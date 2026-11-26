# Changelog

## 2026-11-25 - Tier 2 chunk 12: system image discovery + imaging (107 tests)
- GPT/MBR partition enumeration, ESP/MSR/Windows/Recovery classification, drive-letter
  mapping via volume extents, system-disk detection. Tested on synthetic layouts.
- `image system`: ESP/MSR raw-read + Windows via VSS into per-partition descriptors
  plus a JSON manifest. Live runs need elevation (clean AccessDenied otherwise).
- Every mutating MCP tool requires {"confirm": true}; read tools stay ungated.
- JSON schedules (daily/weekly/once), `schedule add/list/rm/run-due`; run-due
  executes image snapshots + rustic backups (passwords via named env vars).
  `add` prints the schtasks line; nothing is registered without the user.

## 2026-11-25 - Tier 2 chunk 10: incremental chains + retention
- `image create --kind full|incremental|differential --parent`: parent links recorded,
  storage dedupes by hash, images stay self-contained (verify/export need no chain walk).
- `image forget --keep-last N`: keeps newest N descriptors, GCs unreferenced chunks,
  never deletes the last descriptor. Live round-trip proven (chain, forget, re-verify).
- 92 tests green.
- Per-store salt, nonce-per-chunk, BLAKE3 still verifies plaintext after decrypt.
- `--password-env` on all image CLI/MCP paths + GUI password field; wrong-password
  and tamper cases covered by tests. 88 tests green.

## 2026-11-25 - Tier 1 chunks 8-9 (VHDX export, GUI verify/export)
- VHDX writer verified against real Windows images (Docker ext4.vhdx, swap.vhdx):
  plain CRC-32C, 32-byte metadata entries at +0x20, real item GUIDs.
- `image export` CLI/MCP/GUI; Windows Get-DiskImage parses output (BlockSize 1MiB,
  dynamic); mount itself needs elevation (same gate as VSS).
- Chunk 1: rule engine, bundles, gitignore honoring, farm dry-run. Chunk 2: CLI+MCP backup dry-run.
- Chunk 3: egui_treemap crate (squarified + cushion). Chunk 4: egui workstation (skins, Help, chat, LLM, Settings).
- Chunk 5: rustic file repos init/snapshot/list/restore/check/forget. Chunk 6: chunk store + image create/verify.
- Chunk 7: hand-rolled VSS COM (IDL-verified), bitmap reader, LCN-indexed block images.
- 78 tests green; clippy + fmt clean. VSS elevated proof run pending on Goliath.

## 2026-11-25 - Tier 0 scaffold
- Workspace (9 crates), clippy deny gates, command bus shapes, MCP stdio loop, store smoke test.
- Docs: IMAGE_FORMAT.md, DATA_LOSS_MODEL.md, HELP.md skeleton.
- Tests: Tier 0 gate (workspace green target, 20+ tests).
