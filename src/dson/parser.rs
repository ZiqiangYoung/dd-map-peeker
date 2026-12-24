use std::collections::BTreeMap;

use crate::dson::hash::i32_to_ascii4;
use crate::dson::{DsonObject, DsonValue};
use crate::error::DsonError;

const DSON_MAGIC: u32 = 0x0000_B101;
const DSON_HEADER_SIZE: usize = 64;
const MAX_RECURSION_DEPTH: usize = 64;

const ASCII4_FIELDS: &[&str] = &[
    "id",
    "area_id",
    "area_to",
    "entrance_id",
    "final_room_id",
    "in_area",
    "last_room_id",
    "retreat_room",
];

const FLOAT_FIELDS: &[&str] = &[
    "torchlight",
    "start_elapsed_time",
    "ambush_start_torchlight",
    "shard_consume_percent",
    "current_hp",
    "m_Stress",
];

const FLOAT_ARRAY_FIELDS: &[&str] = &["mappos", "sidepos", "bounds"];

#[derive(Debug, Clone, Copy)]
struct Meta1Entry {
    entry_idx: usize,
    num_all: usize,
}

#[derive(Debug, Clone)]
struct Meta2Entry {
    off: usize,
    is_obj: bool,
    nlen: usize,
    m1_idx: usize,
    name: String,
}

/// Parse a binary DSON buffer into a structured `DsonValue::Object`.
pub fn parse_bytes(data: &[u8]) -> Result<DsonValue, DsonError> {
    parse_bytes_inner(data, 0)
}

fn parse_bytes_inner(data: &[u8], depth: usize) -> Result<DsonValue, DsonError> {
    if depth > MAX_RECURSION_DEPTH {
        return Err(DsonError::RecursionLimit {
            max_depth: MAX_RECURSION_DEPTH,
        });
    }
    if data.len() < DSON_HEADER_SIZE {
        return Err(DsonError::TooSmall { len: data.len() });
    }

    let mut hdr = [0u32; 16];
    for (i, slot) in hdr.iter_mut().enumerate() {
        *slot = read_u32_le(data, i * 4, "header")?;
    }

    if hdr[0] != DSON_MAGIC {
        return Err(DsonError::InvalidMagic { magic: hdr[0] });
    }

    let m1_cnt = hdr[5] as usize;
    let m1_off = hdr[6] as usize;
    let m2_cnt = hdr[11] as usize;
    let m2_off = hdr[12] as usize;
    let d_len = hdr[14] as usize;
    let d_off = hdr[15] as usize;

    ensure_range(data.len(), m1_off, m1_cnt.saturating_mul(16), "meta1 table")?;
    ensure_range(data.len(), m2_off, m2_cnt.saturating_mul(12), "meta2 table")?;
    ensure_range(data.len(), d_off, d_len, "data section")?;

    let mut m1 = Vec::with_capacity(m1_cnt);
    for i in 0..m1_cnt {
        let base = m1_off + i * 16;
        let entry_idx = read_i32_le(data, base + 4, "meta1.entry_idx")?;
        let num_all = read_i32_le(data, base + 12, "meta1.num_all")?;
        m1.push(Meta1Entry {
            entry_idx: entry_idx.max(0) as usize,
            num_all: num_all.max(0) as usize,
        });
    }

    let mut m2 = Vec::with_capacity(m2_cnt);
    for i in 0..m2_cnt {
        let base = m2_off + i * 12;
        let _hash = read_u32_le(data, base, "meta2.hash")?;
        let off = read_u32_le(data, base + 4, "meta2.off")? as usize;
        let info = read_u32_le(data, base + 8, "meta2.info")?;
        let is_obj = (info & 1) != 0;
        let nlen = ((info >> 2) & 0x1FF) as usize;
        let m1_idx = ((info >> 11) & 0xF_FFFF) as usize;

        let name_end = off.saturating_add(nlen.saturating_sub(1));
        if off > d_len || name_end > d_len || off > name_end {
            return Err(DsonError::OutOfBounds {
                context: "meta2.name",
                start: d_off.saturating_add(off),
                end: d_off.saturating_add(name_end),
                file_len: data.len(),
            });
        }
        let name_bytes = &data[d_off + off..d_off + name_end];
        let name = String::from_utf8_lossy(name_bytes).into_owned();

        m2.push(Meta2Entry {
            off,
            is_obj,
            nlen,
            m1_idx,
            name,
        });
    }

    if m1.is_empty() || m2.is_empty() {
        return Ok(DsonValue::Object(BTreeMap::new()));
    }

    let ctx = ParseCtx {
        data,
        d_off,
        d_len,
        m1: &m1,
        m2: &m2,
        depth,
    };

    let root_obj = ctx.build_obj(0, 0)?;
    let mut wrapper = BTreeMap::new();
    wrapper.insert(m2[0].name.clone(), DsonValue::Object(root_obj));
    Ok(DsonValue::Object(wrapper))
}

struct ParseCtx<'a> {
    data: &'a [u8],
    d_off: usize,
    d_len: usize,
    m1: &'a [Meta1Entry],
    m2: &'a [Meta2Entry],
    depth: usize,
}

impl<'a> ParseCtx<'a> {
    fn value_bytes(&self, idx: usize) -> Result<(usize, &'a [u8]), DsonError> {
        let entry = &self.m2[idx];
        let start = entry.off.saturating_add(entry.nlen);
        let end = if idx + 1 < self.m2.len() {
            self.m2[idx + 1].off
        } else {
            self.d_len
        };
        if start > end || end > self.d_len {
            return Err(DsonError::OutOfBounds {
                context: "value slice",
                start: self.d_off.saturating_add(start),
                end: self.d_off.saturating_add(end),
                file_len: self.data.len(),
            });
        }
        Ok((start, &self.data[self.d_off + start..self.d_off + end]))
    }

    fn build_obj(&self, m1_idx: usize, obj_depth: usize) -> Result<DsonObject, DsonError> {
        if obj_depth > MAX_RECURSION_DEPTH {
            return Err(DsonError::RecursionLimit {
                max_depth: MAX_RECURSION_DEPTH,
            });
        }
        let meta = self.m1.get(m1_idx).ok_or(DsonError::IndexOutOfBounds {
            context: "meta1 index",
            index: m1_idx,
            limit: self.m1.len(),
        })?;

        let mut obj = BTreeMap::new();
        let mut cur = meta.entry_idx.saturating_add(1);
        let end = cur.saturating_add(meta.num_all).min(self.m2.len());

        while cur < end {
            let entry = &self.m2[cur];
            if entry.is_obj {
                let child_m1 = entry.m1_idx;
                let child_meta = self.m1.get(child_m1).ok_or(DsonError::IndexOutOfBounds {
                    context: "child meta1 index",
                    index: child_m1,
                    limit: self.m1.len(),
                })?;
                let child_obj = self.build_obj(child_m1, obj_depth + 1)?;
                obj.insert(entry.name.clone(), DsonValue::Object(child_obj));
                cur = cur.saturating_add(1 + child_meta.num_all);
            } else {
                let (start_off, raw) = self.value_bytes(cur)?;
                let val = decode_val(&entry.name, start_off, raw, self.depth)?;
                obj.insert(entry.name.clone(), val);
                cur += 1;
            }
        }
        Ok(obj)
    }
}

fn decode_val(name: &str, start_off: usize, raw: &[u8], depth: usize) -> Result<DsonValue, DsonError> {
    let n = raw.len();
    if n == 0 {
        return Ok(DsonValue::Null);
    }
    if n == 1 {
        return Ok(DsonValue::Bool(raw[0] != 0));
    }

    let pad = (4 - (start_off % 4)) % 4;
    if pad > n {
        return Ok(DsonValue::Bytes(raw.to_vec()));
    }
    let aligned = &raw[pad..];
    let an = aligned.len();

    // Nested DSON blobs (e.g. static_save, hero_file_data.raw_data)
    if (name == "static_save" || name == "raw_data") && an >= 8 {
        let blen = u32::from_le_bytes(aligned[0..4].try_into().unwrap()) as usize;
        if 4 + blen == an && &aligned[4..8] == b"\x01\xb1\x00\x00" {
            return parse_bytes_inner(&aligned[4..], depth + 1);
        }
    }

    if an == 4 && ASCII4_FIELDS.contains(&name) {
        let val = i32::from_le_bytes(aligned[0..4].try_into().unwrap());
        return Ok(DsonValue::String(i32_to_ascii4(val)));
    }

    if an == 4 && FLOAT_FIELDS.contains(&name) {
        let val = f32::from_le_bytes(aligned[0..4].try_into().unwrap());
        return Ok(DsonValue::Float((val * 100.0).round() / 100.0));
    }

    if FLOAT_ARRAY_FIELDS.contains(&name) && an > 0 && an.is_multiple_of(4) {
        let floats = aligned
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| {
                let v = f32::from_le_bytes(*c);
                (v * 1000.0).round() / 1000.0
            })
            .collect();
        return Ok(DsonValue::FloatArray(floats));
    }

    // Length-prefixed NUL-terminated UTF-8 string
    if an >= 5 {
        let slen = u32::from_le_bytes(aligned[0..4].try_into().unwrap()) as usize;
        if slen >= 1
            && slen <= an - 4
            && 4 + slen == an
            && aligned[4 + slen - 1] == 0
            && let Ok(s) = std::str::from_utf8(&aligned[4..4 + slen - 1])
            && is_printable_text(s)
        {
            return Ok(DsonValue::String(s.to_owned()));
        }
    }

    // Array of length-prefixed NUL-terminated strings
    if an >= 4 {
        let cnt = u32::from_le_bytes(aligned[0..4].try_into().unwrap()) as usize;
        if cnt > 0 && cnt < 500 {
            let mut pos = 4usize;
            let mut strs = Vec::with_capacity(cnt.min(64));
            let mut ok = true;
            for _ in 0..cnt {
                let p_pad = (4 - ((start_off + pad + pos) % 4)) % 4;
                pos = pos.saturating_add(p_pad);
                if pos + 4 > an {
                    ok = false;
                    break;
                }
                let slen = u32::from_le_bytes(aligned[pos..pos + 4].try_into().unwrap()) as usize;
                pos += 4;
                if slen < 1 || pos + slen > an || aligned[pos + slen - 1] != 0 {
                    ok = false;
                    break;
                }
                match std::str::from_utf8(&aligned[pos..pos + slen - 1]) {
                    Ok(s) if is_printable_text(s) => strs.push(s.to_owned()),
                    _ => {
                        ok = false;
                        break;
                    }
                }
                pos += slen;
            }
            if ok && pos == an {
                return Ok(DsonValue::StringArray(strs));
            }
        }
    }

    if an == 4 {
        let val = i32::from_le_bytes(aligned[0..4].try_into().unwrap());
        return Ok(DsonValue::Int(val));
    }

    if an > 0 && an.is_multiple_of(4) {
        let vals: Vec<i32> = aligned
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes(*c))
            .collect();
        if let Some(&first) = vals.first()
            && first >= 0
            && (first as usize) == vals.len() - 1
        {
            return Ok(DsonValue::IntArray(vals[1..].to_vec()));
        }
        return Ok(DsonValue::IntArray(vals));
    }

    Ok(DsonValue::Bytes(raw.to_vec()))
}

fn is_printable_text(s: &str) -> bool {
    s.chars()
        .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
}

fn ensure_range(
    file_len: usize,
    start: usize,
    len: usize,
    context: &'static str,
) -> Result<(), DsonError> {
    let end = start.checked_add(len).ok_or(DsonError::OutOfBounds {
        context,
        start,
        end: usize::MAX,
        file_len,
    })?;
    if end > file_len {
        return Err(DsonError::OutOfBounds {
            context,
            start,
            end,
            file_len,
        });
    }
    Ok(())
}

fn read_u32_le(data: &[u8], off: usize, context: &'static str) -> Result<u32, DsonError> {
    let slice = data.get(off..off + 4).ok_or(DsonError::OutOfBounds {
        context,
        start: off,
        end: off + 4,
        file_len: data.len(),
    })?;
    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

fn read_i32_le(data: &[u8], off: usize, context: &'static str) -> Result<i32, DsonError> {
    Ok(read_u32_le(data, off, context)? as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dson::hash::dd_hash_u32;

    /// Minimal DSON binary encoder for thorough round-trip testing.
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
        hdr[0] = DSON_MAGIC;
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
    fn roundtrip_complex_dson_with_nested_blob() {
        let nested_blob = encode_dson(
            "base_root",
            &EncNode::Obj(vec![(
                "areas".into(),
                EncNode::Obj(vec![(
                    "rm_a".into(),
                    EncNode::Obj(vec![
                        ("kind".into(), EncNode::Int(0)),
                        ("mappos".into(), EncNode::FloatArr(vec![1.5, -2.25])),
                    ]),
                )]),
            )]),
        );

        let outer = encode_dson(
            "base_root",
            &EncNode::Obj(vec![
                ("in_area".into(), EncNode::Ascii4(*b"rm_a")),
                ("torchlight".into(), EncNode::Float(87.5)),
                ("flag".into(), EncNode::Bool(true)),
                ("dungeon".into(), EncNode::Str("crypts".into())),
                (
                    "goal_ids".into(),
                    EncNode::StrArr(vec!["holy_relic".into(), "explore".into()]),
                ),
                ("heroes".into(), EncNode::IntArr(vec![1, 4, 7, 12])),
                ("static_save".into(), EncNode::NestedDson(nested_blob)),
            ]),
        );

        let parsed = parse_bytes(&outer).expect("valid DSON should parse");
        let root = parsed.get("base_root").expect("base_root exists");

        assert_eq!(root.get("in_area").and_then(DsonValue::as_str), Some("rm_a"));
        assert_eq!(root.get("torchlight").and_then(DsonValue::as_f32), Some(87.5));
        assert_eq!(root.get("flag").and_then(DsonValue::as_bool), Some(true));
        assert_eq!(root.get("dungeon").and_then(DsonValue::as_str), Some("crypts"));
        assert_eq!(
            root.get("goal_ids").map(DsonValue::as_string_vec),
            Some(vec!["holy_relic".to_string(), "explore".to_string()])
        );
        assert_eq!(
            root.get("heroes").and_then(DsonValue::as_i32_slice),
            Some(&[1, 4, 7, 12][..])
        );

        let nested_pos = root
            .get_path(&["static_save", "base_root", "areas", "rm_a", "mappos"])
            .and_then(DsonValue::as_f32_slice);
        assert_eq!(nested_pos, Some(&[1.5, -2.25][..]));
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
