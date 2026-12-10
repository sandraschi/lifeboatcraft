//! Scheduled tasks (Tier 2 chunk 11): JSON-backed schedule store + due computation.
//! Execution lives in lifeboat-mcp (`schedule run-due`), which owns the backup
//! and imaging code paths. Windows Task Scheduler integration is opt-in:
//! `schedule add` prints the exact `schtasks /create` line; nothing is
//! registered without the user running it.

use chrono::{DateTime, Datelike, Local, NaiveTime, TimeZone, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recurrence {
    /// Daily at HH:MM local time.
    Daily { at: String },
    /// Weekly on a weekday at HH:MM local time (e.g. "Sun 03:00").
    Weekly { day: String, at: String },
    /// Once at RFC3339 local time.
    Once { at: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    /// "image" (directory image) or "backup-files" (rustic snapshot).
    pub kind: String,
    /// Bundle name for image tasks; recorded on the snapshot.
    pub bundle: String,
    /// Source dir (image) or source dir (backup-files).
    pub source: String,
    /// Chunk store dir (image) or repository dir (backup-files).
    pub target: String,
    /// Name of the env var holding the store/repo password (never the secret itself).
    pub password_env: String,
    /// Backend options for remote stores (`--opt key=value`); empty = local defaults.
    #[serde(default)]
    pub opts: BTreeMap<String, String>,
    pub recurrence: Recurrence,
    pub enabled: bool,
    pub last_run: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleError {
    HostileInput(String),
    Io(String),
}

impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScheduleError::HostileInput(m) => write!(f, "hostile input: {m}"),
            ScheduleError::Io(m) => write!(f, "io: {m}"),
        }
    }
}

pub fn default_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("lifeboatcraft").join("schedules.json"))
}

pub fn parse_hhmm(s: &str) -> Result<NaiveTime, ScheduleError> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .map_err(|_| ScheduleError::HostileInput("time must be HH:MM (24h)".to_string()))
}

pub fn parse_weekday(s: &str) -> Result<Weekday, ScheduleError> {
    match s.trim().to_lowercase().as_str() {
        "mon" | "monday" => Ok(Weekday::Mon),
        "tue" | "tuesday" => Ok(Weekday::Tue),
        "wed" | "wednesday" => Ok(Weekday::Wed),
        "thu" | "thursday" => Ok(Weekday::Thu),
        "fri" | "friday" => Ok(Weekday::Fri),
        "sat" | "saturday" => Ok(Weekday::Sat),
        "sun" | "sunday" => Ok(Weekday::Sun),
        _ => Err(ScheduleError::HostileInput(
            "day must be Mon..Sun".to_string(),
        )),
    }
}

pub fn load(path: &Path) -> Result<Vec<Schedule>, ScheduleError> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| ScheduleError::Io(std::format!("parse schedules: {e}"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(ScheduleError::Io(std::format!("read schedules: {e}"))),
    }
}

pub fn save(path: &Path, schedules: &[Schedule]) -> Result<(), ScheduleError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ScheduleError::Io(std::format!("create config dir: {e}")))?;
    }
    let text = serde_json::to_string_pretty(schedules)
        .map_err(|e| ScheduleError::Io(std::format!("encode schedules: {e}")))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .map_err(|e| ScheduleError::Io(std::format!("write schedules: {e}")))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| ScheduleError::Io(std::format!("commit schedules: {e}")))?;
    Ok(())
}

fn validate_new(
    kind: &str,
    source: &str,
    target: &str,
    recurrence: &Recurrence,
) -> Result<(), ScheduleError> {
    if kind != "image" && kind != "backup-files" {
        return Err(ScheduleError::HostileInput(
            "kind must be image or backup-files".to_string(),
        ));
    }
    if source.trim().is_empty()
        || source.len() > 512
        || target.trim().is_empty()
        || target.len() > 512
    {
        return Err(ScheduleError::HostileInput(
            "source/target must be 1..=512 chars".to_string(),
        ));
    }
    match recurrence {
        Recurrence::Daily { at } => {
            parse_hhmm(at)?;
        }
        Recurrence::Weekly { day, at } => {
            parse_weekday(day)?;
            parse_hhmm(at)?;
        }
        Recurrence::Once { at } => {
            DateTime::parse_from_rfc3339(at.trim())
                .map_err(|_| ScheduleError::HostileInput("once needs RFC3339 time".to_string()))?;
        }
    }
    Ok(())
}

// 8 params (path/name/kind/source/target/password/recurrence/opts); a struct
// would just move the arity into parsing, same as mcp's schedule_add.
#[allow(clippy::too_many_arguments)]
pub fn add(
    path: &Path,
    name: &str,
    kind: &str,
    source: &str,
    target: &str,
    password_env: &str,
    recurrence: Recurrence,
    opts: BTreeMap<String, String>,
) -> Result<Schedule, ScheduleError> {
    if name.trim().is_empty() || name.len() > 128 {
        return Err(ScheduleError::HostileInput(
            "name must be 1..=128 chars".to_string(),
        ));
    }
    if password_env.len() > 128 {
        return Err(ScheduleError::HostileInput(
            "password_env must be 0..=128 chars".to_string(),
        ));
    }
    if opts.len() > 32 {
        return Err(ScheduleError::HostileInput(
            "at most 32 backend options".to_string(),
        ));
    }
    for (k, v) in &opts {
        if k.trim().is_empty() || k.len() > 128 || v.len() > 1024 {
            return Err(ScheduleError::HostileInput(
                "backend opt key/value out of range".to_string(),
            ));
        }
    }
    validate_new(kind, source, target, &recurrence)?;
    let mut all = load(path)?;
    let id = format!("sch-{}", id_hash(&name_for_id(name, &all)));
    let s = Schedule {
        id,
        name: name.trim().to_string(),
        kind: kind.to_string(),
        bundle: "dev-repo-farm".to_string(),
        source: source.trim().to_string(),
        target: target.trim().to_string(),
        password_env: password_env.trim().to_string(),
        opts,
        recurrence,
        enabled: true,
        last_run: None,
    };
    all.push(s.clone());
    save(path, &all)?;
    Ok(s)
}

fn name_for_id(name: &str, all: &[Schedule]) -> String {
    format!("{}:{}", name, all.len())
}

fn id_hash(seed: &str) -> String {
    // Deterministic-ish id without new deps: hash name+count.
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    seed.hash(&mut h);
    std::format!("{:08x}", h.finish() as u32)
}

pub fn remove(path: &Path, id: &str) -> Result<bool, ScheduleError> {
    let mut all = load(path)?;
    let before = all.len();
    all.retain(|s| s.id != id.trim());
    if all.len() == before {
        return Ok(false);
    }
    save(path, &all)?;
    Ok(true)
}

pub fn mark_ran(path: &Path, id: &str, when_rfc3339: &str) -> Result<bool, ScheduleError> {
    let mut all = load(path)?;
    let mut hit = false;
    for s in all.iter_mut() {
        if s.id == id {
            s.last_run = Some(when_rfc3339.to_string());
            hit = true;
        }
    }
    if hit {
        save(path, &all)?;
    }
    Ok(hit)
}

/// Next due time after `now` (local). None if disabled or unparseable.
pub fn next_due(s: &Schedule, now: &chrono::DateTime<Local>) -> Option<chrono::DateTime<Local>> {
    if !s.enabled {
        return None;
    }
    match &s.recurrence {
        Recurrence::Daily { at } => {
            let t = parse_hhmm(at).ok()?;
            let today = now.date_naive().and_time(t);
            let today = Local.from_local_datetime(&today).single()?;
            if &today > now {
                Some(today)
            } else {
                Some(today + chrono::Duration::days(1))
            }
        }
        Recurrence::Weekly { day, at } => {
            let wd = parse_weekday(day).ok()?;
            let t = parse_hhmm(at).ok()?;
            for delta in 0..8 {
                let date = now.date_naive() + chrono::Duration::days(delta);
                if date.weekday() == wd {
                    if let Some(dt) = Local.from_local_datetime(&date.and_time(t)).single() {
                        if &dt > now {
                            return Some(dt);
                        }
                    }
                }
            }
            None
        }
        Recurrence::Once { at } => {
            let when = DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&Local);
            if &when > now {
                Some(when)
            } else {
                None
            }
        }
    }
}

/// Schedules that should run now (polled, e.g. hourly by Task Scheduler).
/// Daily: due when never ran today. Weekly: due when never ran or ran 7+ days ago.
/// Once: due when never ran and its time has arrived.
pub fn due(path: &Path, now: &chrono::DateTime<Local>) -> Result<Vec<Schedule>, ScheduleError> {
    let all = load(path)?;
    Ok(all
        .into_iter()
        .filter(|s| {
            if !s.enabled {
                return false;
            }
            let last: Option<chrono::DateTime<Local>> = s
                .last_run
                .as_deref()
                .and_then(|l| DateTime::parse_from_rfc3339(l).ok())
                .map(|l| l.with_timezone(&Local));
            match &s.recurrence {
                Recurrence::Daily { .. } => {
                    let day_start = now
                        .date_naive()
                        .and_hms_opt(0, 0, 0)
                        .and_then(|d| Local.from_local_datetime(&d).earliest());
                    match (last, day_start) {
                        (Some(l), Some(start)) => l < start,
                        _ => true,
                    }
                }
                Recurrence::Weekly { .. } => match last {
                    None => true,
                    Some(l) => *now - l > chrono::Duration::days(7),
                },
                Recurrence::Once { at } => {
                    if last.is_some() {
                        return false;
                    }
                    DateTime::parse_from_rfc3339(at)
                        .map(|w| w.with_timezone(&Local) <= *now)
                        .unwrap_or(false)
                }
            }
        })
        .collect())
}

/// Suggested Windows Task Scheduler registration line for a schedule id.
pub fn schtasks_line(exe: &str, schedule_id: &str) -> String {
    std::format!("schtasks /create /tn \"LifeboatCraft\\{schedule_id}\" /tr \"\\\"{exe}\\\" schedule run-due --execute\" /sc daily /st 02:00 /f")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(std::format!("lifeboat-sched-test-{tag}.json"));
        let _ = std::fs::remove_file(&d);
        d
    }

    #[test]
    fn add_list_remove_round_trip() {
        let p = tmp("roundtrip");
        let s = add(
            &p,
            "nightly docs",
            "backup-files",
            "D:/docs",
            "D:/repo",
            "",
            Recurrence::Daily {
                at: "02:00".to_string(),
            },
            BTreeMap::new(),
        )
        .unwrap();
        assert!(s.id.starts_with("sch-"));
        let all = load(&p).unwrap();
        assert_eq!(all.len(), 1);
        assert!(remove(&p, &s.id).unwrap());
        assert!(load(&p).unwrap().is_empty());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn hostile_inputs_rejected() {
        let p = tmp("hostile");
        assert!(add(
            &p,
            "",
            "image",
            "a",
            "b",
            "",
            Recurrence::Daily {
                at: "02:00".to_string()
            },
            BTreeMap::new(),
        )
        .is_err());
        assert!(add(
            &p,
            "x",
            "nope",
            "a",
            "b",
            "",
            Recurrence::Daily {
                at: "02:00".to_string()
            },
            BTreeMap::new(),
        )
        .is_err());
        assert!(add(
            &p,
            "x",
            "image",
            "a",
            "b",
            "",
            Recurrence::Daily {
                at: "25:00".to_string()
            },
            BTreeMap::new(),
        )
        .is_err());
        assert!(add(
            &p,
            "x",
            "image",
            "a",
            "b",
            "",
            Recurrence::Weekly {
                day: "Funday".to_string(),
                at: "02:00".to_string()
            },
            BTreeMap::new(),
        )
        .is_err());
        assert!(!remove(&p, "sch-00000000").unwrap());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn due_respects_enabled_and_last_run() {
        let p = tmp("due");
        let now = Local::now();
        let s = add(
            &p,
            "d",
            "image",
            "a",
            "b",
            "",
            Recurrence::Daily {
                at: "00:00".to_string(),
            },
            BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(due(&p, &now).unwrap().len(), 1);
        mark_ran(&p, &s.id, &now.to_rfc3339()).unwrap();
        // Ran today: not due again until tomorrow.
        assert!(due(&p, &now).unwrap().is_empty());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn next_due_is_in_future() {
        let now = Local::now();
        let s = Schedule {
            id: "sch-1".to_string(),
            name: "n".to_string(),
            kind: "image".to_string(),
            bundle: "dev-repo-farm".to_string(),
            source: "a".to_string(),
            target: "b".to_string(),
            password_env: String::new(),
            opts: BTreeMap::new(),
            recurrence: Recurrence::Daily {
                at: "00:00".to_string(),
            },
            enabled: true,
            last_run: None,
        };
        let next = next_due(&s, &now).unwrap();
        assert!(next > now);
        let off = Schedule {
            enabled: false,
            ..s
        };
        assert!(next_due(&off, &now).is_none());
    }

    #[test]
    fn schtasks_line_names_task() {
        let line = schtasks_line("C:\\x\\lifeboat-mcp.exe", "sch-1");
        assert!(line.contains("sch-1"));
        assert!(line.contains("run-due"));
    }

    #[test]
    fn opts_round_trip_and_old_files_still_load() {
        let p = tmp("opts");
        let mut opts = BTreeMap::new();
        opts.insert("root".to_string(), "C:\\r".to_string());
        let s = add(
            &p,
            "remote nightly",
            "backup-files",
            "D:/docs",
            "opendal:fs",
            "",
            Recurrence::Daily {
                at: "02:00".to_string(),
            },
            opts,
        )
        .unwrap();
        assert_eq!(s.opts.get("root").map(String::as_str), Some("C:\\r"));
        // Reloaded identically (opts survive the JSON round trip).
        let all = load(&p).unwrap();
        assert_eq!(all[0].opts.get("root").map(String::as_str), Some("C:\\r"));
        // Old files without opts still load (serde default).
        let legacy = r#"[{"id":"sch-1","name":"n","kind":"image","bundle":"dev-repo-farm","source":"a","target":"b","password_env":"","recurrence":{"daily":{"at":"00:00"}},"enabled":true,"last_run":null}]"#;
        let old: Vec<Schedule> = serde_json::from_str(legacy).unwrap();
        assert!(old[0].opts.is_empty());
        let _ = std::fs::remove_file(&p);
    }
}
