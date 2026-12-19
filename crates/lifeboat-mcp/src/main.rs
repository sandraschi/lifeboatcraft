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
    /// Image commands (Tier 1 chunk 6: own chunked format, live store)
    Image {
        #[command(subcommand)]
        cmd: ImageCmd,
    },
    /// Live volume commands (Tier 1 chunk 7: VSS; needs elevation)
    Volume {
        #[command(subcommand)]
        cmd: VolumeCmd,
    },
    /// System layout (Tier 2 chunk 12: ESP/MSR/Windows discovery)
    System {
        #[command(subcommand)]
        cmd: SystemCmd,
    },
    /// Scheduled tasks (Tier 2 chunk 11)
    Schedule {
        #[command(subcommand)]
        cmd: ScheduleCmd,
    },
    /// Rescue media from the local WinRE image (Tier 3 chunk 13)
    Rescue {
        #[command(subcommand)]
        cmd: RescueCmd,
    },
    /// Disk/partition clone, live via VSS, with delta re-clone (Tier 4 chunk 16)
    Clone {
        #[command(subcommand)]
        cmd: CloneCmd,
    },
    /// Partition-table conversion + resize on files (Tier 4 chunk 17)
    Partition {
        #[command(subcommand)]
        cmd: PartitionCmd,
    },
    /// Offline driver injection for universal restore (Tier 4 chunk 18)
    Driver {
        #[command(subcommand)]
        cmd: DriverCmd,
    },
    /// MCP stdio server (MCP 2026-07-28, stdout = pure JSON-RPC)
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
    /// Snapshot a directory into a rustic file repository (Tier 1 live)
    Files {
        /// Bundle name recorded on the snapshot (selection enforced Tier 5)
        #[arg(long, default_value_t = String::from("dev-repo-farm"))]
        bundle: String,
        /// Directory to snapshot (must exist)
        #[arg(long)]
        path: PathBuf,
        /// Repository: local path/UNC or backend URL (opendal:|rclone:|rest:)
        #[arg(long)]
        repo: String,
        /// Env var holding the repository password (never passed on the CLI)
        #[arg(long)]
        password_env: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ImageCmd {
    /// Image a directory tree into a chunk store; write the descriptor JSON
    Create {
        /// Directory to image
        #[arg(long)]
        from: PathBuf,
        /// Chunk store directory (created)
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Output descriptor path (*.image.json)
        #[arg(long)]
        out: PathBuf,
        /// Env var holding the store password (enables AES-256-GCM)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
        /// full | incremental | differential (default full)
        #[arg(long, default_value_t = String::from("full"))]
        kind: String,
        /// Parent descriptor path (required unless kind=full)
        #[arg(long)]
        parent: Option<PathBuf>,
    },
    /// Keep newest N descriptors in a dir; delete the rest + unreferenced chunks
    Forget {
        /// Directory holding *.image.json descriptors
        #[arg(long)]
        dir: PathBuf,
        /// Chunk store directory
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Descriptors to keep (1..=10000)
        #[arg(long, default_value_t = 3)]
        keep_last: usize,
        /// Env var holding the store password (if encrypted)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
    /// Image the used clusters of a live volume via VSS into a chunk store
    FromVolume {
        /// Drive root, e.g. C: or C:\ (needs elevation)
        #[arg(long)]
        volume: String,
        /// Chunk store directory (created)
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Output descriptor path (*.image.json)
        #[arg(long)]
        out: PathBuf,
        /// Allow volumes with more than 32 GiB allocated
        #[arg(long, default_value_t = false)]
        allow_large: bool,
        /// Env var holding the store password (enables AES-256-GCM)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
    /// Image the boot set (ESP + MSR + Windows) of a disk (Tier 2 chunk 12)
    System {
        /// Output directory for per-partition descriptors + manifest
        #[arg(long)]
        out_dir: PathBuf,
        /// Chunk store directory (created)
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Disk number (default: the Windows system disk)
        #[arg(long)]
        disk: Option<u32>,
        /// Env var holding the store password (enables AES-256-GCM)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
        /// Allow Windows partitions with more than 32 GiB allocated
        #[arg(long, default_value_t = false)]
        allow_large: bool,
    },
    /// Export an image descriptor as a mountable dynamic VHDX
    Export {
        /// Image descriptor JSON
        #[arg(long)]
        image: PathBuf,
        /// Chunk store directory
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Output path (*.vhdx)
        #[arg(long)]
        out: PathBuf,
        /// Allow virtual disks larger than 32 GiB
        #[arg(long, default_value_t = false)]
        allow_large: bool,
        /// Env var holding the store password (if encrypted)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
    /// Re-hash every chunk of an image descriptor
    Check {
        /// Image descriptor JSON
        #[arg(long)]
        image: PathBuf,
        /// Chunk store directory
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Env var holding the store password (if encrypted)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
    /// Show what a restore would write; touches nothing (Tier 3 chunk 14)
    RestorePlan {
        /// Image descriptor JSON
        #[arg(long)]
        image: PathBuf,
        /// Chunk store directory
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Target file (safe path: VHDX or raw file under test)
        #[arg(long)]
        to_file: Option<PathBuf>,
        /// Raw device path (destructive; needs --disk-id + --type-disk-id + confirm)
        #[arg(long)]
        to_device: Option<String>,
        /// Target disk id for --to-device
        #[arg(long, default_value_t = String::new())]
        disk_id: String,
        /// Env var holding the store password (if encrypted)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
    /// Write an image back to a file or volume (Tier 3 chunk 14, gated)
    Restore {
        /// Image descriptor JSON
        #[arg(long)]
        image: PathBuf,
        /// Chunk store directory
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Target file (safe path: VHDX or raw file under test)
        #[arg(long)]
        to_file: Option<PathBuf>,
        /// Raw device path (destructive; needs --disk-id + --type-disk-id + confirm)
        #[arg(long)]
        to_device: Option<String>,
        /// Target disk id for --to-device
        #[arg(long, default_value_t = String::new())]
        disk_id: String,
        /// Retype the disk id to prove intent (must equal --disk-id)
        #[arg(long, default_value_t = String::new())]
        type_disk_id: String,
        /// Only rewrite changed chunks (target is re-read and compared)
        #[arg(long, default_value_t = false)]
        delta: bool,
        /// Env var holding the store password (if encrypted)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
}

#[derive(Subcommand)]
enum VolumeCmd {
    /// Create a VSS snapshot of a drive (proof command; needs elevation).
    /// The snapshot is deleted when the command exits (non-persistent context).
    Snapshot {
        /// Drive root, e.g. C: or C:\
        #[arg(long)]
        volume: String,
    },
    /// List allocated cluster runs of a drive (needs elevation for the handle)
    Bitmap {
        /// Drive root, e.g. C: or C:\
        #[arg(long)]
        volume: String,
        /// Maximum runs to print
        #[arg(long, default_value_t = 20)]
        max_runs: usize,
    },
}

#[derive(Subcommand)]
enum SystemCmd {
    /// Show disks, partitions and roles (needs elevation for handles)
    Describe,
}

#[derive(Subcommand)]
enum DriverCmd {
    /// List driver packages (.inf) under a directory (Tier 4 chunk 18)
    List {
        /// Directory to scan recursively
        #[arg(long)]
        dir: PathBuf,
    },
    /// Show the DISM injection step for an offline Windows; executes nothing
    InjectPlan {
        /// Offline Windows directory (must contain System32\config\SYSTEM)
        #[arg(long)]
        windows: PathBuf,
        /// Driver source directory
        #[arg(long)]
        drivers: PathBuf,
    },
    /// Inject drivers into an offline Windows via DISM (Tier 4 chunk 18, gated)
    Inject {
        /// Offline Windows directory (never the running system)
        #[arg(long)]
        windows: PathBuf,
        /// Driver source directory
        #[arg(long)]
        drivers: PathBuf,
        /// Also pass /ForceUnsigned to DISM
        #[arg(long, default_value_t = false)]
        force_unsigned: bool,
    },
}

#[derive(Subcommand)]
enum PartitionCmd {
    /// Show what a table conversion would do; reads the file, writes nothing
    ConvertPlan {
        /// File holding the disk image (never a live device path)
        #[arg(long)]
        file: PathBuf,
        /// gpt | mbr
        #[arg(long)]
        to: String,
    },
    /// Convert MBR<->GPT in place (Tier 4 chunk 17; files, or guarded devices)
    Convert {
        /// File holding the disk image (omit when using --device)
        #[arg(long)]
        file: Option<PathBuf>,
        /// Raw device path (destructive; needs --disk-id + --type-disk-id)
        #[arg(long, default_value_t = String::new())]
        device: String,
        /// gpt | mbr
        #[arg(long)]
        to: String,
        /// Target disk id for --device
        #[arg(long, default_value_t = String::new())]
        disk_id: String,
        /// Retype the disk id to prove intent (must equal --disk-id)
        #[arg(long, default_value_t = String::new())]
        type_disk_id: String,
    },
    /// Show what growing a partition to the end would do; writes nothing
    ResizePlan {
        /// File holding the disk image (never a live device path)
        #[arg(long)]
        file: PathBuf,
        /// 0-based partition index among non-empty entries
        #[arg(long, default_value_t = 0)]
        index: usize,
    },
    /// Grow a partition entry to the end of usable space (Tier 4, files or guarded devices)
    Resize {
        /// File holding the disk image (omit when using --device)
        #[arg(long)]
        file: Option<PathBuf>,
        /// 0-based partition index among non-empty entries
        #[arg(long, default_value_t = 0)]
        index: usize,
        /// Raw device path (destructive; needs --disk-id + --type-disk-id)
        #[arg(long, default_value_t = String::new())]
        device: String,
        /// Target disk id for --device
        #[arg(long, default_value_t = String::new())]
        disk_id: String,
        /// Retype the disk id to prove intent (must equal --disk-id)
        #[arg(long, default_value_t = String::new())]
        type_disk_id: String,
    },
}

#[derive(Subcommand)]
enum CloneCmd {
    /// Show what a clone would copy; touches nothing (Tier 4 chunk 16)
    Plan {
        /// Source drive root, e.g. Q: (needs elevation to read)
        #[arg(long)]
        source: String,
        /// Target file (safe path: VHDX or raw file under test)
        #[arg(long)]
        to_file: Option<PathBuf>,
        /// Raw device path (destructive; needs --disk-id)
        #[arg(long)]
        to_device: Option<String>,
        /// Target disk id for --to-device
        #[arg(long, default_value_t = String::new())]
        disk_id: String,
        /// Only copy changed pieces (target is re-read and compared)
        #[arg(long, default_value_t = false)]
        delta: bool,
    },
    /// Copy a volume's used blocks to a file or device (Tier 4 chunk 16, gated)
    Apply {
        /// Source drive root, e.g. Q: (needs elevation to read)
        #[arg(long)]
        source: String,
        /// Target file (safe path: VHDX or raw file under test)
        #[arg(long)]
        to_file: Option<PathBuf>,
        /// Raw device path (destructive; needs --disk-id + --type-disk-id)
        #[arg(long)]
        to_device: Option<String>,
        /// Target disk id for --to-device
        #[arg(long, default_value_t = String::new())]
        disk_id: String,
        /// Retype the disk id to prove intent (must equal --disk-id)
        #[arg(long, default_value_t = String::new())]
        type_disk_id: String,
        /// Only rewrite changed pieces (target is re-read and compared)
        #[arg(long, default_value_t = false)]
        delta: bool,
    },
}

#[derive(Subcommand)]
enum RescueCmd {
    /// List usable WinRE/WinPE images on this machine (validates the WIM header)
    Find,
    /// Print the build plan for a target; nothing is executed
    Plan {
        /// boot-menu | iso | usb
        #[arg(long, default_value_t = String::from("boot-menu"))]
        target: String,
        /// Output file for --target iso
        #[arg(long, default_value_t = String::from("lifeboat-rescue.iso"))]
        file: String,
        /// Drive letter for --target usb (e.g. F)
        #[arg(long, default_value_t = String::new())]
        drive: String,
    },
    /// Copy the discovered image into a staging directory (no boot changes)
    Stage {
        /// Staging directory (default C:\Lifeboat\Rescue)
        #[arg(long, default_value_t = String::from(r"C:\Lifeboat\Rescue"))]
        dir: String,
    },
    /// Print the boot-repair steps for a restored Windows (plan only, Tier 3 chunk 14)
    BootRepair {
        /// Restored Windows drive letter (e.g. W)
        #[arg(long)]
        windows: String,
        /// ESP drive letter (e.g. S)
        #[arg(long)]
        esp: String,
    },
    /// Hyper-V restore-and-boot gate (Tier 3 chunk 15): restore to a VHDX,
    /// attach to a throwaway Gen1 VM, start, observe, remove
    BootGate {
        /// Image descriptor JSON
        #[arg(long)]
        image: PathBuf,
        /// Chunk store directory
        #[arg(long)]
        store: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
        /// Work directory for gate.vhdx + script (absolute, non-system)
        #[arg(long)]
        workdir: PathBuf,
        /// VM name suffix, letters/digits/dashes (final: lifeboat-gate-<suffix>)
        #[arg(long, default_value_t = String::from("run-01"))]
        vm: String,
        /// VM RAM in MiB (512..=32768)
        #[arg(long, default_value_t = 2048)]
        memory_mb: u64,
        /// Hyper-V switch name
        #[arg(long, default_value_t = String::from("Default Switch"))]
        switch: String,
        /// Observation timeout in seconds (30..=1800)
        #[arg(long, default_value_t = 120)]
        timeout_s: u64,
        /// Actually run the gate (restore + VM lifecycle). Without it, prints the plan only
        #[arg(long, default_value_t = false)]
        execute: bool,
        /// Env var holding the store password (if encrypted)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
    },
}

#[derive(Subcommand)]
// Add carries the scheduling UX (9 fields); boxed indirection would obscure
// clap parsing for no hot-path gain (parsed once per CLI invocation).
#[allow(clippy::large_enum_variant)]
enum ScheduleCmd {
    /// Add a scheduled task (prints the schtasks registration line; nothing is registered)
    Add {
        /// Human name
        #[arg(long)]
        name: String,
        /// image | backup-files
        #[arg(long, default_value_t = String::from("image"))]
        kind: String,
        /// Source directory
        #[arg(long)]
        source: PathBuf,
        /// Chunk store dir (image) or repo dir (backup-files)
        #[arg(long)]
        target: PathBuf,
        /// Env var holding the secret at run time (never the secret itself)
        #[arg(long, default_value_t = String::new())]
        password_env: String,
        /// daily HH:MM | weekly Day HH:MM | once RFC3339
        #[arg(long, default_value_t = String::from("daily"))]
        every: String,
        /// Day for weekly (Mon..Sun)
        #[arg(long, default_value_t = String::new())]
        day: String,
        /// Time HH:MM for daily/weekly, or RFC3339 for once
        #[arg(long, default_value_t = String::from("02:00"))]
        at: String,
        /// Backend option key=value (repeatable; stored with the schedule)
        #[arg(long)]
        opt: Vec<String>,
    },
    /// List scheduled tasks
    List,
    /// Remove a scheduled task
    Rm {
        /// Schedule id (sch-........)
        #[arg(long)]
        id: String,
    },
    /// Show (or execute) due tasks
    RunDue {
        /// Actually execute due tasks and mark them ran
        #[arg(long, default_value_t = false)]
        execute: bool,
    },
}

#[derive(Subcommand)]
enum RepoCmd {
    /// List shipped rule bundles
    Bundles,
    /// Initialize a new encrypted repository (local path or backend URL)
    Init {
        /// Repository: local path/UNC or backend URL (opendal:|rclone:|rest:)
        #[arg(long)]
        repo: String,
        /// Env var holding the repository password
        #[arg(long)]
        password_env: String,
        /// Backend option key=value (repeatable; e.g. --opt root=C:\r1)
        #[arg(long)]
        opt: Vec<String>,
    },
    /// List snapshots in a repository
    Snapshots {
        /// Repository: local path/UNC or backend URL
        #[arg(long)]
        repo: String,
        /// Env var holding the repository password
        #[arg(long)]
        password_env: String,
        /// Backend option key=value (repeatable)
        #[arg(long)]
        opt: Vec<String>,
    },
    /// Restore a snapshot into a directory (must not exist or be empty)
    Restore {
        /// Repository: local path/UNC or backend URL
        #[arg(long)]
        repo: String,
        /// Snapshot id ("latest" accepted)
        #[arg(long)]
        snapshot: String,
        /// Destination directory (created; must be empty if it exists)
        #[arg(long)]
        to: PathBuf,
        /// Env var holding the repository password
        #[arg(long)]
        password_env: String,
        /// Backend option key=value (repeatable)
        #[arg(long)]
        opt: Vec<String>,
    },
    /// Verify repository integrity
    Check {
        /// Repository: local path/UNC or backend URL
        #[arg(long)]
        repo: String,
        /// Env var holding the repository password
        #[arg(long)]
        password_env: String,
        /// Backend option key=value (repeatable)
        #[arg(long)]
        opt: Vec<String>,
    },
    /// Delete all but the newest N snapshots
    Forget {
        /// Repository: local path/UNC or backend URL
        #[arg(long)]
        repo: String,
        /// Snapshots to keep (1..=10000)
        #[arg(long, default_value_t = 5)]
        keep_last: usize,
        /// Env var holding the repository password
        #[arg(long)]
        password_env: String,
        /// Backend option key=value (repeatable)
        #[arg(long)]
        opt: Vec<String>,
    },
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

fn read_password(env_name: &str) -> Result<String, Value> {
    if env_name.trim().is_empty() || env_name.len() > 128 {
        return Err(json!({"error": "password_env must name an env var (1..=128 chars)"}));
    }
    std::env::var(env_name.trim()).map_err(|_| {
        json!({"error": std::format!("env var {env_name} is not set; refusing to use an empty password")})
    })
}

fn arg_str(args: &Value, key: &str, fallback: &str) -> String {
    args.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or(fallback)
        .to_string()
}

/// Backend options from an MCP `opts` object (`{"root": "..."}`). Non-string
/// values are rejected, never silently stringified.
fn arg_opts(args: &Value) -> Result<Opts, Value> {
    let mut out = Opts::new();
    if let Some(obj) = args.get("opts").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let s = v
                .as_str()
                .ok_or_else(|| json!({"error": std::format!("opts[{k}] must be a string")}))?;
            if k.is_empty() || k.len() > 128 || s.len() > 1024 {
                return Err(json!({"error": std::format!("opts[{k}] out of range")}));
            }
            out.insert(k.clone(), s.to_string());
        }
    }
    Ok(out)
}

type Opts = std::collections::BTreeMap<String, String>;

/// Parse `key=value` backend options (repeatable `--opt`).
fn parse_opts(raw: &[String]) -> Result<Opts, Value> {
    let mut out = Opts::new();
    for r in raw {
        let Some((k, v)) = r.split_once('=') else {
            return Err(json!({"error": std::format!("--opt must be key=value, got {r:?}")}));
        };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() || k.len() > 128 || v.len() > 1024 {
            return Err(json!({"error": std::format!("--opt key/value out of range: {r:?}")}));
        }
        out.insert(k.to_string(), v.to_string());
    }
    Ok(out)
}

fn backup_files(bundle: &str, path: &Path, repo: &str, password: &str, opts: &Opts) -> Value {
    if lifeboat_repo::bundle_by_name(bundle).is_none() {
        let known: Vec<String> = lifeboat_repo::shipped_bundles()
            .iter()
            .map(|x| x.name.clone())
            .collect();
        return json!({"error": std::format!("unknown bundle: {bundle}"), "known": known});
    }
    match lifeboat_repo::filerepo::snapshot(repo, password, path, opts) {
        Ok(info) => json!({
            "snapshot": info,
            "bundle": bundle,
            "note": "Full-directory snapshot. Bundle recorded on the snapshot; bundle-selected (partial) snapshots land in Tier 5.",
        }),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn repo_init(repo: &str, password: &str, opts: &Opts) -> Value {
    match lifeboat_repo::filerepo::init_repo(repo, password, opts) {
        Ok(()) => json!({"ok": true, "repo": repo}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn repo_snapshots(repo: &str, password: &str, opts: &Opts) -> Value {
    match lifeboat_repo::filerepo::list_snapshots(repo, password, opts) {
        Ok(snaps) => json!({"snapshots": snaps}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn repo_restore(repo: &str, password: &str, snap: &str, to: &Path, opts: &Opts) -> Value {
    match lifeboat_repo::filerepo::restore_snapshot(repo, password, snap, to, opts) {
        Ok(report) => json!({"restored": report}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn repo_check(repo: &str, password: &str, opts: &Opts) -> Value {
    match lifeboat_repo::filerepo::check_repo(repo, password, opts) {
        Ok(summary) => json!({"check": summary}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn repo_forget(repo: &str, password: &str, keep: usize, opts: &Opts) -> Value {
    match lifeboat_repo::filerepo::forget_keep_last(repo, password, keep, opts) {
        Ok(report) => json!({"forget": report}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn read_image_file(path: &Path) -> Result<lifeboat_image::ImageFile, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| std::format!("read image descriptor: {e}"))?;
    serde_json::from_str(&text).map_err(|e| std::format!("parse image descriptor: {e}"))
}

fn read_password_opt(env_name: &str) -> Result<Option<String>, Value> {
    if env_name.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(read_password(env_name)?))
}

fn open_store(
    location: &str,
    password_env: &str,
    opts: &std::collections::BTreeMap<String, String>,
) -> Result<lifeboat_image::store::AnyStore, Value> {
    let pw = read_password_opt(password_env)?.unwrap_or_default();
    let pw_opt = if pw.is_empty() {
        None
    } else {
        Some(pw.as_str())
    };
    lifeboat_image::store::open_any(location, pw_opt, opts)
        .map_err(|e| json!({"error": e.to_string()}))
}

fn parse_kind(raw: &str) -> Result<lifeboat_image::ImageKind, Value> {
    match raw.trim().to_lowercase().as_str() {
        "full" | "" => Ok(lifeboat_image::ImageKind::Full),
        "incremental" => Ok(lifeboat_image::ImageKind::Incremental),
        "differential" => Ok(lifeboat_image::ImageKind::Differential),
        other => Err(
            json!({"error": std::format!("unknown kind: {other} (full|incremental|differential)") }),
        ),
    }
}

fn image_create(
    from: &Path,
    store: &str,
    out: &Path,
    password_env: &str,
    kind: &str,
    parent: Option<&Path>,
    opts: &Opts,
) -> Value {
    let store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let kind = match parse_kind(kind) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let parent_str = match (&kind, parent) {
        (lifeboat_image::ImageKind::Full, _) => None,
        (_, Some(p)) => {
            // Parent must be a readable descriptor; chains stay self-contained.
            match std::fs::read_to_string(p) {
                Ok(text) => match serde_json::from_str::<lifeboat_image::ImageFile>(&text) {
                    Ok(_) => Some(p.to_string_lossy().to_string()),
                    Err(e) => {
                        return json!({"error": std::format!("parent is not an image descriptor: {e}")})
                    }
                },
                Err(e) => return json!({"error": std::format!("parent unreadable: {e}")}),
            }
        }
        (_, None) => {
            return json!({"error": "incremental/differential needs --parent <descriptor>"})
        }
    };
    match lifeboat_image::create_image_from_dir(from, &store, kind, parent_str) {
        Ok(image) => {
            let text = serde_json::to_string_pretty(&image).unwrap_or_else(|_| "{}".to_string());
            match std::fs::write(out, &text) {
                Ok(()) => json!({
                    "image": image.header,
                    "chunks": image.chunks.len(),
                    "descriptor": out.to_string_lossy(),
                }),
                Err(e) => json!({"error": std::format!("write descriptor: {e}")}),
            }
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn image_forget(dir: &Path, store: &str, keep: usize, password_env: &str, opts: &Opts) -> Value {
    let store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    match lifeboat_image::retention::forget_keep_last(dir, &store, keep) {
        Ok(report) => json!({"forget": report}),
        Err(e) => json!({"error": e}),
    }
}

fn schedule_file() -> PathBuf {
    if let Some(p) = std::env::var_os("LIFEBOAT_SCHEDULES") {
        return PathBuf::from(p);
    }
    lifeboat_core::schedule::default_path().unwrap_or_else(|| PathBuf::from("schedules.json"))
}

// 9 CLI-parsed params; a struct would just move the arity into parsing.
#[allow(clippy::too_many_arguments)]
fn schedule_add(
    name: &str,
    kind: &str,
    source: &std::path::Path,
    target: &std::path::Path,
    password_env: &str,
    every: &str,
    day: &str,
    at: &str,
    opts: &Opts,
) -> Value {
    use lifeboat_core::schedule::{add, Recurrence};
    let rec = match every.trim().to_lowercase().as_str() {
        "daily" => Recurrence::Daily { at: at.to_string() },
        "weekly" => Recurrence::Weekly {
            day: day.to_string(),
            at: at.to_string(),
        },
        "once" => Recurrence::Once { at: at.to_string() },
        other => {
            return json!({"error": std::format!("unknown schedule: {other} (daily|weekly|once)")})
        }
    };
    match add(
        &schedule_file(),
        name,
        kind,
        &source.to_string_lossy(),
        &target.to_string_lossy(),
        password_env,
        rec,
        opts.clone(),
    ) {
        Ok(s) => {
            let exe = std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| "lifeboat-mcp".to_string());
            json!({
                "schedule": s,
                "register_with_task_scheduler": lifeboat_core::schedule::schtasks_line(&exe, &s.id),
            })
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn schedule_list() -> Value {
    match lifeboat_core::schedule::load(&schedule_file()) {
        Ok(all) => json!({"schedules": all}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn schedule_rm(id: &str) -> Value {
    match lifeboat_core::schedule::remove(&schedule_file(), id) {
        Ok(true) => json!({"removed": id}),
        Ok(false) => json!({"error": std::format!("no such schedule: {id}")}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn schedule_run_due(execute: bool) -> Value {
    let path = schedule_file();
    let now = chrono::Local::now();
    let due = match lifeboat_core::schedule::due(&path, &now) {
        Ok(d) => d,
        Err(e) => return json!({"error": e.to_string()}),
    };
    if !execute {
        return json!({
            "due": due.iter().map(|s| serde_json::json!({
                "id": s.id, "name": s.name, "kind": s.kind,
                "would_run": describe_task(s),
            })).collect::<Vec<_>>(),
        });
    }
    let mut ran: Vec<serde_json::Value> = Vec::new();
    for s in &due {
        let outcome = execute_schedule(s);
        let ok = outcome.get("error").is_none();
        if ok {
            let _ = lifeboat_core::schedule::mark_ran(&path, &s.id, &now.to_rfc3339());
        }
        ran.push(serde_json::json!({"id": s.id, "name": s.name, "result": outcome}));
    }
    json!({"ran": ran})
}

fn describe_task(s: &lifeboat_core::schedule::Schedule) -> String {
    if s.kind == "backup-files" {
        std::format!(
            "lifeboat-mcp backup files --bundle {} --path {} --repo {} --password-env {}",
            s.bundle,
            s.source,
            s.target,
            s.password_env
        )
    } else {
        std::format!(
            "lifeboat-mcp image create --from {} --store {} --out <desc>.image.json --password-env {}",
            s.source, s.target, s.password_env
        )
    }
}

fn execute_schedule(s: &lifeboat_core::schedule::Schedule) -> Value {
    let when = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    if s.kind == "backup-files" {
        if s.password_env.trim().is_empty() {
            return json!({"error": "backup-files schedules need password_env (repos are encrypted)"});
        }
        let pw = match std::env::var(s.password_env.trim()) {
            Ok(v) => v,
            Err(_) => {
                return json!({"error": std::format!("env {} not set; skipping {}", s.password_env, s.id)});
            }
        };
        return backup_files(
            &s.bundle,
            &PathBuf::from(&s.source),
            &s.target,
            &pw,
            &s.opts,
        );
    }
    if s.kind == "image" {
        let desc_name = std::format!("{}-{when}.image.json", s.id);
        let desc = PathBuf::from(&s.target).join("..").join(&desc_name);
        return image_create(
            &PathBuf::from(&s.source),
            &s.target,
            &desc,
            &s.password_env,
            "full",
            None,
            &s.opts,
        );
    }
    json!({"error": std::format!("unknown schedule kind: {}", s.kind)})
}

/// MCP safety: every state-changing tool needs explicit {"confirm": true}.
fn need_confirm(args: &Value, tool: &str) -> Option<Value> {
    let ok = args
        .get("confirm")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if ok {
        None
    } else {
        Some(
            json!({"error": std::format!("{tool} changes state: re-run with {{\"confirm\": true}}")}),
        )
    }
}

fn image_check(image_path: &Path, store: &str, password_env: &str, opts: &Opts) -> Value {
    let image = match read_image_file(image_path) {
        Ok(i) => i,
        Err(e) => return json!({"error": e}),
    };
    let store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    match lifeboat_image::verify_image(&image, &store) {
        Ok(bytes) => json!({"ok": true, "bytes_verified": bytes, "chunks": image.chunks.len()}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

pub fn system_describe() -> Value {
    match lifeboat_win::describe_system() {
        Ok(disks) => json!({"disks": disks}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Discover rescue images on this machine: ReAgent.xml gives the recovery
/// partition's byte offset, which is matched against our own partition enumeration
/// to build a GLOBALROOT path for a partition that has no drive letter.
/// Returns the sources (best first) plus a note explaining an empty result.
fn discover_rescue_sources() -> (Vec<lifeboat_rescue::WinreSource>, Option<String>) {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let mut candidates = lifeboat_rescue::winre_candidates(Path::new(&root));
    let mut reagent_note: Option<String> = None;
    let xml_path = Path::new(&root)
        .join("System32")
        .join("Recovery")
        .join("ReAgent.xml");
    if let Ok(xml) = std::fs::read_to_string(&xml_path) {
        if let Some(loc) = lifeboat_rescue::parse_reagent(&xml) {
            // 1. Partition-matched GLOBALROOT path (needs elevation to enumerate).
            match lifeboat_win::describe_system() {
                Ok(disks) => {
                    let mut matched = false;
                    for d in &disks {
                        for p in &d.partitions {
                            if p.offset_bytes == loc.offset {
                                matched = true;
                                candidates.insert(
                                    0,
                                    (
                                        lifeboat_rescue::globalroot_wim(
                                            d.number, p.number, &loc.path,
                                        ),
                                        lifeboat_rescue::WinreKind::RecoveryPartition,
                                    ),
                                );
                            }
                        }
                    }
                    if !matched {
                        reagent_note = Some(format!(
                            "ReAgent.xml records WinRE at partition offset {} but no enumerated \
                             partition starts there",
                            loc.offset
                        ));
                    }
                }
                Err(e) => {
                    reagent_note = Some(format!(
                        "ReAgent.xml records WinRE at partition offset {} ({}); locating that \
                         partition needs elevation: {e}",
                        loc.offset, loc.guid
                    ));
                }
            }
            // 2. Volume device paths. Volume enumeration and reading the recovery
            //    image need no elevation, so this is the path a normal user gets.
            if let Ok(vols) = lifeboat_win::list_volumes() {
                for v in vols {
                    candidates.push((
                        lifeboat_rescue::volume_guid_wim(&v, &loc.path),
                        lifeboat_rescue::WinreKind::RecoveryPartition,
                    ));
                }
            }
        }
    }
    let found = lifeboat_rescue::find_winre_in(&candidates);
    // An elevation note only matters if the unelevated route found nothing.
    let mut reagent_note = if found.is_empty() { reagent_note } else { None };
    if found.is_empty() && reagent_note.is_none() {
        reagent_note = Some(
            "no WinRE or WinPE image found; install the Windows ADK or run on a machine with an \
             intact recovery image"
                .to_string(),
        );
    }
    (found, reagent_note)
}

/// Discover rescue images on this machine. Enumeration needs elevation, so an
/// unelevated call says so instead of claiming the image is missing.
pub fn rescue_find() -> Value {
    let (found, note) = discover_rescue_sources();
    json!({
        "count": found.len(),
        "sources": found,
        "note": note.unwrap_or_else(|| {
            "best source first; run `rescue plan` to see the build steps".to_string()
        }),
    })
}

/// Build plan for a target. Pure: nothing is executed, and destructive steps are
/// marked needs_confirmation.
pub fn rescue_plan(target: &str, file: &str, drive: &str) -> Value {
    let t = match target {
        "boot-menu" | "boot_menu" | "bootmenu" => lifeboat_rescue::RescueTarget::BootMenu,
        "iso" => lifeboat_rescue::RescueTarget::Iso {
            file: file.to_string(),
        },
        "usb" => lifeboat_rescue::RescueTarget::Usb {
            drive: drive.to_string(),
        },
        other => {
            return json!({
                "error": format!("unknown target '{other}': use boot-menu, iso or usb")
            })
        }
    };
    if matches!(t, lifeboat_rescue::RescueTarget::Usb { .. }) && drive.trim().is_empty() {
        return json!({"error": "--target usb needs --drive <letter>"});
    }
    let (found, note) = discover_rescue_sources();
    let mut plan = lifeboat_rescue::plan_rescue(&t, found.first());
    if plan.source.is_none() {
        if let Some(n) = note {
            // Replace the generic "no image found" text with the real reason.
            plan.warnings = vec![n];
        }
    }
    json!({
        "plan": plan,
        "executed": false,
        "note": "plan only: LifeboatCraft never writes the BCD store or reformats a USB \
                 device without an explicit, confirmed call",
    })
}

/// Stage the discovered image into `dir`. Copies a file; changes no boot config.
pub fn rescue_stage(dir: &str) -> Value {
    let (found, note) = discover_rescue_sources();
    let Some(src) = found.first() else {
        return json!({
            "error": note.unwrap_or_else(|| "no WinRE or WinPE image found to stage".to_string())
        });
    };
    match lifeboat_rescue::stage_image(src, Path::new(dir)) {
        Ok(dest) => json!({
            "staged": dest,
            "source": src,
            "bytes": std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0),
        }),
        Err(e) => json!({"error": format!("staging failed: {e}")}),
    }
}

/// Boot-repair steps for a restored Windows. Plan only; nothing is executed.
pub fn rescue_boot_repair(windows: &str, esp: &str) -> Value {
    match lifeboat_rescue::boot_repair_plan(windows, esp) {
        Ok(steps) => json!({
            "steps": steps,
            "executed": false,
            "note": "plan only: run these from the rescue environment after the restore",
        }),
        Err(e) => json!({"error": e}),
    }
}

/// Boot-gate plan. Pure: validates and renders the VM script, writes nothing.
pub fn rescue_boot_gate_plan(
    workdir: &Path,
    vm: &str,
    memory_mb: u64,
    switch: &str,
    timeout_s: u64,
) -> Value {
    match lifeboat_rescue::bootgate::plan_boot_gate(workdir, vm, memory_mb, switch, timeout_s) {
        Ok(plan) => json!({"plan": plan, "executed": false}),
        Err(e) => json!({"error": e}),
    }
}

/// Knobs for the boot gate VM. Validated by `plan_boot_gate`.
pub struct BootGateOpts {
    pub vm: String,
    pub memory_mb: u64,
    pub switch: String,
    pub timeout_s: u64,
}

/// Boot-gate execute (CLI only): restore the image to `<workdir>/gate.vhdx`,
/// write the VM script beside it, run it, return its report. The VM part needs
/// elevation; without it the script reports access denied honestly.
pub fn rescue_boot_gate(
    image_path: &Path,
    store: &str,
    workdir: &Path,
    opts: &BootGateOpts,
    password_env: &str,
    backend_opts: &Opts,
) -> Value {
    let plan = match lifeboat_rescue::bootgate::plan_boot_gate(
        workdir,
        &opts.vm,
        opts.memory_mb,
        &opts.switch,
        opts.timeout_s,
    ) {
        Ok(p) => p,
        Err(e) => return json!({"error": e}),
    };
    if std::fs::create_dir_all(&plan.config.workdir).is_err() {
        return json!({"error": "cannot create workdir"});
    }
    // The gate needs a real VHDX container (partition table + NTFS), which is
    // what `image export` produces. A raw placed-bytes file is not attachable.
    let exp = image_export(
        image_path,
        store,
        &plan.config.vhdx_path,
        false,
        password_env,
        backend_opts,
    );
    if exp.get("error").is_some() {
        return exp;
    }
    let script_path = plan.config.workdir.join("boot-gate.ps1");
    if std::fs::write(&script_path, &plan.script).is_err() {
        return json!({"error": "cannot write gate script"});
    }
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path.to_string_lossy(),
        ])
        .output();
    match out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).to_string();
            json!({
                "vhdx": plan.config.vhdx_path,
                "vm": plan.config.vm_name,
                "exit": o.status.code(),
                "report": extract_gate_report(&stdout),
                "raw_tail": stdout.lines().rev().take(30).collect::<Vec<_>>(),
                "stderr_tail": stderr.lines().rev().take(10).collect::<Vec<_>>(),
            })
        }
        Err(e) => json!({"error": std::format!("cannot launch powershell: {e}")}),
    }
}

/// Pull the trailing JSON object out of gate stdout. The script prints event
/// lines first (one of which, `"vm_removed: True"`, is itself valid JSON as a
/// bare string), so scanning for the last parseable line grabs the wrong thing.
/// The report object is the final `{`...`}` block instead.
pub fn extract_gate_report(stdout: &str) -> Value {
    let lines: Vec<&str> = stdout.lines().collect();
    let start = lines.iter().rposition(|l| l.trim() == "{");
    let end = lines.iter().rposition(|l| l.trim() == "}");
    match (start, end) {
        (Some(s), Some(e)) if e >= s => {
            serde_json::from_str::<Value>(&lines[s..=e].join("\n")).unwrap_or(Value::Null)
        }
        _ => Value::Null,
    }
}

fn restore_target_from(
    to_file: Option<&Path>,
    to_device: Option<&str>,
    disk_id: &str,
) -> Result<lifeboat_win::RestoreTarget, Value> {
    match (to_file, to_device) {
        (Some(p), None) => Ok(lifeboat_win::RestoreTarget::File {
            path: p.to_path_buf(),
        }),
        (None, Some(dev)) => {
            if disk_id.trim().is_empty() {
                return Err(json!({"error": "--to-device needs --disk-id <id>"}));
            }
            Ok(lifeboat_win::RestoreTarget::Volume {
                device: dev.to_string(),
                disk_id: disk_id.to_string(),
            })
        }
        (Some(_), Some(_)) => Err(json!({"error": "pass --to-file or --to-device, not both"})),
        (None, None) => Err(json!({"error": "pass --to-file <path> or --to-device <path>"})),
    }
}

/// Show what a restore would write; touches nothing.
pub fn image_restore_plan(
    image_path: &Path,
    store: &str,
    to_file: Option<&Path>,
    to_device: Option<&str>,
    disk_id: &str,
    password_env: &str,
    opts: &Opts,
) -> Value {
    let image = match read_image_file(image_path) {
        Ok(i) => i,
        Err(e) => return json!({"error": e}),
    };
    let _store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let target = match restore_target_from(to_file, to_device, disk_id) {
        Ok(t) => t,
        Err(e) => return e,
    };
    match lifeboat_win::plan_restore(&image, &target) {
        Ok(plan) => json!({"plan": plan, "executed": false}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Write an image back. File targets are safe; device targets need a typed disk
/// id (typed twice on the CLI) plus the running-disk guard in the engine.
/// Arguments for `image restore` (bundled: clippy allows 7 args max).
pub struct RestoreArgs {
    pub image: PathBuf,
    pub store: String,
    pub to_file: Option<PathBuf>,
    pub to_device: Option<String>,
    pub disk_id: String,
    pub type_disk_id: String,
    pub password_env: String,
    pub delta: bool,
    pub opts: Opts,
}

pub fn image_restore(args: &RestoreArgs) -> Value {
    let image = match read_image_file(&args.image) {
        Ok(i) => i,
        Err(e) => return json!({"error": e}),
    };
    let store = match open_store(&args.store, &args.password_env, &args.opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    match (args.to_file.as_deref(), args.to_device.as_deref()) {
        (Some(p), None) => match lifeboat_win::restore_to_file(&image, &store, p, args.delta) {
            Ok(report) => json!({"restored": report.target_desc, "report": report}),
            Err(e) => json!({"error": e.to_string()}),
        },
        (None, Some(dev)) => {
            if args.disk_id.trim().is_empty() || args.type_disk_id.trim().is_empty() {
                return json!({"error": "--to-device needs --disk-id and --type-disk-id"});
            }
            if args.disk_id.trim() != args.type_disk_id.trim() {
                return json!({"error": "typed disk id does not match --disk-id; restore refused"});
            }
            match lifeboat_win::restore_to_volume(
                &image,
                &store,
                dev,
                args.disk_id.trim(),
                args.delta,
            ) {
                Ok(report) => json!({"restored": report.target_desc, "report": report}),
                Err(e) => json!({"error": e.to_string()}),
            }
        }
        (Some(_), Some(_)) => json!({"error": "pass --to-file or --to-device, not both"}),
        (None, None) => json!({"error": "pass --to-file <path> or --to-device <path>"}),
    }
}

/// Clone target shared by plan and apply.
fn clone_target_from(
    to_file: Option<&Path>,
    to_device: Option<&str>,
    disk_id: &str,
) -> Result<lifeboat_win::CloneTarget, Value> {
    match (to_file, to_device) {
        (Some(p), None) => Ok(lifeboat_win::CloneTarget::File {
            path: p.to_path_buf(),
        }),
        (None, Some(dev)) => {
            if disk_id.trim().is_empty() {
                return Err(json!({"error": "--to-device needs --disk-id <id>"}));
            }
            Ok(lifeboat_win::CloneTarget::Volume {
                device: dev.to_string(),
                disk_id: disk_id.to_string(),
            })
        }
        (Some(_), Some(_)) => Err(json!({"error": "pass --to-file or --to-device, not both"})),
        (None, None) => Err(json!({"error": "pass --to-file <path> or --to-device <path>"})),
    }
}

/// Show what a clone would copy; touches nothing.
pub fn clone_plan(
    source: &str,
    to_file: Option<&Path>,
    to_device: Option<&str>,
    disk_id: &str,
    delta: bool,
) -> Value {
    let target = match clone_target_from(to_file, to_device, disk_id) {
        Ok(t) => t,
        Err(e) => return e,
    };
    match lifeboat_win::plan_clone(source, &target, delta) {
        Ok(plan) => json!({"plan": plan, "executed": false}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Copy a volume's used blocks. File targets are safe; device targets need a
/// typed disk id (typed twice on the CLI) plus the running-disk guard.
pub fn clone_apply(
    source: &str,
    to_file: Option<&Path>,
    to_device: Option<&str>,
    disk_id: &str,
    type_disk_id: &str,
    delta: bool,
) -> Value {
    match (to_file, to_device) {
        (Some(p), None) => match lifeboat_win::clone_to_file(source, p, delta) {
            Ok(report) => json!({"cloned": report.target_desc, "report": report}),
            Err(e) => json!({"error": e.to_string()}),
        },
        (None, Some(dev)) => {
            if disk_id.trim().is_empty() || type_disk_id.trim().is_empty() {
                return json!({"error": "--to-device needs --disk-id and --type-disk-id"});
            }
            if disk_id.trim() != type_disk_id.trim() {
                return json!({"error": "typed disk id does not match --disk-id; clone refused"});
            }
            match lifeboat_win::clone_to_volume(source, dev, disk_id.trim(), delta) {
                Ok(report) => json!({"cloned": report.target_desc.clone(), "report": report}),
                Err(e) => json!({"error": e.to_string()}),
            }
        }
        (Some(_), Some(_)) => json!({"error": "pass --to-file or --to-device, not both"}),
        (None, None) => json!({"error": "pass --to-file <path> or --to-device <path>"}),
    }
}

/// Partition-table convert plan. Reads the file, writes nothing.
pub fn partition_convert_plan(file: &Path, to: &str) -> Value {
    let r = match to {
        "gpt" => lifeboat_win::plan_convert_to_gpt(file),
        "mbr" => lifeboat_win::plan_convert_to_mbr(file),
        other => {
            return json!({"error": format!("unknown target '{other}': use gpt or mbr")});
        }
    };
    match r {
        Ok(plan) => json!({"plan": plan, "executed": false}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Convert MBR<->GPT in place on a file.
pub fn partition_convert(file: &Path, to: &str) -> Value {
    let r = match to {
        "gpt" => lifeboat_win::convert_to_gpt(file),
        "mbr" => lifeboat_win::convert_to_mbr(file),
        other => {
            return json!({"error": format!("unknown target '{other}': use gpt or mbr")});
        }
    };
    match r {
        Ok(report) => json!({"converted": report.file.clone(), "report": report}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Resize plan. Reads the file, writes nothing.
pub fn partition_resize_plan(file: &Path, index: usize) -> Value {
    match lifeboat_win::plan_resize_to_end(file, index) {
        Ok(plan) => json!({"plan": plan, "executed": false}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

/// Grow a partition entry to the end of usable space (table-level only).
pub fn partition_resize(file: &Path, index: usize) -> Value {
    match lifeboat_win::resize_to_end(file, index) {
        Ok(report) => json!({"resized": report.file.clone(), "report": report}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn check_device_target(device: &str, disk_id: &str, type_disk_id: &str) -> Result<String, Value> {
    if device.trim().is_empty() {
        return Err(json!({"error": "pass --file <path> or --device <path>"}));
    }
    if disk_id.trim().is_empty() || type_disk_id.trim().is_empty() {
        return Err(json!({"error": "--device needs --disk-id and --type-disk-id"}));
    }
    if disk_id.trim() != type_disk_id.trim() {
        return Err(json!({"error": "typed disk id does not match --disk-id; refused"}));
    }
    Ok(disk_id.trim().to_string())
}

/// Convert on a file or, with a typed disk id, on a raw device.
pub fn partition_convert_target(
    file: Option<&Path>,
    device: &str,
    to: &str,
    disk_id: &str,
    type_disk_id: &str,
) -> Value {
    if !device.trim().is_empty() {
        let id = match check_device_target(device, disk_id, type_disk_id) {
            Ok(id) => id,
            Err(e) => return e,
        };
        let r = match to {
            "gpt" => lifeboat_win::convert_device_to_gpt(Path::new(device), &id),
            "mbr" => lifeboat_win::convert_device_to_mbr(Path::new(device), &id),
            other => {
                return json!({"error": format!("unknown target '{other}': use gpt or mbr")});
            }
        };
        return match r {
            Ok(report) => json!({"converted": report.file.clone(), "report": report}),
            Err(e) => json!({"error": e.to_string()}),
        };
    }
    match file {
        Some(f) => partition_convert(f, to),
        None => json!({"error": "pass --file <path> or --device <path>"}),
    }
}

/// Resize on a file or, with a typed disk id, on a raw device.
pub fn partition_resize_target(
    file: Option<&Path>,
    index: usize,
    device: &str,
    disk_id: &str,
    type_disk_id: &str,
) -> Value {
    if !device.trim().is_empty() {
        let id = match check_device_target(device, disk_id, type_disk_id) {
            Ok(id) => id,
            Err(e) => return e,
        };
        return match lifeboat_win::resize_device(Path::new(device), index, &id) {
            Ok(report) => json!({"resized": report.file.clone(), "report": report}),
            Err(e) => json!({"error": e.to_string()}),
        };
    }
    match file {
        Some(f) => partition_resize(f, index),
        None => json!({"error": "pass --file <path> or --device <path>"}),
    }
}

/// List driver packages under a directory. Read-only.
pub fn driver_list(dir: &Path) -> Value {
    match lifeboat_rescue::drivers::list_drivers(dir) {
        Ok(pkgs) => json!({
            "count": pkgs.len(),
            "packages": pkgs.iter().take(200).collect::<Vec<_>>(),
            "truncated": pkgs.len() > 200,
        }),
        Err(e) => json!({"error": e}),
    }
}

/// DISM injection plan for an offline Windows. Pure; never executes.
pub fn driver_inject_plan(windows: &Path, drivers: &Path) -> Value {
    match lifeboat_rescue::drivers::plan_inject(windows, drivers) {
        Ok(plan) => json!({"plan": plan, "executed": false}),
        Err(e) => json!({"error": e}),
    }
}

/// Inject drivers via DISM (CLI only). Refuses the running Windows; DISM
/// itself needs elevation, and its stderr is reported honestly on failure.
pub fn driver_inject(windows: &Path, drivers: &Path, force_unsigned: bool) -> Value {
    let plan = match lifeboat_rescue::drivers::plan_inject(windows, drivers) {
        Ok(p) => p,
        Err(e) => return json!({"error": e}),
    };
    let mut args = plan.dism_args.clone();
    if force_unsigned {
        args.push("/ForceUnsigned".to_string());
    }
    let out = std::process::Command::new("dism.exe").args(&args).output();
    match out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).to_string();
            json!({
                "exit": o.status.code(),
                "success": o.status.success(),
                "packages": plan.packages,
                "stdout_tail": stdout.lines().rev().take(20).collect::<Vec<_>>(),
                "stderr_tail": stderr.lines().rev().take(10).collect::<Vec<_>>(),
            })
        }
        Err(e) => json!({"error": std::format!("cannot launch dism.exe: {e}")}),
    }
}

fn image_system(
    out_dir: &Path,
    store: &str,
    disk: Option<u32>,
    password_env: &str,
    allow_large: bool,
    opts: &Opts,
) -> Value {
    let store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let max = if allow_large {
        u64::MAX
    } else {
        lifeboat_win::MAX_IMAGE_BYTES_DEFAULT
    };
    match lifeboat_win::image_system(out_dir, &store, disk, max, allow_large) {
        Ok(manifest) => json!({"system_image": manifest}),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn volume_snapshot(volume: &str) -> Value {
    match lifeboat_win::vss_snapshot(volume) {
        Ok(device) => json!({
            "device": device,
            "note": "Non-persistent snapshot deleted on drop; use image from-volume for a real capture.",
        }),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn volume_bitmap(volume: &str, max_runs: usize) -> Value {
    match lifeboat_win::used_runs(volume) {
        Ok(runs) => {
            let allocated: u64 = runs.iter().map(|(_, l)| l).sum();
            let shown: Vec<(u64, u64)> = runs.into_iter().take(max_runs.max(1)).collect();
            json!({
                "runs_total": shown.len(),
                "allocated_clusters": allocated,
                "runs": shown.iter().map(|(s, l)| serde_json::json!({"start_lcn": s, "len": l})).collect::<Vec<_>>(),
            })
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn image_from_volume(
    volume: &str,
    store: &str,
    out: &Path,
    allow_large: bool,
    password_env: &str,
    opts: &Opts,
) -> Value {
    let store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let max = if allow_large {
        u64::MAX
    } else {
        lifeboat_win::MAX_IMAGE_BYTES_DEFAULT
    };
    match lifeboat_win::image_volume(
        volume,
        &store,
        lifeboat_image::ImageKind::Full,
        max,
        allow_large,
    ) {
        Ok(image) => {
            let text = serde_json::to_string_pretty(&image).unwrap_or_else(|_| "{}".to_string());
            match std::fs::write(out, &text) {
                Ok(()) => json!({
                    "image": image.header,
                    "chunks": image.chunks.len(),
                    "descriptor": out.to_string_lossy(),
                }),
                Err(e) => json!({"error": std::format!("write descriptor: {e}")}),
            }
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn image_export(
    image_path: &Path,
    store: &str,
    out: &Path,
    allow_large: bool,
    password_env: &str,
    opts: &Opts,
) -> Value {
    let image = match read_image_file(image_path) {
        Ok(i) => i,
        Err(e) => return json!({"error": e}),
    };
    let store = match open_store(store, password_env, opts) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let max = if allow_large {
        u64::MAX
    } else {
        lifeboat_vhdx::EXPORT_SIZE_CAP_DEFAULT
    };
    match lifeboat_vhdx::export_image(&image, &store, out, max) {
        Ok(stats) => json!({"exported": stats}),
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
            {"name": "backup_files", "description": "Snapshot a directory into a rustic repo (local or URL + opts). Args: {bundle, path, repo, password_env, opts?, confirm}."},
            {"name": "repo_bundles", "description": "List shipped rule bundles."},
            {"name": "repo_init", "description": "Init an encrypted repo (local path/UNC or opendal:/rclone:/rest: URL + opts). Args: {repo, password_env, opts?, confirm}."},
            {"name": "repo_snapshots", "description": "List snapshots (local or URL + opts). Args: {repo, password_env, opts?}."},
            {"name": "repo_restore", "description": "Restore a snapshot into an empty dir (local or URL + opts). Args: {repo, snapshot, to, password_env, opts?, confirm}."},
            {"name": "repo_check", "description": "Verify a repo (local or URL + opts). Args: {repo, password_env, opts?}."},
            {"name": "repo_forget", "description": "Keep newest N snapshots (local or URL + opts). Args: {repo, keep_last?, password_env, opts?, confirm}."},
            {"name": "image_create", "description": "Image a dir (full|incremental|differential + parent). Store: local path or opendal: URL + opts. Args: {from, store, out, password_env?, kind?, parent?, opts?, confirm}."},
            {"name": "image_forget", "description": "Keep newest N descriptors + GC unreferenced chunks (local or remote store). Args: {dir, store, keep_last?, password_env?, opts?, confirm}."},
            {"name": "image_check", "description": "Re-hash every chunk (local or remote store). Args: {image, store, password_env?, opts?}."},
            {"name": "image_from_volume", "description": "VSS-snapshot a drive and image used clusters (needs elevation). Store: local or opendal: URL + opts. Args: {volume, store, out, allow_large?, password_env?, opts?, confirm}."},
            {"name": "image_export", "description": "Export an image as mountable dynamic VHDX (local or remote store). Args: {image, store, out, allow_large?, password_env?, opts?, confirm}."},
            {"name": "volume_snapshot", "description": "Create a VSS snapshot (proof only, deleted on exit; needs elevation). Args: {volume, confirm}."},
            {"name": "volume_bitmap", "description": "List allocated cluster runs (needs elevation). Args: {volume, max_runs?}."},
            {"name": "system_describe", "description": "Show disks, partitions and roles (needs elevation for handles). Args: {}."},
            {"name": "image_system", "description": "Image the boot set (ESP+MSR+Windows) of a disk (needs elevation). Store: local or opendal: URL + opts. Args: {out_dir, store, disk?, password_env?, allow_large?, opts?, confirm}."},
            {"name": "schedule_add", "description": "Add a scheduled task (prints schtasks line, registers nothing). Backend opts stored on the task. Args: {name, kind?, source, target, password_env?, every?, day?, at?, opts?, confirm}."},
            {"name": "schedule_list", "description": "List scheduled tasks. Args: {}."},
            {"name": "schedule_rm", "description": "Remove a scheduled task. Args: {id, confirm}."},
            {"name": "schedule_run_due", "description": "Show due tasks, or with execute+confirm run them. Args: {execute?, confirm?}."},
            {"name": "rescue_find", "description": "List usable WinRE/WinPE images (validates the WIM header). Args: {}."},
            {"name": "rescue_plan", "description": "Print the rescue build plan for a target; executes nothing. Args: {target?, file?, drive?}."},
            {"name": "rescue_stage", "description": "Copy the discovered image into a staging dir (no boot changes). Args: {dir, confirm}."},
            {"name": "rescue_boot_repair", "description": "Print boot-repair steps for a restored Windows; executes nothing. Args: {windows, esp}."},
            {"name": "rescue_boot_gate_plan", "description": "Validate and render the Hyper-V gate (VM script); writes nothing. Args: {workdir, vm?, memory_mb?, switch?, timeout_s?}."},
            {"name": "clone_plan", "description": "Show what a clone would copy; touches nothing. Args: {source, to_file?, to_device?, disk_id?, delta?}."},
            {"name": "partition_convert_plan", "description": "Show what an MBR<->GPT conversion would do; reads the file, writes nothing. Args: {file, to}."},
            {"name": "partition_resize_plan", "description": "Show what growing a partition to the end would do; writes nothing. Args: {file, index?}."},
            {"name": "driver_list", "description": "List driver packages (.inf) under a directory. Args: {dir}."},
            {"name": "driver_inject_plan", "description": "Show the DISM injection step for an offline Windows; executes nothing. Args: {windows, drivers}."},
            {"name": "image_restore_plan", "description": "Show what a restore would write; touches nothing (local or remote store). Args: {image, store, to_file?, to_device?, disk_id?, password_env?, opts?}."},
        ]
    })
}

fn call_tool(name: &str, args: &Value) -> Value {
    // Mutating tools require explicit {"confirm": true}. Read-only tools do not.
    // (CLI callers are interactive and never gated.)
    const NEEDS_CONFIRM: &[&str] = &[
        "backup_files",
        "backup.files",
        "repo_init",
        "repo.init",
        "repo_restore",
        "repo.restore",
        "repo_forget",
        "repo.forget",
        "image_create",
        "image.create",
        "image_from_volume",
        "image.from_volume",
        "image_export",
        "image.export",
        "image_forget",
        "image.forget",
        "volume_snapshot",
        "volume.snapshot",
        "image_system",
        "image.system",
        "schedule_add",
        "schedule.add",
        "schedule_rm",
        "schedule.rm",
        "rescue_stage",
        "rescue.stage",
    ];
    if NEEDS_CONFIRM.contains(&name) {
        if let Some(e) = need_confirm(args, name) {
            return e;
        }
    }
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
        "backup_files" | "backup.files" => {
            let password_env = arg_str(args, "password_env", "");
            match read_password(&password_env) {
                Ok(pw) => match arg_opts(args) {
                    Ok(opts) => backup_files(
                        &arg_str(args, "bundle", "dev-repo-farm"),
                        &PathBuf::from(arg_str(args, "path", ".")),
                        &arg_str(args, "repo", "."),
                        &pw,
                        &opts,
                    ),
                    Err(e) => e,
                },
                Err(e) => e,
            }
        }
        "repo_init" | "repo.init" => match read_password(&arg_str(args, "password_env", "")) {
            Ok(pw) => match arg_opts(args) {
                Ok(opts) => repo_init(&arg_str(args, "repo", "."), &pw, &opts),
                Err(e) => e,
            },
            Err(e) => e,
        },
        "repo_snapshots" | "repo.snapshots" => {
            match read_password(&arg_str(args, "password_env", "")) {
                Ok(pw) => match arg_opts(args) {
                    Ok(opts) => repo_snapshots(&arg_str(args, "repo", "."), &pw, &opts),
                    Err(e) => e,
                },
                Err(e) => e,
            }
        }
        "repo_restore" | "repo.restore" => {
            match read_password(&arg_str(args, "password_env", "")) {
                Ok(pw) => match arg_opts(args) {
                    Ok(opts) => repo_restore(
                        &arg_str(args, "repo", "."),
                        &pw,
                        &arg_str(args, "snapshot", "latest"),
                        &PathBuf::from(arg_str(args, "to", ".")),
                        &opts,
                    ),
                    Err(e) => e,
                },
                Err(e) => e,
            }
        }
        "repo_check" | "repo.check" => match read_password(&arg_str(args, "password_env", "")) {
            Ok(pw) => match arg_opts(args) {
                Ok(opts) => repo_check(&arg_str(args, "repo", "."), &pw, &opts),
                Err(e) => e,
            },
            Err(e) => e,
        },
        "repo_forget" | "repo.forget" => match read_password(&arg_str(args, "password_env", "")) {
            Ok(pw) => match arg_opts(args) {
                Ok(opts) => repo_forget(
                    &arg_str(args, "repo", "."),
                    &pw,
                    args.get("keep_last").and_then(|k| k.as_u64()).unwrap_or(5) as usize,
                    &opts,
                ),
                Err(e) => e,
            },
            Err(e) => e,
        },
        "image_create" | "image.create" => match arg_opts(args) {
            Ok(opts) => image_create(
                &PathBuf::from(arg_str(args, "from", ".")),
                &arg_str(args, "store", "."),
                &PathBuf::from(arg_str(args, "out", "image.json")),
                &arg_str(args, "password_env", ""),
                &arg_str(args, "kind", "full"),
                args.get("parent")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from)
                    .as_deref(),
                &opts,
            ),
            Err(e) => e,
        },
        "image_forget" | "image.forget" => match arg_opts(args) {
            Ok(opts) => image_forget(
                &PathBuf::from(arg_str(args, "dir", ".")),
                &arg_str(args, "store", "."),
                args.get("keep_last").and_then(|v| v.as_u64()).unwrap_or(3) as usize,
                &arg_str(args, "password_env", ""),
                &opts,
            ),
            Err(e) => e,
        },
        "image_check" | "image.check" => match arg_opts(args) {
            Ok(opts) => image_check(
                &PathBuf::from(arg_str(args, "image", ".")),
                &arg_str(args, "store", "."),
                &arg_str(args, "password_env", ""),
                &opts,
            ),
            Err(e) => e,
        },
        "image_from_volume" | "image.from_volume" => match arg_opts(args) {
            Ok(opts) => image_from_volume(
                &arg_str(args, "volume", "C:"),
                &arg_str(args, "store", "."),
                &PathBuf::from(arg_str(args, "out", "volume.image.json")),
                args.get("allow_large")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                &arg_str(args, "password_env", ""),
                &opts,
            ),
            Err(e) => e,
        },
        "image_export" | "image.export" => match arg_opts(args) {
            Ok(opts) => image_export(
                &PathBuf::from(arg_str(args, "image", ".")),
                &arg_str(args, "store", "."),
                &PathBuf::from(arg_str(args, "out", "export.vhdx")),
                args.get("allow_large")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                &arg_str(args, "password_env", ""),
                &opts,
            ),
            Err(e) => e,
        },
        "volume_snapshot" | "volume.snapshot" => volume_snapshot(&arg_str(args, "volume", "C:")),
        "volume_bitmap" | "volume.bitmap" => volume_bitmap(
            &arg_str(args, "volume", "C:"),
            args.get("max_runs").and_then(|v| v.as_u64()).unwrap_or(20) as usize,
        ),
        "system_describe" | "system.describe" => system_describe(),
        "image_system" | "image.system" => match arg_opts(args) {
            Ok(opts) => image_system(
                &PathBuf::from(arg_str(args, "out_dir", "system-image")),
                &arg_str(args, "store", "."),
                args.get("disk").and_then(|v| v.as_u64()).map(|d| d as u32),
                &arg_str(args, "password_env", ""),
                args.get("allow_large")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                &opts,
            ),
            Err(e) => e,
        },
        "schedule_add" | "schedule.add" => match arg_opts(args) {
            Ok(opts) => schedule_add(
                &arg_str(args, "name", ""),
                &arg_str(args, "kind", "image"),
                &PathBuf::from(arg_str(args, "source", ".")),
                &PathBuf::from(arg_str(args, "target", ".")),
                &arg_str(args, "password_env", ""),
                &arg_str(args, "every", "daily"),
                &arg_str(args, "day", ""),
                &arg_str(args, "at", "02:00"),
                &opts,
            ),
            Err(e) => e,
        },
        "schedule_list" | "schedule.list" => schedule_list(),
        "schedule_rm" | "schedule.rm" => schedule_rm(&arg_str(args, "id", "")),
        "schedule_run_due" | "schedule.run_due" => {
            let execute = args
                .get("execute")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if execute {
                if let Some(e) = need_confirm(args, "schedule_run_due") {
                    return e;
                }
            }
            schedule_run_due(execute)
        }
        "rescue_find" | "rescue.find" => rescue_find(),
        "rescue_plan" | "rescue.plan" => {
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .unwrap_or("boot-menu");
            let file = args
                .get("file")
                .and_then(|v| v.as_str())
                .unwrap_or("lifeboat-rescue.iso");
            let drive = args.get("drive").and_then(|v| v.as_str()).unwrap_or("");
            rescue_plan(target, file, drive)
        }
        "rescue_stage" | "rescue.stage" => {
            let dir = args
                .get("dir")
                .and_then(|v| v.as_str())
                .unwrap_or(r"C:\Lifeboat\Rescue");
            rescue_stage(dir)
        }
        "rescue_boot_repair" | "rescue.boot_repair" => {
            rescue_boot_repair(&arg_str(args, "windows", ""), &arg_str(args, "esp", ""))
        }
        "rescue_boot_gate_plan" | "rescue.boot_gate_plan" => rescue_boot_gate_plan(
            &PathBuf::from(arg_str(args, "workdir", r"C:\Temp\lb-gate")),
            &arg_str(args, "vm", "run-01"),
            args.get("memory_mb")
                .and_then(|v| v.as_u64())
                .unwrap_or(2048),
            &arg_str(args, "switch", "Default Switch"),
            args.get("timeout_s")
                .and_then(|v| v.as_u64())
                .unwrap_or(120),
        ),
        // No MCP execute path for the gate: starting VMs from an agent session
        // is outside the safety model. Use the CLI (`rescue boot-gate --execute`).
        "clone_plan" | "clone.plan" => {
            let to_file = args
                .get("to_file")
                .and_then(|v| v.as_str())
                .map(PathBuf::from);
            clone_plan(
                &arg_str(args, "source", ""),
                to_file.as_deref(),
                args.get("to_device").and_then(|v| v.as_str()),
                &arg_str(args, "disk_id", ""),
                args.get("delta").and_then(|v| v.as_bool()).unwrap_or(false),
            )
        }
        // MCP plans clones but never executes them: a volume write from an
        // agent session is outside the safety model. Use the CLI (`clone apply`).
        "partition_convert_plan" | "partition.convert_plan" => partition_convert_plan(
            &PathBuf::from(arg_str(args, "file", "")),
            &arg_str(args, "to", ""),
        ),
        "partition_resize_plan" | "partition.resize_plan" => partition_resize_plan(
            &PathBuf::from(arg_str(args, "file", "")),
            args.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        ),
        // MCP plans table edits but never executes them, same rule as restores
        // and clones. Use the CLI (`partition convert|resize`).
        "driver_list" | "driver.list" => driver_list(&PathBuf::from(arg_str(args, "dir", ""))),
        "driver_inject_plan" | "driver.inject_plan" => driver_inject_plan(
            &PathBuf::from(arg_str(args, "windows", "")),
            &PathBuf::from(arg_str(args, "drivers", "")),
        ),
        // MCP plans injections but never executes them: DISM writes to an
        // offline image from an agent session is outside the safety model.
        "image_restore_plan" | "image.restore_plan" => match arg_opts(args) {
            Ok(opts) => {
                let to_file = args
                    .get("to_file")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                image_restore_plan(
                    &PathBuf::from(arg_str(args, "image", ".")),
                    &arg_str(args, "store", "."),
                    to_file.as_deref(),
                    args.get("to_device").and_then(|v| v.as_str()),
                    &arg_str(args, "disk_id", ""),
                    &arg_str(args, "password_env", ""),
                    &opts,
                )
            }
            Err(e) => e,
        },
        // MCP plans restores but never executes them: a volume write from an
        // agent session is outside the safety model, so this entry point is
        // deliberately absent here. Use image_restore_plan, or run the CLI
        // (`image restore`) interactively with a typed disk id.
        "repo_bundles" | "repo.bundles" => repo_bundles(),
        _ => lifeboat_core::dispatch(name),
    }
}

/// Newest MCP revision this server speaks.
const PROTOCOL_VERSION: &str = "2026-07-28";
/// Revisions this server can answer in. On `initialize` the client's requested version is
/// echoed when listed, else [`PROTOCOL_VERSION`] (MCP version negotiation, as in devcraft).
/// Claude Code rejected a fixed 2026-07-28 reply ("protocol version is not supported"), BUG-098.
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    PROTOCOL_VERSION,
    "2025-11-25",
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
];

fn negotiate_protocol(params: Option<&serde_json::Value>) -> &'static str {
    let asked = params
        .and_then(|p| p.get("protocolVersion"))
        .and_then(serde_json::Value::as_str);
    SUPPORTED_PROTOCOL_VERSIONS
        .iter()
        .copied()
        .find(|v| Some(*v) == asked)
        .unwrap_or(PROTOCOL_VERSION)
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
                "result": {"protocolVersion": negotiate_protocol(req.get("params")), "capabilities": {"tools": {}}, "serverInfo": {"name": "lifeboat-mcp", "version": env!("CARGO_PKG_VERSION")}}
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
            BackupCmd::Files {
                bundle,
                path,
                repo,
                password_env,
                opt,
            } => match read_password(&password_env) {
                Ok(pw) => match parse_opts(&opt) {
                    Ok(opts) => print_json(&backup_files(&bundle, &path, &repo, &pw, &opts)),
                    Err(e) => print_json(&e),
                },
                Err(e) => print_json(&e),
            },
        },
        Cmd::Repo { cmd } => match cmd {
            RepoCmd::Bundles => print_json(&repo_bundles()),
            RepoCmd::Init {
                repo,
                password_env,
                opt,
            } => match read_password(&password_env) {
                Ok(pw) => match parse_opts(&opt) {
                    Ok(opts) => print_json(&repo_init(&repo, &pw, &opts)),
                    Err(e) => print_json(&e),
                },
                Err(e) => print_json(&e),
            },
            RepoCmd::Snapshots {
                repo,
                password_env,
                opt,
            } => match read_password(&password_env) {
                Ok(pw) => match parse_opts(&opt) {
                    Ok(opts) => print_json(&repo_snapshots(&repo, &pw, &opts)),
                    Err(e) => print_json(&e),
                },
                Err(e) => print_json(&e),
            },
            RepoCmd::Restore {
                repo,
                snapshot,
                to,
                password_env,
                opt,
            } => match read_password(&password_env) {
                Ok(pw) => match parse_opts(&opt) {
                    Ok(opts) => print_json(&repo_restore(&repo, &pw, &snapshot, &to, &opts)),
                    Err(e) => print_json(&e),
                },
                Err(e) => print_json(&e),
            },
            RepoCmd::Check {
                repo,
                password_env,
                opt,
            } => match read_password(&password_env) {
                Ok(pw) => match parse_opts(&opt) {
                    Ok(opts) => print_json(&repo_check(&repo, &pw, &opts)),
                    Err(e) => print_json(&e),
                },
                Err(e) => print_json(&e),
            },
            RepoCmd::Forget {
                repo,
                keep_last,
                password_env,
                opt,
            } => match read_password(&password_env) {
                Ok(pw) => match parse_opts(&opt) {
                    Ok(opts) => print_json(&repo_forget(&repo, &pw, keep_last, &opts)),
                    Err(e) => print_json(&e),
                },
                Err(e) => print_json(&e),
            },
        },
        Cmd::Image { cmd } => match cmd {
            ImageCmd::Create {
                from,
                store,
                out,
                password_env,
                kind,
                parent,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_create(
                    &from,
                    &store,
                    &out,
                    &password_env,
                    &kind,
                    parent.as_deref(),
                    &opts,
                )),
                Err(e) => print_json(&e),
            },
            ImageCmd::Forget {
                dir,
                store,
                keep_last,
                password_env,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => {
                    print_json(&image_forget(&dir, &store, keep_last, &password_env, &opts))
                }
                Err(e) => print_json(&e),
            },
            ImageCmd::Check {
                image,
                store,
                password_env,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_check(&image, &store, &password_env, &opts)),
                Err(e) => print_json(&e),
            },
            ImageCmd::FromVolume {
                volume,
                store,
                out,
                allow_large,
                password_env,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_from_volume(
                    &volume,
                    &store,
                    &out,
                    allow_large,
                    &password_env,
                    &opts,
                )),
                Err(e) => print_json(&e),
            },
            ImageCmd::Export {
                image,
                store,
                out,
                allow_large,
                password_env,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_export(
                    &image,
                    &store,
                    &out,
                    allow_large,
                    &password_env,
                    &opts,
                )),
                Err(e) => print_json(&e),
            },
            ImageCmd::System {
                out_dir,
                store,
                disk,
                password_env,
                allow_large,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_system(
                    &out_dir,
                    &store,
                    disk,
                    &password_env,
                    allow_large,
                    &opts,
                )),
                Err(e) => print_json(&e),
            },
            ImageCmd::RestorePlan {
                image,
                store,
                to_file,
                to_device,
                disk_id,
                password_env,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_restore_plan(
                    &image,
                    &store,
                    to_file.as_deref(),
                    to_device.as_deref(),
                    &disk_id,
                    &password_env,
                    &opts,
                )),
                Err(e) => print_json(&e),
            },
            ImageCmd::Restore {
                image,
                store,
                to_file,
                to_device,
                disk_id,
                type_disk_id,
                delta,
                password_env,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&image_restore(&RestoreArgs {
                    image,
                    store,
                    to_file,
                    to_device,
                    disk_id,
                    type_disk_id,
                    password_env,
                    delta,
                    opts,
                })),
                Err(e) => print_json(&e),
            },
        },
        Cmd::Volume { cmd } => match cmd {
            VolumeCmd::Snapshot { volume } => print_json(&volume_snapshot(&volume)),
            VolumeCmd::Bitmap { volume, max_runs } => print_json(&volume_bitmap(&volume, max_runs)),
        },
        Cmd::System { cmd } => match cmd {
            SystemCmd::Describe => print_json(&system_describe()),
        },
        Cmd::Rescue { cmd } => match cmd {
            RescueCmd::Find => print_json(&rescue_find()),
            RescueCmd::Plan {
                target,
                file,
                drive,
            } => print_json(&rescue_plan(&target, &file, &drive)),
            RescueCmd::Stage { dir } => print_json(&rescue_stage(&dir)),
            RescueCmd::BootRepair { windows, esp } => {
                print_json(&rescue_boot_repair(&windows, &esp))
            }
            RescueCmd::BootGate {
                image,
                store,
                workdir,
                vm,
                memory_mb,
                switch,
                timeout_s,
                execute,
                password_env,
                opt,
            } => {
                if execute {
                    let gopts = BootGateOpts {
                        vm,
                        memory_mb,
                        switch,
                        timeout_s,
                    };
                    match parse_opts(&opt) {
                        Ok(backend_opts) => print_json(&rescue_boot_gate(
                            &image,
                            &store,
                            &workdir,
                            &gopts,
                            &password_env,
                            &backend_opts,
                        )),
                        Err(e) => print_json(&e),
                    }
                } else {
                    print_json(&rescue_boot_gate_plan(
                        &workdir, &vm, memory_mb, &switch, timeout_s,
                    ))
                }
            }
        },
        Cmd::Partition { cmd } => match cmd {
            PartitionCmd::ConvertPlan { file, to } => {
                print_json(&partition_convert_plan(&file, &to))
            }
            PartitionCmd::Convert {
                file,
                device,
                to,
                disk_id,
                type_disk_id,
            } => print_json(&partition_convert_target(
                file.as_deref(),
                &device,
                &to,
                &disk_id,
                &type_disk_id,
            )),
            PartitionCmd::ResizePlan { file, index } => {
                print_json(&partition_resize_plan(&file, index))
            }
            PartitionCmd::Resize {
                file,
                index,
                device,
                disk_id,
                type_disk_id,
            } => print_json(&partition_resize_target(
                file.as_deref(),
                index,
                &device,
                &disk_id,
                &type_disk_id,
            )),
        },
        Cmd::Driver { cmd } => match cmd {
            DriverCmd::List { dir } => print_json(&driver_list(&dir)),
            DriverCmd::InjectPlan { windows, drivers } => {
                print_json(&driver_inject_plan(&windows, &drivers))
            }
            DriverCmd::Inject {
                windows,
                drivers,
                force_unsigned,
            } => print_json(&driver_inject(&windows, &drivers, force_unsigned)),
        },
        Cmd::Schedule { cmd } => match cmd {
            ScheduleCmd::Add {
                name,
                kind,
                source,
                target,
                password_env,
                every,
                day,
                at,
                opt,
            } => match parse_opts(&opt) {
                Ok(opts) => print_json(&schedule_add(
                    &name,
                    &kind,
                    &source,
                    &target,
                    &password_env,
                    &every,
                    &day,
                    &at,
                    &opts,
                )),
                Err(e) => print_json(&e),
            },
            ScheduleCmd::List => print_json(&schedule_list()),
            ScheduleCmd::Rm { id } => print_json(&schedule_rm(&id)),
            ScheduleCmd::RunDue { execute } => print_json(&schedule_run_due(execute)),
        },
        Cmd::Clone { cmd } => match cmd {
            CloneCmd::Plan {
                source,
                to_file,
                to_device,
                disk_id,
                delta,
            } => print_json(&clone_plan(
                &source,
                to_file.as_deref(),
                to_device.as_deref(),
                &disk_id,
                delta,
            )),
            CloneCmd::Apply {
                source,
                to_file,
                to_device,
                disk_id,
                type_disk_id,
                delta,
            } => print_json(&clone_apply(
                &source,
                to_file.as_deref(),
                to_device.as_deref(),
                &disk_id,
                &type_disk_id,
                delta,
            )),
        },
        Cmd::Mcp => run_mcp_stdio(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn empty_opts() -> Opts {
        Opts::new()
    }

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

    #[test]
    fn password_env_must_be_set() {
        assert!(read_password("").is_err());
        assert!(read_password("LIFEBOAT_DEFINITELY_UNSET_VAR_XYZ").is_err());
    }

    #[test]
    fn mcp_file_tools_refuse_without_password() {
        let args = serde_json::json!({"repo": "D:/nope", "password_env": ""});
        assert!(call_tool("repo_init", &args).get("error").is_some());
        assert!(call_tool("repo_snapshots", &args).get("error").is_some());
        assert!(call_tool("backup_files", &args).get("error").is_some());
    }

    #[test]
    fn mcp_tools_list_covers_file_repo() {
        let v = tools_list();
        let names: Vec<&str> = v
            .get("tools")
            .and_then(|t| t.as_array())
            .unwrap()
            .iter()
            .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
            .collect();
        for want in [
            "backup_files",
            "repo_init",
            "repo_snapshots",
            "repo_restore",
            "repo_check",
            "repo_forget",
            "image_create",
            "image_forget",
            "image_check",
            "image_from_volume",
            "image_export",
            "volume_snapshot",
            "volume_bitmap",
        ] {
            assert!(names.contains(&want), "{names:?}");
        }
    }

    #[test]
    fn volume_tools_fail_cleanly_unelevated_or_succeed() {
        // Either a device path (elevated) or an error string (not elevated).
        // Must never panic, never return fake success.
        let v = volume_snapshot("C:");
        assert!(v.get("device").is_some() || v.get("error").is_some(), "{v}");
        let b = volume_bitmap("C:", 5);
        assert!(
            b.get("runs_total").is_some() || b.get("error").is_some(),
            "{b}"
        );
        let f = image_from_volume(
            "C:",
            "D:/nope-store",
            &PathBuf::from("D:/nope.json"),
            false,
            "",
            &empty_opts(),
        );
        assert!(f.get("error").is_some() || f.get("image").is_some(), "{f}");
    }

    #[test]
    fn image_create_and_check_round_trip() {
        let base = std::env::temp_dir().join("lifeboat-mcp-image");
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("src");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.txt"), "image me").unwrap();
        let store = base.join("store").to_string_lossy().into_owned();
        let out = base.join("test.image.json");
        let v = image_create(&from, &store, &out, "", "full", None, &empty_opts());
        assert!(v.get("error").is_none(), "{v}");
        assert!(out.exists());
        // Incremental child links the parent; store dedupes identical bytes.
        std::fs::write(from.join("b.txt"), "more").unwrap();
        let out2 = base.join("test2.image.json");
        let v2 = image_create(
            &from,
            &store,
            &out2,
            "",
            "incremental",
            Some(out.as_path()),
            &empty_opts(),
        );
        assert!(v2.get("error").is_none(), "{v2}");
        let c = image_check(&out2, &store, "", &empty_opts());
        assert_eq!(c.get("ok").and_then(|o| o.as_bool()), Some(true), "{c}");
        // Bad kind and missing parent are clean errors, not panics.
        assert!(
            image_create(&from, &store, &out2, "", "sideways", None, &empty_opts())
                .get("error")
                .is_some()
        );
        assert!(
            image_create(&from, &store, &out2, "", "incremental", None, &empty_opts())
                .get("error")
                .is_some()
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn image_create_refuses_missing_source() {
        let base = std::env::temp_dir().join("lifeboat-mcp-image-missing");
        let v = image_create(
            &base.join("nope"),
            &base.join("store").to_string_lossy(),
            &base.join("out.json"),
            "",
            "full",
            None,
            &empty_opts(),
        );
        assert!(v.get("error").is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn image_forget_gc_round_trip() {
        let base = std::env::temp_dir().join("lifeboat-mcp-forget");
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("src");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.txt"), "keep me").unwrap();
        let store = base.join("store").to_string_lossy().into_owned();
        let d1 = base.join("a.image.json");
        let v1 = image_create(&from, &store, &d1, "", "full", None, &empty_opts());
        assert!(v1.get("error").is_none(), "{v1}");
        std::fs::write(from.join("b.txt"), "new file").unwrap();
        let d2 = base.join("b.image.json");
        let v2 = image_create(
            &from,
            &store,
            &d2,
            "",
            "incremental",
            Some(d1.as_path()),
            &empty_opts(),
        );
        assert!(v2.get("error").is_none(), "{v2}");
        let f = image_forget(&base, &store, 1, "", &empty_opts());
        assert!(f.get("forget").is_some(), "{f}");
        assert!(!d1.exists());
        assert!(d2.exists());
        // Child still verifies after the parent descriptor is gone (self-contained).
        let c = image_check(&d2, &store, "", &empty_opts());
        assert_eq!(c.get("ok").and_then(|o| o.as_bool()), Some(true), "{c}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn image_export_round_trip() {
        let base = std::env::temp_dir().join("lifeboat-mcp-export");
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("src");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.txt"), "export me").unwrap();
        let store = base.join("store").to_string_lossy().into_owned();
        let desc = base.join("img.json");
        let v = image_create(&from, &store, &desc, "", "full", None, &empty_opts());
        assert!(v.get("error").is_none(), "{v}");
        let out = base.join("img.vhdx");
        let e = image_export(&desc, &store, &out, false, "", &empty_opts());
        assert!(e.get("exported").is_some(), "{e}");
        assert!(out.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn encrypted_image_round_trip_cli() {
        let _env = ENV_LOCK.lock().unwrap();
        std::env::set_var("LIFEBOAT_TEST_PW", "cli-test-pw");
        let base = std::env::temp_dir().join("lifeboat-mcp-enc");
        let _ = std::fs::remove_dir_all(&base);
        let from = base.join("src");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.txt"), "encrypted me").unwrap();
        let store = base.join("store").to_string_lossy().into_owned();
        let out = base.join("enc.image.json");
        let v = image_create(
            &from,
            &store,
            &out,
            "LIFEBOAT_TEST_PW",
            "full",
            None,
            &empty_opts(),
        );
        assert!(v.get("error").is_none(), "{v}");
        assert!(
            v.get("image")
                .and_then(|h| h.get("encrypted"))
                .and_then(|e| e.as_bool())
                == Some(true),
            "{v}"
        );
        let c = image_check(&out, &store, "LIFEBOAT_TEST_PW", &empty_opts());
        assert_eq!(c.get("ok").and_then(|o| o.as_bool()), Some(true), "{c}");
        // Wrong password fails cleanly.
        std::env::set_var("LIFEBOAT_TEST_PW_WRONG", "nope");
        let c2 = image_check(&out, &store, "LIFEBOAT_TEST_PW_WRONG", &empty_opts());
        assert!(c2.get("error").is_some());
        // No password fails cleanly.
        let c3 = image_check(&out, &store, "", &empty_opts());
        assert!(c3.get("error").is_some());
        std::env::remove_var("LIFEBOAT_TEST_PW");
        std::env::remove_var("LIFEBOAT_TEST_PW_WRONG");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mutating_tools_require_confirm() {
        let _env = ENV_LOCK.lock().unwrap();
        let no_confirm = serde_json::json!({});
        for tool in [
            "backup_files",
            "repo_init",
            "repo_restore",
            "repo_forget",
            "image_create",
            "image_from_volume",
            "image_export",
            "image_forget",
            "image_system",
            "volume_snapshot",
            "schedule_add",
            "schedule_rm",
        ] {
            let r = call_tool(tool, &no_confirm);
            assert!(
                r.get("error")
                    .and_then(|e| e.as_str())
                    .unwrap_or("")
                    .contains("confirm"),
                "{tool}: {r}"
            );
        }
        // Read-only tools are ungated.
        assert!(call_tool("repo_bundles", &no_confirm)
            .get("error")
            .is_none());
        assert!(call_tool("schedule_list", &no_confirm)
            .get("error")
            .is_none());
        let dry = call_tool("schedule_run_due", &serde_json::json!({}));
        assert!(dry.get("due").is_some() || dry.get("error").is_some());
        // execute=true without confirm is refused before touching anything.
        let r = call_tool("schedule_run_due", &serde_json::json!({"execute": true}));
        assert!(
            r.get("error")
                .map(|e| e.to_string())
                .unwrap_or_default()
                .contains("confirm"),
            "{r}"
        );
    }

    #[test]
    fn schedule_round_trip_isolated() {
        let _env = ENV_LOCK.lock().unwrap();
        let f = std::env::temp_dir().join("lifeboat-mcp-sched.json");
        let _ = std::fs::remove_file(&f);
        std::env::set_var("LIFEBOAT_SCHEDULES", &f);
        let v = schedule_add(
            "night",
            "image",
            &PathBuf::from("D:/src"),
            &PathBuf::from("D:/store"),
            "",
            "daily",
            "",
            "02:00",
            &empty_opts(),
        );
        assert!(v.get("schedule").is_some(), "{v}");
        assert!(v.get("register_with_task_scheduler").is_some(), "{v}");
        let l = schedule_list();
        assert_eq!(
            l.get("schedules")
                .and_then(|s| s.as_array())
                .map(|a| a.len()),
            Some(1)
        );
        let id = v
            .get("schedule")
            .and_then(|s| s.get("id"))
            .and_then(|i| i.as_str())
            .unwrap()
            .to_string();
        let r = schedule_rm("sch-does-not-exist");
        assert!(r.get("error").is_some());
        let r2 = schedule_rm(&id);
        assert_eq!(
            r2.get("removed").and_then(|x| x.as_str()),
            Some(id.as_str())
        );
        std::env::remove_var("LIFEBOAT_SCHEDULES");
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn system_describe_is_honest_unelevated_or_live() {
        // Either real data (elevated) or a clean error (not elevated). Never fake.
        let d = system_describe();
        assert!(d.get("disks").is_some() || d.get("error").is_some(), "{d}");
    }

    #[test]
    fn image_system_needs_confirm_and_clean_out_dir() {
        let r = call_tool("image_system", &serde_json::json!({}));
        assert!(
            r.get("error")
                .map(|e| e.to_string())
                .unwrap_or_default()
                .contains("confirm"),
            "{r}"
        );
        // With confirm but no elevation / no disks: still an honest error, never fake data.
        let r2 = call_tool(
            "image_system",
            &serde_json::json!({"confirm": true, "out_dir": "D:/nope-lifeboat", "store": "D:/nope-store"}),
        );
        assert!(
            r2.get("error").is_some() || r2.get("system_image").is_some(),
            "{r2}"
        );
        // Occupied out dir is refused before touching any disk.
        let base = std::env::temp_dir().join("lifeboat-sys-occupied");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("old.image.json"), "{}").unwrap();
        let store = base.join("store").to_string_lossy().into_owned();
        let r3 = image_system(&base, &store, None, "", false, &empty_opts());
        assert!(r3.get("error").is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn boot_gate_plan_validates_without_side_effects() {
        // Relative workdir rejected; nothing created.
        let r = call_tool(
            "rescue_boot_gate_plan",
            &serde_json::json!({"workdir": "relative/path", "vm": "t-01"}),
        );
        assert!(r.get("error").is_some(), "{r}");
        // Hostile VM suffix rejected.
        let r2 = call_tool(
            "rescue_boot_gate_plan",
            &serde_json::json!({"workdir": "C:\\Temp\\lb-gate-t", "vm": "x';evil"}),
        );
        assert!(r2.get("error").is_some(), "{r2}");
        // Valid plan reports config and never executes.
        let r3 = call_tool(
            "rescue_boot_gate_plan",
            &serde_json::json!({"workdir": "C:\\Temp\\lb-gate-t", "vm": "t-01"}),
        );
        assert_eq!(
            r3.get("plan")
                .and_then(|p| p.get("config"))
                .and_then(|c| c.get("vm_name"))
                .and_then(|v| v.as_str()),
            Some("lifeboat-gate-t-01"),
            "{r3}"
        );
        assert_eq!(
            r3.get("executed").and_then(|v| v.as_bool()),
            Some(false),
            "{r3}"
        );
    }

    #[test]
    fn gate_report_skips_decoy_event_strings() {
        // Live shape: event lines, then the JSON object. One event line is
        // itself valid JSON (a bare string); the extractor must return the
        // object, not the decoy.
        let out = "state: Running\n\"vm_removed: True\"\n{\n  \"end_state\": \"Running\",\n  \"vm_removed\": true\n}\n";
        let r = extract_gate_report(out);
        assert_eq!(
            r.get("end_state").and_then(|v| v.as_str()),
            Some("Running"),
            "{r}"
        );
        assert_eq!(
            r.get("vm_removed").and_then(|v| v.as_bool()),
            Some(true),
            "{r}"
        );
        assert!(extract_gate_report("no json here").is_null());
    }

    #[test]
    fn partition_plan_tools_are_read_only_and_validated() {
        // Unknown target rejected without touching anything.
        let r = call_tool(
            "partition_convert_plan",
            &serde_json::json!({"file": "C:\\Temp\\lb-part-nope.bin", "to": "gpt2"}),
        );
        assert!(r.get("error").is_some(), "{r}");
        // Missing file is an honest error, not fake data.
        let r2 = call_tool(
            "partition_resize_plan",
            &serde_json::json!({"file": "C:\\Temp\\lb-part-nope.bin", "index": 0}),
        );
        assert!(r2.get("error").is_some(), "{r2}");
        // Device paths are refused at the plan layer already.
        let r3 = call_tool(
            "partition_convert_plan",
            &serde_json::json!({"file": "\\\\.\\PhysicalDrive9", "to": "gpt"}),
        );
        assert!(
            r3.get("error")
                .is_some_and(|e| e.to_string().contains("device")),
            "{r3}"
        );
    }

    #[test]
    fn device_resize_gates_before_touching_any_disk() {
        // Regression: clap once demanded --file even with --device, so a
        // device-only call never reached the typed-id gate. Direct calls:
        // mismatched ids refuse without opening anything.
        let r = partition_resize_target(None, 0, "\\\\.\\PhysicalDrive9", "WRONG", "RIGHT");
        assert!(
            r.get("error")
                .is_some_and(|e| e.to_string().contains("match")),
            "{r}"
        );
        // No file and no device is a usage error, not a silent no-op.
        let r2 = partition_resize_target(None, 0, "", "", "");
        assert!(r2.get("error").is_some(), "{r2}");
        // The running disk is refused even with matching ids.
        let running = lifeboat_win::running_disk_id().id;
        let r3 = partition_resize_target(None, 0, "\\\\.\\PhysicalDrive0", &running, &running);
        assert!(r3.get("error").is_some(), "{r3}");
    }

    #[test]
    fn boot_gate_execute_needs_a_real_image() {
        // Missing descriptor fails before any workdir, VM or disk is touched.
        let opts = BootGateOpts {
            vm: "t-01".to_string(),
            memory_mb: 2048,
            switch: "Default Switch".to_string(),
            timeout_s: 120,
        };
        let r = rescue_boot_gate(
            Path::new("C:\\Temp\\lb-gate-nope\\missing.image.json"),
            "C:\\Temp\\lb-gate-nope\\store",
            Path::new("C:\\Temp\\lb-gate-nope"),
            &opts,
            "",
            &empty_opts(),
        );
        assert!(r.get("error").is_some(), "{r}");
        // No gate artifacts: no VHDX, no VM script (the store dir itself may
        // exist because opening a store creates it; that is normal).
        assert!(
            !Path::new("C:\\Temp\\lb-gate-nope\\gate.vhdx").exists(),
            "no VHDX on a bad descriptor"
        );
        assert!(
            !Path::new("C:\\Temp\\lb-gate-nope\\boot-gate.ps1").exists(),
            "no script on a bad descriptor"
        );
        let _ = std::fs::remove_dir_all("C:\\Temp\\lb-gate-nope");
    }
}

#[cfg(test)]
mod bug098_negotiate_tests {
    use super::*;

    #[test]
    fn initialize_echoes_a_supported_client_version() {
        let p = |v: &str| serde_json::json!({ "protocolVersion": v });
        assert_eq!(negotiate_protocol(Some(&p("2024-11-05"))), "2024-11-05");
        assert_eq!(negotiate_protocol(Some(&p("2025-06-18"))), "2025-06-18");
        assert_eq!(negotiate_protocol(Some(&p("1999-01-01"))), PROTOCOL_VERSION);
        assert_eq!(negotiate_protocol(None), PROTOCOL_VERSION);
    }
}
