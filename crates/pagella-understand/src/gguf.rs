//! Minimal GGUF v3 single-tensor F32 reader/writer used to exercise the model
//! weight container format without external dependencies.

use std::fmt;

const MAGIC: &[u8; 4] = b"GGUF";
const VERSION: u32 = 3;
const GGML_TYPE_F32: u32 = 0;
const ALIGNMENT: usize = 32;

/// Errors produced by GGUF parsing/writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GgufError {
    /// File does not start with `GGUF`.
    BadMagic,
    /// Version is not 3.
    UnsupportedVersion(u32),
    /// Tensor count other than one is unsupported by this minimal codec.
    UnsupportedTensorCount(u64),
    /// Metadata count other than zero is unsupported by the single-tensor codec.
    UnsupportedMetadataCount(u64),
    /// Metadata value type is not a supported string.
    UnsupportedMetadataType(u32),
    /// Tensor type is not F32.
    UnsupportedType(u32),
    /// Input ended before a required structure.
    Truncated,
    /// Tensor name is not valid UTF-8.
    InvalidName,
    /// Tensor shape product does not match data length or overflows.
    InvalidShape,
}

impl fmt::Display for GgufError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => formatter.write_str("invalid GGUF magic"),
            Self::UnsupportedVersion(version) => {
                write!(formatter, "unsupported GGUF version {version}")
            }
            Self::UnsupportedTensorCount(count) => {
                write!(formatter, "unsupported GGUF tensor count {count}")
            }
            Self::UnsupportedMetadataCount(count) => {
                write!(formatter, "unsupported GGUF metadata count {count}")
            }
            Self::UnsupportedMetadataType(kind) => {
                write!(formatter, "unsupported GGUF metadata type {kind}")
            }
            Self::UnsupportedType(kind) => write!(formatter, "unsupported GGUF tensor type {kind}"),
            Self::Truncated => formatter.write_str("truncated GGUF data"),
            Self::InvalidName => formatter.write_str("invalid UTF-8 tensor name"),
            Self::InvalidShape => formatter.write_str("invalid GGUF tensor shape or data length"),
        }
    }
}

impl std::error::Error for GgufError {}

/// One decoded single-tensor F32 GGUF file.
#[derive(Debug, Clone, PartialEq)]
pub struct GgufFile {
    /// Tensor name.
    pub name: String,
    /// Shape dimensions.
    pub dims: Vec<u64>,
    /// Row-major F32 values.
    pub data: Vec<f32>,
}

fn align_up(position: usize, alignment: usize) -> usize {
    position.div_ceil(alignment) * alignment
}

fn shape_len(dims: &[u64]) -> Result<usize, GgufError> {
    if dims.is_empty() || dims.contains(&0) {
        return Err(GgufError::InvalidShape);
    }
    let product = dims
        .iter()
        .try_fold(1u64, |product, &dimension| product.checked_mul(dimension))
        .ok_or(GgufError::InvalidShape)?;
    usize::try_from(product).map_err(|_| GgufError::InvalidShape)
}

/// Writes a GGUF v3 file with one F32 tensor and no metadata.
pub fn write_gguf_f32(name: &str, dims: &[u64], data: &[f32]) -> Result<Vec<u8>, GgufError> {
    let expected = shape_len(dims)?;
    if data.len() != expected {
        return Err(GgufError::InvalidShape);
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&(name.len() as u64).to_le_bytes());
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&(dims.len() as u32).to_le_bytes());
    for dimension in dims {
        bytes.extend_from_slice(&dimension.to_le_bytes());
    }
    bytes.extend_from_slice(&GGML_TYPE_F32.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    let data_offset = align_up(bytes.len(), ALIGNMENT);
    bytes.resize(data_offset, 0);
    for value in data {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    Ok(bytes)
}

fn read_u32(bytes: &[u8], position: &mut usize) -> Result<u32, GgufError> {
    let end = position.checked_add(4).ok_or(GgufError::Truncated)?;
    let slice = bytes.get(*position..end).ok_or(GgufError::Truncated)?;
    let mut array = [0u8; 4];
    array.copy_from_slice(slice);
    *position = end;
    Ok(u32::from_le_bytes(array))
}

fn read_u64(bytes: &[u8], position: &mut usize) -> Result<u64, GgufError> {
    let end = position.checked_add(8).ok_or(GgufError::Truncated)?;
    let slice = bytes.get(*position..end).ok_or(GgufError::Truncated)?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    *position = end;
    Ok(u64::from_le_bytes(array))
}

/// Reads a minimal GGUF v3 single-tensor F32 file.
pub fn read_gguf_f32(bytes: &[u8]) -> Result<GgufFile, GgufError> {
    if bytes.len() < 4 || &bytes[..4] != MAGIC {
        return Err(GgufError::BadMagic);
    }
    let mut position = 4usize;
    let version = read_u32(bytes, &mut position)?;
    if version != VERSION {
        return Err(GgufError::UnsupportedVersion(version));
    }
    let tensor_count = read_u64(bytes, &mut position)?;
    if tensor_count != 1 {
        return Err(GgufError::UnsupportedTensorCount(tensor_count));
    }
    let metadata_count = read_u64(bytes, &mut position)?;
    if metadata_count != 0 {
        return Err(GgufError::UnsupportedMetadataCount(metadata_count));
    }
    let name_len = read_u64(bytes, &mut position)?;
    let name_len = usize::try_from(name_len).map_err(|_| GgufError::Truncated)?;
    let name_end = position.checked_add(name_len).ok_or(GgufError::Truncated)?;
    let name_bytes = bytes.get(position..name_end).ok_or(GgufError::Truncated)?;
    let name = std::str::from_utf8(name_bytes)
        .map_err(|_| GgufError::InvalidName)?
        .to_owned();
    position = name_end;
    let n_dims = read_u32(bytes, &mut position)?;
    if n_dims == 0 || n_dims > 8 {
        return Err(GgufError::InvalidShape);
    }
    let mut dims = Vec::with_capacity(n_dims as usize);
    for _ in 0..n_dims {
        dims.push(read_u64(bytes, &mut position)?);
    }
    let expected = shape_len(&dims)?;
    let tensor_type = read_u32(bytes, &mut position)?;
    if tensor_type != GGML_TYPE_F32 {
        return Err(GgufError::UnsupportedType(tensor_type));
    }
    let tensor_offset = read_u64(bytes, &mut position)?;
    let tensor_offset = usize::try_from(tensor_offset).map_err(|_| GgufError::Truncated)?;
    let aligned = align_up(position, ALIGNMENT);
    let data_start = aligned
        .checked_add(tensor_offset)
        .ok_or(GgufError::Truncated)?;
    let byte_len = expected.checked_mul(4).ok_or(GgufError::InvalidShape)?;
    let data_end = data_start
        .checked_add(byte_len)
        .ok_or(GgufError::Truncated)?;
    let data_bytes = bytes
        .get(data_start..data_end)
        .ok_or(GgufError::Truncated)?;
    let mut data = Vec::with_capacity(expected);
    for chunk in data_bytes.chunks_exact(4) {
        let mut array = [0u8; 4];
        array.copy_from_slice(chunk);
        data.push(f32::from_le_bytes(array));
    }
    Ok(GgufFile { name, dims, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_single_f32_tensor() {
        let bytes = write_gguf_f32("weight", &[2, 2], &[1.0, -2.5, 3.0, 4.5]).expect("write");
        assert_eq!(&bytes[..4], b"GGUF");
        let parsed = read_gguf_f32(&bytes).expect("read");
        assert_eq!(parsed.name, "weight");
        assert_eq!(parsed.dims, vec![2, 2]);
        assert_eq!(parsed.data, vec![1.0, -2.5, 3.0, 4.5]);
        assert_eq!(bytes.len(), 112);
    }

    #[test]
    fn rejects_bad_magic_version_shape_and_truncation() {
        let mut bytes = write_gguf_f32("w", &[2], &[1.0, 2.0]).expect("write");
        assert!(matches!(read_gguf_f32(b"BAD!"), Err(GgufError::BadMagic)));
        assert!(write_gguf_f32("w", &[2], &[1.0]).is_err());
        assert!(write_gguf_f32("w", &[], &[]).is_err());
        let mut bad_version = bytes.clone();
        bad_version[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert!(matches!(
            read_gguf_f32(&bad_version),
            Err(GgufError::UnsupportedVersion(2))
        ));
        bytes.truncate(bytes.len() - 4);
        assert!(matches!(read_gguf_f32(&bytes), Err(GgufError::Truncated)));
    }
}

/// One F32 tensor inside a multi-tensor GGUF file.
#[derive(Debug, Clone, PartialEq)]
pub struct GgufTensor {
    /// Tensor name.
    pub name: String,
    /// Shape dimensions.
    pub dims: Vec<u64>,
    /// Row-major F32 values.
    pub data: Vec<f32>,
}

/// A decoded multi-tensor GGUF file (F32 tensors, no metadata).
#[derive(Debug, Clone, PartialEq)]
pub struct GgufMultiFile {
    /// Tensors in file order.
    pub tensors: Vec<GgufTensor>,
}

struct TensorInfo {
    name: String,
    dims: Vec<u64>,
    offset: usize,
    expected: usize,
}

fn encode_tensor_info(
    bytes: &mut Vec<u8>,
    tensor: &GgufTensor,
    offset: usize,
) -> Result<(), GgufError> {
    let expected = shape_len(&tensor.dims)?;
    if tensor.data.len() != expected {
        return Err(GgufError::InvalidShape);
    }
    bytes.extend_from_slice(&(tensor.name.len() as u64).to_le_bytes());
    bytes.extend_from_slice(tensor.name.as_bytes());
    bytes.extend_from_slice(&(tensor.dims.len() as u32).to_le_bytes());
    for dimension in &tensor.dims {
        bytes.extend_from_slice(&dimension.to_le_bytes());
    }
    bytes.extend_from_slice(&GGML_TYPE_F32.to_le_bytes());
    bytes.extend_from_slice(&(offset as u64).to_le_bytes());
    Ok(())
}

fn decode_tensor_info(bytes: &[u8], position: &mut usize) -> Result<TensorInfo, GgufError> {
    let name_len = usize::try_from(read_u64(bytes, position)?).map_err(|_| GgufError::Truncated)?;
    let name_end = position.checked_add(name_len).ok_or(GgufError::Truncated)?;
    let name = std::str::from_utf8(bytes.get(*position..name_end).ok_or(GgufError::Truncated)?)
        .map_err(|_| GgufError::InvalidName)?
        .to_owned();
    *position = name_end;
    let n_dims = read_u32(bytes, position)?;
    if n_dims == 0 || n_dims > 8 {
        return Err(GgufError::InvalidShape);
    }
    let mut dims = Vec::with_capacity(n_dims as usize);
    for _ in 0..n_dims {
        dims.push(read_u64(bytes, position)?);
    }
    let expected = shape_len(&dims)?;
    let tensor_type = read_u32(bytes, position)?;
    if tensor_type != GGML_TYPE_F32 {
        return Err(GgufError::UnsupportedType(tensor_type));
    }
    let offset = usize::try_from(read_u64(bytes, position)?).map_err(|_| GgufError::Truncated)?;
    Ok(TensorInfo {
        name,
        dims,
        offset,
        expected,
    })
}

fn decode_tensor_data(
    bytes: &[u8],
    data_start: usize,
    info: &TensorInfo,
) -> Result<Vec<f32>, GgufError> {
    let start = data_start
        .checked_add(info.offset)
        .ok_or(GgufError::Truncated)?;
    let byte_len = info
        .expected
        .checked_mul(4)
        .ok_or(GgufError::InvalidShape)?;
    let end = start.checked_add(byte_len).ok_or(GgufError::Truncated)?;
    let slice = bytes.get(start..end).ok_or(GgufError::Truncated)?;
    Ok(slice
        .chunks_exact(4)
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect())
}

/// Writes a GGUF v3 file containing multiple aligned F32 tensors.
pub fn write_gguf_f32_multi(tensors: &[GgufTensor]) -> Result<Vec<u8>, GgufError> {
    write_gguf_f32_multi_with_metadata(tensors, &[])
}

/// Writes a multi-tensor GGUF v3 file with string metadata entries.
pub fn write_gguf_f32_multi_with_metadata(
    tensors: &[GgufTensor],
    metadata: &[(String, String)],
) -> Result<Vec<u8>, GgufError> {
    if tensors.is_empty() {
        return Err(GgufError::UnsupportedTensorCount(0));
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&(tensors.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(metadata.len() as u64).to_le_bytes());
    for (key, value) in metadata {
        bytes.extend_from_slice(&(key.len() as u64).to_le_bytes());
        bytes.extend_from_slice(key.as_bytes());
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
        bytes.extend_from_slice(value.as_bytes());
    }
    let mut offset = 0usize;
    for tensor in tensors {
        encode_tensor_info(&mut bytes, tensor, offset)?;
        let byte_len = shape_len(&tensor.dims)?
            .checked_mul(4)
            .ok_or(GgufError::InvalidShape)?;
        offset = align_up(offset + byte_len, ALIGNMENT);
    }
    let data_start = align_up(bytes.len(), ALIGNMENT);
    bytes.resize(data_start, 0);
    for tensor in tensors {
        for value in &tensor.data {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let aligned_end = align_up(bytes.len(), ALIGNMENT);
        bytes.resize(aligned_end, 0);
    }
    Ok(bytes)
}

/// Reads a multi-tensor GGUF v3 file containing only F32 tensors.
pub fn read_gguf_f32_multi(bytes: &[u8]) -> Result<GgufMultiFile, GgufError> {
    read_gguf_f32_multi_with_metadata(bytes).map(|(file, _)| file)
}

/// Reads a multi-tensor GGUF file and its string metadata entries.
pub fn read_gguf_f32_multi_with_metadata(
    bytes: &[u8],
) -> Result<(GgufMultiFile, Vec<(String, String)>), GgufError> {
    if bytes.len() < 4 || &bytes[..4] != MAGIC {
        return Err(GgufError::BadMagic);
    }
    let mut position = 4usize;
    let version = read_u32(bytes, &mut position)?;
    if version != VERSION {
        return Err(GgufError::UnsupportedVersion(version));
    }
    let tensor_count = usize::try_from(read_u64(bytes, &mut position)?)
        .map_err(|_| GgufError::UnsupportedTensorCount(u64::MAX))?;
    if tensor_count == 0 {
        return Err(GgufError::UnsupportedTensorCount(0));
    }
    let metadata_count = usize::try_from(read_u64(bytes, &mut position)?)
        .map_err(|_| GgufError::UnsupportedMetadataCount(u64::MAX))?;
    let mut metadata = Vec::with_capacity(metadata_count);
    for _ in 0..metadata_count {
        let key_len =
            usize::try_from(read_u64(bytes, &mut position)?).map_err(|_| GgufError::Truncated)?;
        let key_end = position.checked_add(key_len).ok_or(GgufError::Truncated)?;
        let key = std::str::from_utf8(bytes.get(position..key_end).ok_or(GgufError::Truncated)?)
            .map_err(|_| GgufError::InvalidName)?
            .to_owned();
        position = key_end;
        let value_type = read_u32(bytes, &mut position)?;
        if value_type != 8 {
            return Err(GgufError::UnsupportedMetadataType(value_type));
        }
        let value_len =
            usize::try_from(read_u64(bytes, &mut position)?).map_err(|_| GgufError::Truncated)?;
        let value_end = position
            .checked_add(value_len)
            .ok_or(GgufError::Truncated)?;
        let value =
            std::str::from_utf8(bytes.get(position..value_end).ok_or(GgufError::Truncated)?)
                .map_err(|_| GgufError::InvalidName)?
                .to_owned();
        position = value_end;
        metadata.push((key, value));
    }
    let mut infos = Vec::with_capacity(tensor_count);
    for _ in 0..tensor_count {
        infos.push(decode_tensor_info(bytes, &mut position)?);
    }
    let data_start = align_up(position, ALIGNMENT);
    let mut tensors = Vec::with_capacity(tensor_count);
    for info in &infos {
        tensors.push(GgufTensor {
            name: info.name.clone(),
            dims: info.dims.clone(),
            data: decode_tensor_data(bytes, data_start, info)?,
        });
    }
    Ok((GgufMultiFile { tensors }, metadata))
}

#[cfg(test)]
mod multi_tensor_tests {
    use super::*;

    #[test]
    fn roundtrips_multiple_f32_tensors() {
        let tensors = vec![
            GgufTensor {
                name: "embed.weight".to_owned(),
                dims: vec![2, 2],
                data: vec![1.0, 2.0, 3.0, 4.0],
            },
            GgufTensor {
                name: "norm.weight".to_owned(),
                dims: vec![3],
                data: vec![-1.5, 0.0, 1.5],
            },
        ];
        let bytes = write_gguf_f32_multi(&tensors).expect("write multi");
        let parsed = read_gguf_f32_multi(&bytes).expect("read multi");
        assert_eq!(parsed.tensors, tensors);
        assert_eq!(&bytes[..4], b"GGUF");
    }

    #[test]
    fn rejects_empty_bad_type_and_truncated_multi_files() {
        assert!(write_gguf_f32_multi(&[]).is_err());
        let tensors = vec![GgufTensor {
            name: "w".to_owned(),
            dims: vec![2],
            data: vec![1.0, 2.0],
        }];
        let mut bytes = write_gguf_f32_multi(&tensors).expect("write");
        let mut bad_type = bytes.clone();
        let info_start = 4 + 4 + 8 + 8;
        let name_len = bad_type[info_start] as usize;
        let type_position = info_start + 8 + name_len + 4 + 8;
        bad_type[type_position..type_position + 4].copy_from_slice(&2u32.to_le_bytes());
        assert!(matches!(
            read_gguf_f32_multi(&bad_type),
            Err(GgufError::UnsupportedType(2))
        ));
        bytes.truncate(8);
        assert!(matches!(
            read_gguf_f32_multi(&bytes),
            Err(GgufError::Truncated)
        ));
    }

    #[test]
    fn roundtrips_string_metadata_with_tensors() {
        let tensors = vec![GgufTensor {
            name: "w".to_owned(),
            dims: vec![2],
            data: vec![1.0, 2.0],
        }];
        let metadata = vec![
            ("general.name".to_owned(), "demo-model".to_owned()),
            ("license".to_owned(), "OFL-1.1".to_owned()),
        ];
        let bytes = write_gguf_f32_multi_with_metadata(&tensors, &metadata).expect("write");
        let (file, parsed) = read_gguf_f32_multi_with_metadata(&bytes).expect("read");
        assert_eq!(file.tensors, tensors);
        assert_eq!(parsed, metadata);
    }
}

const GGML_TYPE_Q8_0: u32 = 30;

/// One symmetric int8 tensor stored with a single scale in GGUF.
#[derive(Debug, Clone, PartialEq)]
pub struct GgufQuantTensor {
    /// Tensor name.
    pub name: String,
    /// Shape dimensions.
    pub dims: Vec<u64>,
    /// Dequantization scale.
    pub scale: f32,
    /// Signed quantized values.
    pub data: Vec<i8>,
}

/// Writes a GGUF v3 file with one Q8_0-style f32 scale and int8 payload.
pub fn write_gguf_q8_0(
    name: &str,
    dims: &[u64],
    scale: f32,
    data: &[i8],
) -> Result<Vec<u8>, GgufError> {
    let expected = shape_len(dims)?;
    if data.len() != expected {
        return Err(GgufError::InvalidShape);
    }
    if !scale.is_finite() || scale <= 0.0 {
        return Err(GgufError::InvalidShape);
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&1u64.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    bytes.extend_from_slice(&(name.len() as u64).to_le_bytes());
    bytes.extend_from_slice(name.as_bytes());
    bytes.extend_from_slice(&(dims.len() as u32).to_le_bytes());
    for dimension in dims {
        bytes.extend_from_slice(&dimension.to_le_bytes());
    }
    bytes.extend_from_slice(&GGML_TYPE_Q8_0.to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    let data_start = align_up(bytes.len(), ALIGNMENT);
    bytes.resize(data_start, 0);
    bytes.extend_from_slice(&scale.to_le_bytes());
    for value in data {
        bytes.push(*value as u8);
    }
    let aligned_end = align_up(bytes.len(), ALIGNMENT);
    bytes.resize(aligned_end, 0);
    Ok(bytes)
}

/// Reads a GGUF v3 file containing one Q8_0-style scale/int8 tensor.
pub fn read_gguf_q8_0(bytes: &[u8]) -> Result<GgufQuantTensor, GgufError> {
    if bytes.len() < 4 || &bytes[..4] != MAGIC {
        return Err(GgufError::BadMagic);
    }
    let mut position = 4usize;
    if read_u32(bytes, &mut position)? != VERSION {
        return Err(GgufError::UnsupportedVersion(VERSION));
    }
    if read_u64(bytes, &mut position)? != 1 {
        return Err(GgufError::UnsupportedTensorCount(1));
    }
    if read_u64(bytes, &mut position)? != 0 {
        return Err(GgufError::UnsupportedMetadataCount(0));
    }
    let name_len =
        usize::try_from(read_u64(bytes, &mut position)?).map_err(|_| GgufError::Truncated)?;
    let name_end = position.checked_add(name_len).ok_or(GgufError::Truncated)?;
    let name = std::str::from_utf8(bytes.get(position..name_end).ok_or(GgufError::Truncated)?)
        .map_err(|_| GgufError::InvalidName)?
        .to_owned();
    position = name_end;
    let n_dims = read_u32(bytes, &mut position)?;
    if n_dims == 0 || n_dims > 8 {
        return Err(GgufError::InvalidShape);
    }
    let mut dims = Vec::with_capacity(n_dims as usize);
    for _ in 0..n_dims {
        dims.push(read_u64(bytes, &mut position)?);
    }
    let expected = shape_len(&dims)?;
    let tensor_type = read_u32(bytes, &mut position)?;
    if tensor_type != GGML_TYPE_Q8_0 {
        return Err(GgufError::UnsupportedType(tensor_type));
    }
    let offset =
        usize::try_from(read_u64(bytes, &mut position)?).map_err(|_| GgufError::Truncated)?;
    let data_start = align_up(position, ALIGNMENT)
        .checked_add(offset)
        .ok_or(GgufError::Truncated)?;
    let end = data_start
        .checked_add(4 + expected)
        .ok_or(GgufError::Truncated)?;
    let slice = bytes.get(data_start..end).ok_or(GgufError::Truncated)?;
    let mut scale_bytes = [0u8; 4];
    scale_bytes.copy_from_slice(&slice[..4]);
    let scale = f32::from_le_bytes(scale_bytes);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(GgufError::InvalidShape);
    }
    let data = slice[4..].iter().map(|byte| *byte as i8).collect();
    Ok(GgufQuantTensor {
        name,
        dims,
        scale,
        data,
    })
}

/// A decoded multi-tensor GGUF file with Q8_0 quantized tensors.
#[derive(Debug, Clone, PartialEq)]
pub struct Q8_0MultiFile {
    /// Quantized tensors in file order.
    pub tensors: Vec<GgufQuantTensor>,
}

fn encode_q8_0_tensor_info(
    bytes: &mut Vec<u8>,
    tensor: &GgufQuantTensor,
    offset: usize,
) -> Result<(), GgufError> {
    let expected = shape_len(&tensor.dims)?;
    if tensor.data.len() != expected {
        return Err(GgufError::InvalidShape);
    }
    if !tensor.scale.is_finite() || tensor.scale <= 0.0 {
        return Err(GgufError::InvalidShape);
    }
    bytes.extend_from_slice(&(tensor.name.len() as u64).to_le_bytes());
    bytes.extend_from_slice(tensor.name.as_bytes());
    bytes.extend_from_slice(&(tensor.dims.len() as u32).to_le_bytes());
    for dimension in &tensor.dims {
        bytes.extend_from_slice(&dimension.to_le_bytes());
    }
    bytes.extend_from_slice(&GGML_TYPE_Q8_0.to_le_bytes());
    bytes.extend_from_slice(&(offset as u64).to_le_bytes());
    Ok(())
}

/// Writes a GGUF v3 file containing multiple aligned Q8_0 tensors.
pub fn write_gguf_q8_0_multi(tensors: &[GgufQuantTensor]) -> Result<Vec<u8>, GgufError> {
    if tensors.is_empty() {
        return Err(GgufError::UnsupportedTensorCount(0));
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&(tensors.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes());
    let mut offset = 0usize;
    for tensor in tensors {
        encode_q8_0_tensor_info(&mut bytes, tensor, offset)?;
        let byte_len = shape_len(&tensor.dims)?
            .checked_add(4)
            .ok_or(GgufError::InvalidShape)?;
        offset = align_up(offset + byte_len, ALIGNMENT);
    }
    let data_start = align_up(bytes.len(), ALIGNMENT);
    bytes.resize(data_start, 0);
    for tensor in tensors {
        bytes.extend_from_slice(&tensor.scale.to_le_bytes());
        for value in &tensor.data {
            bytes.push(*value as u8);
        }
        let aligned_end = align_up(bytes.len(), ALIGNMENT);
        bytes.resize(aligned_end, 0);
    }
    Ok(bytes)
}

/// Reads a GGUF v3 file containing multiple Q8_0 tensors.
pub fn read_gguf_q8_0_multi(bytes: &[u8]) -> Result<Q8_0MultiFile, GgufError> {
    if bytes.len() < 4 || &bytes[..4] != MAGIC {
        return Err(GgufError::BadMagic);
    }
    let mut position = 4usize;
    if read_u32(bytes, &mut position)? != VERSION {
        return Err(GgufError::UnsupportedVersion(VERSION));
    }
    let tensor_count = usize::try_from(read_u64(bytes, &mut position)?)
        .map_err(|_| GgufError::UnsupportedTensorCount(u64::MAX))?;
    if tensor_count == 0 {
        return Err(GgufError::UnsupportedTensorCount(0));
    }
    if read_u64(bytes, &mut position)? != 0 {
        return Err(GgufError::UnsupportedMetadataCount(0));
    }
    let mut infos = Vec::with_capacity(tensor_count);
    for _ in 0..tensor_count {
        let name_len =
            usize::try_from(read_u64(bytes, &mut position)?).map_err(|_| GgufError::Truncated)?;
        let name_end = position.checked_add(name_len).ok_or(GgufError::Truncated)?;
        let name = std::str::from_utf8(bytes.get(position..name_end).ok_or(GgufError::Truncated)?)
            .map_err(|_| GgufError::InvalidName)?
            .to_owned();
        position = name_end;
        let n_dims = read_u32(bytes, &mut position)?;
        if n_dims == 0 || n_dims > 8 {
            return Err(GgufError::InvalidShape);
        }
        let mut dims = Vec::with_capacity(n_dims as usize);
        for _ in 0..n_dims {
            dims.push(read_u64(bytes, &mut position)?);
        }
        let expected = shape_len(&dims)?;
        let tensor_type = read_u32(bytes, &mut position)?;
        if tensor_type != GGML_TYPE_Q8_0 {
            return Err(GgufError::UnsupportedType(tensor_type));
        }
        let offset =
            usize::try_from(read_u64(bytes, &mut position)?).map_err(|_| GgufError::Truncated)?;
        infos.push((name, dims, offset, expected));
    }
    let data_start = align_up(position, ALIGNMENT);
    let mut tensors = Vec::with_capacity(infos.len());
    for (name, dims, offset, expected) in infos {
        let start = data_start.checked_add(offset).ok_or(GgufError::Truncated)?;
        let byte_len = expected.checked_add(4).ok_or(GgufError::InvalidShape)?;
        let end = start.checked_add(byte_len).ok_or(GgufError::Truncated)?;
        let slice = bytes.get(start..end).ok_or(GgufError::Truncated)?;
        let scale = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
        if !scale.is_finite() || scale <= 0.0 {
            return Err(GgufError::InvalidShape);
        }
        let data = slice[4..].iter().map(|byte| *byte as i8).collect();
        tensors.push(GgufQuantTensor {
            name,
            dims,
            scale,
            data,
        });
    }
    Ok(Q8_0MultiFile { tensors })
}

#[cfg(test)]
mod quant_tensor_tests {
    use super::*;

    #[test]
    fn roundtrips_q8_0_scale_and_values() {
        let bytes = write_gguf_q8_0("q.weight", &[2, 2], 0.125, &[-1, 0, 1, -2]).expect("write");
        let parsed = read_gguf_q8_0(&bytes).expect("read");
        assert_eq!(parsed.name, "q.weight");
        assert_eq!(parsed.dims, vec![2, 2]);
        assert_eq!(parsed.scale, 0.125);
        assert_eq!(parsed.data, vec![-1, 0, 1, -2]);
    }

    #[test]
    fn rejects_invalid_q8_0_scale_shape_and_type() {
        assert!(write_gguf_q8_0("w", &[2], 0.0, &[1, 2]).is_err());
        assert!(write_gguf_q8_0("w", &[2], 1.0, &[1]).is_err());
        let mut bytes = write_gguf_q8_0("w", &[2], 1.0, &[1, 2]).expect("write");
        let info_start = 4 + 4 + 8 + 8;
        let name_len = bytes[info_start] as usize;
        let type_position = info_start + 8 + name_len + 4 + 8;
        bytes[type_position..type_position + 4].copy_from_slice(&GGML_TYPE_F32.to_le_bytes());
        assert!(matches!(
            read_gguf_q8_0(&bytes),
            Err(GgufError::UnsupportedType(0))
        ));
    }

    #[test]
    fn roundtrips_multiple_q8_0_tensors() {
        let tensors = vec![
            GgufQuantTensor {
                name: "layers.0.weight".to_owned(),
                dims: vec![2, 2],
                scale: 0.25,
                data: vec![-2, -1, 0, 3],
            },
            GgufQuantTensor {
                name: "layers.0.bias".to_owned(),
                dims: vec![2],
                scale: 0.125,
                data: vec![1, -4],
            },
        ];
        let bytes = write_gguf_q8_0_multi(&tensors).expect("write multi");
        let parsed = read_gguf_q8_0_multi(&bytes).expect("read multi");
        assert_eq!(parsed.tensors, tensors);
        assert!(write_gguf_q8_0_multi(&[]).is_err());
    }

    #[test]
    fn rejects_truncated_and_wrong_type_q8_0_multi() {
        let tensors = vec![GgufQuantTensor {
            name: "w".to_owned(),
            dims: vec![4],
            scale: 1.0,
            data: vec![1, 2, 3, 4],
        }];
        let mut bytes = write_gguf_q8_0_multi(&tensors).expect("write");
        bytes.truncate(bytes.len() / 2);
        assert!(read_gguf_q8_0_multi(&bytes).is_err());
        let mut bytes = write_gguf_q8_0_multi(&tensors).expect("write");
        let name_len = 1usize;
        let type_position = 4 + 4 + 8 + 8 + 8 + name_len + 4 + 8;
        bytes[type_position..type_position + 4].copy_from_slice(&GGML_TYPE_F32.to_le_bytes());
        assert!(matches!(
            read_gguf_q8_0_multi(&bytes),
            Err(GgufError::UnsupportedType(0))
        ));
    }
}
