# LifeboatCraft

> DISCLAIMER - READ FIRST. This project is not for piracy. It contains no and will accept
> no features, advice or examples for: obtaining copyrighted works from unauthorised sources,
> automating such downloads, breaking DRM, or scraping grey metadata. For LifeboatCraft
> additionally: it backs up machines the user owns or administers. No covert or silent copying
> of other people's data, no hidden operation, no exfiltration features.

Clean-room, pure-Rust Hasleo Backup Suite-class imaging tool: VSS live backup, disk/partition/file
images with incremental/differential chains, encryption, clone, universal restore, locally built
WinRE rescue media, plus dedup file repos (rustic), VHDX export, and Hyper-V restore-and-boot proofs.

- **Status:** Tier 0 scaffold (2026-11-25). Spec: `mcp-central-docs/projects/lifeboatcraft/PRD.md`.
- **Planned repo:** `D:\Dev\repos\lifeboatcraft`, GitHub `sandraschi/lifeboatcraft` (private until beta).
- **Family:** ArtCraft-standard pure-Rust craft app.

## Feature matrix

| Feature | Status | Notes |
|---|---|---|
| status/disks/volumes/images via command bus | Implemented (Tier 1 CLI+MCP+GUI share dispatch) | lifeboat-core dispatch, `--json` + stdio + egui chips |
| backup dry-run + repo bundles | Implemented (Tier 1) | rule bundles, gitignore honoring, writes nothing |
| Sources treemap (squarified cushion, click-to-rule) | Implemented (Tier 1) | egui_treemap, colored by outcome |
| Skins, Help Center, chat dock, LLM discovery, Settings | Implemented Tier-1 slice (PRD sec 14) | Dark/Light/RescueAmber, 7 help tabs, Ollama/LMStudio probe, full Settings page |
| VSS snapshots, used-block imaging | Partial: hand-rolled VSS COM verified to privilege boundary (elevated run pending), bitmap/run reader + block image writer live | lifeboat-win vss/volume, `volume` + `image from-volume` CLI/MCP |
| Image encryption (AES-256-GCM, Argon2id) | Implemented (Tier 2 chunk 9): per-store salt, nonce-per-chunk, wrong-password/tamper clean errors | `FileStore::open_encrypted`, `--password-env` on all image CLI/MCP/GUI paths |
| check, VHDX export + mount | Partial: `check` + `export-vhdx` live, Windows parses output (Get-DiskImage OK, mount needs elevation) | lifeboat-vhdx, `image export` CLI/MCP/GUI |
| Incremental/differential chains + image retention | Implemented (Tier 2 chunk 10): kind + parent links, storage dedupes by hash, self-contained (no chain walk for verify/export); `forget --keep-last` + unreferenced-chunk GC, never deletes the last descriptor | `image create --kind --parent`, `image forget` CLI/MCP |
| Schedules, MCP confirm gates | Implemented (Tier 2 chunk 11): gate on all mutating MCP tools; JSON schedules + run-due executor |
| System image (ESP/MSR/Windows set) | Implemented Tier-2 slice (chunk 12): GPT/MBR discovery + role classification, per-partition descriptors + manifest, tested on synthetic layouts; live run needs elevation | `system describe`, `image system` CLI+MCP | lifeboat-core schedule, `schedule` CLI/MCP |
| System image | Planned | Tier 2 next |
| Rescue media from WinRE, restore, boot repair, Hyper-V gate | Partial | Discovery + staging + plan live (chunk 13); restore engine + boot-repair plan, file round-trip proven (chunk 14); Hyper-V gate live proof passed (chunk 15, Tier 3 closed); ISO/USB writing stays plan-only by design |
| Clone/delta, MBR/GPT, resize, universal restore | Partial | Clone + delta live (chunk 16); MBR/GPT + resize live on files (chunk 17); DISM driver injection engine + honest plumbing live, mounted-WIM success path open (chunk 18) |
| Dedup file repos (rustic), NAS/cloud, MagpieCraft link | Partial: init/snapshot/list/restore/check/forget live on local disks (Tier 1); NAS/cloud + MagpieCraft link Tier 5 |
| BitLocker, ARM64, small-disk restore, server polish | Planned | Tier 6 |
| Skins/appearance, Help Center, chat, LLM, Settings | Planned (skeleton Tier 0, full Tier 1-2) | PRD sec 14 |

## Layout

Pure-Rust workspace: `lifeboat-core`, `lifeboat-image`, `lifeboat-win`, `lifeboat-vhdx`,
`lifeboat-repo`, `lifeboat-rescue`, `lifeboat-store`, `lifeboat-mcp` (CLI + MCP stdio),
`lifeboat-app` (Tier 1 egui workstation), `egui_treemap` (shared-candidate cushion treemap crate).

Build rule: core/image/win/repo never depend on app (checked in CI).
