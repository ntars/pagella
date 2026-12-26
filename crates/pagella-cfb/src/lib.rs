//! OLE/CFB (Compound File Binary, MS-CFB) container reader.
//!
//! Pure-Rust reader for the Compound File Binary Format used by legacy
//! Office `.doc`/`.xls`/`.ppt` files and some WPS containers. Implements
//! header parsing, FAT/DIFAT chains, directory entries, mini-stream and
//! stream extraction with cycle protection.

#![forbid(unsafe_code)]

/// Errors returned when parsing a CFB container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfbError {
    /// File too short or truncated.
    Truncated(String),
    /// Bad CFB signature.
    BadSignature,
    /// Invalid header fields.
    InvalidHeader(String),
    /// Cyclic or out-of-range sector chain.
    InvalidChain(String),
    /// Requested stream was not found.
    NotFound(String),
}

impl core::fmt::Display for CfbError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated(message) => write!(f, "CFB truncated: {message}"),
            Self::BadSignature => f.write_str("not a CFB container (bad signature)"),
            Self::InvalidHeader(message) => write!(f, "invalid CFB header: {message}"),
            Self::InvalidChain(message) => write!(f, "invalid CFB chain: {message}"),
            Self::NotFound(name) => write!(f, "CFB stream not found: {name}"),
        }
    }
}

impl std::error::Error for CfbError {}

const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const END_OF_CHAIN: u32 = 0xFFFF_FFFE;
const FREE_SECTOR: u32 = 0xFFFF_FFFF;

/// One directory entry.
#[derive(Debug, Clone)]
pub struct DirectoryEntry {
    /// Entry name (UTF-16LE decoded).
    pub name: String,
    /// Object type: 1 storage, 2 stream, 5 root storage.
    pub object_type: u8,
    /// Starting sector.
    pub start_sector: u32,
    /// Stream size in bytes.
    pub size: u64,
}

/// A parsed CFB container.
#[derive(Debug, Clone)]
pub struct CfbFile {
    data: Vec<u8>,
    sector_size: usize,
    mini_sector_size: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini_cutoff: u64,
    directory: Vec<DirectoryEntry>,
    mini_stream: Vec<u8>,
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, CfbError> {
    let slice = data
        .get(offset..offset + 2)
        .ok_or_else(|| CfbError::Truncated("u16".to_owned()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, CfbError> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| CfbError::Truncated("u32".to_owned()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

impl CfbFile {
    /// Parses a CFB container from bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, CfbError> {
        if bytes.len() < 512 {
            return Err(CfbError::Truncated(
                "header smaller than 512 bytes".to_owned(),
            ));
        }
        if bytes[..8] != SIGNATURE {
            return Err(CfbError::BadSignature);
        }
        let sector_shift = read_u16(bytes, 30)? as usize;
        let mini_sector_shift = read_u16(bytes, 32)? as usize;
        if sector_shift > 16 || mini_sector_shift > 16 {
            return Err(CfbError::InvalidHeader("sector shift too large".to_owned()));
        }
        let sector_size = 1usize << sector_shift;
        let mini_sector_size = 1usize << mini_sector_shift;

        let num_fat_sectors = read_u32(bytes, 44)? as usize;
        let first_dir_sector = read_u32(bytes, 48)?;
        let mini_cutoff = read_u32(bytes, 56)? as u64;
        let first_mini_fat_sector = read_u32(bytes, 60)?;
        let _num_mini_fat_sectors = read_u32(bytes, 64)? as usize;
        let first_difat_sector = read_u32(bytes, 68)?;
        let _num_difat_sectors = read_u32(bytes, 72)? as usize;

        // DIFAT list: 109 entries in header + optional DIFAT sectors.
        let mut fat_sectors: Vec<u32> = Vec::new();
        for i in 0..109 {
            let entry = read_u32(bytes, 76 + i * 4)?;
            if entry == FREE_SECTOR || entry == END_OF_CHAIN {
                break;
            }
            fat_sectors.push(entry);
        }
        let mut difat_sector = first_difat_sector;
        let mut difat_visited = std::collections::HashSet::new();
        while difat_sector != END_OF_CHAIN
            && difat_sector != FREE_SECTOR
            && difat_visited.insert(difat_sector)
            && difat_visited.len() <= 2048
        {
            let slice = sector_slice(bytes, difat_sector, sector_size)?;
            let entries_per_sector = sector_size / 4 - 1;
            for i in 0..entries_per_sector {
                let entry = read_u32(slice, i * 4)?;
                if entry == FREE_SECTOR || entry == END_OF_CHAIN {
                    continue;
                }
                fat_sectors.push(entry);
            }
            difat_sector = read_u32(slice, sector_size - 4)?;
        }
        fat_sectors.truncate(num_fat_sectors.max(fat_sectors.len()));

        let mut fat = Vec::new();
        for &fat_sector in &fat_sectors {
            let slice = sector_slice(bytes, fat_sector, sector_size)?;
            for i in 0..sector_size / 4 {
                fat.push(read_u32(slice, i * 4)?);
            }
        }

        let directory = read_directory(bytes, &fat, first_dir_sector, sector_size)?;

        // Mini FAT.
        let mut mini_fat = Vec::new();
        for sector in chain(&fat, first_mini_fat_sector, bytes.len() / sector_size + 2)? {
            let slice = sector_slice(bytes, sector, sector_size)?;
            for i in 0..sector_size / 4 {
                mini_fat.push(read_u32(slice, i * 4)?);
            }
        }

        // Mini stream from the root entry.
        let mini_stream = if let Some(root) = directory.first() {
            if root.object_type == 5 && root.size > 0 {
                let sectors = chain(&fat, root.start_sector, bytes.len() / sector_size + 2)?;
                let mut out = Vec::new();
                for sector in sectors {
                    out.extend_from_slice(sector_slice(bytes, sector, sector_size)?);
                }
                out.truncate(root.size as usize);
                out
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        Ok(Self {
            data: bytes.to_vec(),
            sector_size,
            mini_sector_size,
            fat,
            mini_fat,
            mini_cutoff,
            directory,
            mini_stream,
        })
    }

    /// Lists directory entries.
    #[must_use]
    pub fn entries(&self) -> &[DirectoryEntry] {
        &self.directory
    }

    /// Lists stream names (object type 2).
    #[must_use]
    pub fn stream_names(&self) -> Vec<&str> {
        self.directory
            .iter()
            .filter(|entry| entry.object_type == 2)
            .map(|entry| entry.name.as_str())
            .collect()
    }

    /// Reads a stream by name.
    pub fn read_stream(&self, name: &str) -> Result<Vec<u8>, CfbError> {
        let entry = self
            .directory
            .iter()
            .find(|entry| entry.object_type == 2 && entry.name == name)
            .ok_or_else(|| CfbError::NotFound(name.to_owned()))?;
        if entry.size < self.mini_cutoff && !self.mini_fat.is_empty() {
            let mut out = Vec::with_capacity(entry.size as usize);
            let mut sector = entry.start_sector;
            let mut visited = std::collections::HashSet::new();
            while sector != END_OF_CHAIN {
                if !visited.insert(sector) || sector as usize >= self.mini_fat.len() {
                    break;
                }
                let start = sector as usize * self.mini_sector_size;
                let end = (start + self.mini_sector_size).min(self.mini_stream.len());
                if start < self.mini_stream.len() {
                    out.extend_from_slice(&self.mini_stream[start..end]);
                }
                let next = self.mini_fat[sector as usize];
                if next == FREE_SECTOR || next == END_OF_CHAIN {
                    break;
                }
                sector = next;
            }
            out.truncate(entry.size as usize);
            Ok(out)
        } else {
            let mut out = Vec::new();
            let mut sector = entry.start_sector;
            let mut visited = std::collections::HashSet::new();
            while sector != END_OF_CHAIN && sector != FREE_SECTOR {
                if !visited.insert(sector) || sector as usize >= self.fat.len() {
                    return Err(CfbError::InvalidChain(
                        "cycle or out-of-range sector".to_owned(),
                    ));
                }
                let slice = sector_slice(&self.data, sector, self.sector_size)?;
                out.extend_from_slice(slice);
                sector = self.fat[sector as usize];
            }
            out.truncate(entry.size as usize);
            Ok(out)
        }
    }
}

fn sector_slice(data: &[u8], sector: u32, sector_size: usize) -> Result<&[u8], CfbError> {
    let start = (sector as usize + 1) * sector_size;
    data.get(start..start + sector_size)
        .ok_or_else(|| CfbError::InvalidHeader("sector out of range".to_owned()))
}

fn chain(fat: &[u32], start: u32, max_steps: usize) -> Result<Vec<u32>, CfbError> {
    let mut out = Vec::new();
    let mut sector = start;
    let mut visited = std::collections::HashSet::new();
    while sector != END_OF_CHAIN && sector != FREE_SECTOR {
        if out.len() > max_steps || !visited.insert(sector) {
            return Err(CfbError::InvalidChain("cycle in FAT chain".to_owned()));
        }
        if sector as usize >= fat.len() {
            return Err(CfbError::InvalidChain("FAT index out of range".to_owned()));
        }
        out.push(sector);
        let next = fat[sector as usize];
        if next == sector {
            return Err(CfbError::InvalidChain("self-referencing sector".to_owned()));
        }
        sector = next;
    }
    Ok(out)
}

fn read_directory(
    data: &[u8],
    fat: &[u32],
    first_dir_sector: u32,
    sector_size: usize,
) -> Result<Vec<DirectoryEntry>, CfbError> {
    let mut out = Vec::new();
    for sector in chain(fat, first_dir_sector, data.len() / sector_size + 2)? {
        let slice = sector_slice(data, sector, sector_size)?;
        for entry in slice.chunks_exact(128) {
            let name_len = u16::from_le_bytes([entry[64], entry[65]]) as usize;
            let object_type = entry[66];
            if object_type == 0 {
                continue;
            }
            let mut name_units = Vec::new();
            let chars = name_len.saturating_sub(2) / 2;
            for i in 0..chars.min(32) {
                name_units.push(u16::from_le_bytes([entry[i * 2], entry[i * 2 + 1]]));
            }
            let name = String::from_utf16_lossy(&name_units);
            let start_sector = u32::from_le_bytes([entry[116], entry[117], entry[118], entry[119]]);
            let size = u64::from_le_bytes([
                entry[120], entry[121], entry[122], entry[123], entry[124], entry[125], entry[126],
                entry[127],
            ]);
            out.push(DirectoryEntry {
                name,
                object_type,
                start_sector,
                size,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a small CFB with a single root entry + one stream in regular
    /// sectors (stream size >= 4096 to avoid mini-stream complexity).
    fn build_test_cfb(stream_name: &str, payload: &[u8]) -> Vec<u8> {
        assert!(payload.len() >= 4096);
        let sector_size = 512usize;
        let mut sectors: Vec<Vec<u8>> = Vec::new();
        // Sector 0: directory
        let mut dir = vec![0u8; 512];
        // Root entry (index 0)
        write_dir_entry(&mut dir[0..128], "Root Entry", 5, END_OF_CHAIN, 0);
        // Stream entry (index 1)
        let stream_start = 1u32;
        let stream_sectors = payload.len().div_ceil(sector_size) as u32;
        write_dir_entry(
            &mut dir[128..256],
            stream_name,
            2,
            stream_start,
            payload.len() as u64,
        );
        sectors.push(dir);
        // Stream sectors starting at sector 1.
        let mut chunks: Vec<Vec<u8>> = payload
            .chunks(sector_size)
            .map(|chunk| {
                let mut buf = vec![0u8; sector_size];
                buf[..chunk.len()].copy_from_slice(chunk);
                buf
            })
            .collect();
        while chunks.len() < stream_sectors as usize {
            chunks.push(vec![0u8; sector_size]);
        }
        sectors.extend(chunks);
        // FAT sector at the end: one FAT sector covers 128 sectors.
        let fat_sector_index = stream_start + stream_sectors;
        let mut fat = vec![0u32; 128];
        fat[0] = END_OF_CHAIN; // directory sector 0 is single sector
        for i in 0..stream_sectors {
            let s = (1 + i) as usize;
            fat[s] = if i + 1 == stream_sectors {
                END_OF_CHAIN
            } else {
                (s + 1) as u32
            };
        }
        fat[fat_sector_index as usize] = 0xFFFF_FFFD; // FATSECT
        // Reserve slot for the FAT sector itself.
        let mut fat_sector = vec![0u8; 512];
        for (i, value) in fat.iter().enumerate() {
            fat_sector[i * 4..i * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        sectors.push(fat_sector);
        // Header
        let mut out = vec![0u8; 512];
        out[..8].copy_from_slice(&SIGNATURE);
        out[24..26].copy_from_slice(&0x3Eu16.to_le_bytes()); // minor version
        out[26..28].copy_from_slice(&3u16.to_le_bytes()); // major version
        out[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes()); // byte order
        out[30..32].copy_from_slice(&9u16.to_le_bytes()); // sector shift 512
        out[32..34].copy_from_slice(&6u16.to_le_bytes()); // mini sector shift 64
        out[44..48].copy_from_slice(&1u32.to_le_bytes()); // num FAT sectors
        out[48..52].copy_from_slice(&0u32.to_le_bytes()); // first dir sector
        out[56..60].copy_from_slice(&4096u32.to_le_bytes()); // mini cut-off
        out[60..64].copy_from_slice(&END_OF_CHAIN.to_le_bytes()); // first mini FAT
        out[64..68].copy_from_slice(&0u32.to_le_bytes()); // num mini FAT
        out[68..72].copy_from_slice(&END_OF_CHAIN.to_le_bytes()); // first DIFAT
        out[72..76].copy_from_slice(&0u32.to_le_bytes()); // num DIFAT
        // DIFAT[0] = fat sector index
        out[76..80].copy_from_slice(&fat_sector_index.to_le_bytes());
        for i in 1..109 {
            let start = 76 + i * 4;
            out[start..start + 4].copy_from_slice(&FREE_SECTOR.to_le_bytes());
        }
        for sector in sectors {
            out.extend_from_slice(&sector);
        }
        out
    }

    fn write_dir_entry(
        entry: &mut [u8],
        name: &str,
        object_type: u8,
        start_sector: u32,
        size: u64,
    ) {
        let units: Vec<u16> = name.encode_utf16().collect();
        for (i, unit) in units.iter().enumerate().take(31) {
            entry[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        let name_len = ((units.len().min(31) + 1) * 2) as u16;
        entry[64..66].copy_from_slice(&name_len.to_le_bytes());
        entry[66] = object_type;
        entry[67] = 1; // black
        entry[116..120].copy_from_slice(&start_sector.to_le_bytes());
        entry[120..128].copy_from_slice(&size.to_le_bytes());
    }

    #[test]
    fn rejects_bad_signature() {
        assert_eq!(
            CfbFile::parse(b"not cfb").err(),
            Some(CfbError::Truncated(
                "header smaller than 512 bytes".to_owned()
            ))
        );
        let mut bad = vec![0u8; 512];
        bad[..8].copy_from_slice(b"NOTCFB!!");
        assert_eq!(CfbFile::parse(&bad).err(), Some(CfbError::BadSignature));
    }

    #[test]
    fn reads_directory_and_stream() {
        let payload: Vec<u8> = (0..5000).map(|i| (i % 251) as u8).collect();
        let cfb = build_test_cfb("WordDocument", &payload);
        let file = CfbFile::parse(&cfb).expect("parse cfb");
        assert!(file.entries().iter().any(|e| e.name == "Root Entry"));
        assert_eq!(file.stream_names(), vec!["WordDocument"]);
        let stream = file.read_stream("WordDocument").expect("stream");
        assert_eq!(stream, payload);
    }

    #[test]
    fn reports_missing_stream() {
        let payload = vec![0u8; 4096];
        let cfb = build_test_cfb("WordDocument", &payload);
        let file = CfbFile::parse(&cfb).expect("parse cfb");
        assert_eq!(
            file.read_stream("Missing"),
            Err(CfbError::NotFound("Missing".to_owned()))
        );
    }
}
