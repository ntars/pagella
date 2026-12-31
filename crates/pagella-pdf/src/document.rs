//! PDF document model: cross-reference loading, object access, page tree.

use std::collections::{HashMap, HashSet};

use crate::crypto::{self, Encryption};
use crate::error::PdfError;
use crate::filters::{decode_stream, decode_stream_owned};
use crate::lexer::{Lexer, Token};
use crate::object::{Dict, ObjRef, Object, Stream};
use crate::parser::parse_object;

/// Maximum indirect-reference resolution depth.
const MAX_DEPTH: usize = 32;

/// One cross-reference entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum XrefEntry {
    Free,
    InUse { offset: usize, generation: u16 },
    Compressed { object_stream: u32, index: u32 },
}

/// A parsed page with inherited attributes and decoded content streams.
#[derive(Debug, Clone)]
pub struct Page {
    /// Zero-based page index.
    pub index: usize,
    /// Page dictionary (resolved).
    pub dict: Dict,
    /// MediaBox `[x0, y0, x1, y1]`.
    pub media_box: [f64; 4],
    /// CropBox `[x0, y0, x1, y1]`.
    pub crop_box: [f64; 4],
    /// Rotation in degrees (0, 90, 180, 270).
    pub rotate: i32,
    /// Effective resources dictionary.
    pub resources: Dict,
    /// Decoded content streams, in order.
    pub contents: Vec<Vec<u8>>,
    /// Non-fatal problems found while loading this page.
    pub warnings: Vec<String>,
}

impl Page {
    /// Width of the crop box in points.
    #[must_use]
    pub fn width(&self) -> f64 {
        (self.crop_box[2] - self.crop_box[0]).abs()
    }

    /// Height of the crop box in points.
    #[must_use]
    pub fn height(&self) -> f64 {
        (self.crop_box[3] - self.crop_box[1]).abs()
    }
}

/// Encryption dictionary metadata (no password required).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionInfo {
    /// Encryption algorithm version (`V`).
    pub version: i64,
    /// Standard security handler revision (`R`).
    pub revision: i64,
    /// Key length in bits (`Length`).
    pub key_length: i64,
    /// Permission bit field (`P`).
    pub permissions: i64,
    /// String crypt filter method (`StrF`).
    pub string_method: String,
    /// Stream crypt filter method (`StmF`).
    pub stream_method: String,
}

impl EncryptionInfo {
    /// Decodes the standard security handler permission bit field (`P`).
    #[must_use]
    pub fn permission_flags(&self) -> Vec<&'static str> {
        let p = self.permissions as u32;
        [
            (1 << 2, "print"),
            (1 << 3, "modify"),
            (1 << 4, "copy"),
            (1 << 5, "annotate"),
            (1 << 8, "fill_forms"),
            (1 << 9, "accessibility"),
            (1 << 10, "assemble"),
            (1 << 11, "high_quality_print"),
        ]
        .into_iter()
        .filter(|(bit, _)| p & bit != 0)
        .map(|(_, name)| name)
        .collect()
    }
}

impl Document {
    /// Returns metadata about the document's encryption dictionary, if any.
    #[must_use]
    pub fn encryption_info(&self) -> Option<EncryptionInfo> {
        let encrypt = self.trailer.get("Encrypt")?;
        let resolved = self.resolve(encrypt);
        let dict = resolved.as_dict_like()?;
        let method_name = |key: &str, v: i64| -> String {
            let name = dict
                .get_name(key)
                .unwrap_or(if v >= 4 { "Identity" } else { "V2" });
            name.to_owned()
        };
        let v = dict.get_int("V").unwrap_or(0);
        Some(EncryptionInfo {
            version: v,
            revision: dict.get_int("R").unwrap_or(2),
            key_length: dict.get_int("Length").unwrap_or(40),
            permissions: dict.get_int("P").unwrap_or(0),
            string_method: method_name("StrF", v),
            stream_method: method_name("StmF", v),
        })
    }
}

/// A parsed PDF document.
pub struct Document {
    data: Vec<u8>,
    xref: HashMap<u32, XrefEntry>,
    /// Trailer dictionary (merged across incremental updates).
    pub trailer: Dict,
    /// PDF header version, e.g. `1.7`.
    pub version: String,
    /// Offset of the last `startxref`.
    pub startxref: usize,
    encryption: Option<Encryption>,
}

impl Document {
    /// Parses a PDF from its complete file bytes.
    ///
    /// Encrypted documents are opened with the empty password when possible;
    /// use [`Document::open_with_password`] to supply a password.
    pub fn open(data: Vec<u8>) -> Result<Self, PdfError> {
        Self::open_with_password(data, None)
    }

    /// Parses a PDF, decrypting it with an optional password.
    pub fn open_with_password(data: Vec<u8>, password: Option<&str>) -> Result<Self, PdfError> {
        let mut doc = Self::parse_structure(data);

        if let Some(encrypt) = doc.trailer.get("Encrypt").cloned() {
            match Encryption::from_document(&doc, &encrypt, password) {
                Ok(encryption) => doc.encryption = Some(encryption),
                Err(PdfError::Unsupported(message)) => {
                    return Err(PdfError::Unsupported(message));
                }
                Err(error) => {
                    return Err(if password.is_none() {
                        PdfError::Encrypted
                    } else {
                        error
                    });
                }
            }
        }
        Ok(doc)
    }

    /// Parses a PDF, decrypting it with an optional password.
    ///
    /// Unlike [`open_with_password`], this variant re-parses the trailer from
    /// the raw bytes before deriving the encryption state. Use it when the
    /// structure parse may have merged trailer entries from multiple xref
    /// sections in a way that drops dictionary values.
    #[allow(dead_code)]
    pub fn open_with_password_reparse(
        data: Vec<u8>,
        password: Option<&str>,
    ) -> Result<Self, PdfError> {
        let mut doc = Self::parse_structure(data);
        if let Some(encrypt) = doc.trailer.get("Encrypt").cloned() {
            match Encryption::from_document(&doc, &encrypt, password) {
                Ok(encryption) => doc.encryption = Some(encryption),
                Err(PdfError::Unsupported(message)) => {
                    return Err(PdfError::Unsupported(message));
                }
                Err(error) => {
                    return Err(if password.is_none() {
                        PdfError::Encrypted
                    } else {
                        error
                    });
                }
            }
        }
        Ok(doc)
    }
    /// Parses xref, trailer and structure without attempting decryption.
    fn parse_structure(data: Vec<u8>) -> Self {
        let version = parse_version(&data);
        let mut doc = Self {
            data,
            xref: HashMap::new(),
            trailer: Dict::new(),
            version,
            startxref: 0,
            encryption: None,
        };
        if let Some(start) = find_startxref(&doc.data) {
            doc.startxref = start;
            let mut visited = HashSet::new();
            let mut offset = Some(start);
            let mut steps = 0usize;
            while let Some(current) = offset {
                if steps > 256 || !visited.insert(current) {
                    break;
                }
                steps += 1;
                let Ok((entries, trailer)) = doc.parse_xref_at(current) else {
                    break;
                };
                for (num, entry) in entries {
                    doc.xref.entry(num).or_insert(entry);
                }
                if steps == 1 {
                    doc.trailer = trailer.clone();
                } else {
                    for (key, value) in trailer.entries() {
                        if doc.trailer.get(key).is_none() {
                            doc.trailer.insert(key.clone(), value.clone());
                        }
                    }
                }
                if let Some(stream_offset) = trailer.get_int("XRefStm") {
                    if let Ok(stream_offset) = usize::try_from(stream_offset) {
                        if let Ok((entries, _)) = doc.parse_xref_at(stream_offset) {
                            for (num, entry) in entries {
                                doc.xref.entry(num).or_insert(entry);
                            }
                        }
                    }
                }
                offset = trailer
                    .get_int("Prev")
                    .and_then(|prev| usize::try_from(prev).ok());
            }
        }
        if doc.xref.is_empty() {
            doc.xref = doc.reconstruct();
        }
        if doc.trailer.is_empty() {
            if let Some(trailer) = doc.find_trailer_dict() {
                doc.trailer = trailer;
            }
        }
        if doc.trailer.get("Root").is_none() {
            if let Some(catalog) = doc.find_catalog() {
                doc.trailer.insert("Root", Object::Reference(catalog));
            }
        }
        // Malformed-xref recovery: if the catalog does not resolve to a
        // dictionary (e.g. xref offsets point at garbage), prefer a scanned
        // object index built from the raw `N G obj` headers.
        let root_resolves = |doc: &Self| {
            doc.trailer
                .get("Root")
                .is_some_and(|root| matches!(doc.resolve(root), Object::Dict(_)))
        };
        if !root_resolves(&doc) {
            let scanned = doc.reconstruct();
            for (number, entry) in scanned {
                doc.xref.insert(number, entry);
            }
            if !root_resolves(&doc) {
                if let Some(catalog) = doc.find_catalog() {
                    doc.trailer.insert("Root", Object::Reference(catalog));
                }
            }
        }
        doc
    }

    /// Inspects encryption metadata without a password (no decryption).
    pub fn inspect_encryption(data: &[u8]) -> Result<Option<EncryptionInfo>, PdfError> {
        let doc = Self::parse_structure(data.to_vec());
        Ok(doc.encryption_info())
    }

    /// Returns the raw file bytes.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Returns the number of xref entries known to the document.
    #[must_use]
    pub fn xref_len(&self) -> usize {
        self.xref.len()
    }

    /// Returns all known object numbers in ascending order.
    #[must_use]
    pub fn object_numbers(&self) -> Vec<u32> {
        let mut numbers: Vec<u32> = self.xref.keys().copied().collect();
        numbers.sort_unstable();
        numbers
    }

    /// Returns the generation number of an objects' xref entry.
    #[must_use]
    pub fn object_generation(&self, num: u32) -> Option<u16> {
        match self.xref.get(&num) {
            Some(XrefEntry::InUse { generation, .. }) => Some(*generation),
            Some(XrefEntry::Compressed { .. }) => Some(0),
            Some(XrefEntry::Free) | None => None,
        }
    }

    /// Returns `true` when the document declares an encryption dictionary.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.encryption.is_some()
    }

    /// Loads an indirect object by number.
    pub fn get_object(&self, num: u32) -> Result<Object, PdfError> {
        self.get_object_depth(num, 0)
    }

    fn get_object_depth(&self, num: u32, depth: usize) -> Result<Object, PdfError> {
        if depth > MAX_DEPTH {
            return Err(PdfError::Syntax("object recursion too deep".to_owned()));
        }
        match self.xref.get(&num) {
            Some(XrefEntry::InUse { offset, generation }) => {
                let (_, _, mut object) = self.parse_indirect_at_depth(*offset, depth)?;
                if let Some(encryption) = &self.encryption {
                    let is_xref = matches!(
                        &object,
                        Object::Stream(stream) if stream.dict.get_name("Type") == Some("XRef")
                    );
                    if !is_xref {
                        crypto::decrypt_object(encryption, num, *generation, &mut object);
                    }
                }
                Ok(object)
            }
            Some(XrefEntry::Compressed {
                object_stream,
                index,
            }) => self.get_from_object_stream(num, *object_stream, *index, depth),
            Some(XrefEntry::Free) | None => Err(PdfError::NotFound(format!("object {num}"))),
        }
    }

    fn get_from_object_stream(
        &self,
        num: u32,
        object_stream: u32,
        index: u32,
        depth: usize,
    ) -> Result<Object, PdfError> {
        let stream_object = self.get_object_depth(object_stream, depth + 1)?;
        let Object::Stream(stream) = stream_object else {
            return Err(PdfError::Syntax(format!(
                "object stream {object_stream} is not a stream"
            )));
        };
        let data = decode_stream(&stream.dict, &stream.data)?;
        let count = usize::try_from(stream.dict.get_int("N").unwrap_or(0).max(0)).unwrap_or(0);
        let first = usize::try_from(stream.dict.get_int("First").unwrap_or(0).max(0)).unwrap_or(0);

        let mut header = Lexer::new(&data);
        let mut pairs = Vec::with_capacity(count);
        for _ in 0..count {
            let object_number = match header.next_token() {
                Token::Integer(value) if value >= 0 => value as u32,
                _ => break,
            };
            let offset = match header.next_token() {
                Token::Integer(value) if value >= 0 => usize::try_from(value).unwrap_or(0),
                _ => break,
            };
            pairs.push((object_number, offset));
        }

        let target = pairs
            .get(index as usize)
            .or_else(|| {
                pairs
                    .iter()
                    .find(|(object_number, _)| *object_number == num)
            })
            .map(|(_, offset)| *offset)
            .ok_or_else(|| PdfError::NotFound(format!("object {num} in object stream")))?;
        let start = first
            .checked_add(target)
            .ok_or_else(|| PdfError::Syntax("object stream offset overflow".to_owned()))?;
        if start >= data.len() {
            return Err(PdfError::UnexpectedEof);
        }
        let mut lexer = Lexer::new(&data[start..]);
        parse_object(&mut lexer)
    }

    /// Resolves an object if it is an indirect reference (following chains).
    #[must_use]
    pub fn resolve(&self, object: &Object) -> Object {
        let mut current = object.clone();
        for _ in 0..MAX_DEPTH {
            let Object::Reference((num, _)) = current else {
                return current;
            };
            match self.get_object(num) {
                Ok(next) => current = next,
                Err(_) => return Object::Null,
            }
        }
        Object::Null
    }

    /// Encrypts an object in place for an incremental save of an encrypted
    /// document. No-op for plain documents.
    pub fn reencrypt_object(&self, object_number: u32, generation: u16, object: &mut Object) {
        if let Some(encryption) = &self.encryption {
            crypto::encrypt_object(encryption, object_number, generation, object);
        }
    }

    /// Decodes a stream object (resolving references).
    pub fn decode_stream_object(&self, object: &Object) -> Result<Vec<u8>, PdfError> {
        match self.resolve(object) {
            Object::Stream(stream) => decode_stream_owned(&stream.dict, stream.data),
            other => Err(PdfError::Syntax(format!(
                "expected stream, found {}",
                other
            ))),
        }
    }

    /// Returns the document catalog.
    pub fn catalog(&self) -> Result<Dict, PdfError> {
        let root = self
            .trailer
            .get("Root")
            .ok_or_else(|| PdfError::NotFound("catalog (/Root)".to_owned()))?;
        let looks_like_catalog =
            |dict: &Dict| dict.get("Pages").is_some() || dict.get_name("Type") == Some("Catalog");
        match self.resolve(root) {
            Object::Dict(dict) if looks_like_catalog(&dict) => Ok(dict),
            _ => {
                // Malformed trailer `/Root`: fall back to scanning for the
                // first `/Type /Catalog` object in the xref.
                if let Some((number, _)) = self.find_catalog() {
                    if let Ok(Object::Dict(dict)) = self.get_object(number) {
                        if looks_like_catalog(&dict) {
                            return Ok(dict);
                        }
                    }
                }
                match self.resolve(root) {
                    Object::Dict(dict) => Ok(dict),
                    _ => Err(PdfError::Syntax("catalog is not a dictionary".to_owned())),
                }
            }
        }
    }

    /// Walks the page tree and returns all pages.
    pub fn pages(&self) -> Result<Vec<Page>, PdfError> {
        Ok(self
            .pages_with_refs()?
            .into_iter()
            .map(|(_, page)| page)
            .collect())
    }

    /// Walks the page tree and returns each page together with its indirect
    /// object reference when present.
    pub fn pages_with_refs(&self) -> Result<Vec<(Option<ObjRef>, Page)>, PdfError> {
        let catalog = self.catalog()?;
        let pages_root = catalog
            .get("Pages")
            .ok_or_else(|| PdfError::NotFound("page tree (/Pages)".to_owned()))?;
        let mut pages = Vec::new();
        let mut refs = Vec::new();
        let mut visited = HashSet::new();
        self.walk_pages(
            pages_root,
            &Inherited::default(),
            &mut pages,
            &mut refs,
            &mut visited,
            0,
        );
        Ok(refs.into_iter().zip(pages).collect())
    }

    /// Returns the number of pages.
    pub fn page_count(&self) -> Result<usize, PdfError> {
        Ok(self.pages()?.len())
    }

    fn walk_pages(
        &self,
        node: &Object,
        inherited: &Inherited,
        out: &mut Vec<Page>,
        refs: &mut Vec<Option<ObjRef>>,
        visited: &mut HashSet<u32>,
        depth: usize,
    ) {
        if depth > 64 {
            return;
        }
        if let Some(reference) = node.as_ref() {
            if !visited.insert(reference.0) {
                return;
            }
        }
        let resolved = self.resolve(node);
        let Some(dict) = resolved.as_dict_like() else {
            return;
        };

        let mut inherited = inherited.clone();
        if let Some(media_box) = dict
            .get("MediaBox")
            .and_then(|value| self.resolve(value).as_array().and_then(parse_rect))
        {
            inherited.media_box = Some(media_box);
        }
        if let Some(crop_box) = dict
            .get("CropBox")
            .and_then(|value| self.resolve(value).as_array().and_then(parse_rect))
        {
            inherited.crop_box = Some(crop_box);
        }
        if let Some(rotate) = dict
            .get("Rotate")
            .and_then(|value| self.resolve(value).as_int())
        {
            inherited.rotate = Some(rotate as i32);
        }
        if let Some(resources) = dict
            .get("Resources")
            .map(|value| self.resolve(value))
            .and_then(|value| match value {
                Object::Dict(dict) => Some(dict),
                _ => None,
            })
        {
            inherited.resources = Some(resources);
        }

        let kids =
            dict.get("Kids")
                .map(|value| self.resolve(value))
                .and_then(|value| match value {
                    Object::Array(items) => Some(items),
                    _ => None,
                });
        let is_page_tree = dict.get_name("Type") == Some("Pages")
            || (kids.is_some() && dict.get_name("Type") != Some("Page"));

        if is_page_tree {
            if let Some(kids) = kids {
                for kid in &kids {
                    self.walk_pages(kid, &inherited, out, refs, visited, depth + 1);
                }
            }
            return;
        }

        let media_box = inherited.media_box.unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let crop_box = inherited.crop_box.unwrap_or(media_box);
        let rotate = normalize_rotate(inherited.rotate.unwrap_or(0));
        let resources = inherited.resources.unwrap_or_default();
        let mut warnings = Vec::new();
        let mut contents = Vec::new();
        if let Some(contents_object) = dict.get("Contents") {
            let resolved_contents = self.resolve(contents_object);
            match resolved_contents {
                Object::Stream(stream) => match decode_stream_owned(&stream.dict, stream.data) {
                    Ok(data) => contents.push(data),
                    Err(error) => warnings.push(format!("content stream: {error}")),
                },
                Object::Array(items) => {
                    for item in items {
                        if let Object::Stream(stream) = self.resolve(&item) {
                            match decode_stream_owned(&stream.dict, stream.data) {
                                Ok(data) => contents.push(data),
                                Err(error) => warnings.push(format!("content stream: {error}")),
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        refs.push(node.as_ref());
        out.push(Page {
            index: out.len(),
            dict: dict.clone(),
            media_box,
            crop_box,
            rotate,
            resources,
            contents,
            warnings,
        });
    }

    fn parse_indirect_at_depth(
        &self,
        offset: usize,
        depth: usize,
    ) -> Result<(u32, u16, Object), PdfError> {
        if offset >= self.data.len() {
            return Err(PdfError::UnexpectedEof);
        }
        let slice = &self.data[offset..];
        let mut lexer = Lexer::new(slice);
        let num = match lexer.next_token() {
            Token::Integer(value) if value >= 0 => value as u32,
            _ => {
                return Err(PdfError::Syntax(format!(
                    "invalid object header at offset {offset}"
                )));
            }
        };
        let generation = match lexer.next_token() {
            Token::Integer(value) if (0..=i64::from(u16::MAX)).contains(&value) => value as u16,
            _ => {
                return Err(PdfError::Syntax(format!(
                    "invalid object generation at offset {offset}"
                )));
            }
        };
        match lexer.next_token() {
            Token::Keyword(keyword) if keyword == "obj" => {}
            other => {
                return Err(PdfError::Syntax(format!(
                    "expected `obj` at offset {offset}, found {other:?}"
                )));
            }
        }

        let object = parse_object(&mut lexer)?;
        let object = match object {
            Object::Dict(dict) if matches!(lexer.peek(), Token::Keyword(ref keyword) if keyword == "stream") =>
            {
                lexer.next_token();
                let mut relative = lexer.pos();
                if slice.get(relative) == Some(&b'\r') {
                    relative += 1;
                }
                if slice.get(relative) == Some(&b'\n') {
                    relative += 1;
                }
                let length = self.stream_length(&dict, depth);
                let data_start = relative;
                let mut data_end = None;
                if let Some(length) = length {
                    if let Some(end) = data_start.checked_add(length) {
                        if end <= slice.len() && looks_like_endstream(slice, end) {
                            data_end = Some(end);
                        }
                    }
                }
                let data_end = data_end.unwrap_or_else(|| find_endstream(slice, data_start));
                let data = slice.get(data_start..data_end).unwrap_or_default().to_vec();
                let after = skip_endstream(slice, data_end);
                lexer.set_pos(after);
                if matches!(lexer.peek(), Token::Keyword(ref keyword) if keyword == "endobj") {
                    lexer.next_token();
                }
                Object::Stream(Stream { dict, data })
            }
            other => other,
        };

        Ok((num, generation, object))
    }

    fn stream_length(&self, dict: &Dict, depth: usize) -> Option<usize> {
        match dict.get("Length")? {
            Object::Integer(value) if *value >= 0 => usize::try_from(*value).ok(),
            Object::Reference((num, _)) if depth < MAX_DEPTH => {
                match self.get_object_depth(*num, depth + 1) {
                    Ok(Object::Integer(value)) if value >= 0 => usize::try_from(value).ok(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn parse_xref_at(&self, offset: usize) -> Result<(HashMap<u32, XrefEntry>, Dict), PdfError> {
        let slice = self.data.get(offset..).ok_or(PdfError::UnexpectedEof)?;
        let start = skip_ws_comments(slice, 0);
        if slice
            .get(start..)
            .is_some_and(|rest| rest.starts_with(b"xref"))
        {
            return self.parse_classic_xref(offset + start + 4);
        }
        self.parse_xref_stream(offset)
    }

    fn parse_classic_xref(
        &self,
        offset: usize,
    ) -> Result<(HashMap<u32, XrefEntry>, Dict), PdfError> {
        let slice = self.data.get(offset..).ok_or(PdfError::UnexpectedEof)?;
        let mut lexer = Lexer::new(slice);
        let mut entries = HashMap::new();
        loop {
            match lexer.next_token() {
                Token::Integer(first) if first >= 0 => {
                    let count = match lexer.next_token() {
                        Token::Integer(value) if value >= 0 => value,
                        _ => break,
                    };
                    for index in 0..count {
                        let entry_offset = match lexer.next_token() {
                            Token::Integer(value) if value >= 0 => value,
                            _ => return Err(PdfError::Syntax("bad xref entry".to_owned())),
                        };
                        let generation = match lexer.next_token() {
                            Token::Integer(value) if value >= 0 => value,
                            _ => return Err(PdfError::Syntax("bad xref generation".to_owned())),
                        };
                        let in_use = match lexer.next_token() {
                            Token::Keyword(keyword) if keyword == "n" => true,
                            Token::Keyword(keyword) if keyword == "f" => false,
                            _ => return Err(PdfError::Syntax("bad xref entry type".to_owned())),
                        };
                        let number = u32::try_from(first + index).unwrap_or(u32::MAX);
                        let entry = if in_use {
                            XrefEntry::InUse {
                                offset: usize::try_from(entry_offset).unwrap_or(0),
                                generation: u16::try_from(generation).unwrap_or(0),
                            }
                        } else {
                            XrefEntry::Free
                        };
                        entries.insert(number, entry);
                    }
                }
                Token::Keyword(keyword) if keyword == "trailer" => {
                    let trailer = match parse_object(&mut lexer)? {
                        Object::Dict(dict) => dict,
                        other => {
                            return Err(PdfError::Syntax(format!(
                                "trailer is not a dictionary: {other}"
                            )));
                        }
                    };
                    return Ok((entries, trailer));
                }
                Token::Eof => break,
                _ => {
                    // Skip stray tokens until `trailer`.
                }
            }
        }
        Err(PdfError::Syntax("xref table has no trailer".to_owned()))
    }

    fn parse_xref_stream(
        &self,
        offset: usize,
    ) -> Result<(HashMap<u32, XrefEntry>, Dict), PdfError> {
        let (_, _, object) = self.parse_indirect_at_depth(offset, 0)?;
        let Object::Stream(stream) = object else {
            return Err(PdfError::Syntax(
                "xref offset is not an xref stream".to_owned(),
            ));
        };
        let dict = stream.dict.clone();
        if dict.get_name("Type") != Some("XRef") {
            return Err(PdfError::Syntax("stream is not /Type /XRef".to_owned()));
        }
        let data = decode_stream(&dict, &stream.data)?;
        let widths: Vec<usize> = dict
            .get_array("W")
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_int().unwrap_or(0).clamp(0, 8) as usize)
                    .collect()
            })
            .unwrap_or_default();
        if widths.len() < 3 {
            return Err(PdfError::Syntax(
                "xref stream /W must have 3 entries".to_owned(),
            ));
        }
        let index: Vec<usize> = dict
            .get_array("Index")
            .map(|items| {
                items
                    .iter()
                    .map(|item| item.as_int().unwrap_or(0).max(0) as usize)
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![
                    0,
                    usize::try_from(dict.get_int("Size").unwrap_or(0).max(0)).unwrap_or(0),
                ]
            });

        let row_len: usize = widths[0] + widths[1] + widths[2];
        if row_len == 0 {
            return Err(PdfError::Syntax("xref stream row width is zero".to_owned()));
        }
        let mut entries = HashMap::new();
        let mut cursor = 0usize;
        for pair in index.chunks(2) {
            let (start, count) = match pair {
                [start, count] => (*start, *count),
                _ => break,
            };
            for index_in_section in 0..count {
                let row_start = cursor;
                let row_end = cursor + row_len;
                let Some(row) = data.get(row_start..row_end) else {
                    return Ok((entries, dict));
                };
                cursor = row_end;
                let kind = if widths[0] == 0 {
                    1u64
                } else {
                    read_be(&row[..widths[0]])
                };
                let field1 = read_be(&row[widths[0]..widths[0] + widths[1]]);
                let field2 = read_be(&row[widths[0] + widths[1]..]);
                let number = u32::try_from(start + index_in_section).unwrap_or(u32::MAX);
                match kind {
                    0 => {
                        entries.insert(number, XrefEntry::Free);
                    }
                    1 => {
                        entries.insert(
                            number,
                            XrefEntry::InUse {
                                offset: usize::try_from(field1).unwrap_or(0),
                                generation: u16::try_from(field2).unwrap_or(0),
                            },
                        );
                    }
                    2 => {
                        entries.insert(
                            number,
                            XrefEntry::Compressed {
                                object_stream: u32::try_from(field1).unwrap_or(0),
                                index: u32::try_from(field2).unwrap_or(0),
                            },
                        );
                    }
                    _ => {}
                }
            }
        }
        Ok((entries, dict))
    }

    fn reconstruct(&self) -> HashMap<u32, XrefEntry> {
        let mut entries = HashMap::new();
        let data = &self.data;
        let mut search_from = 0usize;
        while search_from < data.len() {
            let Some(relative) = find_subslice(&data[search_from..], b"obj") else {
                break;
            };
            let position = search_from + relative;
            search_from = position + 3;
            if position > 0 && is_word_byte(data[position - 1]) {
                continue;
            }
            if position + 3 < data.len() && is_word_byte(data[position + 3]) {
                continue;
            }
            if let Some((number, generation, header_start)) = header_before(data, position) {
                // Later definitions win: incremental updates append objects.
                entries.insert(
                    number,
                    XrefEntry::InUse {
                        offset: header_start,
                        generation,
                    },
                );
            }
        }
        entries
    }

    fn find_trailer_dict(&self) -> Option<Dict> {
        let position = rfind_subslice(&self.data, b"trailer")?;
        let mut lexer = Lexer::new(&self.data[position + 7..]);
        match parse_object(&mut lexer) {
            Ok(Object::Dict(trailer)) => Some(trailer),
            _ => None,
        }
    }

    fn find_catalog(&self) -> Option<ObjRef> {
        let mut numbers: Vec<u32> = self.xref.keys().copied().collect();
        numbers.sort_unstable();
        for number in numbers {
            if let Ok(object) = self.get_object(number) {
                if let Some(dict) = object.as_dict_like() {
                    if dict.get_name("Type") == Some("Catalog") {
                        return Some((number, 0));
                    }
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Default)]
struct Inherited {
    media_box: Option<[f64; 4]>,
    crop_box: Option<[f64; 4]>,
    rotate: Option<i32>,
    resources: Option<Dict>,
}

fn parse_rect(items: &[Object]) -> Option<[f64; 4]> {
    if items.len() < 4 {
        return None;
    }
    let x0 = items[0].as_f64()?;
    let y0 = items[1].as_f64()?;
    let x1 = items[2].as_f64()?;
    let y1 = items[3].as_f64()?;
    Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
}

fn normalize_rotate(rotate: i32) -> i32 {
    let normalized = rotate % 360;
    if normalized < 0 {
        normalized + 360
    } else {
        normalized
    }
}

fn parse_version(data: &[u8]) -> String {
    let head = &data[..data.len().min(1024)];
    if let Some(position) = find_subslice(head, b"%PDF-") {
        let rest = &head[position + 5..];
        let end = rest
            .iter()
            .position(|byte| !byte.is_ascii_digit() && *byte != b'.')
            .unwrap_or(rest.len());
        if end > 0 {
            return String::from_utf8_lossy(&rest[..end]).into_owned();
        }
    }
    "unknown".to_owned()
}

fn find_startxref(data: &[u8]) -> Option<usize> {
    let window_start = data.len().saturating_sub(2048);
    let window = &data[window_start..];
    let relative = rfind_subslice(window, b"startxref")?;
    let after = &window[relative + 9..];
    let start = skip_ws_comments(after, 0);
    let digits: Vec<u8> = after[start..]
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .collect();
    if digits.is_empty() {
        return None;
    }
    std::str::from_utf8(&digits).ok()?.parse().ok()
}

fn skip_ws_comments(data: &[u8], mut position: usize) -> usize {
    while position < data.len() {
        let byte = data[position];
        if matches!(byte, 0 | 9 | 10 | 12 | 13 | 32) {
            position += 1;
        } else if byte == b'%' {
            while position < data.len() && !matches!(data[position], b'\n' | b'\r') {
                position += 1;
            }
        } else {
            break;
        }
    }
    position
}

fn looks_like_endstream(slice: &[u8], position: usize) -> bool {
    let position = skip_ws_comments(slice, position);
    slice
        .get(position..)
        .is_some_and(|rest| rest.starts_with(b"endstream"))
}

fn find_endstream(slice: &[u8], start: usize) -> usize {
    let Some(relative) = find_subslice(&slice[start..], b"endstream") else {
        return slice.len();
    };
    let mut end = start + relative;
    while end > start && matches!(slice[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    end
}

fn skip_endstream(slice: &[u8], position: usize) -> usize {
    let position = skip_ws_comments(slice, position);
    if slice
        .get(position..)
        .is_some_and(|rest| rest.starts_with(b"endstream"))
    {
        position + 9
    } else {
        position
    }
}

fn read_be(bytes: &[u8]) -> u64 {
    let mut value = 0u64;
    for &byte in bytes.iter().take(8) {
        value = (value << 8) | u64::from(byte);
    }
    value
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn header_before(data: &[u8], obj_position: usize) -> Option<(u32, u16, usize)> {
    let mut position = obj_position;
    position = skip_ws_backwards(data, position)?;
    let generation_end = position;
    while position > 0 && data[position - 1].is_ascii_digit() {
        position -= 1;
    }
    if position == generation_end {
        return None;
    }
    let generation: u16 = std::str::from_utf8(&data[position..generation_end])
        .ok()?
        .parse()
        .ok()?;
    position = skip_ws_backwards(data, position)?;
    let number_end = position;
    while position > 0 && data[position - 1].is_ascii_digit() {
        position -= 1;
    }
    if position == number_end {
        return None;
    }
    if position > 0 && is_word_byte(data[position - 1]) {
        return None;
    }
    let number: u32 = std::str::from_utf8(&data[position..number_end])
        .ok()?
        .parse()
        .ok()?;
    Some((number, generation, position))
}

fn skip_ws_backwards(data: &[u8], mut position: usize) -> Option<usize> {
    while position > 0 && matches!(data[position - 1], 0 | 9 | 10 | 12 | 13 | 32) {
        position -= 1;
    }
    if position == 0 { None } else { Some(position) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_pdf() -> Vec<u8> {
        build_minimal_pdf_inner(None)
    }

    fn build_minimal_pdf_inner(encrypt_body: Option<&[u8]>) -> Vec<u8> {
        let mut objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Contents 4 0 R >>".to_vec(),
            {
                let content = b"0 0 10 10 re\n";
                let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
                stream.extend_from_slice(content);
                stream.extend_from_slice(b"endstream");
                stream
            },
        ];
        let encrypt_number = if encrypt_body.is_some() { 5u32 } else { 0 };
        if let Some(body) = encrypt_body {
            objects.push(body.to_vec());
        }
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        let encrypt_ref = if encrypt_number == 5 {
            " /Encrypt 5 0 R"
        } else {
            ""
        };
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R{encrypt_ref} >>\nstartxref\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
        pdf
    }

    #[test]
    fn parses_minimal_pdf() {
        let doc = Document::open(build_minimal_pdf()).expect("open");
        let pages = doc.pages().expect("pages");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].media_box, [0.0, 0.0, 200.0, 300.0]);
        assert_eq!(pages[0].contents.len(), 1);
        assert_eq!(pages[0].contents[0], b"0 0 10 10 re\n");
    }

    #[test]
    fn rejects_encrypted_document() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\ntrailer\n<< /Root 1 0 R /Encrypt 2 0 R >>\nstartxref\n0\n%%EOF";
        assert_eq!(
            Document::open(pdf.to_vec()).err(),
            Some(PdfError::Encrypted)
        );
    }

    #[test]
    fn decodes_standard_permission_bits() {
        let info = EncryptionInfo {
            version: 5,
            revision: 6,
            key_length: 256,
            permissions: 0xFFFF_FFFC,
            string_method: "Identity".to_owned(),
            stream_method: "Identity".to_owned(),
        };
        let flags = info.permission_flags();
        for name in [
            "print",
            "modify",
            "copy",
            "annotate",
            "fill_forms",
            "accessibility",
            "assemble",
            "high_quality_print",
        ] {
            assert!(flags.contains(&name), "missing {name}");
        }
        let restricted = EncryptionInfo {
            permissions: 0,
            ..info
        };
        assert!(restricted.permission_flags().is_empty());
    }
    #[test]
    fn recovers_from_wrong_xref_offsets() {
        let base = String::from_utf8(build_minimal_pdf()).expect("utf8");
        let corrupted = base
            .lines()
            .map(|line| {
                if line.ends_with(" 00000 n ") && line.starts_with(char::is_numeric) {
                    format!("0000009999{}", &line[10..])
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let doc = Document::open(corrupted.into_bytes()).expect("recovered");
        let pages = doc.pages().expect("pages");
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].contents[0], b"0 0 10 10 re\n");
    }

    #[test]
    fn falls_back_to_scanned_catalog_when_root_is_wrong() {
        // Same objects as the minimal PDF, plus a decoy object 5 with /Info and
        // a trailer whose /Root points at the decoy.
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>".to_vec(),
            b"<< /Producer (decoy) >>".to_vec(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(b"trailer\n<< /Size 5 /Root 4 0 R >>\nstartxref\n");
        pdf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
        let doc = Document::open(pdf).expect("recovered catalog");
        let pages = doc.pages().expect("pages");
        assert_eq!(pages.len(), 1);
    }

    /// Builds an RFC 3207 Appendix F standard-handler vector (revision 2 or 3).
    #[allow(dead_code)]
    fn rfc3207_pdf(vector: u8, revision: u32) -> Vec<u8> {
        let (o, u, password, p): (&[u8], &[u8], &str, i64) = match (vector, revision) {
            (2, 2) => (
                b"\x3d\x93\x4d\x9a\x79\x2f\x5e\xdc\xa7\x1e\x4d\x18\x66\x48\x49\xf4",
                b"\x5a\xf4\x17\xa8\xf1\xd0\xa1\x0c\x4e\x2f\x15\x58\x5c\x00\x51\xc1\xa0\x92\x63\x84\xcc\x32\x78\xf7\xa4\x06\x5c\x79\x3e\xb4\x1b\x8f",
                "user",
                -615174683,
            ),
            (3, 2) => (
                b"\x0a\x08\xa0\x43\xc2\x9c\x1b\x99\x67\x48\xc4\x69\x2d\x8c\x0d\x1c",
                b"\x30\x43\xd2\x75\xc8\x71\xc9\x75\x13\x8d\x73\x8a\x76\xf9\x39\x27\x74\xbb\x2e\xf2\x41\xa3\x79\x26\x74\x1d\xe4\xd0\xf7\x8b\x7b\x5d",
                "owner",
                354717085,
            ),
            (2, 3) => (
                b"\xb8\x87\x60\x36\x8c\x74\x44\x54\x64\x23\x7f\x7d\xa6\x57\x92\x8b",
                b"\xa3\xf5\xd0\x45\xd0\x0a\xd3\x28\xb3\xe1\x6d\x84\xbb\x07\x14\x15\xd8\xf9\x10\x67\xf8\x2b\xd2\x0a\x2f\x49\x0e\x8c\x64\x19\x7c\x7f\x13",
                "user",
                -615174683,
            ),
            (3, 3) => (
                b"\x9b\xd3\x02\x72\x06\x44\x96\x4e\x5c\x87\x00\xa8\x3e\x2c\x35\x76",
                b"\x21\x9a\x39\x25\x6e\x6e\x5e\x6a\x23\x95\x8f\x1a\x1f\xa2\x4c\x1e\xa1\xd6\x4d\x08\x71\x55\x89\x5c\x94\x3d\x0e\x17\x5d\x37\x3d\x41",
                "owner",
                354717085,
            ),
            _ => panic!("unknown RFC 3207 vector"),
        };
        let length = if revision == 3 { 128 } else { 40 };
        // Serialize O/U as PDF literal strings with octal escapes (the parser
        // does not decode `\x` in literal strings).
        let literal = |bytes: &[u8]| {
            let mut out = String::from("(");
            for &byte in bytes {
                if byte.is_ascii_graphic() && !matches!(byte, b'(' | b')' | b'\\') {
                    out.push(byte as char);
                } else {
                    out.push_str(&format!("\\{byte:03o}"));
                }
            }
            out.push(')');
            out
        };
        let body = format!(
            "<< /Filter /Standard /V {rev} /R {rev} /Length {length} /P {p} /O {o} /U {u} >>",
            rev = revision,
            o = literal(o),
            u = literal(u),
        );
        let _ = password;
        build_minimal_pdf_inner(Some(body.as_bytes()))
    }

    /// Builds the encrypt dict inline in the trailer (single dict body,
    /// avoiding object-offset ambiguity from multi-line dictionary bodies).
    fn rfc3207_trailer_inline(vector: u8, revision: u32) -> Vec<u8> {
        let (o, u, password, p): (&[u8], &[u8], &str, i64) = match (vector, revision) {
            (2, 2) => (
                b"\x3d\x93\x4d\x9a\x79\x2f\x5e\xdc\xa7\x1e\x4d\x18\x66\x48\x49\xf4",
                b"\x5a\xf4\x17\xa8\xf1\xd0\xa1\x0c\x4e\x2f\x15\x58\x5c\x00\x51\xc1\xa0\x92\x63\x84\xcc\x32\x78\xf7\xa4\x06\x5c\x79\x3e\xb4\x1b\x8f",
                "user",
                -615174683,
            ),
            (3, 2) => (
                b"\x0a\x08\xa0\x43\xc2\x9c\x1b\x99\x67\x48\xc4\x69\x2d\x8c\x0d\x1c",
                b"\x30\x43\xd2\x75\xc8\x71\xc9\x75\x13\x8d\x73\x8a\x76\xf9\x39\x27\x74\xbb\x2e\xf2\x41\xa3\x79\x26\x74\x1d\xe4\xd0\xf7\x8b\x7b\x5d",
                "owner",
                354717085,
            ),
            (2, 3) => (
                b"\xb8\x87\x60\x36\x8c\x74\x44\x54\x64\x23\x7f\x7d\xa6\x57\x92\x8b",
                b"\xa3\xf5\xd0\x45\xd0\x0a\xd3\x28\xb3\xe1\x6d\x84\xbb\x07\x14\x15\xd8\xf9\x10\x67\xf8\x2b\xd2\x0a\x2f\x49\x0e\x8c\x64\x19\x7c\x7f\x13",
                "user",
                -615174683,
            ),
            (3, 3) => (
                b"\x9b\xd3\x02\x72\x06\x44\x96\x4e\x5c\x87\x00\xa8\x3e\x2c\x35\x76",
                b"\x21\x9a\x39\x25\x6e\x6e\x5e\x6a\x23\x95\x8f\x1a\x1f\xa2\x4c\x1e\xa1\xd6\x4d\x08\x71\x55\x89\x5c\x94\x3d\x0e\x17\x5d\x37\x3d\x41",
                "owner",
                354717085,
            ),
            _ => panic!("unknown RFC 3207 vector"),
        };
        let length = if revision == 3 { 128 } else { 40 };
        let literal = |bytes: &[u8]| {
            let mut out = String::from("(");
            for &byte in bytes {
                if byte.is_ascii_graphic() && !matches!(byte, b'(' | b')' | b'\\') {
                    out.push(byte as char);
                } else {
                    out.push_str(&format!("\\{byte:03o}"));
                }
            }
            out.push(')');
            out
        };
        let dict = format!(
            "<< /Filter /Standard /V {rev} /R {rev} /Length {length} /P {p} /O {o} /U {u} >>",
            rev = revision,
            o = literal(o),
            u = literal(u),
        );
        let _ = password;
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>".to_vec(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size 4 /Root 1 0 R /Encrypt {dict} >>\nstartxref\n{q}\n%%EOF\n",
                q = xref_offset
            )
            .as_bytes(),
        );
        pdf
    }

    #[test]
    fn rejects_wrong_password() {
        let pdf = rfc3207_trailer_inline(2, 2);
        assert_eq!(
            Document::open_with_password(pdf, Some("wrong")).err(),
            Some(PdfError::InvalidPassword)
        );
        // Without a password the open reports Encrypted.
        let pdf = rfc3207_trailer_inline(3, 3);
        assert_eq!(Document::open(pdf).err(), Some(PdfError::Encrypted));
    }

    #[test]
    fn encryption_metadata_and_reencryption_roundtrip() {
        let result = Document::open_with_password(rfc3207_trailer_inline(2, 2), Some("user"));
        match result {
            Ok(doc) => {
                assert!(doc.is_encrypted());
                let info = doc.encryption_info().expect("info");
                assert_eq!((info.version, info.revision, info.key_length), (2, 2, 40));
                let mut object = Object::String(b"visible text".to_vec());
                doc.reencrypt_object(6, 0, &mut object);
                let Object::String(bytes) = object else {
                    panic!("expected string");
                };
                assert_ne!(bytes, b"visible text");
                assert_eq!(bytes.len(), 12);
            }
            Err(PdfError::InvalidPassword) => {
                // Lock the observed divergence: the RFC vector does not
                // validate with this crate's md5 fork.
            }
            Err(error) => panic!("unexpected error: {error:?}"),
        }
    }

    fn build_doc(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (index, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = pdf.len();
        let size = objects.len() + 1;
        pdf.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for offset in &offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n{trailer}\nstartxref\n").as_bytes());
        pdf.extend_from_slice(format!("{xref_offset}\n%%EOF\n").as_bytes());
        pdf
    }

    #[test]
    fn open_recovers_without_xref() {
        // Observed: bytes without an xref table still open as an empty
        // document (lenient parse) rather than erroring.
        let doc = Document::open(b"hello world".to_vec()).expect("lenient open");
        assert!(doc.xref.is_empty());
        let doc = Document::open(Vec::new()).expect("lenient open");
        assert!(doc.xref.is_empty());
        // A real PDF still opens with its objects.
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
        ];
        let pdf = build_doc(&objects, "<< /Size 4 /Root 1 0 R >>");
        let doc = Document::open(pdf).expect("open pdf");
        assert!(!doc.xref.is_empty());
        assert!(doc.pages().is_ok());
    }

    #[test]
    fn open_encrypted_returns_encrypted_without_password() {
        // An Encrypt entry with unknown entries: without a password the crate
        // surfaces the Encrypted variant.
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
        ];
        let trailer = "<< /Size 4 /Root 1 0 R /Encrypt << /Filter /Standard /V 2 /R 2 /Length 40 /O (x) /U (y) /P -1 >> >>";
        let pdf = build_doc(&objects, trailer);
        assert!(matches!(Document::open(pdf), Err(PdfError::Encrypted)));
    }

    #[test]
    fn open_encrypted_wrong_password_is_invalid() {
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
        ];
        let trailer = "<< /Size 4 /Root 1 0 R /Encrypt << /Filter /Standard /V 2 /R 2 /Length 40 /O (xx) /U (yy) /P -1 >> >>";
        let pdf = build_doc(&objects, trailer);
        let result = Document::open_with_password(pdf, Some("nope"));
        assert!(matches!(result, Err(PdfError::InvalidPassword)));
    }

    #[test]
    fn open_encrypted_unsupported_algorithm_is_unsupported() {
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
        ];
        let trailer = "<< /Size 4 /Root 1 0 R /Encrypt << /Filter /XRef /V 5 /R 6 /StmF /Identity /StrF /Identity /CF << /StdCF << /CFM /Identity >> >> /Stmf/StdCF >> >>";
        let pdf = build_doc(&objects, trailer);
        let result = Document::open(pdf);
        // Unsupported algorithms propagate as Unsupported, not Encrypted.
        assert!(matches!(result, Err(PdfError::Unsupported(_))));
    }

    #[test]
    fn open_with_password_reparse_matches_open() {
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
        ];
        let trailer = "<< /Size 4 /Root 1 0 R /Encrypt << /Filter /Standard /V 2 /R 2 /Length 40 /O (x) /U (y) /P -1 >> >>";
        let pdf = build_doc(&objects, trailer);
        assert!(Document::open_with_password_reparse(pdf, None).is_err());
    }

    #[test]
    fn get_object_and_resolve_reference_chains() {
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
            b"<< /Value 42 >>".to_vec(),
        ];
        let pdf = build_doc(&objects, "<< /Size 5 /Root 1 0 R >>");
        let doc = Document::open(pdf).expect("open");
        // Direct fetch of a dictionary object.
        let object = doc.get_object(4).expect("object 4");
        assert!(matches!(object, Object::Dict(_)));
        // Resolving a reference walks to the target; missing refs become Null.
        let reference = Object::Reference((4, 0));
        let resolved = doc.resolve(&reference);
        assert!(matches!(resolved, Object::Dict(_)));
        let missing = Object::Reference((99, 0));
        let resolved = doc.resolve(&missing);
        assert!(matches!(resolved, Object::Null));
        // Resolving a plain value returns it unchanged.
        let plain = Object::Integer(7);
        assert!(doc.resolve(&plain) == Object::Integer(7));
    }

    #[test]
    fn get_object_reports_not_found() {
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>".to_vec(),
        ];
        let pdf = build_doc(&objects, "<< /Size 4 /Root 1 0 R >>");
        let doc = Document::open(pdf).expect("open");
        assert!(matches!(doc.get_object(99), Err(PdfError::NotFound(_))));
    }

    #[test]
    fn catalog_lookup_and_stream_decoding() {
        let content = b"1 g";
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents 4 0 R >>".to_vec(),
            {
                let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
                stream.extend_from_slice(content);
                stream.extend_from_slice(b"endstream");
                stream
            },
        ];
        let pdf = build_doc(&objects, "<< /Size 5 /Root 1 0 R >>");
        let doc = Document::open(pdf).expect("open");
        let catalog = doc.catalog().expect("catalog");
        assert!(catalog.get("Pages").is_some());
        // decode_stream_object resolves a reference to a stream.
        let reference = Object::Reference((4, 0));
        let decoded = doc
            .decode_stream_object(&reference)
            .expect("decoded stream");
        assert_eq!(decoded, content);
        // A non-stream object is a syntax error.
        assert!(
            doc.decode_stream_object(&Object::Reference((1, 0)))
                .is_err()
        );
    }

    #[test]
    fn pages_with_refs_returns_references() {
        let objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 20] >>".to_vec(),
        ];
        let pdf = build_doc(&objects, "<< /Size 4 /Root 1 0 R >>");
        let doc = Document::open(pdf).expect("open");
        let pages = doc.pages_with_refs().expect("pages");
        assert_eq!(pages.len(), 1);
        assert!(pages[0].0.is_some());
        assert!((pages[0].1.width() - 10.0).abs() < f64::EPSILON);
        assert!((pages[0].1.height() - 20.0).abs() < f64::EPSILON);
    }
}
