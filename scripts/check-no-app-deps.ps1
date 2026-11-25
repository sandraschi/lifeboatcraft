param(
  [string]$RepoRoot = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = "Stop"
# PRD 13 build rule: engine crates must never depend on the app or egui.
$guarded = @("lifeboat-core", "lifeboat-image", "lifeboat-win", "lifeboat-repo")
$fail = $false
foreach ($c in $guarded) {
  $toml = Join-Path $RepoRoot "crates\$c\Cargo.toml"
  $text = Get-Content $toml -Raw
  if ($text -match "lifeboat-app" -or $text -match "eframe" -or $text -match "\begui\b") {
    Write-Host "FAIL: $c depends on app/egui"
    $fail = $true
  }
}
if ($fail) { exit 1 }
Write-Host "OK: engine crates are app-independent."
