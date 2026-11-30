//! Universal restore: offline driver injection (Tier 4 chunk 18).
//!
//! After restoring Windows to dissimilar hardware, the restored system needs
//! its storage/network/chipset drivers. This module enumerates driver packages
//! (`.inf` files with a `[Version]` section) and renders the DISM steps that
//! inject them into a mounted offline image. Plans are data; the CLI executes
//! them, MCP only plans them.
//!
//! Safety: the injection target must be an offline Windows (it must contain
//! `Windows\\System32\\config\\SYSTEM` and must not be the running system).
//! Driver *sources* may be anywhere readable, including the live DriverStore
//! (exporting the running system's drivers into an image is a real workflow).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One driver package: an .inf plus its parsed `[Version]` identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverPackage {
    pub inf_path: PathBuf,
    pub provider: String,
    pub class: String,
    pub driver_ver: String,
}

/// Parse the `[Version]` section of an .inf. Returns None when the file is not
/// a Windows driver inf (wrong signature or no Version section).
pub fn parse_inf_version(text: &str) -> Option<(String, String, String)> {
    let mut in_version = false;
    let mut signature_ok = false;
    let mut provider: Option<String> = None;
    let mut class: Option<String> = None;
    let mut driver_ver: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            in_version = line.eq_ignore_ascii_case("[version]");
            continue;
        }
        if !in_version || line.is_empty() || line.starts_with(';') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        // Strip inline comments and surrounding quotes.
        let value = v
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        match k.trim().to_ascii_lowercase().as_str() {
            "signature" => {
                signature_ok = value.eq_ignore_ascii_case("$windows nt$");
            }
            "provider" => provider = Some(value),
            "class" => class = Some(value),
            "driverver" => driver_ver = Some(value),
            _ => {}
        }
    }
    if !signature_ok {
        return None;
    }
    Some((
        provider.unwrap_or_default(),
        class.unwrap_or_default(),
        driver_ver.unwrap_or_default(),
    ))
}

/// Decode an .inf as UTF-8, falling back to UTF-16LE (Windows drivers are
/// routinely UTF-16 with a BOM; `read_to_string` rejects those as invalid).
fn decode_inf(bytes: &[u8]) -> Option<String> {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Some(s.to_string());
    }
    let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
    let (chunks, remainder) = body.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let units: Vec<u16> = chunks.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16(&units).ok()
}

/// Recursively list driver packages under `dir`. Unreadable files and non-inf
/// content are skipped, never fatal: a driver folder routinely contains catalogs
/// and binaries alongside the infs.
pub fn list_drivers(dir: &Path) -> Result<Vec<DriverPackage>, String> {
    if !dir.is_dir() {
        return Err(std::format!(
            "driver source is not a directory: {}",
            dir.display()
        ));
    }
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries =
            std::fs::read_dir(&d).map_err(|e| std::format!("list {}: {e}", d.display()))?;
        for e in entries {
            let e = e.map_err(|e| std::format!("list {}: {e}", d.display()))?;
            let path = e.path();
            let kind = std::fs::symlink_metadata(&path)
                .map_err(|e| std::format!("stat {}: {e}", path.display()))?
                .file_type();
            if kind.is_symlink() {
                continue;
            } else if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|x| x.eq_ignore_ascii_case("inf"))
            {
                let bytes = std::fs::read(&path).unwrap_or_default();
                let text = decode_inf(&bytes).unwrap_or_default();
                if let Some((provider, class, driver_ver)) = parse_inf_version(&text) {
                    out.push(DriverPackage {
                        inf_path: path,
                        provider,
                        class,
                        driver_ver,
                    });
                }
            }
        }
        if out.len() > 100_000 {
            return Err("driver source holds over 100k infs; refusing".to_string());
        }
    }
    out.sort_by(|a, b| a.inf_path.cmp(&b.inf_path));
    Ok(out)
}

/// Validate an injection target: must exist, must look like an offline Windows
/// (SYSTEM hive present), and must not be the running system.
pub fn validate_target(windows_dir: &Path) -> Result<PathBuf, String> {
    let hive = windows_dir.join("System32").join("config").join("SYSTEM");
    if !hive.is_file() {
        // is_file() is false both when the hive is absent and when it cannot
        // be read (access denied unelevated). Say which case is likely.
        let hint = if windows_dir.join("System32").is_dir() {
            " (the hive is absent, or it cannot be read: run elevated)"
        } else {
            ""
        };
        return Err(std::format!(
            "not a readable Windows install (no {}{}): {}",
            hive.display(),
            hint,
            windows_dir.display()
        ));
    }
    // The running system is never a valid injection target.
    if let Ok(root) = std::env::var("SystemRoot") {
        let canon = |p: &Path| {
            std::fs::canonicalize(p)
                .unwrap_or_else(|_| p.to_path_buf())
                .to_string_lossy()
                .to_lowercase()
        };
        let live = canon(Path::new(&root));
        let want = canon(windows_dir);
        if !live.is_empty() && want == live {
            return Err(
                "refusing to inject into the running Windows; target an offline image".to_string(),
            );
        }
    }
    Ok(windows_dir.to_path_buf())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjectPlan {
    pub windows_dir: PathBuf,
    pub driver_dir: PathBuf,
    pub packages: usize,
    pub dism_args: Vec<String>,
    pub warnings: Vec<String>,
}

/// Render the DISM step for an offline image. Pure: validates, never executes.
pub fn plan_inject(windows_dir: &Path, driver_dir: &Path) -> Result<InjectPlan, String> {
    let windows = validate_target(windows_dir)?;
    let packages = list_drivers(driver_dir)?;
    if packages.is_empty() {
        return Err(std::format!(
            "no driver packages (.inf with a [Version] section) under {}",
            driver_dir.display()
        ));
    }
    Ok(InjectPlan {
        dism_args: vec![
            std::format!("/Image:{}", windows.display()),
            "/Add-Driver".to_string(),
            std::format!("/Driver:{}", driver_dir.display()),
            "/Recurse".to_string(),
        ],
        windows_dir: windows,
        driver_dir: driver_dir.to_path_buf(),
        packages: packages.len(),
        warnings: vec![
            "unsigned drivers fail unless /ForceUnsigned is added explicitly".to_string(),
        ],
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(std::format!(
            "lb-drivers-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    const SAMPLE_INF: &str = "; sample\r\n[Version]\r\nSignature=\"$WINDOWS NT$\"\r\nClass=Net\r\nClassGuid={4d36e972-e325-11ce-bfc1-08002be10318}\r\nProvider=%MSFT%\r\nDriverVer=06/21/2006,10.0.26100.1\r\n";

    #[test]
    fn parses_version_section() {
        let (provider, class, ver) = parse_inf_version(SAMPLE_INF).unwrap();
        assert_eq!(provider, "%MSFT%");
        assert_eq!(class, "Net");
        assert_eq!(ver, "06/21/2006,10.0.26100.1");
    }

    #[test]
    fn wrong_signature_rejected() {
        assert!(parse_inf_version("[Version]\nSignature=\"$Chicago$\"\n").is_none());
        assert!(parse_inf_version("no sections here").is_none());
    }

    #[test]
    fn utf16_inf_decodes() {
        // Windows ships most INFs as UTF-16LE with a BOM; read_to_string
        // rejects those, so the enumerator must decode them itself.
        let mut bytes = vec![0xFF, 0xFE];
        for u in SAMPLE_INF.encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let text = decode_inf(&bytes).unwrap();
        let (provider, class, _) = parse_inf_version(&text).unwrap();
        assert_eq!(provider, "%MSFT%");
        assert_eq!(class, "Net");
    }

    #[test]
    fn lists_nested_infs_skips_junk() {
        let dir = tmpdir("list");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.inf"), SAMPLE_INF).unwrap();
        std::fs::write(dir.join("sub").join("b.INF"), SAMPLE_INF).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a driver").unwrap();
        std::fs::write(dir.join("c.inf"), "junk").unwrap();
        let found = list_drivers(&dir).unwrap();
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|p| p.class == "Net"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn target_needs_system_hive() {
        let dir = tmpdir("nohive");
        assert!(validate_target(&dir).is_err());
        std::fs::create_dir_all(dir.join("Windows").join("System32").join("config")).unwrap();
        std::fs::write(
            dir.join("Windows")
                .join("System32")
                .join("config")
                .join("SYSTEM"),
            b"fake",
        )
        .unwrap();
        // A fake hive passes shape validation (content is DISM's business).
        assert!(validate_target(&dir.join("Windows")).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn running_windows_refused() {
        if let Ok(root) = std::env::var("SystemRoot") {
            let hive = Path::new(&root)
                .join("System32")
                .join("config")
                .join("SYSTEM");
            if hive.is_file() {
                assert!(validate_target(Path::new(&root)).is_err());
            }
        }
    }

    #[test]
    fn plan_names_dism_args() {
        let dir = tmpdir("plan");
        std::fs::write(dir.join("d.inf"), SAMPLE_INF).unwrap();
        std::fs::create_dir_all(dir.join("W").join("System32").join("config")).unwrap();
        std::fs::write(
            dir.join("W").join("System32").join("config").join("SYSTEM"),
            b"fake",
        )
        .unwrap();
        // Point away from SystemRoot so the guard cannot trip on test machines.
        let plan = plan_inject(&dir.join("W"), &dir).unwrap();
        assert_eq!(plan.packages, 1);
        assert!(plan.dism_args.iter().any(|a| a == "/Add-Driver"));
        assert!(plan.dism_args.iter().any(|a| a == "/Recurse"));
        assert!(plan.warnings.iter().any(|w| w.contains("ForceUnsigned")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
