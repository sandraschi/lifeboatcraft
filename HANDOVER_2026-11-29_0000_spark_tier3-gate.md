# HANDOVER 2026-11-29 - Tier 3 Hyper-V gate: LIVE PROOF PASSED (spark)

- Status: Tier 3 CLOSED. Tree green, 134 tests, clippy clean.
- Exit evidence (real hardware, elevated, Goliath, 2026-11-28 run, `C:\Temp\lb-gate.log`):
  - 400 MB NTFS VHDX with 7 unique files -> `image from-volume` via VSS: 50 chunks,
    `source_bytes` 418,312,192 recorded.
  - `rescue boot-gate --execute`: exported gate.vhdx, created throwaway
    `lifeboat-gate-gate01` (Gen1, 2 GiB, Default Switch), VM reached `Running`,
    heartbeat `No Contact` (expected: data image, no OS), `end_state: Running`,
    `vm_removed: True`, no leftover VMs, workdir + source volume cleaned.
  - Gate elapsed ~109 s (includes the 90 s observation window).
- What the gate proves: restore -> export -> Hyper-V attach -> start -> cleanup.
  It does NOT prove an OS boot (needs a bootable system image + chunk-14 boot
  repair applied in the rescue environment; follow-up work).
- Fix in this block: gate report parser grabbed a decoy event string
  (`"vm_removed: True"` is valid JSON as a bare string). Now extracts the
  trailing `{`...`}` object; regression test `gate_report_skips_decoy_event_strings`.
- Deliberate limits (unchanged): MCP plans restores/gates but never executes them;
  ISO build and USB write remain plan-only (oscdimg/format steps emitted, gated).
- Next: Tier 4 (clone/delta, MBR-GPT handling, resize, universal restore).
- Note: per the fleet handover standard v2.0, this dated file replaces further
  edits to the legacy bare `HANDOVER.md` in this repo.
