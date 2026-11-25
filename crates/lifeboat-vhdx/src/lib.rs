#![forbid(unsafe_code)]
//! lifeboat-vhdx: VHDX writer for export (Tier 0: shapes only, Tier 1: writer).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VhdxError {
    HostileInput(String),
    NotImplemented(String),
}

impl std::fmt::Display for VhdxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VhdxError::HostileInput(m) => write!(f, "hostile input: {m}"),
            VhdxError::NotImplemented(m) => write!(f, "not_implemented: {m}"),
        }
    }
}

pub fn validate_out_path(raw: &str) -> Result<(), VhdxError> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 260 {
        return Err(VhdxError::HostileInput(
            "out path must be 1..=260 chars".to_string(),
        ));
    }
    if !t.to_lowercase().ends_with(".vhdx") {
        return Err(VhdxError::HostileInput(
            "out path must end with .vhdx".to_string(),
        ));
    }
    Ok(())
}

pub fn export_image(_image_id: &str, _out: &str) -> Result<(), VhdxError> {
    Err(VhdxError::NotImplemented(
        "VHDX export lands in Tier 1".to_string(),
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn accepts_vhdx_paths() {
        assert!(validate_out_path("D:\\backups\\sys.vhdx").is_ok());
    }

    #[test]
    fn rejects_non_vhdx() {
        assert!(validate_out_path("D:\\backups\\sys.img").is_err());
        assert!(validate_out_path("").is_err());
    }
}
