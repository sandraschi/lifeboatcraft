//! GPT header + entries codec (Tier 4 chunk 17).
//!
//! Layout on a 512-byte-sector disk with N sectors: LBA0 protective MBR, LBA1
//! header, LBA2..=33 entries (128 x 128 bytes), LBA N-33..=N-2 backup entries,
//! LBA N-1 backup header. first_usable = 34, last_usable = N-34.
//!
//! GUIDs are EFI mixed-endian: data1/data2/data3 little-endian, data4 raw.

use windows_sys::core::GUID;

use super::crc32::crc32_iso;
use crate::WinError;

pub const HEADER_LBA: u64 = 1;
pub const ENTRIES_LBA: u64 = 2;
pub const ENTRIES_COUNT: u32 = 128;
pub const ENTRY_SIZE: u32 = 128;
pub const HEADER_SIZE: u32 = 92;
pub const FIRST_USABLE: u64 = 34;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GptEntry {
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
    pub start_lba: u64,
    pub end_lba: u64,
    pub attrs: u64,
    pub name: [u16; 36],
}

impl GptEntry {
    pub fn empty() -> GptEntry {
        GptEntry {
            type_guid: [0; 16],
            unique_guid: [0; 16],
            start_lba: 0,
            end_lba: 0,
            attrs: 0,
            name: [0; 36],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.type_guid == [0; 16]
    }

    pub fn set_name(&mut self, s: &str) {
        let mut units = [0u16; 36];
        for (i, u) in s.encode_utf16().take(36).enumerate() {
            units[i] = u;
        }
        self.name = units;
    }

    fn parse(raw: &[u8]) -> GptEntry {
        let mut type_guid = [0u8; 16];
        let mut unique_guid = [0u8; 16];
        let mut name = [0u16; 36];
        type_guid.copy_from_slice(&raw[..16]);
        unique_guid.copy_from_slice(&raw[16..32]);
        for (i, w) in name.iter_mut().enumerate() {
            *w = u16::from_le_bytes([raw[56 + i * 2], raw[57 + i * 2]]);
        }
        GptEntry {
            type_guid,
            unique_guid,
            start_lba: u64::from_le_bytes(raw[32..40].try_into().unwrap_or([0; 8])),
            end_lba: u64::from_le_bytes(raw[40..48].try_into().unwrap_or([0; 8])),
            attrs: u64::from_le_bytes(raw[48..56].try_into().unwrap_or([0; 8])),
            name,
        }
    }

    fn serialize(&self, out: &mut [u8]) {
        out[..16].copy_from_slice(&self.type_guid);
        out[16..32].copy_from_slice(&self.unique_guid);
        out[32..40].copy_from_slice(&self.start_lba.to_le_bytes());
        out[40..48].copy_from_slice(&self.end_lba.to_le_bytes());
        out[48..56].copy_from_slice(&self.attrs.to_le_bytes());
        for (i, w) in self.name.iter().enumerate() {
            out[56 + i * 2..58 + i * 2].copy_from_slice(&w.to_le_bytes());
        }
    }
}

/// EFI mixed-endian GUID bytes: data1/2/3 little-endian, data4 as stored.
pub fn guid_to_bytes(g: &GUID) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&g.data1.to_le_bytes());
    out[4..6].copy_from_slice(&g.data2.to_le_bytes());
    out[6..8].copy_from_slice(&g.data3.to_le_bytes());
    out[8..16].copy_from_slice(&g.data4);
    out
}

pub fn bytes_to_guid(raw: &[u8; 16]) -> GUID {
    GUID {
        data1: u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
        data2: u16::from_le_bytes([raw[4], raw[5]]),
        data3: u16::from_le_bytes([raw[6], raw[7]]),
        data4: [
            raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15],
        ],
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptHeader {
    pub current_lba: u64,
    pub backup_lba: u64,
    pub first_usable: u64,
    pub last_usable: u64,
    pub disk_guid: [u8; 16],
    pub entries_lba: u64,
}

pub fn parse_header(raw: &[u8]) -> Result<GptHeader, WinError> {
    if raw.len() < HEADER_SIZE as usize || &raw[..8] != b"EFI PART" {
        return Err(WinError::HostileInput(
            "no GPT signature at LBA1".to_string(),
        ));
    }
    let size = u32::from_le_bytes(raw[12..16].try_into().unwrap_or([0; 4]));
    if size < HEADER_SIZE || size as usize > raw.len() {
        return Err(WinError::HostileInput(
            "GPT header size out of range".to_string(),
        ));
    }
    let stored = u32::from_le_bytes(raw[16..20].try_into().unwrap_or([0; 4]));
    let mut zeroed = raw[..size as usize].to_vec();
    zeroed[16..20].copy_from_slice(&[0, 0, 0, 0]);
    if crc32_iso(&zeroed) != stored {
        return Err(WinError::HostileInput(
            "GPT header CRC mismatch".to_string(),
        ));
    }
    let mut disk_guid = [0u8; 16];
    disk_guid.copy_from_slice(&raw[56..72]);
    Ok(GptHeader {
        current_lba: u64::from_le_bytes(raw[24..32].try_into().unwrap_or([0; 8])),
        backup_lba: u64::from_le_bytes(raw[32..40].try_into().unwrap_or([0; 8])),
        first_usable: u64::from_le_bytes(raw[40..48].try_into().unwrap_or([0; 8])),
        last_usable: u64::from_le_bytes(raw[48..56].try_into().unwrap_or([0; 8])),
        disk_guid,
        entries_lba: u64::from_le_bytes(raw[72..80].try_into().unwrap_or([0; 8])),
    })
}

pub fn serialize_header(h: &GptHeader, entries_crc: u32) -> [u8; 512] {
    let mut out = [0u8; 512];
    out[..8].copy_from_slice(b"EFI PART");
    out[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    out[12..16].copy_from_slice(&HEADER_SIZE.to_le_bytes());
    // CRC field zeroed for the calculation, filled below.
    out[20..24].copy_from_slice(&[0, 0, 0, 0]);
    out[24..32].copy_from_slice(&h.current_lba.to_le_bytes());
    out[32..40].copy_from_slice(&h.backup_lba.to_le_bytes());
    out[40..48].copy_from_slice(&h.first_usable.to_le_bytes());
    out[48..56].copy_from_slice(&h.last_usable.to_le_bytes());
    out[56..72].copy_from_slice(&h.disk_guid);
    out[72..80].copy_from_slice(&h.entries_lba.to_le_bytes());
    out[80..84].copy_from_slice(&ENTRIES_COUNT.to_le_bytes());
    out[84..88].copy_from_slice(&ENTRY_SIZE.to_le_bytes());
    out[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crc32_iso(&out[..HEADER_SIZE as usize]);
    out[16..20].copy_from_slice(&crc.to_le_bytes());
    out
}

pub fn parse_entries(raw: &[u8], expected_crc: u32) -> Result<Vec<GptEntry>, WinError> {
    let need = ENTRIES_COUNT as usize * ENTRY_SIZE as usize;
    if raw.len() < need {
        return Err(WinError::HostileInput(
            "GPT entries area truncated".to_string(),
        ));
    }
    if crc32_iso(&raw[..need]) != expected_crc {
        return Err(WinError::HostileInput(
            "GPT entries CRC mismatch".to_string(),
        ));
    }
    Ok((0..ENTRIES_COUNT as usize)
        .map(|i| GptEntry::parse(&raw[i * 128..(i + 1) * 128]))
        .collect())
}

pub fn serialize_entries(entries: &[GptEntry]) -> Vec<u8> {
    let mut out = vec![0u8; ENTRIES_COUNT as usize * ENTRY_SIZE as usize];
    for (i, e) in entries.iter().take(ENTRIES_COUNT as usize).enumerate() {
        e.serialize(&mut out[i * 128..(i + 1) * 128]);
    }
    for _ in entries.len()..ENTRIES_COUNT as usize {
        // Remainder stays zeroed (empty entries).
    }
    out
}

pub fn entries_crc(entries_bytes: &[u8]) -> u32 {
    crc32_iso(entries_bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn guid_round_trip_mixed_endian() {
        // C12A7328-F81F-11D2-BA4F-00A0C93EC93B on disk is little-endian first.
        let g = crate::partition::GUID_ESP;
        let bytes = guid_to_bytes(&g);
        assert_eq!(
            bytes,
            [
                0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4F, 0x00, 0xA0, 0xC9, 0x3E,
                0xC9, 0x3B
            ]
        );
        let back = bytes_to_guid(&bytes);
        assert_eq!(crate::partition::guid_bytes(&back), bytes);
    }

    #[test]
    fn header_round_trip_with_crc() {
        let h = GptHeader {
            current_lba: 1,
            backup_lba: 8191,
            first_usable: 34,
            last_usable: 8158,
            disk_guid: [7; 16],
            entries_lba: 2,
        };
        let entries = serialize_entries(&[]);
        let raw = serialize_header(&h, entries_crc(&entries));
        assert_eq!(&raw[..8], b"EFI PART");
        let back = parse_header(&raw).unwrap();
        assert_eq!(back, h);
        let parsed = parse_entries(&entries, entries_crc(&entries)).unwrap();
        assert_eq!(parsed.len(), 128);
        assert!(parsed.iter().all(|e| e.is_empty()));
    }

    #[test]
    fn corrupt_header_refused() {
        let h = GptHeader {
            current_lba: 1,
            backup_lba: 8191,
            first_usable: 34,
            last_usable: 8158,
            disk_guid: [0; 16],
            entries_lba: 2,
        };
        let entries = serialize_entries(&[]);
        let mut raw = serialize_header(&h, entries_crc(&entries));
        raw[40] ^= 0xFF;
        assert!(parse_header(&raw).is_err());
    }

    #[test]
    fn corrupt_entries_refused() {
        let mut entries = serialize_entries(&[]);
        let good = entries_crc(&entries);
        entries[100] ^= 0x01;
        assert!(parse_entries(&entries, good).is_err());
    }
}
