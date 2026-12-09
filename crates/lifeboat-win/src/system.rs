//! System image assembly (Tier 2 chunk 12): ESP + MSR + Windows partition set.
//!
//! Layout: one self-contained ImageFile per partition plus a small JSON manifest
//! binding them. Every existing tool (verify, VHDX export, retention) keeps working
//! per partition; Tier 3 (restore + boot repair) consumes the manifest.
//!
//! Sources: ESP and MSR are read raw from the physical disk (FAT32 ESPs and the
//! MSR have no VSS provider); the Windows partition goes through the VSS
//! used-block path. All reads are read-only; nothing is mounted or modified.

use std::path::Path;

use crate::partition::{describe, DiskInfo, PartRole};
use crate::WinError;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SystemPart {
    pub role: String,
    pub disk: u32,
    pub partition: u32,
    pub offset_bytes: u64,
    pub length_bytes: u64,
    pub descriptor: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SystemImage {
    pub version: u32,
    pub created_utc: String,
    pub system_drive: Option<String>,
    pub parts: Vec<SystemPart>,
}

pub fn describe_system() -> Result<Vec<DiskInfo>, WinError> {
    describe()
}

/// Raw-read `[offset, offset+len)` from a physical disk into the store in
/// 1 MiB pieces. Chunks get partition-absolute LCNs (byte offset / 4096).
fn image_raw_range(
    disk: u32,
    offset: u64,
    len: u64,
    store: &dyn lifeboat_image::store::ChunkStore,
    kind: lifeboat_image::ImageKind,
    source_label: &str,
) -> Result<lifeboat_image::ImageFile, WinError> {
    use crate::volume::VolumeHandle;
    if len == 0 || len > 2 * 1024 * 1024 * 1024 {
        return Err(WinError::HostileInput(
            "partition size out of range (must be 1..=2GiB for raw read)".to_string(),
        ));
    }
    let dev = crate::vss::wide(&std::format!("\\\\.\\PhysicalDrive{disk}"));
    let handle = VolumeHandle::open(&dev)?;
    let mut chunks = Vec::new();
    let mut index: u32 = 0;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut left = len;
    let mut at = offset;
    while left > 0 {
        let take = left.min(buf.len() as u64) as usize;
        handle.read_at(at, &mut buf[..take])?;
        let hex = store
            .put(&buf[..take])
            .map_err(|e| WinError::Io(e.to_string()))?;
        chunks.push(lifeboat_image::ChunkRef {
            index,
            hash_hex: hex,
            bytes: take as u64,
            lcn: Some(at / 4096),
        });
        index = index.saturating_add(1);
        at += take as u64;
        left -= take as u64;
    }
    let manifest = serde_json::to_vec(&serde_json::json!({
        "kind": "partition-raw",
        "source": source_label,
        "partition_offset": offset,
        "partition_length": len,
    }))
    .map_err(|e| WinError::Io(std::format!("manifest: {e}")))?;
    let manifest_hash = store
        .put(&manifest)
        .map_err(|e| WinError::Io(e.to_string()))?;
    chunks.push(lifeboat_image::ChunkRef {
        index,
        hash_hex: manifest_hash,
        bytes: manifest.len() as u64,
        lcn: None,
    });
    let mut header = lifeboat_image::ImageHeader {
        magic: *lifeboat_image::IMAGE_FORMAT_MAGIC,
        version: lifeboat_image::IMAGE_FORMAT_VERSION,
        kind,
        parent: None,
        chunk_count: 0,
        source_volume: Some(source_label.to_string()),
        cluster_bytes: Some(4096),
        // Chunks carry disk-absolute LCNs, so the extent end is the floor an
        // export must not go below (a free tail would otherwise truncate it).
        source_bytes: Some(offset.saturating_add(len)),
        encrypted: store.is_encrypted(),
    };
    if chunks.len() > 16_000_000 {
        return Err(WinError::HostileInput(
            "chunk_count exceeds 16M sanity bound".to_string(),
        ));
    }
    header.chunk_count = chunks.len() as u32;
    header
        .validate()
        .map_err(|e| WinError::HostileInput(e.to_string()))?;
    Ok(lifeboat_image::ImageFile { header, chunks })
}

/// Image the boot set of `disk` into `out_dir` (descriptor files) using `store`.
/// Windows partition goes through VSS; ESP/MSR are read raw.
pub fn image_system(
    out_dir: &Path,
    store: &dyn lifeboat_image::store::ChunkStore,
    disk: Option<u32>,
    max_bytes: u64,
    allow_large: bool,
) -> Result<SystemImage, WinError> {
    if out_dir.exists() {
        let has_desc = std::fs::read_dir(out_dir)
            .map_err(|e| WinError::Io(std::format!("list out dir: {e}")))?
            .any(|e| {
                e.map(|e| {
                    e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .map(|x| x.eq_ignore_ascii_case("json"))
                        .unwrap_or(false)
                })
                .unwrap_or(false)
            });
        if has_desc {
            return Err(WinError::HostileInput(
                "refusing: out dir already holds descriptors".to_string(),
            ));
        }
    } else {
        std::fs::create_dir_all(out_dir)
            .map_err(|e| WinError::Io(std::format!("create out dir: {e}")))?;
    }
    let disks = describe()?;
    let sys_disk = match disk {
        Some(n) => disks
            .iter()
            .find(|d| d.number == n)
            .ok_or_else(|| WinError::HostileInput(std::format!("disk {n} not found")))?,
        None => disks.iter().find(|d| d.is_system_disk).ok_or_else(|| {
            WinError::HostileInput("no system disk found (use --disk N)".to_string())
        })?,
    };
    let mut parts: Vec<SystemPart> = Vec::new();
    for p in &sys_disk.partitions {
        let role = match p.role {
            PartRole::Esp => "esp",
            PartRole::Msr => "msr",
            PartRole::Windows => "windows",
            _ => continue,
        };
        let file_name = std::format!("{role}.image.json");
        let descriptor = out_dir.join(&file_name);
        if role == "windows" {
            let letter = p.volume.clone().ok_or_else(|| {
                WinError::HostileInput("system partition has no drive letter".to_string())
            })?;
            let img = super::volume::image_volume(
                &letter,
                store,
                lifeboat_image::ImageKind::Full,
                max_bytes,
                allow_large,
            )?;
            let text = serde_json::to_string_pretty(&img)
                .map_err(|e| WinError::Io(std::format!("encode descriptor: {e}")))?;
            std::fs::write(&descriptor, text)
                .map_err(|e| WinError::Io(std::format!("write descriptor: {e}")))?;
            parts.push(SystemPart {
                role: role.to_string(),
                disk: sys_disk.number,
                partition: p.number,
                offset_bytes: p.offset_bytes,
                length_bytes: p.length_bytes,
                descriptor: file_name,
            });
        } else {
            let img = image_raw_range(
                sys_disk.number,
                p.offset_bytes,
                p.length_bytes,
                store,
                lifeboat_image::ImageKind::Full,
                role,
            )?;
            let text = serde_json::to_string_pretty(&img)
                .map_err(|e| WinError::Io(std::format!("encode descriptor: {e}")))?;
            std::fs::write(&descriptor, text)
                .map_err(|e| WinError::Io(std::format!("write descriptor: {e}")))?;
            parts.push(SystemPart {
                role: role.to_string(),
                disk: sys_disk.number,
                partition: p.number,
                offset_bytes: p.offset_bytes,
                length_bytes: p.length_bytes,
                descriptor: file_name,
            });
        }
    }
    if !parts.iter().any(|p| p.role == "windows") {
        return Err(WinError::HostileInput(
            "system disk has no Windows partition".to_string(),
        ));
    }
    let manifest = SystemImage {
        version: 1,
        created_utc: chrono_like_utc_now(),
        system_drive: crate::partition::system_drive(),
        parts,
    };
    let text = serde_json::to_string_pretty(&manifest)
        .map_err(|e| WinError::Io(std::format!("encode manifest: {e}")))?;
    std::fs::write(out_dir.join("system.image.json"), text)
        .map_err(|e| WinError::Io(std::format!("write manifest: {e}")))?;
    Ok(manifest)
}

fn chrono_like_utc_now() -> String {
    // std-only UTC-ish timestamp (no chrono dep in lifeboat-win).
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    std::format!("unix:{secs}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn manifest_serializes() {
        let m = SystemImage {
            version: 1,
            created_utc: "unix:0".to_string(),
            system_drive: Some("C".to_string()),
            parts: vec![SystemPart {
                role: "esp".to_string(),
                disk: 0,
                partition: 1,
                offset_bytes: 1048576,
                length_bytes: 104857600,
                descriptor: "esp.image.json".to_string(),
            }],
        };
        let text = serde_json::to_string(&m).unwrap();
        let back: SystemImage = serde_json::from_str(&text).unwrap();
        assert_eq!(m, back);
    }

    #[test]
    fn image_system_refuses_occupied_out_dir() {
        let dir = std::env::temp_dir().join("lifeboat-sys-refuse");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old.image.json"), "{}").unwrap();
        let store_dir = dir.join("store");
        let store = lifeboat_image::store::FileStore::open(&store_dir).unwrap();
        let r = image_system(&dir, &store, None, 1024, true);
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
