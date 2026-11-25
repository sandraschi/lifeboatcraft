#![forbid(unsafe_code)]
//! CRC-32C (Castagnoli) for VHDX structures. Table-driven, pure Rust.
//! Test vector: CRC32C("123456789") = 0xE3069283 (RFC 3720 B.4).

const POLY: u32 = 0x82F6_3B78; // reflected Castagnoli

const fn table_entry(i: u32) -> u32 {
    let mut crc = i;
    let mut _k = 0;
    while _k < 8 {
        crc = if crc & 1 == 1 {
            (crc >> 1) ^ POLY
        } else {
            crc >> 1
        };
        _k += 1;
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

pub fn crc32c(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn rfc3720_vector() {
        assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    }

    #[test]
    fn empty_is_zero_complement() {
        assert_eq!(crc32c(b""), 0x0000_0000);
    }

    #[test]
    fn incremental_matches_whole() {
        let data = vec![7u8; 4096];
        let mut crc = 0xFFFF_FFFFu32;
        for chunk in data.chunks(100) {
            for &b in chunk {
                crc = TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
            }
        }
        assert_eq!(!crc, crc32c(&data));
    }
}
