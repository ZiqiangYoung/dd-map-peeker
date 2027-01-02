use std::collections::BTreeMap;

use crate::dson::{DsonObject, DsonValue};
use crate::error::DsonError;

pub(super) const DSON_MAGIC: u32 = 0x0000_B101;
const DSON_HEADER_SIZE: usize = 64;
pub(super) const MAX_RECURSION_DEPTH: usize = 64;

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

/// Parse a binary DSON buffer into a domain-agnostic `DsonValue::Object`.
pub fn parse_bytes(data: &[u8]) -> Result<DsonValue, DsonError> {
    parse_bytes_at_depth(data, 0)
}

pub(super) fn parse_bytes_at_depth(data: &[u8], depth: usize) -> Result<DsonValue, DsonError> {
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
        let name = String::from_utf8_lossy(&data[d_off + off..d_off + name_end]).into_owned();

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
        if self.depth.saturating_add(obj_depth) > MAX_RECURSION_DEPTH {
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
                let val = decode_leaf(start_off, raw, self.depth);
                obj.insert(entry.name.clone(), val);
                cur += 1;
            }
        }
        Ok(obj)
    }
}

/// Decode a leaf value structurally without any field-name heuristics or precision loss.
/// Because `(start_off + pad) % 4 == 0`, the sliced `Aligned` buffer preserves 4-byte
/// alignment at offset 0 for strings, arrays, and nested DSON blobs.
fn decode_leaf(start_off: usize, raw: &[u8], depth: usize) -> DsonValue {
    match raw.len() {
        0 => DsonValue::Null,
        1 => DsonValue::Bool(raw[0] != 0),
        n => {
            let pad = (4 - (start_off % 4)) % 4;
            if pad > n {
                DsonValue::Unaligned(raw.to_vec())
            } else {
                DsonValue::Aligned {
                    bytes: raw[pad..].to_vec(),
                    depth,
                }
            }
        }
    }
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
