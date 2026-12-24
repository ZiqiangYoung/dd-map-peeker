/// Darkest Dungeon string hashing algorithm: `h = (h * 53 + byte) mod 2^32`.
pub const fn dd_hash_u32(text: &str) -> u32 {
    let bytes = text.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_mul(53).wrapping_add(bytes[i] as u32);
        i += 1;
    }
    h
}

/// Signed 32-bit variant used for `curio_prop`, `prop_name_id`, and `item_id_hash`.
pub const fn dd_hash_i32(text: &str) -> i32 {
    dd_hash_u32(text) as i32
}

/// Decode a little-endian 32-bit integer as a 4-character printable ASCII identifier
/// (e.g., `rm_a`, `cr_b`, `sec0`), falling back to hex representation if non-ASCII.
pub fn i32_to_ascii4(val: i32) -> String {
    let raw = val.to_le_bytes();
    if raw.iter().all(|&b| (32..127).contains(&b)) {
        // Safety guaranteed by printable ASCII range check.
        String::from_utf8(raw.to_vec()).unwrap_or_else(|_| format!("0x{:08x}", val as u32))
    } else {
        format!("0x{:08x}", val as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_python_reference() {
        // Verify deterministic wrapping behavior
        assert_eq!(dd_hash_u32(""), 0);
        assert_eq!(dd_hash_u32("a"), b'a' as u32);
        // "crate": (((((0*53+99)*53+114)*53+97)*53+116)*53+101) & 0xFFFFFFFF
        let expected = ((((99u32.wrapping_mul(53).wrapping_add(114))
            .wrapping_mul(53)
            .wrapping_add(97))
        .wrapping_mul(53)
        .wrapping_add(116))
        .wrapping_mul(53)
        .wrapping_add(101)) as i32;
        assert_eq!(dd_hash_i32("crate"), expected);
    }

    #[test]
    fn ascii4_decodes_area_ids() {
        let rm_a = i32::from_le_bytes(*b"rm_a");
        assert_eq!(i32_to_ascii4(rm_a), "rm_a");

        let sec0 = i32::from_le_bytes(*b"sec0");
        assert_eq!(i32_to_ascii4(sec0), "sec0");

        assert_eq!(i32_to_ascii4(0x0001_0203), "0x00010203");
    }
}
