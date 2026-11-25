#![forbid(unsafe_code)]
//! lifeboat-win: VSS snapshots, volume bitmap, raw disk I/O (Tier 0: guards only).
//! Real VSS/COM work lands in Tier 1/2. This crate owns the safety gates so no
//! later tier can accidentally target the running system disk.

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
}

impl std::fmt::Display for WinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WinError::HostileInput(m) => write!(f, "hostile input: {m}"),
            WinError::RunningDiskGuard(m) => write!(f, "running-disk guard: {m}"),
            WinError::NotImplemented(m) => write!(f, "not_implemented: {m}"),
        }
    }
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
