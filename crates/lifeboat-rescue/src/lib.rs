#![forbid(unsafe_code)]
//! lifeboat-rescue: rescue media built from the local WinRE image.
//!
//! WinPE and WinRE images may not be redistributed, so the rescue environment is
//! assembled on the user's own machine from files Windows already has (or from the
//! Windows ADK if it is installed). This crate discovers and validates that image,
//! stages a ramdisk layout, and emits the exact commands for each target.
//!
//! Safety: nothing here modifies the boot configuration or a USB device. Plans are
//! data (`PlanStep`), and destructive steps are marked `NeedsConfirmation`. The
//! caller decides whether to execute them, which keeps the MCP surface plan-only.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod bootgate;
pub mod drivers;

/// A WIM must start with this 8-byte signature.
const WIM_MAGIC: &[u8; 8] = b"MSWIM\0\0\0";
/// Below this a "WIM" is a stub or truncated download, not a bootable image.
const MIN_WIM_BYTES: u64 = 32 * 1024 * 1024;

/// The WinRE location recorded by `reagentc` in ReAgent.xml. The offset is a
/// partition start in bytes, which is what makes an undrivelettered recovery
/// partition findable: match it against enumerated partitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReagentLocation {
    /// Directory on the recovery partition, e.g. "\Recovery\WindowsRE".
    pub path: String,
    pub offset: u64,
    pub guid: String,
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!("{name}=\"");
    let start = tag.find(&pat)? + pat.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Parse the `<WinreLocation .../>` element out of ReAgent.xml.
///
/// Hand-parsed on purpose: one attribute triple from a file Windows writes does
/// not justify an XML dependency in an engine crate.
pub fn parse_reagent(xml: &str) -> Option<ReagentLocation> {
    let start = xml.find("<WinreLocation")?;
    let end = xml[start..].find("/>")? + start + 2;
    let tag = &xml[start..end];
    let path = attr(tag, "path")?.to_string();
    let offset: u64 = attr(tag, "offset")?.parse().ok()?;
    let guid = attr(tag, "guid")?.to_string();
    if path.trim().is_empty() {
        return None;
    }
    Some(ReagentLocation { path, offset, guid })
}

/// Path to a file inside an undrivelettered partition, using the volume device
/// namespace. `rel` is a partition-rooted directory such as "\Recovery\WindowsRE".
pub fn globalroot_wim(disk: u32, part: u32, rel: &str) -> PathBuf {
    let rel = rel.trim_end_matches(['\\', '/']);
    PathBuf::from(format!(
        r"\\?\GLOBALROOT\device\harddisk{disk}\partition{part}{rel}\WinRE.wim"
    ))
}

/// Same file reached through a volume device path (e.g.
/// "\\?\Volume{guid}\"). This form needs no elevation to enumerate, which is how
/// a normal user can find the recovery image.
pub fn volume_guid_wim(volume_device: &str, rel: &str) -> PathBuf {
    let dev = volume_device.trim_end_matches(['\\', '/']);
    let rel = rel.trim_matches(['\\', '/']);
    PathBuf::from(format!("{dev}\\{rel}\\WinRE.wim"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RescueTarget {
    Usb { drive: String },
    Iso { file: String },
    BootMenu,
}

/// Where a rescue image came from, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WinreKind {
    /// C:\Windows\System32\Recovery\WinRE.wim (the installed recovery image).
    Installed,
    /// \Recovery\WindowsRE\WinRE.wim on a recovery partition.
    RecoveryPartition,
    /// WinPE from the Windows ADK (needs the ADK installed).
    AdkWinPe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WinreSource {
    pub path: PathBuf,
    pub kind: WinreKind,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PlanStep {
    CopyFile { from: PathBuf, to: PathBuf },
    RunCommand { program: String, args: Vec<String> },
    NeedsConfirmation { what: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RescuePlan {
    pub target: RescueTarget,
    pub source: Option<WinreSource>,
    pub staging_dir: PathBuf,
    pub steps: Vec<PlanStep>,
    pub warnings: Vec<String>,
}

/// Candidate locations, most preferred first. `windows_root` is normally C:\Windows.
pub fn winre_candidates(windows_root: &Path) -> Vec<(PathBuf, WinreKind)> {
    let mut out = vec![
        (
            windows_root
                .join("System32")
                .join("Recovery")
                .join("WinRE.wim"),
            WinreKind::Installed,
        ),
        (
            windows_root
                .join("System32")
                .join("Recovery")
                .join("Winre.wim"),
            WinreKind::Installed,
        ),
    ];
    // Recovery partition staging (mounted or drive-lettered).
    for letter in 'C'..='Z' {
        let p = PathBuf::from(format!("{letter}:\\Recovery\\WindowsRE\\WinRE.wim"));
        out.push((p, WinreKind::RecoveryPartition));
    }
    // ADK WinPE.
    for base in [
        r"C:\Program Files (x86)\Windows Kits\10\Assessment and Deployment Kit",
        r"C:\Program Files\Windows Kits\10\Assessment and Deployment Kit",
    ] {
        for arch in ["amd64", "arm64", "x86"] {
            out.push((
                PathBuf::from(format!(
                    r"{base}\Windows Preinstallation Environment\{arch}\en-us\winpe.wim"
                )),
                WinreKind::AdkWinPe,
            ));
        }
    }
    out
}

/// Validate one candidate. Returns `None` for missing, tiny or non-WIM files so a
/// stub cannot be mistaken for a bootable image.
pub fn validate_wim(path: &Path, kind: WinreKind) -> Option<WinreSource> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() < MIN_WIM_BYTES {
        return None;
    }
    let mut head = [0u8; 8];
    let mut f = std::fs::File::open(path).ok()?;
    std::io::Read::read_exact(&mut f, &mut head).ok()?;
    if &head != WIM_MAGIC {
        return None;
    }
    Some(WinreSource {
        path: path.to_path_buf(),
        kind,
        bytes: meta.len(),
    })
}

/// Discover every usable rescue image, best first.
///
/// De-duplicated by path, and also by (kind, size): one WinRE.wim is reachable
/// through a GLOBALROOT path and a volume device path, and reporting it twice
/// would look like two recovery images.
pub fn find_winre_in(candidates: &[(PathBuf, WinreKind)]) -> Vec<WinreSource> {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut out: Vec<WinreSource> = Vec::new();
    for (path, kind) in candidates {
        let key = path.to_string_lossy().to_lowercase();
        if seen
            .iter()
            .any(|p| p.to_string_lossy().to_lowercase() == key)
        {
            continue;
        }
        if let Some(src) = validate_wim(path, *kind) {
            if out
                .iter()
                .any(|s| s.kind == src.kind && s.bytes == src.bytes)
            {
                continue;
            }
            seen.push(path.clone());
            out.push(src);
        }
    }
    out
}

/// Discover against the live machine.
pub fn find_winre() -> Vec<WinreSource> {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    find_winre_in(&winre_candidates(Path::new(&root)))
}

/// Build a plan for `target` from `source`. Pure: no filesystem writes.
pub fn plan_rescue(target: &RescueTarget, source: Option<&WinreSource>) -> RescuePlan {
    let staging_dir = PathBuf::from(r"C:\Lifeboat\Rescue");
    let mut steps = Vec::new();
    let mut warnings = Vec::new();

    match source {
        None => warnings.push(
            "no WinRE or WinPE image found: install the Windows ADK, or run on a machine whose \
             recovery image is intact"
                .to_string(),
        ),
        Some(src) => {
            if src.kind == WinreKind::AdkWinPe {
                warnings.push(
                    "WinPE from the ADK has no backup tooling inside it; LifeboatCraft binaries \
                     must be injected into the image (DISM /Add-Driver, or mount+copy)"
                        .to_string(),
                );
            }
            steps.push(PlanStep::CopyFile {
                from: src.path.clone(),
                to: staging_dir.join("WinRE.wim"),
            });
        }
    }

    match target {
        RescueTarget::BootMenu => {
            let wim = staging_dir.join("WinRE.wim");
            steps.push(PlanStep::NeedsConfirmation {
                what: "add a boot menu entry (modifies the live BCD store)".to_string(),
            });
            // Documented ramdisk boot: point a copy of the current entry at the WIM.
            steps.push(PlanStep::RunCommand {
                program: "bcdedit".to_string(),
                args: vec![
                    "/create".into(),
                    "{ramdiskoptions}".into(),
                    "/d".into(),
                    "Lifeboat Ramdisk".into(),
                ],
            });
            steps.push(PlanStep::RunCommand {
                program: "bcdedit".to_string(),
                args: vec![
                    "/set".into(),
                    "{ramdiskoptions}".into(),
                    "ramdisksdidevice".into(),
                    "partition=C:".into(),
                ],
            });
            steps.push(PlanStep::RunCommand {
                program: "bcdedit".to_string(),
                args: vec![
                    "/set".into(),
                    "{ramdiskoptions}".into(),
                    "ramdisksdipath".into(),
                    r"\Lifeboat\Rescue\boot.sdi".into(),
                ],
            });
            steps.push(PlanStep::RunCommand {
                program: "bcdedit".to_string(),
                args: vec![
                    "/copy".into(),
                    "{current}".into(),
                    "/d".into(),
                    "LifeboatCraft Rescue".into(),
                ],
            });
            steps.push(PlanStep::RunCommand {
                program: "bcdedit".to_string(),
                args: vec![
                    "/set".into(),
                    "{new}".into(),
                    "device".into(),
                    format!("ramdisk=[C:]{},{{ramdiskoptions}}", wim.display()),
                ],
            });
            steps.push(PlanStep::RunCommand {
                program: "bcdedit".to_string(),
                args: vec!["/set".into(), "{new}".into(), "winpe".into(), "yes".into()],
            });
        }
        RescueTarget::Iso { file } => {
            steps.push(PlanStep::RunCommand {
                program: "oscdimg".to_string(),
                args: vec![
                    "-b".into(),
                    r"C:\Lifeboat\Rescue\etfsboot.com".into(),
                    "-h".into(),
                    "-m".into(),
                    "-o".into(),
                    "-u2".into(),
                    staging_dir.display().to_string(),
                    file.clone(),
                ],
            });
            warnings.push(
                "oscdimg ships with the Windows ADK; without it no ISO is produced".to_string(),
            );
        }
        RescueTarget::Usb { drive } => {
            steps.push(PlanStep::NeedsConfirmation {
                what: format!("erase and reformat {drive}: as FAT32 (all data on it is lost)"),
            });
            steps.push(PlanStep::RunCommand {
                program: "format".to_string(),
                args: vec![
                    format!("{drive}:"),
                    "/FS:FAT32".into(),
                    "/Q".into(),
                    "/Y".into(),
                ],
            });
        }
    }
    RescuePlan {
        target: target.clone(),
        source: source.cloned(),
        staging_dir,
        steps,
        warnings,
    }
}

/// Copy the source image into `staging` as WinRE.wim. Real file work, no boot changes.
pub fn stage_image(source: &WinreSource, staging: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(staging)?;
    let dest = staging.join("WinRE.wim");
    std::fs::copy(&source.path, &dest)?;
    Ok(dest)
}

/// Boot repair plan after a restore: point the ESP at the restored Windows.
/// Pure data, never executed here. Letters accept `C:`, `C` or `C:\` so the CLI
/// can pass a bare letter; anything else is rejected before it can become a
/// bcdboot argument.
pub fn boot_repair_plan(windows_letter: &str, esp_letter: &str) -> Result<Vec<PlanStep>, String> {
    fn letter(raw: &str, name: &str) -> Result<char, String> {
        let t = raw.trim().to_ascii_uppercase();
        let mut chars = t.chars();
        let first = chars
            .next()
            .ok_or_else(|| std::format!("{name} drive must be a letter like C:, got {raw:?}"))?;
        if !first.is_ascii_alphabetic() {
            return Err(std::format!(
                "{name} drive must be a letter like C:, got {raw:?}"
            ));
        }
        let rest: String = chars.collect();
        if !rest.is_empty() && rest != ":" && rest != ":\\" && rest != ":/" {
            return Err(std::format!(
                "{name} drive must be a letter like C:, got {raw:?}"
            ));
        }
        Ok(first)
    }
    let w = letter(windows_letter, "windows")?;
    let s = letter(esp_letter, "esp")?;
    Ok(vec![
        PlanStep::NeedsConfirmation {
            what: std::format!(
                "repair boot files: write {s}: bootloader pointing at {w}:\\Windows"
            ),
        },
        PlanStep::RunCommand {
            program: "bcdboot".to_string(),
            args: vec![
                std::format!("{w}:\\Windows"),
                "/s".to_string(),
                std::format!("{s}:"),
                "/f".to_string(),
                "UEFI".to_string(),
            ],
        },
    ])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmpdir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "lb-rescue-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn write_wim(path: &Path, magic: &[u8; 8], len: u64) {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).unwrap();
        }
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(magic).unwrap();
        f.set_len(len).unwrap();
    }

    #[test]
    fn parses_reagent_winre_location() {
        // Shape taken from a live Windows 11 ReAgent.xml.
        let xml = r#"<?xml version='1.0' encoding='utf-8'?>
<WindowsRE version="2.0">
  <WinreBCD id="{3ee74289-c135-11f1-9651-e0d464de2ae6}"/>
  <WinreLocation path="\Recovery\WindowsRE" id="0" offset="1999534817280" guid="{1e116bc3-ead1-4775-8f6e-9d49c0b71275}"/>
  <ImageLocation path="" id="0" offset="0" guid="{00000000-0000-0000-0000-000000000000}"/>
</WindowsRE>"#;
        let loc = parse_reagent(xml).unwrap();
        assert_eq!(loc.path, r"\Recovery\WindowsRE");
        assert_eq!(loc.offset, 1_999_534_817_280);
        assert_eq!(loc.guid, "{1e116bc3-ead1-4775-8f6e-9d49c0b71275}");
    }

    #[test]
    fn empty_image_location_is_not_a_source() {
        let xml = r#"<WindowsRE><WinreLocation path="" offset="0" guid="{0}"/></WindowsRE>"#;
        assert!(parse_reagent(xml).is_none());
    }

    #[test]
    fn globalroot_path_shape() {
        let p = globalroot_wim(1, 3, r"\Recovery\WindowsRE");
        assert_eq!(
            p.to_string_lossy(),
            r"\\?\GLOBALROOT\device\harddisk1\partition3\Recovery\WindowsRE\WinRE.wim"
        );
    }

    #[test]
    fn volume_guid_path_has_no_double_separator() {
        // FindFirstVolumeW returns the device with a trailing backslash and
        // ReAgent.xml records the directory with a leading one.
        let p = volume_guid_wim(
            r"\\?\Volume{8b99df36-e47e-4d21-8a14-ae0221a4f208}\",
            r"\Recovery\WindowsRE",
        );
        assert_eq!(
            p.to_string_lossy(),
            r"\\?\Volume{8b99df36-e47e-4d21-8a14-ae0221a4f208}\Recovery\WindowsRE\WinRE.wim"
        );
        assert!(!p.to_string_lossy().contains(r"\\Recovery"));
    }

    #[test]
    fn boot_repair_is_gated_and_validated() {
        let steps = boot_repair_plan("C:", "S:").unwrap();
        assert!(matches!(steps[0], PlanStep::NeedsConfirmation { .. }));
        assert!(matches!(
            &steps[1],
            PlanStep::RunCommand { program, args }
            if program == "bcdboot" && args[0] == r"C:\Windows" && args[2] == "S:"
        ));
        assert!(boot_repair_plan("C:\\Windows", "S:").is_err());
        assert!(boot_repair_plan("C:", "esp").is_err());
    }

    #[test]
    fn accepts_a_real_wim_header() {
        let dir = tmpdir("ok");
        let p = dir.join("WinRE.wim");
        write_wim(&p, WIM_MAGIC, MIN_WIM_BYTES + 1024);
        let found = find_winre_in(&[(p.clone(), WinreKind::Installed)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, WinreKind::Installed);
        assert!(found[0].bytes > MIN_WIM_BYTES);
    }

    #[test]
    fn rejects_wrong_magic_and_tiny_files() {
        let dir = tmpdir("bad");
        let bad_magic = dir.join("a.wim");
        write_wim(&bad_magic, b"NOTAWIM\0", MIN_WIM_BYTES + 1024);
        let tiny = dir.join("b.wim");
        write_wim(&tiny, WIM_MAGIC, 4096);
        let found = find_winre_in(&[
            (bad_magic, WinreKind::Installed),
            (tiny, WinreKind::RecoveryPartition),
        ]);
        assert!(found.is_empty(), "stubs must never be accepted as bootable");
    }

    #[test]
    fn dedupes_case_insensitively() {
        let dir = tmpdir("dup");
        let p = dir.join("WinRE.wim");
        write_wim(&p, WIM_MAGIC, MIN_WIM_BYTES + 1);
        let found = find_winre_in(&[
            (p.clone(), WinreKind::Installed),
            (p.clone(), WinreKind::RecoveryPartition),
        ]);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn no_source_warns_and_still_plans() {
        let plan = plan_rescue(&RescueTarget::BootMenu, None);
        assert!(plan.source.is_none());
        assert!(plan.warnings.iter().any(|w| w.contains("no WinRE")));
        assert!(!plan.steps.is_empty());
    }

    #[test]
    fn boot_menu_requires_confirmation_before_bcd() {
        let src = WinreSource {
            path: PathBuf::from(r"C:\x\WinRE.wim"),
            kind: WinreKind::Installed,
            bytes: MIN_WIM_BYTES,
        };
        let plan = plan_rescue(&RescueTarget::BootMenu, Some(&src));
        let first_bcd = plan.steps.iter().position(
            |s| matches!(s, PlanStep::RunCommand { program, .. } if program == "bcdedit"),
        );
        let confirm = plan
            .steps
            .iter()
            .position(|s| matches!(s, PlanStep::NeedsConfirmation { .. }));
        assert!(confirm.is_some(), "BCD change must be gated");
        assert!(
            confirm.unwrap() < first_bcd.unwrap(),
            "gate must come first"
        );
    }

    #[test]
    fn usb_plan_gates_destruction() {
        let plan = plan_rescue(&RescueTarget::Usb { drive: "F".into() }, None);
        assert!(plan
            .steps
            .iter()
            .any(|s| matches!(s, PlanStep::NeedsConfirmation { what } if what.contains("erase"))));
    }

    #[test]
    fn staging_copies_the_image() {
        let dir = tmpdir("stage");
        let src_path = dir.join("src").join("WinRE.wim");
        write_wim(&src_path, WIM_MAGIC, MIN_WIM_BYTES + 1);
        let src = WinreSource {
            path: src_path,
            kind: WinreKind::Installed,
            bytes: MIN_WIM_BYTES + 1,
        };
        let dest = stage_image(&src, &dir.join("staging")).unwrap();
        assert!(dest.exists());
        assert_eq!(std::fs::metadata(&dest).unwrap().len(), MIN_WIM_BYTES + 1);
    }
}
