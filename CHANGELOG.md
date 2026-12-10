# Changelog

## Unreleased → v0.2.0-alpha
- CLI `--file` for `partition convert|resize` is now truly optional
  (`Option<PathBuf>`; was wrongly still required despite the default).
  Device-only calls reach the typed-id guard instead of a usage error.
- Tier 4 close-out proofs: DISM driver injection verified (driver added to a
  mounted WinRE image, 29→30); NTFS filesystem grow verified (418→837 MB
  volume, chkdsk clean, content intact, cleanup verified).
- Still open: table resize on a live attached disk (engine needs raw-disk
  length via ioctl, not `metadata()`); then a single elevated re-run.

## 2026-12-10 - Tier 5 chunk 22: MCP contract + Magpie planner client (174 + 4 magpie tests)
- New `docs/MCP_CONTRACT.md` v1: the stable integration surface (plan-only
  semantics, backend URL scheme, 3-2-1 worked example, additive-only promise).
- New `magpiecraft::lifeboat::plan_321` + `Command::Lifeboat321`: builds the
  ordered LifeboatCraft MCP calls for local/NAS/cloud copies. Plan data only,
  never executes. CLI `backup-lifeboat321`, MCP `media_health` op
  `backup_lifeboat321`; 4 unit tests; full magpie suite green (315).
- `multi-backup-mcp` retirement deliberately NOT done here: active repo with
  uncommitted changes and no handover from its owner. Needs Sandra's go-ahead.
- Scheduled remote backups work end-to-end (opts stored on the schedule).

## 2026-12-09 - Tier 5 chunk 21: OpenDAL remote chunk stores (174 tests)
- `ChunkStore` trait; `FileStore` refactored onto shared `Sealer` (unchanged
  behavior); `AnyStore` routes local paths vs `opendal:` URLs; `--opt`
  key=value on CLI, `opts` object on MCP; credentials via env only.
- Live (unelevated): `opendal:fs` create/check/export round-trip, `.enc` at
  rest, wrong-password honest failure, remote GC verified.
- S3/WebDAV untested (no servers here): documented, not claimed.

## 2026-12-09 - Tier 5 chunk 20: repo URL backends (164 tests)
- `repo` accepts local paths/UNC (fast path, unchanged) or backend URLs
  (`opendal:`, `rclone:`, `rest:`) with repeatable `--opt key=value` / MCP
  `opts` object. Live: `opendal:fs` full round-trip; unknown schemes and
  unreachable REST fail honestly and fast. No new dependencies were needed.

## 2026-12-05 - v0.1.0-alpha released (pre-release)
- First push to origin (main in sync), tag `v0.1.0-alpha`, GitHub pre-release
  with release-built `lifeboat-mcp.exe` (31 MB) + `lifeboat-app.exe` (33 MB).
- Notes state the honest scope: proven backup maker, not yet a recovery
  guarantee (no rescue-boot restore yet; no BitLocker/NAS/Server).

## 2026-11-30 - Tier 4 chunk 19: delta image restore (160 tests)
- `image restore --delta` (block compare, skip identical); device entry
  points for convert/resize behind typed disk-id guards (zero live reps yet).
- Live (files): full restore 100,007 B; identical delta skips all;
  shifted-stream rewrite verified byte-correct in the target.

## 2026-11-30 - Tier 4 chunk 18: universal restore via DISM (159 tests)
- `driver list|inject-plan|inject`; MCP plan-only. Live: 785 real packages
  enumerated; DISM Error 740 surfaced honestly unelevated. Full injection
  success-path (mounted WIM) is a follow-up, not claimed.

## 2026-11-30 - Tier 4 chunk 17: MBR/GPT conversion + resize (152 tests)
- `partition convert|convert-plan|resize|resize-plan` on files; MCP plan-only.
  Live: mbr->gpt (boot flag kept), resize 100,000 -> 407,519 sectors exact,
  gpt->mbr round trip. Table-level only; device paths refused.

## 2026-11-29 - Tier 4 chunk 16: clone + delta re-clone, live proof passed (137 tests)
- `clone plan|apply` (VSS source, `--delta`, file or guarded device targets);
  MCP `clone_plan` only. Live: full clone 50.1 MB; 1-file change -> delta
  skipped 12.1 MB; no-change delta skipped 93% (hash-equality content proof).

## 2026-11-29 - Tier 3 CLOSED: Hyper-V gate live proof passed (134 tests)
- Elevated run on Goliath: VSS image of a 400 MB NTFS volume (50 chunks) ->
  export -> throwaway Gen1 VM reached `Running`, heartbeat `No Contact`
  (expected, no OS), `vm_removed: True`, no leftovers, everything cleaned.
- Fix: gate report parser now extracts the trailing JSON object instead of a
  decoy event string (regression tested).
- Tier 3 done: WinRE discovery/staging/plan, restore engine, boot-repair plan,
  Hyper-V gate. ISO/USB execution stays plan-only by design.

## 2026-11-28 - Tier 3 chunk 15: Hyper-V gate code done, live proof pending (133 tests)
- `lifeboat-rescue::bootgate` + CLI `rescue boot-gate` (`--execute` runs,
  otherwise plan only) + MCP `rescue_boot_gate_plan`. Restores via export to a
  real VHDX, throwaway `lifeboat-gate-*` Gen1 VM, start/observe/remove with a
  `vm_removed` self-check. Live elevated run still open (UAC cancelled).

## 2026-11-27 - Tier 3 chunk 14: restore engine + boot repair plan (126 tests)
- `lifeboat-win::restore`: `plan_restore` (pure) + `restore_to_file` (safe Rust)
  + `restore_to_volume` (running-disk guard; typed disk id required by callers).
- `lifeboat-rescue::boot_repair_plan`: NeedsConfirmation + bcdboot as data.
- CLI `image restore-plan|restore`, `rescue boot-repair`; MCP `image_restore_plan`
  + `rescue_boot_repair` only (no execute path by design).
- Live: file restore byte-identical round-trip; boot-repair plan correct.

## 2026-11-27 - Tier 3 chunk 13: WinRE discovery, validation, staging (120 tests)
- `rescue find|plan|stage` (CLI + MCP `rescue_find`, `rescue_plan`, `rescue_stage`).
- Discovery is driven by ReAgent.xml: the recorded partition offset is matched
  against our own partition enumeration (GLOBALROOT path, needs elevation), and
  every volume device path is also tried (no elevation, the normal-user route).
- WIM validation requires the MSWIM magic and a 32 MiB floor, so a truncated
  download cannot pass as bootable media.
- Plans are data: bcdedit/oscdimg/format steps are emitted, never executed, and
  destructive steps are NeedsConfirmation ordered before any bcdedit call.
- Live: found the real 751,068,465-byte WinRE.wim unelevated and staged it
  byte-exact. `lifeboat-win::list_volumes` added for drive-letterless volumes.

## 2026-11-27 - Tier 2 elevated proof passed (110 tests)
- Elevated end-to-end proof on real hardware: VSS snapshot -> allocation bitmap ->
  chunk store -> verify -> VHDX export -> mount -> 13/13 files SHA-256 identical,
  `chkdsk /scan` exit 0, exported NTFS size equals the source exactly.
- Fixed: VSS treated `VSS_S_ASYNC_FINISHED` (0x0004230A), a success code, as a failure
  because it tested `hr != S_OK` instead of `FAILED(hr)`. Also skips `Wait` when the
  async out-parameter is null (synchronous completion).
- Fixed: `FSCTL_GET_VOLUME_BITMAP` returns `ERROR_MORE_DATA` (234) when the buffer is
  small; that is the documented "ask for more", not an error. The buffer is now sized
  from volume geometry instead of a fixed 64 MiB ceiling, which was 16 KiB short on a
  2 TB volume.
- Fixed: VHDX export sized the virtual disk from the highest allocated cluster, which
  truncated any volume whose tail is free (a 400 MB volume exported as 134 MiB and
  would not mount). `source_bytes` is now recorded in block-image descriptors and is
  the virtual-size floor.
- Regression tests: VSS success codes are not failures; export honors `source_bytes`.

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
