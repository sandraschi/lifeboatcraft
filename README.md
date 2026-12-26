# LifeboatCraft

**Image your Windows disk while you work, and get it back.** Live system images, incremental and encrypted, with restore, clone and rescue tools, all scriptable from the command line. Alpha: do not make it your only backup.

**[Download](https://github.com/sandraschi/lifeboatcraft/releases)** `lifeboat-mcp.exe`, the command line tool and MCP server. No installer yet.

**Known problem in v0.2.0-alpha:** the desktop window (`lifeboat-app.exe`) shows empty boxes instead of text. Use the command line tool until the next release.

[![CI](https://github.com/sandraschi/lifeboatcraft/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/sandraschi/lifeboatcraft/actions)
[![Release](https://img.shields.io/github/v/release/sandraschi/lifeboatcraft?include_prereleases)](https://github.com/sandraschi/lifeboatcraft/releases)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE-MIT)
[![Platform](https://img.shields.io/badge/platform-Windows_x64-0078D4)](https://github.com/sandraschi/lifeboatcraft/releases)

> DISCLAIMER - READ FIRST. This project is not for piracy. It contains no and will accept
> no features, advice or examples for: obtaining copyrighted works from unauthorised sources,
> automating such downloads, breaking DRM, or scraping grey metadata. For LifeboatCraft
> additionally: it backs up machines the user owns or administers. No covert or silent copying
> of other people's data, no hidden operation, no exfiltration features.

Clean-room, pure-Rust Hasleo Backup Suite-class imaging tool: VSS live backup, disk/partition/file
images with incremental/differential chains, encryption, clone, universal restore, locally built
WinRE rescue media, plus dedup file repos (rustic), VHDX export, and Hyper-V restore-and-boot proofs.

- **Status:** v0.2.0-alpha (pre-release). Tiers 0-4 engine complete, Tier 5 in progress. See `docs/STATUS.md` for the honest feature-by-feature verdict.
- **Install:** no installer yet - download `lifeboat-mcp.exe` / `lifeboat-app.exe` from [Releases](https://github.com/sandraschi/lifeboatcraft/releases), or build from source (`cargo build --release`).
- **Family:** ArtCraft-standard pure-Rust craft app.

## Feature matrix

| Feature | Status | Notes |
|---|---|---|
| status/disks/volumes/images via command bus | Live (all tiers share one dispatch: CLI, MCP stdio, egui) | lifeboat-core dispatch, `--json` + stdio + egui chips |
| backup dry-run + repo bundles | Live (Tier 1) | rule bundles, gitignore honoring, writes nothing |
| Sources treemap (squarified cushion, click-to-rule) | Live (Tier 1) | egui_treemap, colored by outcome |
| Skins, Help Center, chat dock, LLM discovery, Settings | Live Tier-1 slice (PRD sec 14) | Dark/Light/RescueAmber, 7 help tabs, Ollama/LMStudio probe, full Settings page |
| VSS snapshots, used-block imaging | Live: real shadow copies, 467M-cluster bitmap on a 2 TB volume, block imaging verified end-to-end | `volume snapshot/bitmap`, `image from-volume` CLI/MCP |
| Image encryption (AES-256-GCM, Argon2id) | Live (Tier 2): per-store salt, nonce-per-chunk, wrong-password/tamper clean errors | `FileStore::open_encrypted`, `--password-env` on all image CLI/MCP paths |
| check, VHDX export + mount | Live: `check` re-hashes every chunk; `export` produces mountable dynamic VHDX (verified by attaching in Hyper-V gate) | lifeboat-vhdx, `image export` CLI/MCP |
| Incremental/differential chains + image retention | Live (Tier 2): kind + parent links, hash dedup, self-contained descriptors; `forget --keep-last` + unreferenced-chunk GC | `image create --kind --parent`, `image forget` CLI/MCP |
| Schedules, MCP confirm gates | Live (Tier 2): confirm gate on all mutating MCP tools; JSON schedules + run-due executor, now with backend `opts` for remote stores | lifeboat-core schedule, `schedule` CLI/MCP |
| System image (ESP/MSR/Windows set) | Live: GPT/MBR discovery + role classification, per-partition descriptors + manifest, proven on real Goliath disks | `system describe`, `image system` CLI/MCP |
| Rescue media from WinRE, restore, boot repair, Hyper-V gate | Mostly live (Tier 3 closed): WinRE discovery + staging live; restore engine + boot-repair plan proven; Hyper-V gate passed (VM ran, cleaned, no leftovers); ISO/USB writing stays plan-only by design | `rescue` CLI/MCP, `image restore`, image `export` |
| Clone/delta, MBR/GPT, resize, universal restore | Mostly live (Tier 4): file clone + delta proven (93% no-change skip); restore is delta-capable; MBR/GPT + table resize live on files with guarded device paths; DISM driver injection proven (driver added to mounted WIM). Live device-path + NTFS grow: in progress | `clone`, `partition`, `image restore --delta`, `driver`, `image export` |
| Dedup file repos (rustic), NAS/cloud, MagpieCraft link | Partial (Tier 5 in progress): local repos live; `opendal:`/`rclone:`/`rest:` URLs + remote chunk stores live via `opendal:fs`; Magpie `backup.lifeboat321` planner client live; S3/WebDAV untested, multi-backup-mcp retirement pending owner go-ahead | `repo`/`image` `--opt`, `docs/MCP_CONTRACT.md` |
| BitLocker, ARM64, small-disk restore, server polish | Planned | Tier 6 |

## Layout

Pure-Rust workspace: `lifeboat-core`, `lifeboat-image`, `lifeboat-win`, `lifeboat-vhdx`,
`lifeboat-repo`, `lifeboat-rescue`, `lifeboat-store`, `lifeboat-mcp` (CLI + MCP stdio),
`lifeboat-app` (Tier 1 egui workstation), `egui_treemap` (shared-candidate cushion treemap crate).

Build rule: core/image/win/repo never depend on app (checked in CI).
