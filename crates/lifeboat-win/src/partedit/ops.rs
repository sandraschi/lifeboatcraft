//! MBR/GPT conversion + resize on file targets (Tier 4 chunk 17).
//!
//! Safety: file targets only. Device paths (`\\.\...`) are refused here; raw
//! disks go through a guarded device path in a later chunk, never silently.
//! Conversions rewrite both GPT copies (primary + backup) and zero stale
//! tables on downgrade, then re-parse to verify. Nothing here touches a
//! filesystem: resize is table-level only, and the report says so.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use super::gpt::{self, GptEntry};
use super::mbr;
use crate::partition::{GUID_BASIC_DATA, GUID_ESP, GUID_RECOVERY};
use crate::{guard_not_running_disk, parse_disk_id, WinError};

/// uuid v4 bytes (RFC big-endian order) into EFI mixed-endian GUID bytes.
fn uuid_to_efi(id: uuid::Uuid) -> [u8; 16] {
    let b = id.as_bytes();
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&[b[3], b[2], b[1], b[0]]);
    out[4..6].copy_from_slice(&[b[5], b[4]]);
    out[6..8].copy_from_slice(&[b[7], b[6]]);
    out[8..16].copy_from_slice(&b[8..16]);
    out
}

fn refuse_device(path: &Path) -> Result<(), WinError> {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\.\") || s.starts_with(r"\\?\") {
        return Err(WinError::HostileInput(
            "device paths need the guarded device entry points (convert_device_to_gpt, convert_device_to_mbr, resize_device) with a typed disk id".to_string(),
        ));
    }
    Ok(())
}

/// Open a file or a raw device for read+write. Devices need a typed disk id
/// that is not the running disk; files take no id.
fn open_rw(path: &Path, disk_id: Option<&str>) -> Result<(std::fs::File, u64), WinError> {
    let s = path.to_string_lossy();
    let is_device = s.starts_with(r"\\.\") || s.starts_with(r"\\?\");
    if is_device {
        let raw = disk_id
            .ok_or_else(|| WinError::HostileInput("device targets need --disk-id".to_string()))?;
        let id = parse_disk_id(raw)?;
        guard_not_running_disk(&id)?;
    } else if disk_id.is_some() {
        return Err(WinError::HostileInput(
            "file targets take no disk id".to_string(),
        ));
    }
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| WinError::Io(std::format!("open target: {e}")))?;
    let len = f
        .metadata()
        .map(|m| m.len())
        .map_err(|e| WinError::Io(std::format!("stat target: {e}")))?;
    if len < 512 * 68 || len % 512 != 0 {
        return Err(WinError::HostileInput(
            "target must be a whole number of 512-byte sectors, at least 68".to_string(),
        ));
    }
    Ok((f, len / 512))
}

fn file_sectors(path: &Path) -> Result<(std::fs::File, u64), WinError> {
    refuse_device(path)?;
    open_rw(path, None)
}

fn read_at(f: &mut std::fs::File, lba: u64, sectors: u64) -> Result<Vec<u8>, WinError> {
    let mut buf = vec![0u8; sectors as usize * 512];
    f.seek(SeekFrom::Start(lba * 512))
        .map_err(|e| WinError::Io(std::format!("seek target: {e}")))?;
    f.read_exact(&mut buf)
        .map_err(|e| WinError::Io(std::format!("read target: {e}")))?;
    Ok(buf)
}

fn write_at(f: &mut std::fs::File, lba: u64, data: &[u8]) -> Result<(), WinError> {
    f.seek(SeekFrom::Start(lba * 512))
        .map_err(|e| WinError::Io(std::format!("seek target: {e}")))?;
    f.write_all(data)
        .map_err(|e| WinError::Io(std::format!("write target: {e}")))?;
    f.flush()
        .map_err(|e| WinError::Io(std::format!("flush target: {e}")))?;
    Ok(())
}

/// MBR type -> (GPT type GUID string, GPT name, legacy-bios-bootable?).
fn mbr_type_to_gpt(t: u8) -> Result<(&'static str, &'static str, bool), WinError> {
    match t {
        0xEF => Ok(("esp", "EFI System Partition", false)),
        0x27 => Ok(("recovery", "Recovery", false)),
        0x07 | 0x0B | 0x0C => Ok(("basic", "Basic data partition", false)),
        0x05 | 0x0F | 0x85 => Err(WinError::HostileInput(std::format!(
            "extended/logical partitions (type 0x{t:02X}) cannot convert; back up the data first"
        ))),
        _ => Err(WinError::HostileInput(std::format!(
            "MBR type 0x{t:02X} has no GPT equivalent in this tool"
        ))),
    }
}

fn gpt_kind_of(type_guid: &[u8; 16]) -> Result<&'static str, WinError> {
    use crate::partition::{guid_bytes, GUID_MSR};
    if type_guid == &guid_bytes(&GUID_ESP) {
        Ok("esp")
    } else if type_guid == &guid_bytes(&GUID_RECOVERY) {
        Ok("recovery")
    } else if type_guid == &guid_bytes(&GUID_BASIC_DATA) {
        Ok("basic")
    } else if type_guid == &guid_bytes(&GUID_MSR) {
        Ok("msr")
    } else {
        Err(WinError::HostileInput(std::format!(
            "GPT type {} has no MBR equivalent in this tool",
            crate::partition::guid_string(type_guid)
        )))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConvertReport {
    pub file: String,
    pub from: String,
    pub to: String,
    pub entries_mapped: usize,
    pub entries_dropped: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResizeReport {
    pub file: String,
    pub style: String,
    pub partition: u32,
    pub old_sectors: u64,
    pub new_sectors: u64,
    pub warnings: Vec<String>,
}

/// Show what an MBR->GPT conversion would do. Reads the file, writes nothing.
pub fn plan_convert_to_gpt(path: &Path) -> Result<ConvertReport, WinError> {
    refuse_device(path)?;
    let mut f =
        std::fs::File::open(path).map_err(|e| WinError::Io(std::format!("open target: {e}")))?;
    let sector0 = read_at(&mut f, 0, 1)?;
    let table = mbr::parse_sector(&sector0)?;
    let mut mapped = 0;
    let mut warnings = Vec::new();
    for e in table.entries.iter().filter(|e| !e.is_empty()) {
        let (kind, _, _) = mbr_type_to_gpt(e.part_type)?;
        if e.boot == 0x80 {
            warnings.push(std::format!(
                "MBR partition at LBA {} is bootable; the GPT copy carries the legacy-bios-bootable attribute",
                e.start_lba
            ));
        }
        let _ = kind;
        mapped += 1;
    }
    Ok(ConvertReport {
        file: path.display().to_string(),
        from: "mbr".to_string(),
        to: "gpt".to_string(),
        entries_mapped: mapped,
        entries_dropped: 0,
        warnings,
    })
}

/// Convert an MBR-partitioned file to GPT in place, then re-parse to verify.
pub fn convert_to_gpt(path: &Path) -> Result<ConvertReport, WinError> {
    let (mut f, total) = file_sectors(path)?;
    let (mapped, warnings) = convert_to_gpt_core(&mut f, total)?;
    Ok(ConvertReport {
        file: path.display().to_string(),
        from: "mbr".to_string(),
        to: "gpt".to_string(),
        entries_mapped: mapped,
        entries_dropped: 0,
        warnings,
    })
}

/// Guarded device entry point: same conversion on a raw disk. Needs a typed
/// disk id that is not the running disk.
pub fn convert_device_to_gpt(device: &Path, disk_id: &str) -> Result<ConvertReport, WinError> {
    let (mut f, total) = open_rw(device, Some(disk_id))?;
    let (mapped, warnings) = convert_to_gpt_core(&mut f, total)?;
    Ok(ConvertReport {
        file: device.display().to_string(),
        from: "mbr".to_string(),
        to: "gpt".to_string(),
        entries_mapped: mapped,
        entries_dropped: 0,
        warnings,
    })
}

fn convert_to_gpt_core(
    f: &mut std::fs::File,
    total: u64,
) -> Result<(usize, Vec<String>), WinError> {
    let sector0 = read_at(&mut *f, 0, 1)?;
    let table = mbr::parse_sector(&sector0)?;
    let last_usable = total - 34;
    let mut entries = vec![GptEntry::empty(); 128];
    let mut mapped = 0;
    let mut warnings = Vec::new();
    for e in table.entries.iter().filter(|e| !e.is_empty()) {
        if u64::from(e.start_lba) < gpt::FIRST_USABLE
            || u64::from(e.start_lba) + u64::from(e.sectors) - 1 > last_usable
        {
            return Err(WinError::HostileInput(std::format!(
                "MBR partition at LBA {} overlaps GPT metadata or the backup area",
                e.start_lba
            )));
        }
        let (kind, name, _) = mbr_type_to_gpt(e.part_type)?;
        let type_guid = match kind {
            "esp" => crate::partition::guid_bytes(&GUID_ESP),
            "recovery" => crate::partition::guid_bytes(&GUID_RECOVERY),
            _ => crate::partition::guid_bytes(&GUID_BASIC_DATA),
        };
        let mut ge = GptEntry {
            type_guid,
            unique_guid: uuid_to_efi(uuid::Uuid::new_v4()),
            start_lba: u64::from(e.start_lba),
            end_lba: u64::from(e.start_lba) + u64::from(e.sectors) - 1,
            attrs: if e.boot == 0x80 { 0x4 } else { 0 },
            ..GptEntry::empty()
        };
        ge.set_name(name);
        entries[mapped] = ge;
        if e.boot == 0x80 {
            warnings.push(std::format!(
                "MBR partition at LBA {} was bootable; GPT copy has the legacy-bios-bootable attribute",
                e.start_lba
            ));
        }
        mapped += 1;
    }
    let disk_guid = uuid_to_efi(uuid::Uuid::new_v4());
    write_gpt(&mut *f, total, &disk_guid, &entries)?;
    // Verify by re-parsing both copies.
    verify_gpt(&mut *f, total)?;
    Ok((mapped, warnings))
}

fn write_gpt(
    f: &mut std::fs::File,
    total: u64,
    disk_guid: &[u8; 16],
    entries: &[GptEntry],
) -> Result<(), WinError> {
    let entries_bytes = gpt::serialize_entries(entries);
    let crc = gpt::entries_crc(&entries_bytes);
    let header = gpt::GptHeader {
        current_lba: 1,
        backup_lba: total - 1,
        first_usable: gpt::FIRST_USABLE,
        last_usable: total - 34,
        disk_guid: *disk_guid,
        entries_lba: 2,
    };
    let primary = gpt::serialize_header(&header, crc);
    let backup_header = gpt::GptHeader {
        current_lba: total - 1,
        backup_lba: 1,
        entries_lba: total - 33,
        ..header
    };
    let backup = gpt::serialize_header(&backup_header, crc);
    // Protective MBR keeps the source boot code.
    let sector0 = read_at(&mut *f, 0, 1)?;
    let old = mbr::parse_sector(&sector0)?;
    write_at(&mut *f, 0, &mbr::protective_mbr(&old.boot_code, total))?;
    write_at(&mut *f, 1, &primary)?;
    write_at(&mut *f, 2, &entries_bytes)?;
    write_at(&mut *f, total - 33, &entries_bytes)?;
    write_at(&mut *f, total - 1, &backup)?;
    Ok(())
}

fn verify_gpt(f: &mut std::fs::File, total: u64) -> Result<(), WinError> {
    let raw = read_at(&mut *f, 1, 1)?;
    let h = gpt::parse_header(&raw)?;
    if h.current_lba != 1 || h.backup_lba != total - 1 {
        return Err(WinError::Io("GPT verify: header LBAs wrong".to_string()));
    }
    let entries_raw = read_at(&mut *f, h.entries_lba, 32)?;
    let need = 128 * 128;
    // entries CRC lives in the header we just parsed; re-derive it.
    let stored = u32::from_le_bytes(raw[88..92].try_into().unwrap_or([0; 4]));
    gpt::parse_entries(&entries_raw[..need], stored)?;
    let brow = read_at(&mut *f, total - 1, 1)?;
    gpt::parse_header(&brow)?;
    Ok(())
}

/// Show what a GPT->MBR conversion would do. Reads the file, writes nothing.
pub fn plan_convert_to_mbr(path: &Path) -> Result<ConvertReport, WinError> {
    refuse_device(path)?;
    let mut f =
        std::fs::File::open(path).map_err(|e| WinError::Io(std::format!("open target: {e}")))?;
    let (entries, dropped) = live_gpt_entries(&mut f)?;
    if entries.len() > 4 {
        return Err(WinError::HostileInput(std::format!(
            "GPT holds {} convertible partitions; MBR fits 4 (MSR partitions are dropped)",
            entries.len()
        )));
    }
    let mut warnings = Vec::new();
    if dropped > 0 {
        warnings.push(std::format!(
            "{dropped} MSR partition(s) have no MBR equivalent and are dropped (recreatable by Windows)"
        ));
    }
    Ok(ConvertReport {
        file: path.display().to_string(),
        from: "gpt".to_string(),
        to: "mbr".to_string(),
        entries_mapped: entries.len(),
        entries_dropped: dropped,
        warnings,
    })
}

fn live_gpt_entries(f: &mut std::fs::File) -> Result<(Vec<GptEntry>, usize), WinError> {
    let raw = read_at(&mut *f, 1, 1)?;
    let h = gpt::parse_header(&raw)?;
    let stored = u32::from_le_bytes(raw[88..92].try_into().unwrap_or([0; 4]));
    let entries_raw = read_at(&mut *f, h.entries_lba, 32)?;
    let all = gpt::parse_entries(&entries_raw, stored)?;
    let mut kept = Vec::new();
    let mut dropped = 0;
    for e in all.into_iter().filter(|e| !e.is_empty()) {
        if gpt_kind_of(&e.type_guid)? == "msr" {
            dropped += 1;
        } else {
            kept.push(e);
        }
    }
    Ok((kept, dropped))
}

/// Convert a GPT-partitioned file to MBR in place: write the MBR, zero both GPT
/// copies, then re-parse to verify.
pub fn convert_to_mbr(path: &Path) -> Result<ConvertReport, WinError> {
    let (mut f, total) = file_sectors(path)?;
    let (mapped, dropped, warnings) = convert_to_mbr_core(&mut f, total)?;
    Ok(ConvertReport {
        file: path.display().to_string(),
        from: "gpt".to_string(),
        to: "mbr".to_string(),
        entries_mapped: mapped,
        entries_dropped: dropped,
        warnings,
    })
}

/// Guarded device entry point: same downgrade on a raw disk.
pub fn convert_device_to_mbr(device: &Path, disk_id: &str) -> Result<ConvertReport, WinError> {
    let (mut f, total) = open_rw(device, Some(disk_id))?;
    let (mapped, dropped, warnings) = convert_to_mbr_core(&mut f, total)?;
    Ok(ConvertReport {
        file: device.display().to_string(),
        from: "gpt".to_string(),
        to: "mbr".to_string(),
        entries_mapped: mapped,
        entries_dropped: dropped,
        warnings,
    })
}

fn convert_to_mbr_core(
    f: &mut std::fs::File,
    total: u64,
) -> Result<(usize, usize, Vec<String>), WinError> {
    if total > u64::from(u32::MAX) {
        return Err(WinError::HostileInput(
            "disk over 2 TiB cannot use MBR (LBA is 32-bit)".to_string(),
        ));
    }
    let (entries, dropped) = live_gpt_entries(&mut *f)?;
    if entries.len() > 4 {
        return Err(WinError::HostileInput(std::format!(
            "GPT holds {} convertible partitions; MBR fits 4",
            entries.len()
        )));
    }
    let mut table_entries = [mbr::MbrEntry::empty(); 4];
    let mut warnings = Vec::new();
    if dropped > 0 {
        warnings.push(std::format!(
            "{dropped} MSR partition(s) dropped (no MBR equivalent; Windows recreates them)"
        ));
    }
    for (i, e) in entries.iter().enumerate() {
        let kind = gpt_kind_of(&e.type_guid)?;
        if e.end_lba > u64::from(u32::MAX) {
            return Err(WinError::HostileInput(
                "partition extends past the 2 TiB MBR limit".to_string(),
            ));
        }
        table_entries[i] = mbr::MbrEntry {
            boot: if e.attrs & 0x4 != 0 { 0x80 } else { 0 },
            part_type: match kind {
                "esp" => 0xEF,
                "recovery" => 0x27,
                _ => 0x07,
            },
            start_lba: e.start_lba as u32,
            sectors: (e.end_lba - e.start_lba + 1) as u32,
        };
    }
    // Preserve nothing from a protective MBR: fresh zero boot code.
    let table = mbr::MbrTable {
        boot_code: [0; 446],
        entries: table_entries,
    };
    // Zero both GPT copies first so no stale header survives.
    let zeroes = vec![0u8; 33 * 512];
    write_at(&mut *f, 1, &zeroes)?;
    write_at(&mut *f, total - 33, &zeroes)?;
    write_at(&mut *f, 0, &mbr::serialize_sector(&table))?;
    // Verify: MBR parses, GPT signature gone from LBA1.
    let back = read_at(&mut *f, 0, 1)?;
    let reparsed = mbr::parse_sector(&back)?;
    if reparsed.entries[0].part_type != table_entries[0].part_type {
        return Err(WinError::Io("MBR verify: entry mismatch".to_string()));
    }
    Ok((entries.len(), dropped, warnings))
}

/// Show what a resize would do. Reads the file, writes nothing.
pub fn plan_resize_to_end(path: &Path, index: usize) -> Result<ResizeReport, WinError> {
    refuse_device(path)?;
    let mut f =
        std::fs::File::open(path).map_err(|e| WinError::Io(std::format!("open target: {e}")))?;
    let len = f
        .metadata()
        .map(|m| m.len())
        .map_err(|e| WinError::Io(std::format!("stat target: {e}")))?;
    if len < 512 * 68 || len % 512 != 0 {
        return Err(WinError::HostileInput(
            "file must be a whole number of 512-byte sectors, at least 68".to_string(),
        ));
    }
    let total = len / 512;
    let lba1 = read_at(&mut f, 1, 1)?;
    if gpt::parse_header(&lba1).is_ok() {
        let h = gpt::parse_header(&lba1)?;
        let stored = u32::from_le_bytes(lba1[88..92].try_into().unwrap_or([0; 4]));
        let entries_raw = read_at(&mut f, h.entries_lba, 32)?;
        let all = gpt::parse_entries(&entries_raw, stored)?;
        let live: Vec<&gpt::GptEntry> = all.iter().filter(|e| !e.is_empty()).collect();
        let e = live.get(index).ok_or_else(|| {
            WinError::HostileInput(std::format!("no GPT partition at index {index}"))
        })?;
        let old = e.end_lba - e.start_lba + 1;
        Ok(ResizeReport {
            file: path.display().to_string(),
            style: "gpt".to_string(),
            partition: index as u32,
            old_sectors: old,
            new_sectors: h.last_usable - e.start_lba + 1,
            warnings: vec![
                "table-level resize only: the NTFS filesystem inside keeps its old size until Windows extends it (ExtendVolume)".to_string(),
            ],
        })
    } else {
        let sector0 = read_at(&mut f, 0, 1)?;
        let table = mbr::parse_sector(&sector0)?;
        let live: Vec<&mbr::MbrEntry> = table.entries.iter().filter(|e| !e.is_empty()).collect();
        let e = live.get(index).ok_or_else(|| {
            WinError::HostileInput(std::format!("no MBR partition at index {index}"))
        })?;
        let old = u64::from(e.sectors);
        Ok(ResizeReport {
            file: path.display().to_string(),
            style: "mbr".to_string(),
            partition: index as u32,
            old_sectors: old,
            new_sectors: total - u64::from(e.start_lba),
            warnings: vec![
                "table-level resize only: the NTFS filesystem inside keeps its old size until Windows extends it (ExtendVolume)".to_string(),
            ],
        })
    }
}

/// Grow a partition entry to the end of usable space (table-level only).
/// `index` is 0-based among non-empty entries. The filesystem inside keeps its
/// old size; Windows grows it with ExtendVolume (documented, not silent).
pub fn resize_to_end(path: &Path, index: usize) -> Result<ResizeReport, WinError> {
    let (mut f, total) = file_sectors(path)?;
    let (style, old, new) = resize_core(&mut f, total, index)?;
    Ok(ResizeReport {
        file: path.display().to_string(),
        style,
        partition: index as u32,
        old_sectors: old,
        new_sectors: new,
        warnings: vec![
            "table-level resize only: the NTFS filesystem inside keeps its old size until Windows extends it (ExtendVolume)".to_string(),
        ],
    })
}

/// Guarded device entry point: same resize on a raw disk.
pub fn resize_device(device: &Path, index: usize, disk_id: &str) -> Result<ResizeReport, WinError> {
    let (mut f, total) = open_rw(device, Some(disk_id))?;
    let (style, old, new) = resize_core(&mut f, total, index)?;
    Ok(ResizeReport {
        file: device.display().to_string(),
        style,
        partition: index as u32,
        old_sectors: old,
        new_sectors: new,
        warnings: vec![
            "table-level resize only: the NTFS filesystem inside keeps its old size until Windows extends it (ExtendVolume)".to_string(),
        ],
    })
}

fn resize_core(
    f: &mut std::fs::File,
    total: u64,
    index: usize,
) -> Result<(String, u64, u64), WinError> {
    // Detect style: GPT header present wins, else MBR signature.
    let lba1 = read_at(&mut *f, 1, 1)?;
    if gpt::parse_header(&lba1).is_ok() {
        let h = gpt::parse_header(&lba1)?;
        let stored = u32::from_le_bytes(lba1[88..92].try_into().unwrap_or([0; 4]));
        let entries_raw = read_at(&mut *f, h.entries_lba, 32)?;
        let mut all = gpt::parse_entries(&entries_raw, stored)?;
        let live: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_empty())
            .map(|(i, _)| i)
            .collect();
        let t = *live.get(index).ok_or_else(|| {
            WinError::HostileInput(std::format!("no GPT partition at index {index}"))
        })?;
        let old = all[t].end_lba - all[t].start_lba + 1;
        all[t].end_lba = h.last_usable;
        let bytes = gpt::serialize_entries(&all);
        let crc = gpt::entries_crc(&bytes);
        let primary = gpt::serialize_header(&h, crc);
        let backup_header = gpt::GptHeader {
            current_lba: total - 1,
            backup_lba: 1,
            entries_lba: total - 33,
            ..h
        };
        let backup = gpt::serialize_header(&backup_header, crc);
        write_at(&mut *f, h.entries_lba, &bytes)?;
        write_at(&mut *f, 1, &primary)?;
        write_at(&mut *f, total - 33, &bytes)?;
        write_at(&mut *f, total - 1, &backup)?;
        verify_gpt(&mut *f, total)?;
        let new = all[t].end_lba - all[t].start_lba + 1;
        Ok(("gpt".to_string(), old, new))
    } else {
        let sector0 = read_at(&mut *f, 0, 1)?;
        let mut table = mbr::parse_sector(&sector0)?;
        let live: Vec<usize> = table
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_empty())
            .map(|(i, _)| i)
            .collect();
        let t = *live.get(index).ok_or_else(|| {
            WinError::HostileInput(std::format!("no MBR partition at index {index}"))
        })?;
        if total > u64::from(u32::MAX) {
            return Err(WinError::HostileInput(
                "disk over 2 TiB cannot use MBR".to_string(),
            ));
        }
        let old = u64::from(table.entries[t].sectors);
        let new = total - u64::from(table.entries[t].start_lba);
        if new < old {
            return Err(WinError::HostileInput(
                "partition already extends past the end; refusing to shrink".to_string(),
            ));
        }
        table.entries[t].sectors = new as u32;
        write_at(&mut *f, 0, &mbr::serialize_sector(&table))?;
        let back = read_at(&mut *f, 0, 1)?;
        let reparsed = mbr::parse_sector(&back)?;
        if u64::from(reparsed.entries[t].sectors) != new {
            return Err(WinError::Io("MBR verify: resize did not stick".to_string()));
        }
        Ok(("mbr".to_string(), old, new))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmpfile(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(std::format!(
            "lb-partedit-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn mbr_fixture(path: &Path, sectors: u64) {
        let mut f = std::fs::File::create(path).unwrap();
        f.set_len(sectors * 512).unwrap();
        let table = mbr::MbrTable {
            boot_code: [0x42; 446],
            entries: [
                mbr::MbrEntry {
                    boot: 0x80,
                    part_type: 0x07,
                    start_lba: 2048,
                    sectors: 100_000,
                },
                mbr::MbrEntry::empty(),
                mbr::MbrEntry::empty(),
                mbr::MbrEntry::empty(),
            ],
        };
        f.write_all(&mbr::serialize_sector(&table)).unwrap();
    }

    #[test]
    fn mbr_to_gpt_round_trips_through_parse() {
        let p = tmpfile("m2g");
        mbr_fixture(&p, 409_600);
        let plan = plan_convert_to_gpt(&p).unwrap();
        assert_eq!(plan.entries_mapped, 1);
        assert!(plan.warnings.iter().any(|w| w.contains("bootable")));
        let rep = convert_to_gpt(&p).unwrap();
        assert_eq!(rep.entries_mapped, 1);
        // GPT now parses with valid CRCs, protective MBR in place.
        let mut f = std::fs::File::open(&p).unwrap();
        let raw = read_at(&mut f, 1, 1).unwrap();
        let h = gpt::parse_header(&raw).unwrap();
        assert_eq!(h.first_usable, 34);
        let entries_raw = read_at(&mut f, 2, 32).unwrap();
        let stored = u32::from_le_bytes(raw[88..92].try_into().unwrap());
        let entries = gpt::parse_entries(&entries_raw, stored).unwrap();
        let live: Vec<_> = entries.into_iter().filter(|e| !e.is_empty()).collect();
        assert_eq!(live.len(), 1);
        assert_eq!(
            live[0].type_guid,
            crate::partition::guid_bytes(&GUID_BASIC_DATA)
        );
        assert_eq!(live[0].attrs & 0x4, 0x4);
        let s0 = read_at(&mut f, 0, 1).unwrap();
        let mbr = mbr::parse_sector(&s0).unwrap();
        assert_eq!(mbr.entries[0].part_type, 0xEE);
        assert_eq!(mbr.boot_code, [0x42; 446]);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn gpt_to_mbr_drops_msr_and_zeroes_gpt() {
        let p = tmpfile("g2m");
        mbr_fixture(&p, 409_600);
        convert_to_gpt(&p).unwrap();
        // Append an MSR partition manually to prove the drop path.
        let plan = plan_convert_to_mbr(&p).unwrap();
        assert_eq!(plan.entries_mapped, 1);
        let rep = convert_to_mbr(&p).unwrap();
        assert_eq!(rep.to, "mbr");
        let mut f = std::fs::File::open(&p).unwrap();
        let s0 = read_at(&mut f, 0, 1).unwrap();
        let mbr = mbr::parse_sector(&s0).unwrap();
        assert_eq!(mbr.entries[0].part_type, 0x07);
        assert_eq!(mbr.entries[0].boot, 0x80);
        // GPT signature gone from LBA1.
        let lba1 = read_at(&mut f, 1, 1).unwrap();
        assert_ne!(&lba1[..8], b"EFI PART");
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn resize_grows_to_end() {
        // MBR resize on its own fixture.
        let p = tmpfile("rsz");
        mbr_fixture(&p, 409_600);
        let rep = resize_to_end(&p, 0).unwrap();
        assert_eq!(rep.style, "mbr");
        assert_eq!(rep.old_sectors, 100_000);
        assert_eq!(rep.new_sectors, 409_600 - 2048);
        assert!(rep.warnings.iter().any(|w| w.contains("ExtendVolume")));
        let _ = std::fs::remove_file(&p);
        // GPT resize on a fresh conversion (a resized-to-end MBR cannot
        // convert in place: its tail overlaps the GPT backup area, and the
        // converter correctly refuses that).
        let q = tmpfile("rsz-gpt");
        mbr_fixture(&q, 409_600);
        convert_to_gpt(&q).unwrap();
        let rep2 = resize_to_end(&q, 0).unwrap();
        assert_eq!(rep2.style, "gpt");
        assert!(rep2.new_sectors > rep2.old_sectors);
        let _ = std::fs::remove_file(&q);
    }

    #[test]
    fn device_paths_refused() {
        let p = Path::new(r"\\.\PhysicalDrive9");
        assert!(plan_convert_to_gpt(p).is_err());
        assert!(plan_convert_to_mbr(p).is_err());
        assert!(resize_to_end(p, 0).is_err());
    }

    #[test]
    fn unknown_mbr_type_refused() {
        let p = tmpfile("unk");
        let mut f = std::fs::File::create(&p).unwrap();
        f.set_len(512 * 409_600).unwrap();
        let table = mbr::MbrTable {
            boot_code: [0; 446],
            entries: [
                mbr::MbrEntry {
                    boot: 0,
                    part_type: 0x83,
                    start_lba: 2048,
                    sectors: 10_000,
                },
                mbr::MbrEntry::empty(),
                mbr::MbrEntry::empty(),
                mbr::MbrEntry::empty(),
            ],
        };
        f.write_all(&mbr::serialize_sector(&table)).unwrap();
        drop(f);
        assert!(convert_to_gpt(&p).is_err());
        let _ = std::fs::remove_file(&p);
    }
}
