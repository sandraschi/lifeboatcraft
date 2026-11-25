#![forbid(unsafe_code)]
//! lifeboat-mcp: CLI-first binary + MCP stdio server over lifeboat-core dispatch.
//! Tier 1 chunk 2: backup dry-run and repo bundle tools backed by lifeboat-repo.

use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "lifeboat-mcp",
    version,
    about = "LifeboatCraft engine CLI + MCP server"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Engine status as JSON
    Status {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// List disks (Tier 0: planned placeholder)
    Disks {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// List volumes (Tier 0: planned placeholder)
    Volumes {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// List images (Tier 0: planned placeholder)
    Images {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Backup commands (Tier 1: dry-run live, real backup in chunk 4)
    Backup {
        #[command(subcommand)]
        cmd: BackupCmd,
    },
    /// Rule bundle commands (Tier 1 live)
    Repo {
        #[command(subcommand)]
        cmd: RepoCmd,
    },
    /// MCP stdio server (MCP 2024-11-05, stdout = pure JSON-RPC)
    Mcp,
}

#[derive(Subcommand)]
enum BackupCmd {
    /// Dry-run a bundle against a directory: list decisions, write nothing
    DryRun {
        /// Bundle name (see `repo bundles`)
        #[arg(long)]
        bundle: String,
        /// Directory to walk
        #[arg(long)]
        path: PathBuf,
        /// Cap on files walked (1..=500000)
        #[arg(long, default_value_t = 5000)]
        max_files: usize,
    },
}

#[derive(Subcommand)]
enum RepoCmd {
    /// List shipped rule bundles
    Bundles,
}

fn print_json(v: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
    );
}

fn backup_dry_run(bundle: &str, path: &Path, max_files: usize) -> Value {
    let b = match lifeboat_repo::bundle_by_name(bundle) {
        Some(b) => b,
        None => {
            let known: Vec<String> = lifeboat_repo::shipped_bundles()
                .iter()
                .map(|x| x.name.clone())
                .collect();
            return json!({"error": std::format!("unknown bundle: {bundle}"), "known": known});
        }
    };
    match b.dry_run(path, max_files) {
        Ok(decisions) => {
            let included = decisions
                .iter()
                .filter(|d| d.outcome == lifeboat_repo::RuleOutcome::Included)
                .count();
            json!({
                "bundle": b.name,
                "root": path.to_string_lossy(),
                "files_seen": decisions.len(),
                "included": included,
                "excluded": decisions.len().saturating_sub(included),
                "decisions": decisions,
                "note": "dry-run: nothing was written.",
            })
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn repo_bundles() -> Value {
    let bundles: Vec<Value> = lifeboat_repo::shipped_bundles()
        .iter()
        .map(|b| {
            json!({
                "name": b.name,
                "version": b.version,
                "rules": b.rules.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({ "bundles": bundles })
}

fn tools_list() -> Value {
    json!({
        "tools": [
            {"name": "status", "description": "Engine status (Tier 0 live)"},
            {"name": "disks", "description": "List disks (Tier 0 planned placeholder)"},
            {"name": "volumes", "description": "List volumes (Tier 0 planned placeholder)"},
            {"name": "images", "description": "List images (Tier 0 planned placeholder)"},
            {"name": "disks_list", "description": "Alias of disks (strict-host compat)"},
            {"name": "volumes_list", "description": "Alias of volumes"},
            {"name": "images_list", "description": "Alias of images"},
            {"name": "backup_dry_run", "description": "Dry-run a rule bundle against a directory (writes nothing). Args: {bundle, path, max_files?}"},
            {"name": "repo_bundles", "description": "List shipped rule bundles."}
        ]
    })
}

fn call_tool(name: &str, args: &Value) -> Value {
    match name {
        "backup_dry_run" | "backup.dry_run" => {
            let bundle = args
                .get("bundle")
                .and_then(|b| b.as_str())
                .unwrap_or("dev-repo-farm");
            let path = args.get("path").and_then(|p| p.as_str()).unwrap_or(".");
            let max_files = args
                .get("max_files")
                .and_then(|m| m.as_u64())
                .unwrap_or(5000) as usize;
            backup_dry_run(bundle, &PathBuf::from(path), max_files)
        }
        "repo_bundles" | "repo.bundles" => repo_bundles(),
        _ => lifeboat_core::dispatch(name),
    }
}

fn run_mcp_stdio() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc": "2.0", "id": Value::Null, "error": {"code": -32700, "message": e.to_string()}})
                );
                let _ = out.flush();
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0", "id": id,
                "result": {"protocolVersion": "2024-11-05", "serverInfo": {"name": "lifeboat-mcp", "version": env!("CARGO_PKG_VERSION")}}
            }),
            "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": tools_list()}),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or(Value::Null);
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let tool_args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let result = call_tool(name, &tool_args);
                json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": result.to_string()}]}})
            }
            _ => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}})
            }
        };
        let _ = writeln!(out, "{resp}");
        let _ = out.flush();
    }
}

fn main() {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Status { .. } => print_json(&lifeboat_core::dispatch("status")),
        Cmd::Disks { .. } => print_json(&lifeboat_core::dispatch("disks")),
        Cmd::Volumes { .. } => print_json(&lifeboat_core::dispatch("volumes")),
        Cmd::Images { .. } => print_json(&lifeboat_core::dispatch("images")),
        Cmd::Backup { cmd } => match cmd {
            BackupCmd::DryRun {
                bundle,
                path,
                max_files,
            } => print_json(&backup_dry_run(&bundle, &path, max_files)),
        },
        Cmd::Repo { cmd } => match cmd {
            RepoCmd::Bundles => print_json(&repo_bundles()),
        },
        Cmd::Mcp => run_mcp_stdio(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_has_backup_tools() {
        let v = tools_list();
        let tools = v.get("tools").and_then(|t| t.as_array()).unwrap();
        let names: Vec<&str> = tools
            .iter()
            .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
            .collect();
        assert!(names.contains(&"backup_dry_run"));
        assert!(names.contains(&"repo_bundles"));
    }

    #[test]
    fn call_tool_parity_with_core() {
        assert_eq!(
            call_tool("status", &Value::Null),
            lifeboat_core::dispatch("status")
        );
        assert!(call_tool("nope", &Value::Null).get("error").is_some());
    }

    #[test]
    fn unknown_bundle_is_an_error() {
        let v = backup_dry_run("nope", &PathBuf::from("."), 100);
        assert!(v.get("error").is_some());
        assert!(v.get("known").is_some());
    }

    #[test]
    fn dry_run_on_temp_fixture_writes_nothing() {
        let dir = std::env::temp_dir().join("lifeboat-mcp-dryrun");
        let _ = std::fs::create_dir_all(dir.join("src"));
        let _ = std::fs::write(dir.join("src").join("a.rs"), "fn a() {}");
        let before: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        let v = backup_dry_run("dev-repo-farm", &dir, 100);
        assert!(v.get("error").is_none(), "{v}");
        assert!(v.get("files_seen").and_then(|n| n.as_u64()).unwrap() >= 1);
        let after: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(before.len(), after.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repo_bundles_lists_two() {
        let v = repo_bundles();
        assert_eq!(
            v.get("bundles").and_then(|b| b.as_array()).map(|a| a.len()),
            Some(2)
        );
    }
}
