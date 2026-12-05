# HANDOVER 2026-12-05 - v0.1.0-alpha interim release (spark)

- Status: released. Tag `v0.1.0-alpha` pushed; GitHub pre-release live at
  `releases/tag/v0.1.0-alpha` with `lifeboat-mcp.exe` (31 MB) +
  `lifeboat-app.exe` (33 MB), release profile, notes = honest scope
  (proven backup maker, not a recovery guarantee).
- Preconditions found on arrival: main was already in sync with origin
  (the 14 unpushed commits got pushed by another session in between), CI
  runs clippy/test/fmt/no-app-deps on push. Release build took 3m17s, exit 0.
- Tree: 160 tests green, clippy clean, no-app-deps enforced by CI.
- Recorded in CHANGELOG (incl. the missing chunk-19 entry).
- Next: Tier 5 (NAS/cloud + MagpieCraft) or Tier 6 (BitLocker/ARM64), or the
  device-path live proofs (WIM inject success, ExtendVolume grow) per call.
