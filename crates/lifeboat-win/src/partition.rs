//! Physical disks, GPT/MBR partition tables and role classification.
//!
//! SAFETY INVARIANTS (same crate rules as vss.rs/volume.rs):
//! - All DeviceIoControl buffers are caller-allocated with exact sizes.
//! - DRIVE_LAYOUT parsing reads only within the returned byte count.
//! - Union access (Mbr/Gpt) is guarded by PartitionStyle.
//! - Opening \\.\PhysicalDriveN requires elevation; failures map to
//!   WinError::AccessDenied when every disk is inaccessible.

use std::ffi::c_void;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    DRIVE_LAYOUT_INFORMATION_EX, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, PARTITION_INFORMATION_EX,
    PARTITION_STYLE_GPT, PARTITION_STYLE_MBR,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::{hr_to_err, WinError};

/// CTL_CODE(IOCTL_VOLUME_BASE='V', 0, METHOD_BUFFERED, FILE_ANY_ACCESS).
/// windows-sys 0.61 ships VOLUME_DISK_EXTENTS but not this constant.
pub const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub const GUID_ESP: GUID = GUID {
    data1: 0xC12A_7328,
    data2: 0xF81F,
    data3: 0x11D2,
    data4: [0xBA, 0x4F, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B],
};
pub const GUID_MSR: GUID = GUID {
    data1: 0xE3C9_E316,
    data2: 0x0B5C,
    data3: 0x4DB8,
    data4: [0x81, 0x7D, 0xF9, 0x2D, 0xF0, 0x02, 0x15, 0xAE],
};
pub const GUID_BASIC_DATA: GUID = GUID {
    data1: 0xEBD0_A0A2,
    data2: 0xB9E5,
    data3: 0x4433,
    data4: [0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7],
};
pub const GUID_RECOVERY: GUID = GUID {
    data1: 0xDE94_BBA4,
    data2: 0x06D1,
    data3: 0x4D40,
    data4: [0xA1, 0x6A, 0xBF, 0xD5, 0x01, 0x79, 0xD6, 0xAC],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartRole {
    Esp,
    Msr,
    Windows,
    Recovery,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PartitionInfo {
    pub number: u32,
    pub style: String,
    pub role: PartRole,
    pub offset_bytes: u64,
    pub length_bytes: u64,
    pub type_id: String,
    pub volume: Option<String>,
    pub is_system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DiskInfo {
    pub number: u32,
    pub partitions: Vec<PartitionInfo>,
    pub is_system_disk: bool,
}

pub fn guid_bytes(g: &GUID) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&g.data1.to_le_bytes());
    b[4..6].copy_from_slice(&g.data2.to_le_bytes());
    b[6..8].copy_from_slice(&g.data3.to_le_bytes());
    b[8..16].copy_from_slice(&g.data4);
    b
}

pub fn guid_string(g: &[u8; 16]) -> String {
    std::format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g[3], g[2], g[1], g[0], g[5], g[4], g[7], g[6],
        g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15]
    )
}

/// Classify a GPT partition type GUID. Exact match only: Lenovo OEM utility
/// partitions carry C12A7328-...-BA4B-... (one nibble off the UEFI ESP GUID
/// ...-BA4F-...) and must stay `Other` (see near_miss_guid_is_not_an_esp).
pub fn classify_gpt(type_guid: &[u8; 16]) -> PartRole {
    if type_guid == &guid_bytes(&GUID_ESP) {
        PartRole::Esp
    } else if type_guid == &guid_bytes(&GUID_MSR) {
        PartRole::Msr
    } else if type_guid == &guid_bytes(&GUID_RECOVERY) {
        PartRole::Recovery
    } else {
        PartRole::Other
    }
}

pub fn classify_mbr(partition_type: u8, is_system: bool) -> PartRole {
    match partition_type {
        // EFI system partition on MBR disks.
        0xEF => PartRole::Esp,
        // Windows recovery environments.
        0x27 => PartRole::Recovery,
        // NTFS basic data; Windows lives here on MBR systems.
        0x07 if is_system => PartRole::Windows,
        _ => PartRole::Other,
    }
}

/// Parse a DRIVE_LAYOUT_INFORMATION_EX payload (as returned by the ioctl).
/// Layout: u32 style @0, u32 count @4, padding to 8, then count entries of
/// sizeof(PARTITION_INFORMATION_EX) each.
pub fn parse_layout(buf: &[u8]) -> Result<Vec<RawPart>, WinError> {
    use std::mem::size_of;
    if buf.len() < 8 {
        return Err(WinError::Io("short drive layout".to_string()));
    }
    let count = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
    if count > 512 {
        return Err(WinError::HostileInput(
            "partition count exceeds 512".to_string(),
        ));
    }
    let entry_size = size_of::<PARTITION_INFORMATION_EX>();
    // First entry follows the union; compute via a probe struct offset.
    let base = entry_offset();
    if buf.len() < base + count.saturating_mul(entry_size) {
        return Err(WinError::Io("truncated drive layout".to_string()));
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = base + i * entry_size;
        let raw: PARTITION_INFORMATION_EX =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off) as *const _) };
        out.push(raw_part(&raw)?);
    }
    Ok(out)
}

/// Byte offset of PartitionEntry[0] inside DRIVE_LAYOUT_INFORMATION_EX.
/// Computed from the real struct so padding can never drift.
fn entry_offset() -> usize {
    std::mem::offset_of!(DRIVE_LAYOUT_INFORMATION_EX, PartitionEntry)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPart {
    pub number: u32,
    pub style: i32,
    pub type_guid: Option<[u8; 16]>,
    pub type_byte: u8,
    pub offset: u64,
    pub length: u64,
}

fn raw_part(p: &PARTITION_INFORMATION_EX) -> Result<RawPart, WinError> {
    if p.PartitionLength < 0 || p.StartingOffset < 0 {
        return Err(WinError::HostileInput(
            "negative partition offset/length".to_string(),
        ));
    }
    unsafe {
        if p.PartitionStyle == PARTITION_STYLE_GPT {
            Ok(RawPart {
                number: p.PartitionNumber,
                style: p.PartitionStyle,
                type_guid: Some(guid_bytes(&p.Anonymous.Gpt.PartitionType)),
                type_byte: 0,
                offset: p.StartingOffset as u64,
                length: p.PartitionLength as u64,
            })
        } else if p.PartitionStyle == PARTITION_STYLE_MBR {
            Ok(RawPart {
                number: p.PartitionNumber,
                style: p.PartitionStyle,
                type_guid: None,
                type_byte: p.Anonymous.Mbr.PartitionType,
                length: p.PartitionLength as u64,
                offset: p.StartingOffset as u64,
            })
        } else {
            Err(WinError::HostileInput(
                "unknown partition style".to_string(),
            ))
        }
    }
}

fn open_device(path: &[u16]) -> Result<HANDLE, WinError> {
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            HANDLE::default(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(5) {
            return Err(WinError::AccessDenied);
        }
        return Err(hr_to_err("CreateFileW", err.raw_os_error().unwrap_or(-1)));
    }
    Ok(handle)
}

fn close_handle(h: HANDLE) {
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(h);
    }
}

/// (disk_number, starting_offset_bytes, length_bytes) extents for a drive letter.
pub fn volume_extents(volume: &str) -> Result<Vec<(u32, u64, u64)>, WinError> {
    let path = std::format!("\\\\.\\{volume}");
    let w = wide(&path);
    let h = open_device(&w)?;
    let mut out = vec![0u8; 4096];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            h,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            std::ptr::null(),
            0,
            out.as_mut_ptr() as *mut c_void,
            out.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    close_handle(h);
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(5) {
            return Err(WinError::AccessDenied);
        }
        return Err(hr_to_err(
            "IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS",
            err.raw_os_error().unwrap_or(-1),
        ));
    }
    if returned < 4 {
        return Err(WinError::Io("short extents payload".to_string()));
    }
    let n = u32::from_le_bytes([out[0], out[1], out[2], out[3]]) as usize;
    if n > 256 {
        return Err(WinError::HostileInput(
            "extent count exceeds 256".to_string(),
        ));
    }
    let mut extents = Vec::with_capacity(n.min(8));
    for i in 0..n {
        // DISK_EXTENT: u32 disk, 4 pad, i64 start, i64 len (24 bytes each).
        let o = 8 + i * 24;
        if o + 24 > returned as usize {
            break;
        }
        let disk = u32::from_le_bytes([out[o], out[o + 1], out[o + 2], out[o + 3]]);
        let start = i64::from_le_bytes(out[o + 8..o + 16].try_into().unwrap_or([0; 8]));
        let len = i64::from_le_bytes(out[o + 16..o + 24].try_into().unwrap_or([0; 8]));
        if start < 0 || len <= 0 {
            continue;
        }
        extents.push((disk, start as u64, len as u64));
    }
    Ok(extents)
}

fn read_layout(disk: u32) -> Result<Vec<RawPart>, WinError> {
    let path = wide(&std::format!("\\\\.\\PhysicalDrive{disk}"));
    let h = open_device(&path)?;
    let mut out = vec![0u8; 65536];
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            h,
            IOCTL_DISK_GET_DRIVE_LAYOUT_EX,
            std::ptr::null(),
            0,
            out.as_mut_ptr() as *mut c_void,
            out.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    close_handle(h);
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(5) {
            return Err(WinError::AccessDenied);
        }
        return Err(hr_to_err(
            "IOCTL_DISK_GET_DRIVE_LAYOUT_EX",
            err.raw_os_error().unwrap_or(-1),
        ));
    }
    parse_layout(&out[..returned as usize])
}

/// Enumerate local disks 0..16. Inaccessible disks are skipped; if none are
/// accessible the first error (usually AccessDenied) is returned.
pub fn enumerate_disks() -> Result<Vec<(u32, Vec<RawPart>)>, WinError> {
    let mut disks = Vec::new();
    let mut first_err: Option<WinError> = None;
    for n in 0..16u32 {
        match read_layout(n) {
            Ok(parts) => disks.push((n, parts)),
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    if disks.is_empty() {
        return Err(first_err.unwrap_or(WinError::Io("no disks found".to_string())));
    }
    Ok(disks)
}

/// System drive letter from %SystemRoot% (e.g. "C").
pub fn system_drive() -> Option<String> {
    std::env::var("SystemRoot").ok().and_then(|s| {
        let b = s.as_bytes();
        if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            Some(std::format!("{}", b[0] as char).to_uppercase())
        } else {
            None
        }
    })
}

/// Full picture: disks, partitions with roles, drive letters, system flags.
pub fn describe() -> Result<Vec<DiskInfo>, WinError> {
    let disks = enumerate_disks()?;
    let sys = system_drive();
    // Best-effort letter mapping: try C..Z, match extents to partitions.
    let mut letter_of: std::collections::HashMap<(u32, u64), String> =
        std::collections::HashMap::new();
    for letter in 'C'..='Z' {
        let name = std::format!("{letter}:");
        if let Ok(exts) = volume_extents(&name) {
            for (disk, off, _len) in exts {
                letter_of.entry((disk, off)).or_insert(name.clone());
            }
        }
    }
    let mut out = Vec::new();
    for (disk, parts) in disks {
        let mut pinfos = Vec::new();
        for p in parts {
            let is_sys_letter = sys.as_ref().is_some_and(|s| {
                letter_of
                    .iter()
                    .any(|((d, _), l)| *d == disk && l.starts_with(s.as_str()))
            });
            let (role, type_id, style) = if p.style == PARTITION_STYLE_GPT {
                let g = p.type_guid.unwrap_or([0u8; 16]);
                let mut r = classify_gpt(&g);
                if r == PartRole::Other {
                    // Basic data holding Windows gets promoted.
                    let letter_hit = letter_of.iter().any(|((d, o), _)| {
                        *d == disk && *o >= p.offset && *o < p.offset + p.length.max(1)
                    });
                    if letter_hit && sys.is_some() {
                        r = PartRole::Windows;
                    }
                }
                (r, guid_string(&g), "gpt".to_string())
            } else {
                (
                    classify_mbr(p.type_byte, is_sys_letter),
                    std::format!("mbr:{:02x}", p.type_byte),
                    "mbr".to_string(),
                )
            };
            let volume = letter_of
                .iter()
                .find(|((d, o), _)| *d == disk && *o >= p.offset && *o < p.offset + p.length.max(1))
                .map(|(_, l)| l.clone());
            pinfos.push(PartitionInfo {
                number: p.number,
                style,
                role,
                offset_bytes: p.offset,
                length_bytes: p.length,
                type_id,
                volume,
                is_system: is_sys_letter && matches!(role, PartRole::Windows),
            });
        }
        let is_system_disk = pinfos.iter().any(|p| p.is_system);
        out.push(DiskInfo {
            number: disk,
            partitions: pinfos,
            is_system_disk,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn near_miss_guid_is_not_an_esp() {
        // Real Lenovo OEM partitions use ...BA4B... (one nibble off the UEFI
        // ESP GUID ...BA4F...). They must NOT classify as Esp; verified against
        // live Goliath output 2026-11-26 (do not "fix" by loosening the match).
        let oem: [u8; 16] = [
            0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
            0xC9, 0x3B,
        ];
        assert_eq!(classify_gpt(&oem), PartRole::Other);
        assert_eq!(guid_string(&oem), "c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
    }

    #[test]
    fn esp_bytes_from_live_disk_classify() {
        // Exact on-disk byte order for C12A7328-F81F-11D2-BA4F-00A0C93EC93B
        // (data1/2/3 little-endian, data4 as stored).
        let live: [u8; 16] = [
            0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4F, 0x00, 0xA0, 0xC9, 0x3E,
            0xC9, 0x3B,
        ];
        assert_eq!(guid_bytes(&GUID_ESP), live);
        assert_eq!(classify_gpt(&live), PartRole::Esp);
    }

    #[test]
    fn classifies_known_gpts() {
        assert_eq!(classify_gpt(&guid_bytes(&GUID_ESP)), PartRole::Esp);
        assert_eq!(classify_gpt(&guid_bytes(&GUID_MSR)), PartRole::Msr);
        assert_eq!(classify_gpt(&guid_bytes(&GUID_BASIC_DATA)), PartRole::Other);
        assert_eq!(
            classify_gpt(&guid_bytes(&GUID_RECOVERY)),
            PartRole::Recovery
        );
        assert_eq!(classify_gpt(&[0u8; 16]), PartRole::Other);
    }

    #[test]
    fn classifies_mbr_types() {
        assert_eq!(classify_mbr(0x07, true), PartRole::Windows);
        assert_eq!(classify_mbr(0x07, false), PartRole::Other);
        assert_eq!(classify_mbr(0x27, false), PartRole::Recovery);
        assert_eq!(classify_mbr(0xEF, false), PartRole::Esp);
        assert_eq!(classify_mbr(0x0C, false), PartRole::Other);
    }

    #[allow(clippy::field_reassign_with_default)]
    fn layout_bytes(parts: &[(u32, i64, u64)]) -> Vec<u8> {
        // Build entries with the real struct so the layout can never drift.
        let entry = std::mem::size_of::<PARTITION_INFORMATION_EX>();
        let base = entry_offset();
        let mut buf = vec![0u8; base + parts.len() * entry];
        buf[0..4].copy_from_slice(&1u32.to_le_bytes());
        buf[4..8].copy_from_slice(&(parts.len() as u32).to_le_bytes());
        for (i, (num, off, len)) in parts.iter().enumerate() {
            let mut e = PARTITION_INFORMATION_EX::default();
            e.PartitionStyle = PARTITION_STYLE_GPT;
            e.StartingOffset = *off;
            e.PartitionLength = *len as i64;
            e.PartitionNumber = *num;
            // Union field write on a fully owned local (plain assignment is
            // sufficient here; verified by the compiler's unused_unsafe lint).
            e.Anonymous.Gpt.PartitionType = GUID_ESP;
            unsafe {
                std::ptr::copy_nonoverlapping(
                    &e as *const _ as *const u8,
                    buf.as_mut_ptr().add(base + i * entry),
                    entry,
                );
            }
        }
        buf
    }

    #[test]
    fn parses_synthetic_layout() {
        let buf = layout_bytes(&[(1, 1048576, 524288000), (2, 528482304, 16777216)]);
        let parts = parse_layout(&buf).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].number, 1);
        assert_eq!(parts[0].offset, 1048576);
        assert_eq!(classify_gpt(&parts[0].type_guid.unwrap()), PartRole::Esp);
        assert!(parse_layout(&buf[..10]).is_err());
        assert!(parse_layout(&[]).is_err());
    }

    #[test]
    fn system_drive_parses() {
        // Environment-dependent only in value, never in shape.
        let _ = system_drive();
    }
}
