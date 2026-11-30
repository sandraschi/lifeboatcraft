//! MBR partition-table codec (Tier 4 chunk 17).
//!
//! Sector 0 layout: 446 bytes of boot code (opaque, preserved byte-for-byte),
//! four 16-byte entries at 0x1BE, signature 0x55AA at 0x1FE. This module never
//! interprets the boot code; conversion carries it into the protective MBR's
//! code area untouched.

use crate::WinError;

pub const SECTOR_BYTES: u64 = 512;
pub const MBR_ENTRY_OFF: usize = 0x1BE;
pub const MBR_ENTRY_LEN: usize = 16;
pub const MBR_SIG_OFF: usize = 0x1FE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MbrEntry {
    pub boot: u8,
    pub part_type: u8,
    pub start_lba: u32,
    pub sectors: u32,
}

impl MbrEntry {
    pub fn empty() -> MbrEntry {
        MbrEntry {
            boot: 0,
            part_type: 0,
            start_lba: 0,
            sectors: 0,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.part_type == 0 && self.sectors == 0
    }

    fn parse(raw: &[u8]) -> MbrEntry {
        MbrEntry {
            boot: raw[0],
            part_type: raw[4],
            start_lba: u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
            sectors: u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]),
        }
    }

    fn serialize(&self, out: &mut [u8]) {
        out[0] = self.boot;
        // CHS fields (bytes 1-3, 5-7) are obsolete on LBA disks; zero them.
        out[1] = 0;
        out[2] = 0;
        out[3] = 0;
        out[4] = self.part_type;
        out[5] = 0;
        out[6] = 0;
        out[7] = 0;
        out[8..12].copy_from_slice(&self.start_lba.to_le_bytes());
        out[12..16].copy_from_slice(&self.sectors.to_le_bytes());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MbrTable {
    pub boot_code: [u8; 446],
    pub entries: [MbrEntry; 4],
}

pub fn parse_sector(sector: &[u8]) -> Result<MbrTable, WinError> {
    if sector.len() < SECTOR_BYTES as usize {
        return Err(WinError::HostileInput(
            "sector 0 is smaller than 512 bytes".to_string(),
        ));
    }
    if sector[MBR_SIG_OFF] != 0x55 || sector[MBR_SIG_OFF + 1] != 0xAA {
        return Err(WinError::HostileInput(
            "sector 0 has no MBR signature (0x55AA)".to_string(),
        ));
    }
    let mut boot_code = [0u8; 446];
    boot_code.copy_from_slice(&sector[..446]);
    let entries = [
        MbrEntry::parse(&sector[MBR_ENTRY_OFF..MBR_ENTRY_OFF + 16]),
        MbrEntry::parse(&sector[MBR_ENTRY_OFF + 16..MBR_ENTRY_OFF + 32]),
        MbrEntry::parse(&sector[MBR_ENTRY_OFF + 32..MBR_ENTRY_OFF + 48]),
        MbrEntry::parse(&sector[MBR_ENTRY_OFF + 48..MBR_ENTRY_OFF + 64]),
    ];
    Ok(MbrTable { boot_code, entries })
}

pub fn serialize_sector(table: &MbrTable) -> [u8; 512] {
    let mut out = [0u8; 512];
    out[..446].copy_from_slice(&table.boot_code);
    for (i, e) in table.entries.iter().enumerate() {
        e.serialize(&mut out[MBR_ENTRY_OFF + i * MBR_ENTRY_LEN..]);
    }
    out[MBR_SIG_OFF] = 0x55;
    out[MBR_SIG_OFF + 1] = 0xAA;
    out
}

/// Protective MBR for a GPT disk: one 0xEE entry spanning the disk (clamped to
/// u32::MAX sectors), boot code preserved from the source disk.
pub fn protective_mbr(boot_code: &[u8; 446], total_sectors: u64) -> [u8; 512] {
    let span = total_sectors.saturating_sub(1).min(u64::from(u32::MAX)) as u32;
    let table = MbrTable {
        boot_code: *boot_code,
        entries: [
            MbrEntry {
                boot: 0,
                part_type: 0xEE,
                start_lba: 1,
                sectors: span.max(1),
            },
            MbrEntry::empty(),
            MbrEntry::empty(),
            MbrEntry::empty(),
        ],
    };
    serialize_sector(&table)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    pub fn fixture_sector() -> [u8; 512] {
        // One NTFS partition (0x07, bootable) + one ESP (0xEF), rest empty.
        let table = MbrTable {
            boot_code: [0x41; 446],
            entries: [
                MbrEntry {
                    boot: 0x80,
                    part_type: 0x07,
                    start_lba: 2048,
                    sectors: 100_000,
                },
                MbrEntry {
                    boot: 0,
                    part_type: 0xEF,
                    start_lba: 102_048,
                    sectors: 204_800,
                },
                MbrEntry::empty(),
                MbrEntry::empty(),
            ],
        };
        serialize_sector(&table)
    }

    #[test]
    fn round_trip() {
        let raw = fixture_sector();
        let t = parse_sector(&raw).unwrap();
        assert_eq!(t.entries[0].part_type, 0x07);
        assert_eq!(t.entries[0].boot, 0x80);
        assert_eq!(t.entries[1].start_lba, 102_048);
        assert!(t.entries[2].is_empty());
        assert_eq!(serialize_sector(&t), raw);
    }

    #[test]
    fn bad_signature_refused() {
        let mut raw = fixture_sector();
        raw[510] = 0;
        assert!(parse_sector(&raw).is_err());
    }

    #[test]
    fn short_sector_refused() {
        assert!(parse_sector(&[0u8; 100]).is_err());
    }

    #[test]
    fn protective_span_clamps() {
        let out = protective_mbr(&[0u8; 446], u64::from(u32::MAX) + 10_000);
        let t = parse_sector(&out).unwrap();
        assert_eq!(t.entries[0].part_type, 0xEE);
        // Span is total-1 clamped to u32::MAX (start LBA 1 through the last
        // representable sector); the code, not the test, was right.
        assert_eq!(t.entries[0].sectors, u32::MAX);
    }
}
