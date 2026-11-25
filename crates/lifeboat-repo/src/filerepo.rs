#![forbid(unsafe_code)]
//! rustic-backed file repositories (Tier 1 chunk 5). Local disks only; NAS/cloud Tier 5.
//! Engine: rustic_core + rustic_backend (restic repository format; verify with stock `restic check`).

use rustic_backend::LocalBackend;
use rustic_core::{
    BackupOptions, CheckOptions, ConfigOptions, Credentials, IndexedFullStatus, KeyOptions,
    LocalDestination, LsOptions, PathList, Repository, RepositoryBackends, RepositoryOptions,
    RestoreOptions, SnapshotOptions,
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

use crate::RepoError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: String,
    pub time: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReport {
    pub files_to_restore: u64,
    pub bytes_to_restore: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetReport {
    pub kept: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckSummary {
    pub ok: bool,
}

fn engine_err(context: &str, e: impl std::fmt::Display) -> RepoError {
    RepoError::Io(std::format!("{context}: {e}"))
}

fn repo_dir_str(dir: &Path) -> Result<String, RepoError> {
    let s = dir.to_string_lossy().replace('\\', "/");
    if s.trim().is_empty() || s.len() > 512 {
        return Err(RepoError::HostileInput(
            "repository path must be 1..=512 chars".to_string(),
        ));
    }
    Ok(if s.ends_with('/') { s } else { s + "/" })
}

fn repository_backends(repo_dir: &Path) -> Result<RepositoryBackends, RepoError> {
    let raw = repo_dir.to_string_lossy();
    if raw.trim().is_empty() || raw.len() > 512 {
        return Err(RepoError::HostileInput(
            "repository path must be 1..=512 chars".to_string(),
        ));
    }
    // Direct construction: BackendOptions URL parsing misreads `C:/` drive
    // prefixes as a backend type. LocalBackend takes the path as-is.
    let be = LocalBackend::new(raw, Vec::<(String, String)>::new())
        .map_err(|e| engine_err("backend", e))?;
    Ok(RepositoryBackends::new(Arc::new(be), None))
}

fn open_indexed(
    repo_dir: &Path,
    password: &str,
) -> Result<Repository<IndexedFullStatus>, RepoError> {
    if password.is_empty() || password.len() > 1024 {
        return Err(RepoError::HostileInput(
            "password must be 1..=1024 chars".to_string(),
        ));
    }
    let be = repository_backends(repo_dir)?;
    let repo = Repository::new(&RepositoryOptions::default(), &be)
        .map_err(|e| engine_err("open repository", e))?;
    let repo = repo
        .open(&Credentials::Password(password.to_string()))
        .map_err(|e| engine_err("open repository (wrong password or not a repository?)", e))?;
    repo.to_indexed()
        .map_err(|e| engine_err("index repository", e))
}

fn to_info(
    id: impl std::fmt::Display,
    time: impl std::fmt::Display,
    paths: Vec<String>,
) -> SnapshotInfo {
    SnapshotInfo {
        id: std::format!("{id}"),
        time: std::format!("{time}"),
        paths,
    }
}

/// Initialize a new encrypted repository at `repo_dir`. Errors if one exists.
pub fn init_repo(repo_dir: &Path, password: &str) -> Result<(), RepoError> {
    if password.is_empty() || password.len() > 1024 {
        return Err(RepoError::HostileInput(
            "password must be 1..=1024 chars".to_string(),
        ));
    }
    if !repo_dir.exists() {
        std::fs::create_dir_all(repo_dir)
            .map_err(|e| RepoError::Io(std::format!("cannot create repository dir: {e}")))?;
    }
    let be = repository_backends(repo_dir)?;
    let repo = Repository::new(&RepositoryOptions::default(), &be)
        .map_err(|e| engine_err("create repository handle", e))?;
    repo.init(
        &Credentials::Password(password.to_string()),
        &KeyOptions::default(),
        &ConfigOptions::default(),
    )
    .map_err(|e| engine_err("init repository", e))?;
    Ok(())
}

/// Snapshot `source_dir` (must exist) into the repository. Full snapshot (parents: Tier 2).
pub fn snapshot(
    repo_dir: &Path,
    password: &str,
    source_dir: &Path,
) -> Result<SnapshotInfo, RepoError> {
    if !source_dir.is_dir() {
        return Err(RepoError::HostileInput(
            "source must be an existing directory".to_string(),
        ));
    }
    let repo = open_indexed(repo_dir, password)?;
    let snap = SnapshotOptions::default()
        .to_snapshot()
        .map_err(|e| engine_err("snapshot options", e))?;
    let source = PathList::from_string(&source_dir.to_string_lossy())
        .map_err(|e| engine_err("snapshot source", e))?;
    let saved = repo
        .backup(&BackupOptions::default(), &source, snap)
        .map_err(|e| engine_err("backup", e))?;
    Ok(to_info(
        saved.id,
        saved.time,
        saved.paths.iter().map(|p| p.to_string()).collect(),
    ))
}

/// List all snapshots, oldest first.
pub fn list_snapshots(repo_dir: &Path, password: &str) -> Result<Vec<SnapshotInfo>, RepoError> {
    let repo = open_indexed(repo_dir, password)?;
    let mut snaps = repo
        .get_all_snapshots()
        .map_err(|e| engine_err("list snapshots", e))?;
    snaps.sort_by(|a, b| {
        (a.time.to_string(), a.id.to_string()).cmp(&(b.time.to_string(), b.id.to_string()))
    });
    Ok(snaps
        .iter()
        .map(|s| {
            to_info(
                s.id,
                s.time.clone(),
                s.paths.iter().map(|p| p.to_string()).collect(),
            )
        })
        .collect())
}

/// Restore `snap_id` ("latest" accepted) into `dest_dir`.
/// Refuses non-empty destinations; never deletes (`delete: false`).
pub fn restore_snapshot(
    repo_dir: &Path,
    password: &str,
    snap_id: &str,
    dest_dir: &Path,
) -> Result<RestoreReport, RepoError> {
    if snap_id.trim().is_empty() || snap_id.len() > 256 {
        return Err(RepoError::HostileInput(
            "snapshot id must be 1..=256 chars".to_string(),
        ));
    }
    if dest_dir.exists() {
        let empty = std::fs::read_dir(dest_dir)
            .map_err(|e| RepoError::Io(std::format!("cannot list destination: {e}")))?
            .next()
            .is_none();
        if !empty {
            return Err(RepoError::HostileInput(
                "refusing to restore into a non-empty directory".to_string(),
            ));
        }
    }
    let repo = open_indexed(repo_dir, password)?;
    let node = repo
        .node_from_snapshot_path(snap_id, |_| true)
        .map_err(|e| engine_err("find snapshot", e))?;
    let dest = LocalDestination::new(&repo_dir_str(dest_dir)?, true, !node.is_dir())
        .map_err(|e| engine_err("destination backend", e))?;
    let mut ls_opts = LsOptions::default();
    ls_opts.recursive = true;
    let opts = RestoreOptions::default();
    let plan = repo
        .prepare_restore(
            &opts,
            repo.ls(&node, &ls_opts)
                .map_err(|e| engine_err("scan snapshot", e))?,
            &dest,
            false,
        )
        .map_err(|e| engine_err("plan restore", e))?;
    let report = RestoreReport {
        files_to_restore: plan.stats.files.restore,
        bytes_to_restore: plan.restore_size,
    };
    let node2 = repo
        .node_from_snapshot_path(snap_id, |_| true)
        .map_err(|e| engine_err("find snapshot", e))?;
    repo.restore(
        plan,
        &opts,
        repo.ls(&node2, &ls_opts)
            .map_err(|e| engine_err("scan snapshot", e))?,
        &dest,
    )
    .map_err(|e| engine_err("restore", e))?;
    Ok(report)
}

/// Verify repository integrity (`restic check` equivalent).
pub fn check_repo(repo_dir: &Path, password: &str) -> Result<CheckSummary, RepoError> {
    let repo = open_indexed(repo_dir, password)?;
    let results = repo
        .check(CheckOptions::default())
        .map_err(|e| engine_err("check", e))?;
    results.is_ok().map_err(|e| engine_err("check failed", e))?;
    Ok(CheckSummary { ok: true })
}

/// Keep the newest `keep` snapshots, delete the rest. Tier 1: keep-last only.
pub fn forget_keep_last(
    repo_dir: &Path,
    password: &str,
    keep: usize,
) -> Result<ForgetReport, RepoError> {
    if keep == 0 || keep > 10_000 {
        return Err(RepoError::HostileInput(
            "keep must be 1..=10000".to_string(),
        ));
    }
    let repo = open_indexed(repo_dir, password)?;
    let mut snaps = repo
        .get_all_snapshots()
        .map_err(|e| engine_err("list snapshots", e))?;
    snaps.sort_by(|a, b| {
        (a.time.to_string(), a.id.to_string()).cmp(&(b.time.to_string(), b.id.to_string()))
    });
    let total = snaps.len();
    if total <= keep {
        return Ok(ForgetReport {
            kept: total,
            removed: 0,
        });
    }
    let ids: Vec<_> = snaps[..total - keep].iter().map(|s| s.id).collect();
    let removed = ids.len();
    repo.delete_snapshots(&ids)
        .map_err(|e| engine_err("delete snapshots", e))?;
    Ok(ForgetReport {
        kept: keep,
        removed,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod filerepo_tests {
    use super::*;
    use crate::decide_stub;
    use std::fs;

    fn fixture_source(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-repo-src-{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs")).unwrap();
        fs::write(dir.join("docs").join("a.txt"), "hello lifeboat").unwrap();
        fs::write(dir.join("docs").join("b.txt"), "second file").unwrap();
        dir
    }

    fn fresh_repo(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-repo-{tag}"));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn password_is_required() {
        let repo = fresh_repo("pw");
        assert!(init_repo(&repo, "").is_err());
    }

    #[test]
    fn hostile_paths_rejected() {
        assert!(repo_dir_str(Path::new("")).is_err());
        assert!(snapshot(
            Path::new("D:/nope"),
            "pw",
            Path::new("D:/definitely-not-here-lifeboat")
        )
        .is_err());
    }

    fn find_file(root: &Path, name: &str) -> Option<std::path::PathBuf> {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let entries = fs::read_dir(&dir).ok()?;
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.file_name().and_then(|n| n.to_str()) == Some(name) {
                    return Some(p);
                }
            }
        }
        None
    }

    #[test]
    fn init_snapshot_list_restore_check_round_trip() {
        let repo = fresh_repo("roundtrip");
        let src = fixture_source("roundtrip");
        let dest = std::env::temp_dir().join("lifeboat-restore-roundtrip");
        let _ = fs::remove_dir_all(&dest);
        init_repo(&repo, "test-password-1").unwrap();
        let snap = snapshot(&repo, "test-password-1", &src).unwrap();
        assert!(!snap.id.is_empty());
        let snaps = list_snapshots(&repo, "test-password-1").unwrap();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].id, snap.id);
        let report = restore_snapshot(&repo, "test-password-1", "latest", &dest).unwrap();
        assert!(report.files_to_restore >= 2, "{report:?}");
        // rustic reproduces the source path tail under dest (restic semantics),
        // so locate the file instead of assuming a flat layout.
        let found = find_file(&dest, "a.txt").unwrap();
        assert_eq!(fs::read_to_string(&found).unwrap(), "hello lifeboat");
        let found_b = find_file(&dest, "b.txt").unwrap();
        assert_eq!(fs::read_to_string(&found_b).unwrap(), "second file");
        let check = check_repo(&repo, "test-password-1").unwrap();
        assert!(check.ok);
        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn restore_refuses_non_empty_dest() {
        let repo = fresh_repo("nonempty");
        let src = fixture_source("nonempty");
        init_repo(&repo, "pw").unwrap();
        snapshot(&repo, "pw", &src).unwrap();
        let dest = std::env::temp_dir().join("lifeboat-restore-nonempty");
        let _ = fs::create_dir_all(&dest);
        fs::write(dest.join("existing.txt"), "mine").unwrap();
        let r = restore_snapshot(&repo, "pw", "latest", &dest);
        assert!(r.is_err());
        assert!(dest.join("existing.txt").exists());
        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn forget_keep_last_deletes_oldest() {
        let repo = fresh_repo("forget");
        let src = fixture_source("forget");
        init_repo(&repo, "pw").unwrap();
        snapshot(&repo, "pw", &src).unwrap();
        fs::write(src.join("docs").join("c.txt"), "third").unwrap();
        snapshot(&repo, "pw", &src).unwrap();
        assert_eq!(list_snapshots(&repo, "pw").unwrap().len(), 2);
        let rep = forget_keep_last(&repo, "pw", 1).unwrap();
        assert_eq!(rep.removed, 1);
        assert_eq!(rep.kept, 1);
        assert_eq!(list_snapshots(&repo, "pw").unwrap().len(), 1);
        let rep2 = forget_keep_last(&repo, "pw", 5).unwrap();
        assert_eq!(rep2.removed, 0);
        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&src);
    }

    #[test]
    fn wrong_password_fails() {
        let repo = fresh_repo("wrongpw");
        let src = fixture_source("wrongpw");
        init_repo(&repo, "right").unwrap();
        assert!(list_snapshots(&repo, "wrong").is_err());
        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&src);
    }

    #[test]
    fn decide_stub_still_works() {
        assert_eq!(decide_stub("x").outcome, crate::RuleOutcome::Included);
    }
}
