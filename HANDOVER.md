# HANDOVER - lifeboatcraft

- Status: Tier 1 chunks 0-8 done (2026-11-25). Tree green, 82 tests.
- Exit evidence: engine tests green incl. live-skip guards; CLI/MCP/GUI probes green;
  VSS path verified to privilege boundary; VHDX output parsed by Windows Get-DiskImage
  (BlockSize 1MiB, dynamic, 8 MiB virtual). Mount + live snapshot need elevation.
- Next: elevated on Goliath: `volume snapshot`, `image from-volume` on a test volume,
  mount an exported VHDX, verify + restic check.
  Then Tier 2 (system image, incrementals, encryption, schedules, retention).
- Claim: released by this handover (Tier 1 chunks done).

- Status: Tier 0 DONE (2026-11-25, 4 commits on main, tree clean). Ready for Tier 1 (opencode session C).
- Exit evidence: cargo test --workspace 25/25 green, clippy -D warnings clean, cargo fmt clean,
  MCP stdio probe (initialize/tools-list/tools-call) pure JSON-RPC, CLI status/disks/volumes/images
  JSON good, app --smoke good, check-no-app-deps.ps1 OK.
- Next: Tier 1 per handover (rustic file backups, rule bundles, dev repo farm dry-run, cushion
  treemap vendored as crates/egui_treemap, VSS data-volume image, VHDX export+mount, egui pages,
  PRD sec 14 Tier-1 slice: Dark/Light+zoom+persistence, Help full, chat dock, LLM discovery, Settings skeleton).
- Blockers: GitHub remote not yet created (private sandraschi/lifeboatcraft). Local only so far.
- Claim: released by this handover (Tier 0 closed).
