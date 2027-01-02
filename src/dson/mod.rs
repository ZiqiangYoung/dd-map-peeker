pub mod hash;
mod parser;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::error::{DsonError, Error, Result};

pub use hash::{dd_hash_i32, dd_hash_u32, decode_ascii4};
pub use parser::parse_bytes;

/// Ordered key-value map representing a DSON object node.
pub type DsonObject = BTreeMap<String, DsonValue>;

/// Domain-agnostic binary DSON value node with zero-loss typed accessors.
#[derive(Debug, Clone, PartialEq)]
pub enum DsonValue {
    Null,
    Bool(bool),
    /// 4-byte aligned value payload (`offset 0` is guaranteed 4-byte aligned in the DSON data section).
    Aligned {
        bytes: Vec<u8>,
        depth: usize,
    },
    Unaligned(Vec<u8>),
    Object(DsonObject),
}

impl DsonValue {
    /// Construct a 32-bit integer value (convenient for unit-test fixtures).
    pub fn from_i32(v: i32) -> Self {
        Self::Aligned {
            bytes: v.to_le_bytes().to_vec(),
            depth: 0,
        }
    }

    /// Construct a 32-bit float value (convenient for unit-test fixtures).
    pub fn from_f32(v: f32) -> Self {
        Self::Aligned {
            bytes: v.to_le_bytes().to_vec(),
            depth: 0,
        }
    }

    /// Construct a float slice value (convenient for unit-test fixtures).
    pub fn from_f32_slice(values: &[f32]) -> Self {
        Self::Aligned {
            bytes: values.iter().flat_map(|v| v.to_le_bytes()).collect(),
            depth: 0,
        }
    }

    /// Construct a length-prefixed NUL-terminated string value (convenient for unit-test fixtures).
    pub fn from_str_val(s: &str) -> Self {
        let slen = (s.len() + 1) as u32;
        let mut bytes = Vec::with_capacity(4 + s.len() + 1);
        bytes.extend_from_slice(&slen.to_le_bytes());
        bytes.extend_from_slice(s.as_bytes());
        bytes.push(0);
        Self::Aligned { bytes, depth: 0 }
    }

    /// Construct a string-array value (convenient for unit-test fixtures).
    pub fn from_str_slice(items: &[&str]) -> Self {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(items.len() as u32).to_le_bytes());
        for s in items {
            while !bytes.len().is_multiple_of(4) {
                bytes.push(0);
            }
            let slen = (s.len() + 1) as u32;
            bytes.extend_from_slice(&slen.to_le_bytes());
            bytes.extend_from_slice(s.as_bytes());
            bytes.push(0);
        }
        Self::Aligned { bytes, depth: 0 }
    }

    pub fn as_object(&self) -> Option<&DsonObject> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&DsonValue> {
        self.as_object()?.get(key)
    }

    pub fn path(&self, segments: &[&str]) -> Option<&DsonValue> {
        let mut cur = self;
        for segment in segments {
            cur = cur.get(segment)?;
        }
        Some(cur)
    }

    fn aligned_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Aligned { bytes, .. } => Some(bytes.as_slice()),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            Self::Aligned { bytes, .. } if bytes.len() == 4 => {
                Some(i32::from_le_bytes(bytes.as_slice().try_into().ok()?) != 0)
            }
            _ => None,
        }
    }

    pub fn i32(&self) -> Option<i32> {
        let bytes = self.aligned_bytes()?;
        (bytes.len() == 4).then(|| i32::from_le_bytes(bytes.try_into().unwrap()))
    }

    pub fn f32(&self) -> Option<f32> {
        let bytes = self.aligned_bytes()?;
        if bytes.len() != 4 {
            return None;
        }
        let val = f32::from_le_bytes(bytes.try_into().unwrap());
        val.is_finite().then_some(val)
    }

    /// Interpret a 4-byte aligned word as a 4-char ASCII identifier (e.g. `rm_a`, `sec0`),
    /// or fall back to a length-prefixed UTF-8 string if encoded as a regular string.
    pub fn ascii4(&self) -> Option<String> {
        if let Some(raw) = self.i32() {
            return Some(decode_ascii4(raw));
        }
        self.str().map(str::to_owned)
    }

    /// Interpret as a length-prefixed NUL-terminated printable UTF-8 string.
    pub fn str(&self) -> Option<&str> {
        let bytes = self.aligned_bytes()?;
        if bytes.len() < 5 {
            return None;
        }
        let slen = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        if slen >= 1
            && 4 + slen == bytes.len()
            && bytes[4 + slen - 1] == 0
            && let Ok(s) = std::str::from_utf8(&bytes[4..4 + slen - 1])
            && is_printable_text(s)
        {
            return Some(s);
        }
        None
    }

    /// Interpret as an array of length-prefixed NUL-terminated strings (or a single string).
    pub fn str_vec(&self) -> Vec<String> {
        if let Some(s) = self.str() {
            return if s.is_empty() {
                Vec::new()
            } else {
                vec![s.to_owned()]
            };
        }
        let Some(bytes) = self.aligned_bytes() else {
            return Vec::new();
        };
        if bytes.len() < 4 {
            return Vec::new();
        }
        let cnt = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        if cnt == 0 || cnt >= 500 {
            return Vec::new();
        }
        let mut pos = 4usize;
        let mut out = Vec::with_capacity(cnt.min(64));
        for _ in 0..cnt {
            let pad = (4 - (pos % 4)) % 4;
            pos = pos.saturating_add(pad);
            if pos + 4 > bytes.len() {
                return Vec::new();
            }
            let slen = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            pos += 4;
            if slen < 1 || pos + slen > bytes.len() || bytes[pos + slen - 1] != 0 {
                return Vec::new();
            }
            match std::str::from_utf8(&bytes[pos..pos + slen - 1]) {
                Ok(s) if is_printable_text(s) => out.push(s.to_owned()),
                _ => return Vec::new(),
            }
            pos += slen;
        }
        if pos == bytes.len() { out } else { Vec::new() }
    }

    /// Interpret as a 32-bit integer array (automatically stripping a leading count word if present).
    pub fn i32_vec(&self) -> Option<Vec<i32>> {
        let bytes = self.aligned_bytes()?;
        if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
            return None;
        }
        let vals: Vec<i32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes(*c))
            .collect();
        if let Some(&first) = vals.first()
            && first >= 0
            && (first as usize) == vals.len() - 1
        {
            return Some(vals[1..].to_vec());
        }
        Some(vals)
    }

    /// Interpret as a 32-bit float array with full IEEE-754 precision.
    pub fn f32_vec(&self) -> Option<Vec<f32>> {
        let bytes = self.aligned_bytes()?;
        if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
            return None;
        }
        let vals: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        vals.iter().all(|v| v.is_finite()).then_some(vals)
    }

    /// Explicitly decode an embedded length-prefixed DSON document (such as `static_save` or `raw_data`).
    pub fn nested_dson(&self) -> std::result::Result<Option<DsonValue>, DsonError> {
        let Self::Aligned { bytes, depth } = self else {
            return Ok(None);
        };
        if bytes.len() < 8 {
            return Ok(None);
        }
        let blen = u32::from_le_bytes(bytes[0..4].try_into().unwrap()) as usize;
        if 4 + blen == bytes.len()
            && u32::from_le_bytes(bytes[4..8].try_into().unwrap()) == parser::DSON_MAGIC
        {
            return parser::parse_bytes_at_depth(&bytes[4..], depth + 1).map(Some);
        }
        Ok(None)
    }
}

fn is_printable_text(s: &str) -> bool {
    s.chars()
        .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
}

/// Strictly read-only file loader for a Darkest Dungeon binary DSON file.
pub fn parse_file(path: &Path) -> Result<DsonValue> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(parse_bytes(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    enum EncNode {
        Obj(Vec<(String, EncNode)>),
        Bool(bool),
        Int(i32),
        Float(f32),
        Ascii4([u8; 4]),
        FloatArr(Vec<f32>),
        Str(String),
        StrArr(Vec<String>),
        IntArr(Vec<i32>),
        NestedDson(Vec<u8>),
    }

    fn encode_dson(root_name: &str, root: &EncNode) -> Vec<u8> {
        let mut m1: Vec<[i32; 4]> = Vec::new();
        let mut m2: Vec<(u32, u32, u32)> = Vec::new();
        let mut data: Vec<u8> = Vec::new();

        fn emit(
            name: &str,
            node: &EncNode,
            m1: &mut Vec<[i32; 4]>,
            m2: &mut Vec<(u32, u32, u32)>,
            data: &mut Vec<u8>,
        ) -> usize {
            let entry_idx = m2.len();
            let off = data.len() as u32;
            let name_bytes = name.as_bytes();
            data.extend_from_slice(name_bytes);
            data.push(0);
            let nlen = (name_bytes.len() + 1) as u32;
            let hash = dd_hash_u32(name);

            match node {
                EncNode::Obj(children) => {
                    let my_m1 = m1.len();
                    m1.push([0, entry_idx as i32, children.len() as i32, 0]);
                    let info = 1u32 | ((nlen & 0x1FF) << 2) | (((my_m1 as u32) & 0xF_FFFF) << 11);
                    m2.push((hash, off, info));
                    let mut total_desc = 0usize;
                    for (cname, cnode) in children {
                        total_desc += emit(cname, cnode, m1, m2, data);
                    }
                    m1[my_m1][3] = total_desc as i32;
                    1 + total_desc
                }
                _ => {
                    let info = (nlen & 0x1FF) << 2;
                    m2.push((hash, off, info));
                    let align4 = |buf: &mut Vec<u8>| {
                        while !buf.len().is_multiple_of(4) {
                            buf.push(0);
                        }
                    };
                    match node {
                        EncNode::Bool(b) => data.push(u8::from(*b)),
                        EncNode::Int(v) => {
                            align4(data);
                            data.extend_from_slice(&v.to_le_bytes());
                        }
                        EncNode::Float(f) => {
                            align4(data);
                            data.extend_from_slice(&f.to_le_bytes());
                        }
                        EncNode::Ascii4(bytes) => {
                            align4(data);
                            data.extend_from_slice(bytes);
                        }
                        EncNode::FloatArr(arr) => {
                            align4(data);
                            for f in arr {
                                data.extend_from_slice(&f.to_le_bytes());
                            }
                        }
                        EncNode::Str(s) => {
                            align4(data);
                            let slen = (s.len() + 1) as u32;
                            data.extend_from_slice(&slen.to_le_bytes());
                            data.extend_from_slice(s.as_bytes());
                            data.push(0);
                        }
                        EncNode::StrArr(arr) => {
                            align4(data);
                            data.extend_from_slice(&(arr.len() as u32).to_le_bytes());
                            for s in arr {
                                align4(data);
                                let slen = (s.len() + 1) as u32;
                                data.extend_from_slice(&slen.to_le_bytes());
                                data.extend_from_slice(s.as_bytes());
                                data.push(0);
                            }
                        }
                        EncNode::IntArr(arr) => {
                            align4(data);
                            data.extend_from_slice(&(arr.len() as i32).to_le_bytes());
                            for v in arr {
                                data.extend_from_slice(&v.to_le_bytes());
                            }
                        }
                        EncNode::NestedDson(blob) => {
                            align4(data);
                            data.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                            data.extend_from_slice(blob);
                        }
                        EncNode::Obj(_) => unreachable!(),
                    }
                    1
                }
            }
        }

        emit(root_name, root, &mut m1, &mut m2, &mut data);

        let m1_off = 64u32;
        let m2_off = m1_off + (m1.len() * 16) as u32;
        let d_off = m2_off + (m2.len() * 12) as u32;

        let mut hdr = [0u32; 16];
        hdr[0] = parser::DSON_MAGIC;
        hdr[5] = m1.len() as u32;
        hdr[6] = m1_off;
        hdr[11] = m2.len() as u32;
        hdr[12] = m2_off;
        hdr[14] = data.len() as u32;
        hdr[15] = d_off;

        let mut out = Vec::new();
        for w in hdr {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for e in m1 {
            for w in e {
                out.extend_from_slice(&w.to_le_bytes());
            }
        }
        for (h, o, info) in m2 {
            out.extend_from_slice(&h.to_le_bytes());
            out.extend_from_slice(&o.to_le_bytes());
            out.extend_from_slice(&info.to_le_bytes());
        }
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn roundtrip_complex_dson_without_field_name_whitelists() {
        let nested_blob = encode_dson(
            "base_root",
            &EncNode::Obj(vec![(
                "areas".into(),
                EncNode::Obj(vec![(
                    "rm_a".into(),
                    EncNode::Obj(vec![
                        ("kind".into(), EncNode::Int(0)),
                        ("arbitrary_coords".into(), EncNode::FloatArr(vec![1.5, -2.125])),
                    ]),
                )]),
            )]),
        );

        let outer = encode_dson(
            "base_root",
            &EncNode::Obj(vec![
                ("arbitrary_ascii_field".into(), EncNode::Ascii4(*b"rm_a")),
                ("exact_float".into(), EncNode::Float(87.375)),
                ("flag".into(), EncNode::Bool(true)),
                ("dungeon".into(), EncNode::Str("crypts".into())),
                (
                    "goal_ids".into(),
                    EncNode::StrArr(vec!["holy_relic".into(), "explore".into()]),
                ),
                ("heroes".into(), EncNode::IntArr(vec![1, 4, 7, 12])),
                ("arbitrary_nested_blob".into(), EncNode::NestedDson(nested_blob)),
            ]),
        );

        let parsed = parse_bytes(&outer).expect("valid DSON should parse");
        let root = parsed.get("base_root").expect("base_root exists");

        assert_eq!(
            root.get("arbitrary_ascii_field").and_then(DsonValue::ascii4).as_deref(),
            Some("rm_a")
        );
        assert_eq!(root.get("exact_float").and_then(DsonValue::f32), Some(87.375));
        assert_eq!(root.get("flag").and_then(DsonValue::bool), Some(true));
        assert_eq!(root.get("dungeon").and_then(DsonValue::str), Some("crypts"));
        assert_eq!(
            root.get("goal_ids").map(DsonValue::str_vec),
            Some(vec!["holy_relic".to_string(), "explore".to_string()])
        );
        assert_eq!(
            root.get("heroes").and_then(DsonValue::i32_vec),
            Some(vec![1, 4, 7, 12])
        );

        let nested = root
            .get("arbitrary_nested_blob")
            .unwrap()
            .nested_dson()
            .unwrap()
            .expect("nested DSON decodes without hardcoded field name");
        let nested_pos = nested
            .path(&["base_root", "areas", "rm_a", "arbitrary_coords"])
            .and_then(DsonValue::f32_vec);
        assert_eq!(nested_pos, Some(vec![1.5, -2.125]));
    }

    #[test]
    fn rejects_invalid_magic_and_truncated_files() {
        assert!(matches!(parse_bytes(&[0u8; 10]), Err(DsonError::TooSmall { .. })));
        let bad_magic = [0u8; 64];
        assert!(matches!(
            parse_bytes(&bad_magic),
            Err(DsonError::InvalidMagic { magic: 0 })
        ));
    }
}
