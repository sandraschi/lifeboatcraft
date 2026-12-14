//! Hyper-V restore-and-boot gate (Tier 3 chunk 15).
//!
//! Proves a restored image is a valid virtual disk: restore the descriptor to
//! a VHDX under `workdir`, attach it to a throwaway Generation 1 VM, start the
//! VM, observe its state, then remove the VM. Generation 1 is required because
//! our exports carry an MBR partition table; a Gen2/UEFI boot needs ESP boot
//! files and is an explicit non-goal of this chunk.
//!
//! Safety: nothing touches a real disk. The only inputs are an image descriptor
//! and a chunk store; the only outputs are files under `workdir` and one VM
//! whose name always starts with `lifeboat-gate-` and which the gate removes
//! afterwards. Every string embedded in the generated PowerShell is validated
//! first (no quotes, backtick, `$`, or control chars), so a hostile descriptor
//! or workdir cannot break out of its literal.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Fixed VM name prefix. Cleanup deletes only VMs with this prefix.
pub const GATE_VM_PREFIX: &str = "lifeboat-gate-";
/// Bounds for user-tunable knobs.
pub const MEMORY_MB_MIN: u64 = 512;
pub const MEMORY_MB_MAX: u64 = 32_768;
pub const TIMEOUT_S_MIN: u64 = 30;
pub const TIMEOUT_S_MAX: u64 = 1_800;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootGateConfig {
    pub vm_name: String,
    pub vhdx_path: PathBuf,
    pub workdir: PathBuf,
    pub memory_mb: u64,
    pub switch_name: String,
    pub timeout_s: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootGatePlan {
    pub config: BootGateConfig,
    /// PowerShell that performs the VM lifecycle. Written to
    /// `<workdir>/boot-gate.ps1` by the caller and run elevated.
    pub script: String,
    pub warnings: Vec<String>,
}

/// Reject anything that could break out of a single-quoted PowerShell literal
/// or escape the workdir.
fn clean_literal(raw: &str, name: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 260 {
        return Err(std::format!("{name} must be 1..=260 chars"));
    }
    if t.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\'' | '"' | '`' | '$' | ';' | '|' | '&' | '<' | '>' | '\n' | '\r'
            )
    }) {
        return Err(std::format!(
            "{name} contains a character that cannot appear in a gate path ({raw:?})"
        ));
    }
    Ok(t.to_string())
}

fn clean_vm_suffix(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 48 {
        return Err("vm suffix must be 1..=48 chars".to_string());
    }
    if !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(std::format!(
            "vm suffix may only contain letters, digits and dashes, got {raw:?}"
        ));
    }
    Ok(t.to_string())
}

/// Build the gate config. `workdir` must be absolute and must not be a system
/// location; the VHDX always lands directly inside it.
pub fn plan_boot_gate(
    workdir: &Path,
    vm_suffix: &str,
    memory_mb: u64,
    switch_name: &str,
    timeout_s: u64,
) -> Result<BootGatePlan, String> {
    if !workdir.is_absolute() {
        return Err("workdir must be an absolute path".to_string());
    }
    let workdir_s = clean_literal(&workdir.to_string_lossy(), "workdir")?;
    let lowered = workdir_s.to_ascii_lowercase();
    for sys in [
        r"c:\windows",
        r"c:\program files",
        r"c:\program files (x86)",
        r"c:\programdata\microsoft",
    ] {
        if lowered == sys || lowered.starts_with(&std::format!("{sys}\\")) {
            return Err(std::format!(
                "workdir must not be inside a system location ({workdir_s})"
            ));
        }
    }
    if workdir_s.len() <= 3 {
        return Err("workdir must not be a drive root".to_string());
    }
    if !(MEMORY_MB_MIN..=MEMORY_MB_MAX).contains(&memory_mb) {
        return Err(std::format!(
            "memory_mb must be {MEMORY_MB_MIN}..={MEMORY_MB_MAX}"
        ));
    }
    if !(TIMEOUT_S_MIN..=TIMEOUT_S_MAX).contains(&timeout_s) {
        return Err(std::format!(
            "timeout_s must be {TIMEOUT_S_MIN}..={TIMEOUT_S_MAX}"
        ));
    }
    let switch_clean = clean_literal(switch_name, "switch")?;
    let suffix = clean_vm_suffix(vm_suffix)?;
    let vm_name = std::format!("{GATE_VM_PREFIX}{suffix}");
    let vhdx_path = workdir.join("gate.vhdx");
    let config = BootGateConfig {
        vm_name: vm_name.clone(),
        vhdx_path: vhdx_path.clone(),
        workdir: workdir.to_path_buf(),
        memory_mb,
        switch_name: switch_clean.clone(),
        timeout_s,
    };
    let script = render_script(&config);
    let warnings = vec![
        "the gate proves Hyper-V accepts the restored VHDX and starts the VM; \
         a data-only image has no bootloader, so 'no OS found' from the firmware \
         is the expected observation, not a failure"
            .to_string(),
    ];
    Ok(BootGatePlan {
        config,
        script,
        warnings,
    })
}

fn render_script(c: &BootGateConfig) -> String {
    // All interpolations come from validated literals (see clean_literal), so no
    // quoting escape is possible here.
    std::format!(
        r#"# LifeboatCraft boot gate. Generated, not hand-written.
# VM: {vm} | VHDX: {vhdx} | timeout: {timeout}s
$ErrorActionPreference = 'Stop'
$report = [ordered]@{{ vm = '{vm}'; vhdx = '{vhdx}'; events = @() }}
function Ev([string]$m) {{ $report.events += $m; Write-Output $m }}
try {{
  if (Get-VM -Name '{vm}' -ErrorAction SilentlyContinue) {{
    Ev 'cleanup: removing stale gate VM'
    Stop-VM -Name '{vm}' -TurnOff -Force -ErrorAction SilentlyContinue
    Remove-VM -Name '{vm}' -Force -ErrorAction SilentlyContinue
  }}
  Ev 'create: New-VM Generation 1'
  New-VM -Name '{vm}' -MemoryStartupBytes ({mem}MB) -VHDPath '{vhdx}' -Generation 1 -SwitchName '{switch}' | Out-Null
  Ev 'start'
  Start-VM -Name '{vm}'
  $deadline = (Get-Date).AddSeconds({timeout})
  $last = ''
  while ((Get-Date) -lt $deadline) {{
    $v = Get-VM -Name '{vm}'
    if ($v.State -ne $last) {{ $last = $v.State.ToString(); Ev ("state: " + $last) }}
    $hb = (Get-VMIntegrationService -VMName '{vm}' | Where-Object {{ $_.Name -like '*Heartbeat*' }} | Select-Object -First 1).PrimaryStatusDescription
    if ($hb -and $hb -ne $last) {{ $last = $hb; Ev ("heartbeat: " + $hb) }}
    if ($v.State -eq 'Off') {{ break }}
    Start-Sleep -Seconds 5
  }}
  $end = (Get-VM -Name '{vm}').State.ToString()
  Ev ("end_state: " + $end)
  $report.end_state = $end
}} catch {{
  Ev ("ERROR: " + $_.Exception.Message)
  $report.error = $_.Exception.Message
}} finally {{
  Ev 'cleanup: Stop-VM + Remove-VM'
  Stop-VM -Name '{vm}' -TurnOff -Force -ErrorAction SilentlyContinue
  Start-Sleep -Seconds 2
  Remove-VM -Name '{vm}' -Force -ErrorAction SilentlyContinue
  $left = Get-VM -Name '{vm}' -ErrorAction SilentlyContinue
  $report.vm_removed = ($null -eq $left)
  Ev ("vm_removed: " + $report.vm_removed)
}}
$report | ConvertTo-Json -Depth 4
"#,
        vm = c.vm_name,
        vhdx = c.vhdx_path.display(),
        mem = c.memory_mb,
        switch = c.switch_name,
        timeout = c.timeout_s,
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn workdir() -> PathBuf {
        PathBuf::from(r"C:\Temp\lb-gate-test")
    }

    // The boot gate drives Hyper-V, so its planner only accepts absolute Windows
    // paths. `C:\Temp\...` is not absolute on Linux or macOS, where the planner
    // correctly rejects it; these two happy-path tests therefore run on Windows.
    #[cfg(windows)]
    #[test]
    fn plan_builds_sanitized_vm_and_script() {
        let plan = plan_boot_gate(&workdir(), "run-01", 2048, "Default Switch", 120).unwrap();
        assert_eq!(plan.config.vm_name, "lifeboat-gate-run-01");
        assert_eq!(plan.config.vhdx_path, workdir().join("gate.vhdx"));
        assert!(plan.script.contains("New-VM -Name 'lifeboat-gate-run-01'"));
        assert!(plan
            .script
            .contains("Remove-VM -Name 'lifeboat-gate-run-01'"));
        assert!(plan.script.contains("-Generation 1"));
        assert!(plan.warnings.iter().any(|w| w.contains("no OS found")));
    }

    #[test]
    fn hostile_vm_suffix_rejected() {
        assert!(plan_boot_gate(&workdir(), "x';evil", 2048, "Default Switch", 120).is_err());
        assert!(plan_boot_gate(&workdir(), "a b", 2048, "Default Switch", 120).is_err());
        assert!(plan_boot_gate(&workdir(), "", 2048, "Default Switch", 120).is_err());
    }

    #[test]
    fn hostile_paths_rejected() {
        let evil = PathBuf::from(r"C:\Temp\it's-here");
        assert!(plan_boot_gate(&evil, "ok", 2048, "Default Switch", 120).is_err());
        let rel = PathBuf::from(r"Temp\gate");
        assert!(plan_boot_gate(&rel, "ok", 2048, "Default Switch", 120).is_err());
        let root = PathBuf::from(r"C:\");
        assert!(plan_boot_gate(&root, "ok", 2048, "Default Switch", 120).is_err());
        let sys = PathBuf::from(r"C:\Windows\Temp\gate");
        assert!(plan_boot_gate(&sys, "ok", 2048, "Default Switch", 120).is_err());
    }

    #[test]
    fn bounds_enforced() {
        assert!(plan_boot_gate(&workdir(), "ok", 256, "Default Switch", 120).is_err());
        assert!(plan_boot_gate(&workdir(), "ok", 2048, "Default Switch", 5).is_err());
        assert!(plan_boot_gate(&workdir(), "ok", 2048, "Default Switch", 99999).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn script_never_reports_boot_success_by_itself() {
        // The script observes and reports; it must not declare success, because
        // only the caller (which knows whether the image is bootable) can judge.
        let plan = plan_boot_gate(&workdir(), "obs", 2048, "Default Switch", 60).unwrap();
        assert!(!plan.script.to_lowercase().contains("pass"));
        assert!(!plan.script.to_lowercase().contains("success"));
        assert!(plan.script.contains("end_state"));
    }
}
