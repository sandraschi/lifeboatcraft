#![deny(unsafe_op_in_unsafe_fn)]
//! lifeboat-win: VSS snapshots, volume bitmap, raw disk I/O.
//!
//! Exception to the workspace `#![forbid(unsafe_code)]` rule (documented per
//! AGENTS.md): Windows COM/FFI cannot be expressed in safe Rust. All `unsafe`
//! is confined to this crate (`vss` for COM, `volume` for raw handles) with
//! per-item SAFETY comments; every fallible op returns Result, never panics.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskId {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WinError {
    HostileInput(String),
    RunningDiskGuard(String),
    NotImplemented(String),
    Com(String),
    AccessDenied,
    Io(String),
}

impl std::fmt::Display for WinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WinError::HostileInput(m) => write!(f, "hostile input: {m}"),
            WinError::RunningDiskGuard(m) => write!(f, "running-disk guard: {m}"),
            WinError::NotImplemented(m) => write!(f, "not_implemented: {m}"),
            WinError::Com(m) => write!(f, "windows/com: {m}"),
            WinError::AccessDenied => {
                write!(f, "access denied: needs elevation (run as admin); VSS snapshots and raw volume reads require backup privilege")
            }
            WinError::Io(m) => write!(f, "io: {m}"),
        }
    }
}

/// Map an HRESULT to WinError (E_ACCESSDENIED becomes AccessDenied).
/// Prints the value as u32 so the sign bit is never lost when reading logs.
pub fn hr_to_err(op: &str, hr: i32) -> WinError {
    if hr == vss::E_ACCESSDENIED {
        WinError::AccessDenied
    } else {
        WinError::Com(std::format!(
            "{op} failed: HRESULT 0x{:08X} (dec {})",
            hr as u32,
            hr
        ))
    }
}

pub mod clone;
pub mod partedit;
pub mod partition;
pub mod restore;
pub mod system;
pub mod volume;
pub mod vss;

pub use clone::{
    clone_to_file, clone_to_volume, piece_unchanged, plan_clone, CloneReport, CloneTarget,
};
pub use partedit::{
    convert_device_to_gpt, convert_device_to_mbr, convert_to_gpt, convert_to_mbr,
    plan_convert_to_gpt, plan_convert_to_mbr, plan_resize_to_end, resize_device, resize_to_end,
};
pub use partition::{describe, DiskInfo, PartRole, PartitionInfo};
pub use restore::{
    plan_restore, restore_to_file, restore_to_volume, RestorePlan, RestoreReport, RestoreTarget,
};
pub use system::{describe_system, image_system, SystemImage, SystemPart};
pub use volume::{
    cluster_bytes, image_volume, list_volumes, normalize_volume, used_runs, volume_bytes,
    MAX_IMAGE_BYTES_DEFAULT,
};
pub use vss::{VssClient, VssSnapshot, E_ACCESSDENIED};

/// Create a non-persistent VSS snapshot and return its device object.
/// The snapshot is deleted when the underlying guard drops (end of this call).
pub fn vss_snapshot(volume: &str) -> Result<String, WinError> {
    let root = volume::normalize_volume(volume)?;
    let client = unsafe { vss::VssClient::new()? };
    let snap = unsafe { client.snapshot_volume(&root)? };
    Ok(snap.device_object().to_string())
}

pub fn parse_disk_id(raw: &str) -> Result<DiskId, WinError> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 64 {
        return Err(WinError::HostileInput(
            "disk id must be 1..=64 chars".to_string(),
        ));
    }
    if t.chars().any(|c| c.is_control()) {
        return Err(WinError::HostileInput(
            "disk id contains control chars".to_string(),
        ));
    }
    Ok(DiskId { id: t.to_string() })
}

/// Tier 0 stand-in for "which disk did Windows boot from".
/// Tier 1 replaces the body with a real query; the guard semantics stay.
pub fn running_disk_id() -> DiskId {
    DiskId {
        id: "system-disk-unknown-tier0".to_string(),
    }
}

/// Refuse to restore/clone onto the running system disk outside rescue media.
pub fn guard_not_running_disk(target: &DiskId) -> Result<(), WinError> {
    if target.id == running_disk_id().id {
        return Err(WinError::RunningDiskGuard(
            "refusing to target the running system disk outside rescue media".to_string(),
        ));
    }
    Ok(())
}

pub fn snapshot_volume(_volume: &str) -> Result<String, WinError> {
    Err(WinError::NotImplemented(
        "VSS snapshot lands in Tier 1 (lifeboat-win)".to_string(),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_sane_ids() {
        assert!(parse_disk_id("disk-4TB-01").is_ok());
    }

    #[test]
    fn rejects_hostile_ids() {
        assert!(parse_disk_id("").is_err());
        assert!(parse_disk_id("a\u{0}b").is_err());
        let long = "x".repeat(65);
        assert!(parse_disk_id(&long).is_err());
    }

    #[test]
    fn running_disk_is_guarded() {
        let running = running_disk_id();
        assert!(guard_not_running_disk(&running).is_err());
        let other = parse_disk_id("vhdx-test-disk-01").unwrap();
        assert!(guard_not_running_disk(&other).is_ok());
    }

    #[test]
    fn vss_is_honest_placeholder() {
        let e = snapshot_volume("C:").unwrap_err();
        assert!(matches!(e, WinError::NotImplemented(_)));
    }
}
