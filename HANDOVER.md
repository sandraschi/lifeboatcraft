# HANDOVER - lifeboatcraft

- Status: Tier 3 chunk 15 code done, LIVE PROOF PENDING (2026-11-28). Tree green, 133 tests.
- Gate code: `rescue boot-gate` restores via `image export` to `<workdir>/gate.vhdx`,
  writes a generated Hyper-V lifecycle script, runs it, returns the VM report
  (states, heartbeat, vm_removed self-check). Plan by default; `--execute` runs.
  MCP gets `rescue_boot_gate_plan` only.
- Live run attempted 2026-11-28 (C:\Temp\lb-gate.ps1): VSS image of a 400 MB NTFS
  VHDX + export + throwaway Gen1 VM start/observe/remove. UAC prompt was
  cancelled, so no log exists and nothing ran. Re-run elevated to complete Tier 3.
- Expected observation for data images: firmware reports no OS (they carry data,
  not a bootloader). OS boot needs a bootable system image + boot repair (chunk 14
  plan exists). The gate judges attach+start+cleanup, not OS boot.
- Next: run the elevated gate, then Tier 4 (clone/delta, MBR-GPT, resize).
- Claim: released by this handover (chunk 15 code closed; proof open).

- Status: Tier 3 chunk 14 done (2026-11-27). Tree green, 126 tests.
- Exit evidence (live, Goliath, UNELEVATED):
  - `image create` (dir with 50,015 bytes) -> `image restore-plan --to-file` ->
    `image restore --to-file` -> byte-identical round-trip (roundtrip=True).
  - `rescue boot-repair --windows W --esp S` -> NeedsConfirmation + bcdboot
    `W:\Windows /s S: /f UEFI` as data; hostile `--windows 'C:\Windows'` rejected.
  - MCP `image_restore_plan` returns plan JSON over stdio; no `image_restore`
    execute tool exists by design (MCP plans, never performs).
  - Unit: 5 restore tests (floor, round-trip, gate, guard, mixed-mode reject) +
    1 boot-repair test (gated + validated).
- Safety model: file restore is safe Rust and testable; volume restore re-checks
  `guard_not_running_disk` in the engine and the CLI additionally requires
  `--disk-id` == `--type-disk-id`. Restore to a real disk is Hyper-V/VHDX only.
- Next: Tier 3 chunk 15 (automated Hyper-V restore-and-boot gate), then Tier 4.
- Claim: released by this handover (Tier 3 chunk 14 closed).

- Status: Tier 3 chunk 13 done (2026-11-27). Tree green, 120 tests.
- Exit evidence (live, Goliath, UNELEVATED):
  - `rescue find` -> `\\?\Volume{8b99df36-...}\Recovery\WindowsRE\WinRE.wim`,
    751,068,465 bytes, MSWIM header validated. No admin required.
  - `rescue plan --target boot-menu` -> copy step plus bcdedit steps as data,
    NeedsConfirmation ordered before any bcdedit call (test-asserted).
  - `rescue stage` -> byte-exact copy in 840 ms (751,068,465 bytes).
  - Elevated cross-check earlier in the session found the same image via
    `\\?\GLOBALROOT\device\harddisk1\partition3\...` at the same size.
- Design: discovery is driven by ReAgent.xml (partition offset + WinRE dir), not by
  guessing drive letters. Two routes are tried: partition-matched GLOBALROOT
  (elevation) and volume device paths from FindFirstVolumeW (no elevation).
- Deliberate limits: nothing writes the BCD store, reformats a USB device or builds
  an ISO. Those are emitted as plans with a confirmation gate, per the repo safety
  rule that MCP plans and never executes restore/clone/boot changes.
- Gotcha: `std::fs::copy` preserves Hidden+System, so the staged WinRE.wim needs
  `Get-Item -Force` to see. Faithful copy; not a defect.
- Next: Tier 3 chunk 14 (restore engine: write an image back to a target volume or
  VHDX, then boot repair), then the automated Hyper-V restore-and-boot gate.
- Claim: released by this handover (Tier 3 chunk 13 closed).

- Status: Tier 2 elevated proof PASSED (2026-11-27). Tree green, 110 tests.
- Exit evidence (real hardware, elevated, Goliath):
  - VSS snapshot of C: returned `\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopy8`;
    shadow count unchanged after exit (non-persistent cleanup verified).
  - Live bitmap of the 2 TB C: volume: 467,158,326 allocated clusters, 20 runs, ~19 s.
  - 400 MB NTFS VHDX -> `image from-volume`: 68 chunks, `source_bytes` recorded.
  - `image check`: 68 chunks, 69,005,382 bytes re-hashed, ok=true.
  - `image export`: 418,381,824 virtual bytes (399 MiB, matches source), 76 MB on disk.
  - Exported VHDX attached: MBR partition table, NTFS, size 418,312,192 = source exactly,
    health=Healthy, label correct.
  - **13/13 files SHA-256 identical (12 unique 2 MB random blobs + note.txt), 0 mismatch.**
  - `chkdsk /scan` exit 0, "No further action is required", 0 KB bad sectors.
- Bugs found and fixed by that run (commit 7907d41):
  1. VSS: `GatherWriterMetadata` returns `VSS_S_ASYNC_FINISHED` (0x0004230A), a success
     code, and `hr != S_OK` reported it as a failure. Now tests `hr < 0` (`FAILED`) and
     skips `Wait` on a null async out-param.
  2. Bitmap: `ERROR_MORE_DATA` (234) is the documented "buffer too small, here is the
     size" reply, not an error; buffer is now sized from volume geometry (a fixed 64 MiB
     ceiling was 16 KiB short on 2 TB).
  3. Export: a VHDX sized from the highest allocated cluster truncates any volume whose
     tail is free (400 MB volume became 134 MiB, unmountable). `source_bytes` is now in
     the descriptor and is the virtual-size floor.
- Known observations, not defects:
  - 67 data chunks produced 66 present blocks: chunk-to-block is many-to-one and the
    merge is exercised; content verified identical, so it is correct for this geometry.
  - Unelevated `system describe` returns AccessDenied; enumeration needs backup privilege.
- Next: Tier 3 (WinRE rescue media, restore + boot repair, Hyper-V boot gate).
  Restore testing must use Hyper-V VMs or VHDX, never a real disk.
- Claim: released by this handover (Tier 2 closed).

- Status: Tier 2 chunk 12 done (2026-11-25). Tree green, 107 tests.
- Exit evidence: synthetic-layout parse matches real struct offsets; role classification
  covered; live paths fail clean without elevation; confirm gates cover new tools.
- Tier 2 code-complete pending elevated proof run. Next: Tier 3 (WinRE rescue media,
  restore + boot repair, Hyper-V boot gate).
- Claim: released by this handover (Tier 2 chunks 9-10 done).

- Status: Tier 2 chunk 9 done (2026-11-25). Tree green, 88 tests.
- Exit evidence: encrypted round-trip live (CLI + tests); wrong-password/tamper/cross-mode
  cases covered; VHDX of encrypted images works (decrypt-then-export in-process).
- Next: Tier 2 incremental/differential chains + retention, then system image, schedules.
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
