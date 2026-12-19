//! PDF object model.

use std::fmt;

/// An indirect object reference: object number and generation number.
pub type ObjRef = (u32, u16);

/// A PDF object.
#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// Integer number.
    Integer(i64),
    /// Real number.
    Real(f64),
    /// Name object without the leading slash.
    Name(String),
    /// String bytes (literal or hex, already unescaped).
    String(Vec<u8>),
    /// String bytes that should be serialized as a PDF hex string `<...>`.
    HexString(Vec<u8>),
    /// Array.
    Array(Vec<Object>),
    /// Dictionary.
    Dict(Dict),
    /// Stream: dictionary plus raw (still encoded) bytes.
    Stream(Stream),
    /// Indirect reference.
    Reference(ObjRef),
}

impl Object {
    /// Returns the integer value when this is an integer (or integral real).
    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            Self::Real(value) if value.fract() == 0.0 => Some(*value as i64),
            _ => None,
        }
    }

    /// Returns the numeric value as `f64` for integers and reals.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Integer(value) => Some(*value as f64),
            Self::Real(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the string when this is a name.
    #[must_use]
    pub fn as_name(&self) -> Option<&str> {
        match self {
            Self::Name(name) => Some(name),
            _ => None,
        }
    }

    /// Returns the bytes when this is a string.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::String(bytes) | Self::HexString(bytes) => Some(bytes),
            _ => None,
        }
    }

    /// Returns the dictionary when this is a dictionary.
    #[must_use]
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    /// Returns the stream when this is a stream.
    #[must_use]
    pub fn as_stream(&self) -> Option<&Stream> {
        match self {
            Self::Stream(stream) => Some(stream),
            _ => None,
        }
    }

    /// Returns the dictionary of a stream or dictionary object.
    #[must_use]
    pub fn as_dict_like(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) => Some(dict),
            Self::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    /// Returns the array when this is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Object]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the reference when this is an indirect reference.
    #[must_use]
    pub fn as_ref(&self) -> Option<ObjRef> {
        match self {
            Self::Reference(reference) => Some(*reference),
            _ => None,
        }
    }

    /// Returns the boolean when this is a boolean.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns `true` for `null`.
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

/// A PDF dictionary preserving insertion order. Duplicate keys keep the last
/// value, matching common reader behavior.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dict {
    entries: Vec<(String, Object)>,
}

impl Dict {
    /// Creates an empty dictionary.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Looks up a key; the last occurrence wins.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Object> {
        self.entries
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// Inserts or replaces a key.
    pub fn insert(&mut self, key: impl Into<String>, value: Object) {
        let key = key.into();
        if let Some(entry) = self.entries.iter_mut().find(|(name, _)| *name == key) {
            entry.1 = value;
        } else {
            self.entries.push((key, value));
        }
    }

    /// Removes a key if present.
    pub fn remove(&mut self, key: &str) -> Option<Object> {
        let index = self.entries.iter().rposition(|(name, _)| name == key)?;
        Some(self.entries.remove(index).1)
    }

    /// Returns all entries in insertion order.
    #[must_use]
    pub fn entries(&self) -> &[(String, Object)] {
        &self.entries
    }

    /// Returns the number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when the dictionary has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up a name value.
    #[must_use]
    pub fn get_name(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Object::as_name)
    }

    /// Looks up an integer value.
    #[must_use]
    pub fn get_int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Object::as_int)
    }

    /// Looks up a numeric value as `f64`.
    #[must_use]
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Object::as_f64)
    }

    /// Looks up a boolean value.
    #[must_use]
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Object::as_bool)
    }

    /// Looks up an array value.
    #[must_use]
    pub fn get_array(&self, key: &str) -> Option<&[Object]> {
        self.get(key).and_then(Object::as_array)
    }

    /// Looks up a dictionary value.
    #[must_use]
    pub fn get_dict(&self, key: &str) -> Option<&Dict> {
        self.get(key).and_then(Object::as_dict)
    }

    /// Looks up a stream value.
    #[must_use]
    pub fn get_stream(&self, key: &str) -> Option<&Stream> {
        self.get(key).and_then(Object::as_stream)
    }
}

impl FromIterator<(String, Object)> for Dict {
    fn from_iter<T: IntoIterator<Item = (String, Object)>>(iter: T) -> Self {
        let mut dict = Self::new();
        for (key, value) in iter {
            dict.insert(key, value);
        }
        dict
    }
}

/// A PDF stream: its dictionary and raw encoded data.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// Stream dictionary.
    pub dict: Dict,
    /// Raw stream bytes as stored in the file (still encoded).
    pub data: Vec<u8>,
}

impl fmt::Display for Object {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(value) => write!(f, "{value}"),
            Self::Integer(value) => write!(f, "{value}"),
            Self::Real(value) => write!(f, "{value}"),
            Self::Name(name) => write!(f, "/{name}"),
            Self::String(bytes) | Self::HexString(bytes) => write!(f, "({} bytes)", bytes.len()),
            Self::Array(items) => write!(f, "[{} items]", items.len()),
            Self::Dict(dict) => write!(f, "<<{} entries>>", dict.len()),
            Self::Stream(_) => f.write_str("stream"),
            Self::Reference((num, generation)) => write!(f, "{num} {generation} R"),
        }
    }
}
