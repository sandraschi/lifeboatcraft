#![forbid(unsafe_code)]
//! lifeboat-repo: file-level dedup repositories + rule engine (Tier 1 chunk 1).
//! rustic_core integration (snapshot/restore/check) lands in chunk 2; this chunk
//! owns rule bundles, gitignore honoring, and the dry-run decision report that
//! the treemap, CLI/MCP tools and farm bundle all consume.

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOutcome {
    Included,
    ExcludedByRule,
    ExcludedByIgnoreFile,
    InLastSnapshot,
    ChangedSince,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleDecision {
    pub path: String,
    pub outcome: RuleOutcome,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Any,
    Text,
    Image,
    Video,
    Audio,
    Archive,
    Executable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub max_bytes: Option<u64>,
    pub min_age_days: Option<u64>,
    pub kinds: Vec<FileKind>,
    pub honor_ignore_files: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleBundle {
    pub name: String,
    pub version: u32,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoError {
    HostileInput(String),
    BadGlob(String),
    Io(String),
    NotImplemented(String),
}

impl std::fmt::Display for RepoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RepoError::HostileInput(m) => write!(f, "hostile input: {m}"),
            RepoError::BadGlob(m) => write!(f, "bad glob: {m}"),
            RepoError::Io(m) => write!(f, "io: {m}"),
            RepoError::NotImplemented(m) => write!(f, "not_implemented: {m}"),
        }
    }
}

fn build_set(globs: &[String]) -> Result<GlobSet, RepoError> {
    let mut b = GlobSetBuilder::new();
    for g in globs {
        let glob = Glob::new(g).map_err(|_| RepoError::BadGlob(g.clone()))?;
        b.add(glob);
    }
    b.build().map_err(|e| RepoError::BadGlob(e.to_string()))
}

fn kind_of(path: &Path) -> FileKind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "txt" | "md" | "rs" | "toml" | "json" | "yaml" | "yml" | "ps1" => FileKind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tiff" | "webp" => FileKind::Image,
        "mp4" | "mkv" | "avi" | "mov" | "vhd" | "vhdx" => FileKind::Video,
        "mp3" | "flac" | "wav" | "ogg" => FileKind::Audio,
        "zip" | "7z" | "tar" | "gz" => FileKind::Archive,
        "exe" | "msi" | "bat" | "cmd" => FileKind::Executable,
        _ => FileKind::Any,
    }
}

impl Rule {
    pub fn decide(&self, path: &Path, size: u64, age_days: u64) -> Option<RuleDecision> {
        let path_str = path.to_string_lossy().to_string();
        let includes = build_set(&self.include_globs).ok()?;
        let excludes = build_set(&self.exclude_globs).ok()?;
        if !self.include_globs.is_empty() && !includes.is_match(path) {
            return None;
        }
        if excludes.is_match(path) {
            return Some(RuleDecision {
                path: path_str,
                outcome: RuleOutcome::ExcludedByRule,
                rule: self.name.clone(),
            });
        }
        if let Some(max) = self.max_bytes {
            if size > max {
                return Some(RuleDecision {
                    path: path_str,
                    outcome: RuleOutcome::ExcludedByRule,
                    rule: std::format!("{}:size>{max}", self.name),
                });
            }
        }
        if let Some(min_age) = self.min_age_days {
            if age_days < min_age {
                return Some(RuleDecision {
                    path: path_str,
                    outcome: RuleOutcome::ExcludedByRule,
                    rule: std::format!("{}:age<{min_age}d", self.name),
                });
            }
        }
        if !self.kinds.is_empty()
            && !self.kinds.contains(&FileKind::Any)
            && !self.kinds.contains(&kind_of(path))
        {
            return None;
        }
        Some(RuleDecision {
            path: path_str,
            outcome: RuleOutcome::Included,
            rule: self.name.clone(),
        })
    }
}

impl RuleBundle {
    pub fn decide(&self, path: &Path, size: u64, age_days: u64) -> RuleDecision {
        for rule in &self.rules {
            if let Some(d) = rule.decide(path, size, age_days) {
                return d;
            }
        }
        RuleDecision {
            path: path.to_string_lossy().to_string(),
            outcome: RuleOutcome::ExcludedByRule,
            rule: std::format!("{}:no-rule-matched", self.name),
        }
    }

    /// Dry-run walk: lists decisions without writing anything. Honors
    /// .gitignore/.ignore when any rule sets honor_ignore_files.
    pub fn dry_run(&self, root: &Path, max_files: usize) -> Result<Vec<RuleDecision>, RepoError> {
        if max_files == 0 || max_files > 500_000 {
            return Err(RepoError::HostileInput(
                "max_files must be 1..=500000".to_string(),
            ));
        }
        let honor = self.rules.iter().any(|r| r.honor_ignore_files);
        let mut walker = ignore::WalkBuilder::new(root);
        walker
            .hidden(false)
            .git_ignore(honor)
            .ignore(honor)
            .parents(honor)
            .max_depth(Some(12));
        let mut out: Vec<RuleDecision> = Vec::new();
        for entry in walker.build().take(max_files + 1) {
            let entry = entry.map_err(|e| RepoError::Io(e.to_string()))?;
            if out.len() >= max_files {
                break;
            }
            let p = entry.path();
            if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let rel = p.strip_prefix(root).unwrap_or(p).to_path_buf();
            let rel_forward = PathBuf::from(rel.to_string_lossy().replace('\\', "/"));
            out.push(self.decide(&rel_forward, size, 0));
        }
        Ok(out)
    }
}

/// Shipped bundle: Windows user profile (documents, photos, desktop; no caches).
pub fn bundle_user_profile() -> RuleBundle {
    RuleBundle {
        name: "windows-user-profile".to_string(),
        version: 1,
        rules: vec![Rule {
            name: "user-docs".to_string(),
            include_globs: vec![
                "Documents/**".to_string(),
                "Pictures/**".to_string(),
                "Desktop/**".to_string(),
            ],
            exclude_globs: vec![
                "**/Cache/**".to_string(),
                "**/Temp/**".to_string(),
                "**/*.tmp".to_string(),
                "**/node_modules/**".to_string(),
            ],
            max_bytes: Some(2_000_000_000),
            min_age_days: None,
            kinds: vec![FileKind::Any],
            honor_ignore_files: false,
        }],
    }
}

/// Shipped bundle: dev repo farm (D:\\Dev\\repos behaviour, not code).
/// Backs up what GitHub cannot restore; never backs up ignored build output.
pub fn bundle_dev_repo_farm() -> RuleBundle {
    RuleBundle {
        name: "dev-repo-farm".to_string(),
        version: 1,
        rules: vec![
            Rule {
                name: "repo-config".to_string(),
                include_globs: vec![
                    "*/.git/hooks/**".to_string(),
                    "*/.git/config".to_string(),
                    "*/.env*".to_string(),
                    "*/**/*.bundle".to_string(),
                ],
                exclude_globs: vec![],
                max_bytes: Some(100_000_000),
                min_age_days: None,
                kinds: vec![FileKind::Any],
                honor_ignore_files: false,
            },
            Rule {
                name: "working-tree".to_string(),
                include_globs: vec!["**".to_string()],
                exclude_globs: vec![
                    "**/.git/**".to_string(),
                    "**/target/**".to_string(),
                    "**/node_modules/**".to_string(),
                    "**/.venv/**".to_string(),
                    "**/dist/**".to_string(),
                    "**/*.exe".to_string(),
                ],
                max_bytes: None,
                min_age_days: None,
                kinds: vec![FileKind::Any],
                honor_ignore_files: true,
            },
        ],
    }
}

/// All shipped bundles (PRD sec 11: user profile + dev repo farm; more in later tiers).
pub fn shipped_bundles() -> Vec<RuleBundle> {
    vec![bundle_user_profile(), bundle_dev_repo_farm()]
}

pub fn bundle_by_name(name: &str) -> Option<RuleBundle> {
    shipped_bundles().into_iter().find(|b| b.name == name)
}

pub fn decide_stub(path: &str) -> RuleDecision {
    RuleDecision {
        path: path.to_string(),
        outcome: RuleOutcome::Included,
        rule: "tier0-default-include".to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn decision_round_trip() {
        let d = decide_stub("D:/Dev/repos/lifeboatcraft/README.md");
        let s = serde_json::to_string(&d).unwrap();
        let back: RuleDecision = serde_json::from_str(&s).unwrap();
        assert_eq!(d, back);
    }

    #[test]
    fn default_is_include() {
        assert_eq!(decide_stub("x").outcome, RuleOutcome::Included);
    }

    #[test]
    fn exclude_glob_wins() {
        let b = bundle_user_profile();
        let d = b.decide(Path::new("Documents/Cache/big.tmp"), 10, 0);
        assert_eq!(d.outcome, RuleOutcome::ExcludedByRule);
        let ok = b.decide(Path::new("Documents/notes/todo.md"), 10, 0);
        assert_eq!(ok.outcome, RuleOutcome::Included);
    }

    #[test]
    fn size_cap_applies() {
        let b = bundle_user_profile();
        let d = b.decide(Path::new("Pictures/raw/huge.tiff"), 9_000_000_000, 0);
        assert_eq!(d.outcome, RuleOutcome::ExcludedByRule);
        assert!(d.rule.contains("size>"));
    }

    #[test]
    fn build_output_never_backed_up() {
        let b = bundle_dev_repo_farm();
        for p in [
            "some-repo/target/debug/app.exe",
            "some-repo/node_modules/foo/index.js",
            "some-repo/.venv/pyvenv.cfg",
        ] {
            let d = b.decide(Path::new(p), 100, 0);
            assert_eq!(d.outcome, RuleOutcome::ExcludedByRule, "{p}");
        }
    }

    #[test]
    fn bad_glob_is_an_error_not_a_panic() {
        let bad = vec!["[[".to_string()];
        assert!(build_set(&bad).is_err());
    }

    #[test]
    fn hostile_max_files_rejected() {
        let b = bundle_user_profile();
        assert!(b.dry_run(Path::new("."), 0).is_err());
        assert!(b.dry_run(Path::new("."), 500_001).is_err());
    }

    #[test]
    fn dry_run_lists_this_repo_without_writing() {
        let dir = std::env::temp_dir().join("lifeboat-dryrun-fixture");
        let _ = fs::create_dir_all(dir.join("src"));
        let _ = fs::write(dir.join("src").join("a.rs"), "fn a() {}");
        let _ = fs::write(dir.join("src").join("b.tmp"), "x");
        let b = RuleBundle {
            name: "t".to_string(),
            version: 1,
            rules: vec![Rule {
                name: "r".to_string(),
                include_globs: vec!["**".to_string()],
                exclude_globs: vec!["**/*.tmp".to_string()],
                max_bytes: None,
                min_age_days: None,
                kinds: vec![FileKind::Any],
                honor_ignore_files: false,
            }],
        };
        let out = b.dry_run(&dir, 100).unwrap();
        assert!(out
            .iter()
            .any(|d| d.path.ends_with("a.rs") && d.outcome == RuleOutcome::Included));
        assert!(out
            .iter()
            .any(|d| d.path.ends_with("b.tmp") && d.outcome == RuleOutcome::ExcludedByRule));
        let _ = fs::remove_dir_all(&dir);
    }
}
