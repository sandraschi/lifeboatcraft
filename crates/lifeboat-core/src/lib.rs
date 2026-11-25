#![forbid(unsafe_code)]
//! lifeboat-core: command bus, jobs, plans, policies, audit (Tier 0 scaffold).
//! PRD section 8. Build rule (PRD 13): this crate MUST NOT depend on lifeboat-app.

pub mod schedule;

use serde::{Deserialize, Serialize};

pub const CMD_STATUS: &str = "status";
pub const CMD_DISKS: &str = "disks";
pub const CMD_VOLUMES: &str = "volumes";
pub const CMD_IMAGES: &str = "images";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Status,
    Disks,
    Volumes,
    Images,
}

impl Command {
    pub fn id(&self) -> &'static str {
        match self {
            Command::Status => CMD_STATUS,
            Command::Disks => CMD_DISKS,
            Command::Volumes => CMD_VOLUMES,
            Command::Images => CMD_IMAGES,
        }
    }

    pub fn from_id(id: &str) -> Option<Command> {
        match id {
            "status" => Some(Command::Status),
            "disks" => Some(Command::Disks),
            "volumes" => Some(Command::Volumes),
            "images" => Some(Command::Images),
            "disks_list" | "disks.list" => Some(Command::Disks),
            "volumes_list" | "volumes.list" => Some(Command::Volumes),
            "images_list" | "images.list" => Some(Command::Images),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineInfo {
    pub app: String,
    pub version: String,
    pub tier: u8,
    pub mcp_plane: String,
}

pub fn run(cmd: &Command) -> serde_json::Value {
    match cmd {
        Command::Status => {
            let info = EngineInfo {
                app: "lifeboatcraft".to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                tier: 0,
                mcp_plane: "headless".to_string(),
            };
            serde_json::to_value(&info)
                .unwrap_or_else(|_| serde_json::json!({"error": "status serialization failed"}))
        }
        Command::Disks => serde_json::json!({
            "disks": [],
            "note": "Tier 0 scaffold: live disk enumeration lands in Tier 1 (lifeboat-win).",
            "planned": true,
        }),
        Command::Volumes => serde_json::json!({
            "volumes": [],
            "note": "Tier 0 scaffold: VSS volume enumeration lands in Tier 1.",
            "planned": true,
        }),
        Command::Images => serde_json::json!({
            "images": [],
            "note": "Tier 0 scaffold: image catalogue lands in Tier 1 (lifeboat-store).",
            "planned": true,
        }),
    }
}

/// Shared headless dispatch: CLI, MCP and (Tier 1+) egui call this one path.
pub fn dispatch(id: &str) -> serde_json::Value {
    match Command::from_id(id) {
        Some(cmd) => run(&cmd),
        None => serde_json::json!({
            "error": format!("unknown command: {id}"),
            "known": [CMD_STATUS, CMD_DISKS, CMD_VOLUMES, CMD_IMAGES],
        }),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trip() {
        let v = run(&Command::Status);
        assert_eq!(v.get("app").and_then(|a| a.as_str()), Some("lifeboatcraft"));
        assert_eq!(v.get("tier").and_then(|t| t.as_u64()), Some(0));
    }

    #[test]
    fn command_ids_stable() {
        assert_eq!(Command::Status.id(), "status");
        assert_eq!(Command::Disks.id(), "disks");
        assert_eq!(Command::Volumes.id(), "volumes");
        assert_eq!(Command::Images.id(), "images");
    }

    #[test]
    fn dispatch_known_and_unknown() {
        let ok = dispatch("status");
        assert!(ok.get("error").is_none());
        let bad = dispatch("restore.apply");
        assert!(bad.get("error").is_some());
    }

    #[test]
    fn underscore_and_dot_aliases_agree() {
        let a = dispatch("disks_list");
        let b = dispatch("disks.list");
        let c = dispatch("disks");
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    #[test]
    fn tier0_marks_unbuilt_as_planned() {
        for id in [CMD_DISKS, CMD_VOLUMES, CMD_IMAGES] {
            let v = dispatch(id);
            assert_eq!(
                v.get("planned").and_then(|p| p.as_bool()),
                Some(true),
                "Tier 0 must be honest: {id} is planned, not faked"
            );
        }
    }

    #[test]
    fn status_json_serializes() {
        let v = run(&Command::Status);
        let s = serde_json::to_string(&v).unwrap();
        assert!(s.contains("lifeboatcraft"));
    }
}
