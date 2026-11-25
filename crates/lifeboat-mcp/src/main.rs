#![forbid(unsafe_code)]
//! lifeboat-mcp: CLI-first binary + MCP stdio server over lifeboat-core dispatch.

use clap::{Parser, Subcommand};
use serde_json::json;
use std::io::{BufRead, Write};

#[derive(Parser)]
#[command(
    name = "lifeboat-mcp",
    version,
    about = "LifeboatCraft engine CLI + MCP server (Tier 0)"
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
    /// MCP stdio server (MCP 2024-11-05, stdout = pure JSON-RPC)
    Mcp,
}

fn print_json(v: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
    );
}

fn tools_list() -> serde_json::Value {
    json!({
        "tools": [
            {"name": "status", "description": "Engine status (Tier 0 live)"},
            {"name": "disks", "description": "List disks (Tier 0 planned placeholder)"},
            {"name": "volumes", "description": "List volumes (Tier 0 planned placeholder)"},
            {"name": "images", "description": "List images (Tier 0 planned placeholder)"},
            {"name": "disks_list", "description": "Alias of disks (strict-host compat)"},
            {"name": "volumes_list", "description": "Alias of volumes"},
            {"name": "images_list", "description": "Alias of images"}
        ]
    })
}

fn call_tool(name: &str) -> serde_json::Value {
    lifeboat_core::dispatch(name)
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
        let req: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc": "2.0", "id": serde_json::Value::Null, "error": {"code": -32700, "message": e.to_string()}})
                );
                let _ = out.flush();
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(serde_json::Value::Null);
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0", "id": id,
                "result": {"protocolVersion": "2024-11-05", "serverInfo": {"name": "lifeboat-mcp", "version": env!("CARGO_PKG_VERSION")}}
            }),
            "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": tools_list()}),
            "tools/call" => {
                let name = req
                    .get("params")
                    .and_then(|p| p.get("name"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("");
                let result = call_tool(name);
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
        Cmd::Mcp => run_mcp_stdio(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_has_four_base_tools() {
        let v = tools_list();
        let tools = v.get("tools").and_then(|t| t.as_array()).unwrap();
        assert!(tools.len() >= 4);
    }

    #[test]
    fn call_tool_parity_with_core() {
        assert_eq!(call_tool("status"), lifeboat_core::dispatch("status"));
        assert!(call_tool("nope").get("error").is_some());
    }
}
