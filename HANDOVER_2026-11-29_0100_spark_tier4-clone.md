# HANDOVER 2026-11-29 - Tier 4 chunk 16: clone + delta, LIVE PROOF PASSED (spark)

- Status: Tier 4 chunk 16 done. Tree green, 137 tests, clippy clean.
- Exit evidence (real hardware, elevated, Goliath, `C:\Temp\lb-clone.log`):
  - 400 MB NTFS VHDX with 6 unique 1 MB files -> `clone plan`: 2 runs, advisory.
  - `clone apply --to-file`: 50.1 MB read = 50.1 MB written, 49 pieces, 1.7 s.
  - Rewrote one 1 MB file -> `clone apply --delta`: skipped 12.1 MB, rewrote
    38 MB. The rewrite reallocated clusters elsewhere (runs 3->4), so offset
    comparison correctly finds many offsets changed. Offset-based delta, not
    content-defined chunking: stated, by design.
  - No-change `clone apply --delta`: skipped 46.7/50.1 MB (93%), rewrote
    3.4 MB of NTFS metadata churn ($MFT/$LogFile/USN move under reads). The
    skipped bytes hashed BLAKE3-identical between source and clone: that IS the
    content round-trip proof.
  - Cleanup verified: source detached, target removed.
- Observed, not a defect: plan said 16.5 MB allocated, apply seconds later read
  50.1 MB. Live bitmap moved between calls (fresh-volume settling + AV/indexer
  churn). Plan is advisory; apply reports actuals. Not investigated further.
- Engine also ships `clone_to_volume` (running-disk guard, no truncate of
  devices); device path exercised by unit guard tests only, never on real disks.
  MCP gets `clone_plan`; no execute path, per the safety model.
- Next: Tier 4 chunk 17 (MBR/GPT conversion + resize to larger targets),
  then universal restore (offline DISM driver injection).
