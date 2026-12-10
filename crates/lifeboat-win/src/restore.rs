//! Block-image restore (Tier 3 chunk 14): write an image back to a file or volume.
//!
//! Safety model (repo rule: restore/clone are plan-first, MCP plans but never
//! executes):
//! - `plan_restore` is pure: it validates the descriptor and reports what would
//!   be written, touching nothing.
//! - `restore_to_file` is the safe, testable path. It writes a regular file
//!   (VHDX or raw) with safe Rust only (`File` + seek/write, no new `unsafe`).
//!   The file is sized to `source_bytes` first so a free tail is reproduced as
//!   zeros instead of truncating the filesystem.
//! - `restore_to_volume` writes a raw device path and refuses the running disk
//!   via `guard_not_running_disk`. Callers must additionally gate on an explicit
//!   typed disk id plus confirm; the MCP surface exposes plans only.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use lifeboat_image::{ImageError, ImageFile};

use crate::{guard_not_running_disk, parse_disk_id, WinError};

/// Where a restore would go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreTarget {
    /// Regular file (VHDX under test, never a live disk).
    File { path: PathBuf },
    /// Raw device path plus the typed disk id the operator confirmed.
    Volume { device: String, disk_id: String },
}

/// What `plan_restore` reports. Nothing is written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RestorePlan {
    pub target_desc: String,
    pub kind: String,
    pub chunk_count: u32,
    pub data_chunks: usize,
    pub cluster_bytes: Option<u32>,
    /// Virtual size the target must hold (max written end, floored by
    /// `source_bytes` so a free tail is preserved).
    pub virtual_size: u64,
    pub bytes_to_write: u64,
    pub needs_confirmation: bool,
    pub confirm_prompt: String,
    pub warnings: Vec<String>,
}

fn hostile(e: ImageError) -> WinError {
    match e {
        ImageError::HostileInput(m) => WinError::HostileInput(m),
        ImageError::BadMagic => WinError::HostileInput("bad image magic".to_string()),
        ImageError::Io(m) => WinError::Io(m),
        ImageError::NotImplemented(m) => WinError::NotImplemented(m),
    }
}

/// Data chunks are all but the trailing manifest (same convention as export).
fn data_chunks(image: &ImageFile) -> Result<&[lifeboat_image::ChunkRef], WinError> {
    if image.chunks.is_empty() {
        return Err(WinError::HostileInput("image has no chunks".to_string()));
    }
    Ok(&image.chunks[..image.chunks.len() - 1])
}

/// Pure plan: validate the descriptor and report what a restore would write.
pub fn plan_restore(image: &ImageFile, target: &RestoreTarget) -> Result<RestorePlan, WinError> {
    image.header.validate().map_err(hostile)?;
    let data = data_chunks(image)?;
    if data.is_empty() {
        return Err(WinError::HostileInput(
            "image has no data chunks".to_string(),
        ));
    }
    let needs_lcn = data.iter().any(|c| c.lcn.is_some());
    let cluster_bytes = image.header.cluster_bytes;
    if needs_lcn {
        match cluster_bytes {
            Some(b) if b >= 512 => {}
            _ => {
                return Err(WinError::HostileInput(
                    "block image without cluster size".to_string(),
                ))
            }
        }
    }
    let cbytes = cluster_bytes.unwrap_or(4096) as u64;
    let mut max_end: u64 = 0;
    let mut bytes_to_write: u64 = 0;
    let mut cursor: u64 = 0;
    for c in data {
        let off = match c.lcn {
            Some(lcn) => lcn
                .checked_mul(cbytes)
                .ok_or_else(|| WinError::HostileInput("lcn overflow".to_string()))?,
            None => {
                // Stream images concatenate; a block image must not mix modes.
                if needs_lcn {
                    return Err(WinError::HostileInput(
                        "block image mixes placed and stream chunks".to_string(),
                    ));
                }
                let off = cursor;
                cursor = cursor.saturating_add(c.bytes);
                off
            }
        };
        max_end = max_end.max(off.saturating_add(c.bytes));
        bytes_to_write = bytes_to_write.saturating_add(c.bytes);
    }
    if max_end == 0 {
        return Err(WinError::HostileInput("image is empty".to_string()));
    }
    let floor = image.header.source_bytes.unwrap_or(0);
    let virtual_size = max_end.max(floor);
    let (target_desc, needs_confirmation, confirm_prompt, mut warnings) = match target {
        RestoreTarget::File { path } => (
            std::format!("file:{}", path.display()),
            false,
            String::new(),
            Vec::new(),
        ),
        RestoreTarget::Volume { device, disk_id } => {
            let id = parse_disk_id(disk_id)?;
            guard_not_running_disk(&id)?;
            (
                std::format!("volume:{device}"),
                true,
                std::format!("type the target disk id ({}) to confirm", id.id),
                vec!["restoring overwrites every byte on the target volume".to_string()],
            )
        }
    };
    if image.header.source_bytes.is_none() && needs_lcn {
        warnings.push(
            "descriptor has no source_bytes: the target is sized from the highest written \
             cluster and a free tail is not reproduced"
                .to_string(),
        );
    }
    Ok(RestorePlan {
        target_desc,
        kind: std::format!("{:?}", image.header.kind).to_lowercase(),
        chunk_count: image.header.chunk_count,
        data_chunks: data.len(),
        cluster_bytes,
        virtual_size,
        bytes_to_write,
        needs_confirmation,
        confirm_prompt,
        warnings,
    })
}

/// Core copy loop shared by file and volume restores. With `delta`, the
/// existing target is re-read and identical chunks are skipped.
fn copy_chunks(
    image: &lifeboat_image::ImageFile,
    store: &dyn lifeboat_image::store::ChunkStore,
    cbytes: u64,
    target: &mut std::fs::File,
    delta: bool,
) -> Result<(usize, u64, u64), WinError> {
    let data = data_chunks(image)?;
    let needs_lcn = data.iter().any(|c| c.lcn.is_some());
    let mut cursor: u64 = 0;
    let mut buf = vec![0u8; 1024 * 1024];
    let (mut pieces, mut written, mut skipped) = (0usize, 0u64, 0u64);
    for c in data {
        let payload = store
            .get(&c.hash_hex)
            .map_err(|e| WinError::Io(e.to_string()))?;
        if payload.len() as u64 != c.bytes {
            return Err(WinError::Io(std::format!(
                "chunk {} size mismatch",
                c.index
            )));
        }
        let off = match c.lcn {
            Some(lcn) => lcn
                .checked_mul(cbytes)
                .ok_or_else(|| WinError::HostileInput("lcn overflow".to_string()))?,
            None => {
                debug_assert!(!needs_lcn);
                let off = cursor;
                cursor = cursor.saturating_add(c.bytes);
                off
            }
        };
        pieces += 1;
        let mut write_it = true;
        if delta && (c.bytes as usize) <= buf.len() {
            target
                .seek(SeekFrom::Start(off))
                .map_err(|e| WinError::Io(std::format!("seek target: {e}")))?;
            let mut done = 0usize;
            let mut short = false;
            while done < payload.len() {
                match target.read(&mut buf[done..payload.len()]) {
                    Ok(0) => {
                        short = true;
                        break;
                    }
                    Ok(n) => done += n,
                    Err(e) => return Err(WinError::Io(std::format!("read target: {e}"))),
                }
            }
            if !short && crate::clone::piece_unchanged(&payload, &buf[..payload.len()]) {
                write_it = false;
                skipped += c.bytes;
            }
        }
        if write_it {
            target
                .seek(SeekFrom::Start(off))
                .map_err(|e| WinError::Io(std::format!("seek target: {e}")))?;
            target
                .write_all(&payload)
                .map_err(|e| WinError::Io(std::format!("write target: {e}")))?;
            written += c.bytes;
        }
    }
    Ok((pieces, written, skipped))
}

/// What a restore run did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RestoreReport {
    pub target_desc: String,
    pub virtual_size: u64,
    pub chunks: usize,
    pub bytes_written: u64,
    pub bytes_skipped: u64,
    pub delta: bool,
}

/// Write a block or stream image into a regular file. Safe Rust only. With
/// `delta`, unchanged chunks are left in place.
pub fn restore_to_file(
    image: &ImageFile,
    store: &dyn lifeboat_image::store::ChunkStore,
    path: &Path,
    delta: bool,
) -> Result<RestoreReport, WinError> {
    let plan = plan_restore(
        image,
        &RestoreTarget::File {
            path: path.to_path_buf(),
        },
    )?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| WinError::Io(std::format!("create parent dir: {e}")))?;
        }
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .read(true)
        .truncate(!delta)
        .open(path)
        .map_err(|e| WinError::Io(std::format!("open target file: {e}")))?;
    let mut file = file;
    if delta {
        let cur = file.metadata().map(|m| m.len()).unwrap_or(0);
        if cur < plan.virtual_size {
            file.set_len(plan.virtual_size)
                .map_err(|e| WinError::Io(std::format!("size target file: {e}")))?;
        }
    } else {
        file.set_len(plan.virtual_size)
            .map_err(|e| WinError::Io(std::format!("size target file: {e}")))?;
    }
    let cbytes = plan.cluster_bytes.unwrap_or(4096) as u64;
    let (pieces, written, skipped) = copy_chunks(image, store, cbytes, &mut file, delta)?;
    file.flush()
        .map_err(|e| WinError::Io(std::format!("flush target: {e}")))?;
    Ok(RestoreReport {
        target_desc: plan.target_desc,
        virtual_size: plan.virtual_size,
        chunks: pieces,
        bytes_written: written,
        bytes_skipped: skipped,
        delta,
    })
}

/// Write an image to a raw device path. The running-disk guard applies; callers
/// must additionally require a typed disk id plus confirm before calling. With
/// `delta`, unchanged pieces are left in place.
pub fn restore_to_volume(
    image: &ImageFile,
    store: &dyn lifeboat_image::store::ChunkStore,
    device: &str,
    disk_id: &str,
    delta: bool,
) -> Result<RestoreReport, WinError> {
    let id = parse_disk_id(disk_id)?;
    guard_not_running_disk(&id)?;
    if device.trim().is_empty() {
        return Err(WinError::HostileInput(
            "device path must not be empty".to_string(),
        ));
    }
    let plan = plan_restore(
        image,
        &RestoreTarget::Volume {
            device: device.to_string(),
            disk_id: id.id.clone(),
        },
    )?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open(device)
        .map_err(|e| WinError::Io(std::format!("open target device: {e}")))?;
    let mut file = file;
    let cbytes = plan.cluster_bytes.unwrap_or(4096) as u64;
    let (pieces, written, skipped) = copy_chunks(image, store, cbytes, &mut file, delta)?;
    file.flush()
        .map_err(|e| WinError::Io(std::format!("flush target: {e}")))?;
    Ok(RestoreReport {
        target_desc: plan.target_desc,
        virtual_size: plan.virtual_size,
        chunks: pieces,
        bytes_written: written,
        bytes_skipped: skipped,
        delta,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lifeboat_image::store::ChunkStore;

    fn tmpdir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(std::format!(
            "lb-restore-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn block_fixture(tag: &str) -> (PathBuf, lifeboat_image::store::FileStore, ImageFile) {
        let dir = tmpdir(tag);
        let store = lifeboat_image::store::FileStore::open(&dir.join("store")).unwrap();
        // Two placed chunks with a free-tail floor: highest write ends at
        // 3 * 4096 but source_bytes is 8 * 4096.
        let a = vec![0xABu8; 4096];
        let b = vec![0xCDu8; 8192];
        let ha = store.put(&a).unwrap();
        let hb = store.put(&b).unwrap();
        let manifest = store.put(b"manifest").unwrap();
        let mut header = lifeboat_image::ImageHeader::new_full();
        header.source_volume = Some("Q:\\".to_string());
        header.cluster_bytes = Some(4096);
        header.source_bytes = Some(8 * 4096);
        let chunks = vec![
            lifeboat_image::ChunkRef {
                index: 0,
                hash_hex: ha,
                bytes: 4096,
                lcn: Some(0),
            },
            lifeboat_image::ChunkRef {
                index: 1,
                hash_hex: hb,
                bytes: 8192,
                lcn: Some(1),
            },
            lifeboat_image::ChunkRef {
                index: 2,
                hash_hex: manifest,
                bytes: 8,
                lcn: None,
            },
        ];
        header.chunk_count = chunks.len() as u32;
        (dir, store, ImageFile { header, chunks })
    }

    #[test]
    fn plan_reports_floor_and_write_size() {
        let (_dir, _store, image) = block_fixture("plan");
        let plan = plan_restore(
            &image,
            &RestoreTarget::File {
                path: PathBuf::from("out.bin"),
            },
        )
        .unwrap();
        // Highest write ends at 12288; the floor wins.
        assert_eq!(plan.virtual_size, 8 * 4096);
        assert_eq!(plan.bytes_to_write, 4096 + 8192);
        assert_eq!(plan.data_chunks, 2);
        assert!(!plan.needs_confirmation);
    }

    #[test]
    fn file_restore_round_trips_placed_chunks() {
        let (dir, store, image) = block_fixture("file");
        let out = dir.join("restored.bin");
        let report = restore_to_file(&image, &store, &out, false).unwrap();
        assert_eq!(report.virtual_size, 8 * 4096);
        assert_eq!(report.bytes_written, 4096 + 8192);
        assert_eq!(report.bytes_skipped, 0);
        let back = std::fs::read(&out).unwrap();
        assert_eq!(back.len() as u64, 8 * 4096);
        assert!(back[..4096].iter().all(|b| *b == 0xAB));
        assert!(back[4096..12288].iter().all(|b| *b == 0xCD));
        // Free tail is zeros, not truncation.
        assert!(back[12288..].iter().all(|b| *b == 0));
    }

    #[test]
    fn delta_restore_skips_identical_chunks() {
        let (dir, store, image) = block_fixture("delta");
        let out = dir.join("restored.bin");
        restore_to_file(&image, &store, &out, false).unwrap();
        // Identical re-restore writes nothing.
        let report = restore_to_file(&image, &store, &out, true).unwrap();
        assert!(report.delta);
        assert_eq!(report.bytes_written, 0);
        assert_eq!(report.bytes_skipped, 4096 + 8192);
        // Corrupt one chunk in the target; delta rewrites exactly that chunk.
        {
            let mut f = std::fs::OpenOptions::new().write(true).open(&out).unwrap();
            use std::io::{Seek, SeekFrom, Write};
            f.seek(SeekFrom::Start(0)).unwrap();
            f.write_all(&[0u8; 4096]).unwrap();
        }
        let report2 = restore_to_file(&image, &store, &out, true).unwrap();
        assert_eq!(report2.bytes_written, 4096);
        assert_eq!(report2.bytes_skipped, 8192);
        let back = std::fs::read(&out).unwrap();
        assert!(back[..4096].iter().all(|b| *b == 0xAB));
    }

    #[test]
    fn volume_target_needs_confirmation_and_guard() {
        let (_dir, _store, image) = block_fixture("vol");
        let plan = plan_restore(
            &image,
            &RestoreTarget::Volume {
                device: r"\\.\PhysicalDrive9".to_string(),
                disk_id: "vhdx-test-disk-01".to_string(),
            },
        )
        .unwrap();
        assert!(plan.needs_confirmation);
        assert!(plan.confirm_prompt.contains("vhdx-test-disk-01"));
        assert!(plan.warnings.iter().any(|w| w.contains("overwrites")));
    }

    #[test]
    fn running_disk_is_refused_before_any_write() {
        let (_dir, store, image) = block_fixture("guard");
        let running = crate::running_disk_id().id;
        let e =
            restore_to_volume(&image, &store, r"\\.\PhysicalDrive0", &running, false).unwrap_err();
        assert!(matches!(e, WinError::RunningDiskGuard(_)));
    }

    #[test]
    fn mixed_placed_and_stream_chunks_rejected() {
        let (_dir, store, mut image) = block_fixture("mixed");
        image.chunks.insert(
            2,
            lifeboat_image::ChunkRef {
                index: 99,
                hash_hex: store.put(b"x").unwrap(),
                bytes: 1,
                lcn: None,
            },
        );
        image.header.chunk_count = image.chunks.len() as u32;
        let e = plan_restore(
            &image,
            &RestoreTarget::File {
                path: PathBuf::from("o.bin"),
            },
        )
        .unwrap_err();
        assert!(matches!(e, WinError::HostileInput(_)));
    }
}
