//! CRC-32/ISO-HDLC (Tier 4 chunk 17): the checksum GPT headers and entries use.
//!
//! The crate already hand-rolls CRC-32C for VHDX; GPT needs the other
//! polynomial (0xEDB88320), so it gets its own small table implementation.
//! Check value: CRC32(b"123456789") = 0xCBF43926.

const fn table_entry(i: u32) -> u32 {
    let mut crc = i;
    let mut k = 0;
    while k < 8 {
        if crc & 1 == 1 {
            crc = (crc >> 1) ^ 0xEDB8_8320;
        } else {
            crc >>= 1;
        }
        k += 1;
    }
    crc
}

const fn build_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = table_entry(i as u32);
        i += 1;
    }
    t
}

const TABLE: [u32; 256] = build_table();

pub fn crc32_iso(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for b in data {
        crc = TABLE[((crc ^ u32::from(*b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn check_value() {
        assert_eq!(crc32_iso(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_iso(b""), 0x0000_0000);
    }
}
