//! Disk/partition clone (Tier 4 chunk 16): copy a volume's used blocks to a file
//! or a raw device, with delta re-clone that rewrites only changed pieces.
//!
//! Safety model (same as restore): plans are pure data, MCP plans but never
//! executes, volume targets refuse the running disk and require a typed disk id
//! plus confirm at the CLI layer. Clone sources go through a VSS snapshot, so
//! the live filesystem is never read in an inconsistent state.
//!
//! Delta semantics: `--delta` re-reads the existing target at the same offsets
//! and rewrites only pieces whose BLAKE3 differs. This is the SSD-wear and
//! time saver for repeated clones to the same target.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::{guard_not_running_disk, parse_disk_id, WinError};

/// Where a clone goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloneTarget {
    /// Regular file (VHDX under test or a raw file image).
    File { path: PathBuf },
    /// Raw device path plus the typed disk id the operator confirmed.
    Volume { device: String, disk_id: String },
}

/// What `plan_clone` reports. Nothing is read or written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClonePlan {
    pub source_volume: String,
    pub target_desc: String,
    pub runs: usize,
    pub cluster_bytes: u64,
    pub virtual_size: u64,
    pub bytes_to_copy: u64,
    pub delta: bool,
    pub needs_confirmation: bool,
    pub confirm_prompt: String,
    pub warnings: Vec<String>,
}

/// What a clone run did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloneReport {
    pub target_desc: String,
    pub virtual_size: u64,
    pub runs: usize,
    pub pieces: usize,
    pub bytes_read: u64,
    pub bytes_written: u64,
    pub bytes_skipped: u64,
    pub delta: bool,
}

/// Pure plan: validate inputs and report what a clone would copy. Reading the
/// bitmap needs elevation, so an unelevated plan says so instead of guessing.
pub fn plan_clone(volume: &str, target: &CloneTarget, delta: bool) -> Result<ClonePlan, WinError> {
    let root = crate::volume::normalize_volume(volume)?;
    let (target_desc, needs_confirmation, confirm_prompt, mut warnings) = match target {
        CloneTarget::File { path } => (
            std::format!("file:{}", path.display()),
            false,
            String::new(),
            Vec::new(),
        ),
        CloneTarget::Volume { device, disk_id } => {
            let id = parse_disk_id(disk_id)?;
            guard_not_running_disk(&id)?;
            if device.trim().is_empty() {
                return Err(WinError::HostileInput(
                    "device path must not be empty".to_string(),
                ));
            }
            (
                std::format!("volume:{device}"),
                true,
                std::format!("type the target disk id ({}) to confirm", id.id),
                vec!["cloning overwrites every byte of the target volume".to_string()],
            )
        }
    };
    let cbytes = crate::volume::cluster_bytes(&root)?;
    let runs = crate::volume::used_runs(&root)?;
    let allocated: u64 = runs.iter().map(|(_, l)| l).sum::<u64>() * cbytes;
    let floor = crate::volume::volume_bytes(&root).unwrap_or(0);
    let virtual_size = allocated.max(floor);
    if delta {
        warnings.push(
            "delta re-reads the target and rewrites only pieces whose hash differs".to_string(),
        );
    }
    Ok(ClonePlan {
        source_volume: root,
        target_desc,
        runs: runs.len(),
        cluster_bytes: cbytes,
        virtual_size,
        bytes_to_copy: allocated,
        delta,
        needs_confirmation,
        confirm_prompt,
        warnings,
    })
}

/// Compare two byte slices by hash. Pure helper so the delta decision is unit
/// testable without a volume.
pub fn piece_unchanged(current: &[u8], target: &[u8]) -> bool {
    current.len() == target.len()
        && lifeboat_image::store::blake3_hex(current) == lifeboat_image::store::blake3_hex(target)
}

/// Read exactly `buf.len()` bytes from `file` at `offset`. Short reads (target
/// smaller than the source, the normal first-clone case) return Ok(false).
fn read_at(file: &mut std::fs::File, offset: u64, buf: &mut [u8]) -> Result<bool, WinError> {
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| WinError::Io(std::format!("seek target: {e}")))?;
    let mut done = 0usize;
    while done < buf.len() {
        match file
            .read(&mut buf[done..])
            .map_err(|e| WinError::Io(std::format!("read target: {e}")))?
        {
            0 => return Ok(false),
            n => done += n,
        }
    }
    Ok(true)
}

/// Core copy loop shared by file and device targets.
fn copy_runs(
    snap_handle: &crate::volume::VolumeHandle,
    runs: &[(u64, u64)],
    cbytes: u64,
    target: &mut std::fs::File,
    delta: bool,
) -> Result<(usize, u64, u64, u64), WinError> {
    let max_clusters = (1024 * 1024u64).div_ceil(cbytes).max(1);
    let mut src_buf = vec![0u8; 1024 * 1024];
    let mut dst_buf = vec![0u8; 1024 * 1024];
    let (mut pieces, mut bytes_read, mut bytes_written, mut bytes_skipped) =
        (0usize, 0u64, 0u64, 0u64);
    for &(start, len) in runs {
        let mut left = len;
        let mut at = start;
        while left > 0 {
            let take = left.min(max_clusters);
            let bytes = (take * cbytes) as usize;
            snap_handle.read_at(at * cbytes, &mut src_buf[..bytes])?;
            bytes_read += bytes as u64;
            pieces += 1;
            let off = at * cbytes;
            let unchanged = delta
                && read_at(target, off, &mut dst_buf[..bytes])?
                && piece_unchanged(&src_buf[..bytes], &dst_buf[..bytes]);
            if unchanged {
                bytes_skipped += bytes as u64;
            } else {
                target
                    .seek(SeekFrom::Start(off))
                    .map_err(|e| WinError::Io(std::format!("seek target: {e}")))?;
                target
                    .write_all(&src_buf[..bytes])
                    .map_err(|e| WinError::Io(std::format!("write target: {e}")))?;
                bytes_written += bytes as u64;
            }
            at += take;
            left -= take;
        }
    }
    Ok((pieces, bytes_read, bytes_written, bytes_skipped))
}

/// Size the target to `virtual_size`, growing but never shrinking (a delta
/// re-clone must not truncate a target that is already complete).
fn ensure_size(target: &std::fs::File, virtual_size: u64) -> Result<(), WinError> {
    let cur = target.metadata().map(|m| m.len()).unwrap_or(0);
    if cur < virtual_size {
        target
            .set_len(virtual_size)
            .map_err(|e| WinError::Io(std::format!("size target: {e}")))?;
    }
    Ok(())
}

/// Clone the used blocks of `volume` into a regular file.
pub fn clone_to_file(volume: &str, path: &Path, delta: bool) -> Result<CloneReport, WinError> {
    let root = crate::volume::normalize_volume(volume)?;
    let cbytes = crate::volume::cluster_bytes(&root)?;
    let client = unsafe { crate::vss::VssClient::new()? };
    let snap = unsafe { client.snapshot_volume(&root)? };
    let runs = crate::volume::used_runs(&root)?;
    let floor = crate::volume::volume_bytes(&root).unwrap_or(0);
    let allocated: u64 = runs.iter().map(|(_, l)| l).sum::<u64>() * cbytes;
    let virtual_size = allocated.max(floor);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| WinError::Io(std::format!("create parent dir: {e}")))?;
        }
    }
    let dev = crate::vss::wide(snap.device_object());
    let snap_handle = crate::volume::VolumeHandle::open(&dev)?;
    let mut target = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .read(true)
        .truncate(!delta)
        .open(path)
        .map_err(|e| WinError::Io(std::format!("open target file: {e}")))?;
    // Without delta the file is truncated above; with delta an existing target
    // is kept and only changed pieces are rewritten.
    if !delta {
        target
            .set_len(virtual_size)
            .map_err(|e| WinError::Io(std::format!("size target: {e}")))?;
    } else {
        ensure_size(&target, virtual_size)?;
    }
    let (pieces, bytes_read, bytes_written, bytes_skipped) =
        copy_runs(&snap_handle, &runs, cbytes, &mut target, delta)?;
    target
        .flush()
        .map_err(|e| WinError::Io(std::format!("flush target: {e}")))?;
    Ok(CloneReport {
        target_desc: std::format!("file:{}", path.display()),
        virtual_size,
        runs: runs.len(),
        pieces,
        bytes_read,
        bytes_written,
        bytes_skipped,
        delta,
    })
}

/// Clone the used blocks of `volume` onto a raw device. The running-disk guard
/// applies; callers must additionally require a typed disk id plus confirm.
pub fn clone_to_volume(
    volume: &str,
    device: &str,
    disk_id: &str,
    delta: bool,
) -> Result<CloneReport, WinError> {
    let id = parse_disk_id(disk_id)?;
    guard_not_running_disk(&id)?;
    if device.trim().is_empty() {
        return Err(WinError::HostileInput(
            "device path must not be empty".to_string(),
        ));
    }
    let root = crate::volume::normalize_volume(volume)?;
    let cbytes = crate::volume::cluster_bytes(&root)?;
    let client = unsafe { crate::vss::VssClient::new()? };
    let snap = unsafe { client.snapshot_volume(&root)? };
    let runs = crate::volume::used_runs(&root)?;
    let floor = crate::volume::volume_bytes(&root).unwrap_or(0);
    let allocated: u64 = runs.iter().map(|(_, l)| l).sum::<u64>() * cbytes;
    let virtual_size = allocated.max(floor);
    let dev = crate::vss::wide(snap.device_object());
    let snap_handle = crate::volume::VolumeHandle::open(&dev)?;
    let mut target = std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open(device)
        .map_err(|e| WinError::Io(std::format!("open target device: {e}")))?;
    // Devices are never truncated or extended by a clone; a smaller target is
    // an honest error from the first write past its end.
    let (pieces, bytes_read, bytes_written, bytes_skipped) =
        copy_runs(&snap_handle, &runs, cbytes, &mut target, delta)?;
    target
        .flush()
        .map_err(|e| WinError::Io(std::format!("flush target: {e}")))?;
    Ok(CloneReport {
        target_desc: std::format!("volume:{device}"),
        virtual_size,
        runs: runs.len(),
        pieces,
        bytes_read,
        bytes_written,
        bytes_skipped,
        delta,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_detection_is_hash_based() {
        assert!(piece_unchanged(b"same bytes", b"same bytes"));
        assert!(!piece_unchanged(b"same bytes", b"same byted"));
        assert!(!piece_unchanged(b"short", b"shorter"));
    }

    #[test]
    fn volume_target_needs_typed_id_and_guard() {
        let t = CloneTarget::Volume {
            device: r"\\.\PhysicalDrive9".to_string(),
            disk_id: "vhdx-test-disk-01".to_string(),
        };
        // Plan touches the live volume, so on an unelevated or non-Windows CI
        // box this fails at the bitmap step; what matters is it does NOT fail
        // at id parsing or the running-disk guard for a foreign id.
        let e = plan_clone("Q:", &t, false).unwrap_err();
        assert!(
            !matches!(e, WinError::HostileInput(_)),
            "foreign disk id must pass validation, got {e}"
        );
        let running = crate::running_disk_id().id;
        let bad = CloneTarget::Volume {
            device: r"\\.\PhysicalDrive0".to_string(),
            disk_id: running,
        };
        assert!(matches!(
            plan_clone("Q:", &bad, false).unwrap_err(),
            WinError::RunningDiskGuard(_)
        ));
    }

    #[test]
    fn file_target_plan_shape() {
        // Unelevated this errors at cluster_bytes; the target rendering is
        // covered by the report path instead. This test pins the validation
        // order: a bad volume name fails before anything else.
        let t = CloneTarget::File {
            path: PathBuf::from("out.bin"),
        };
        let e = plan_clone("not-a-volume", &t, true).unwrap_err();
        assert!(matches!(e, WinError::HostileInput(_)), "{e}");
    }
}
