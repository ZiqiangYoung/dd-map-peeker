pub mod hash;
mod parser;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::error::{PeekerError, Result};

pub use hash::{dd_hash_i32, dd_hash_u32, i32_to_ascii4};
pub use parser::parse_bytes;

/// Ordered key-value map representing a DSON object node.
pub type DsonObject = BTreeMap<String, DsonValue>;

/// Decoded DSON value node.
#[derive(Debug, Clone, PartialEq)]
pub enum DsonValue {
    Null,
    Bool(bool),
    Int(i32),
    Float(f32),
    String(String),
    IntArray(Vec<i32>),
    FloatArray(Vec<f32>),
    StringArray(Vec<String>),
    Bytes(Vec<u8>),
    Object(DsonObject),
}

impl DsonValue {
    pub fn as_object(&self) -> Option<&DsonObject> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&DsonValue> {
        self.as_object()?.get(key)
    }

    pub fn get_path(&self, path: &[&str]) -> Option<&DsonValue> {
        let mut cur = self;
        for segment in path {
            cur = cur.get(segment)?;
        }
        Some(cur)
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f32),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            Self::Int(v) => Some(*v != 0),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i32_slice(&self) -> Option<&[i32]> {
        match self {
            Self::IntArray(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn as_f32_slice(&self) -> Option<&[f32]> {
        match self {
            Self::FloatArray(v) => Some(v.as_slice()),
            _ => None,
        }
    }

    pub fn as_string_vec(&self) -> Vec<String> {
        match self {
            Self::StringArray(v) => v.clone(),
            Self::String(s) if !s.is_empty() => vec![s.clone()],
            _ => Vec::new(),
        }
    }
}

/// Strictly read-only file loader for a Darkest Dungeon DSON file.
pub fn parse_file(path: &Path) -> Result<DsonValue> {
    let bytes = fs::read(path).map_err(|source| PeekerError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(parse_bytes(&bytes)?)
}
