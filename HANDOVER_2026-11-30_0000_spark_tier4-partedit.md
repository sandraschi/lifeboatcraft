# HANDOVER 2026-11-30 - Tier 4 chunk 17: MBR/GPT conversion + resize (spark)

- Status: Tier 4 chunk 17 done. Tree green, 152 tests, clippy clean.
- Exit evidence (live, Goliath, UNELEVATED, scratch file `C:\Temp\lb-part-proof.bin`):
  - `partition convert-plan --to gpt`: 1 entry mapped, bootable warning; honest
    error on a missing file.
  - `partition convert --to gpt`: GPT written, protective MBR in place, boot
    code preserved, legacy-bios-bootable attribute set, both copies verified
    by re-parse.
  - `partition resize-plan|resize`: 100,000 -> 407,519 sectors, exact
    (last_usable - start + 1 for a 409,600-sector disk).
  - `partition convert --to mbr`: round trip back, stale GPT zeroed.
  - MCP `partition_convert_plan` returns plan JSON over stdio.
- Design limits (deliberate, all reported in-tool, none silent):
  - File targets only; `\\.\` device paths refused (guarded device path later).
  - Resize is table-level; NTFS still needs ExtendVolume (every report says so).
  - Extended/logical MBR, unknown types, >4 GPT partitions, >2 TiB MBR refused
    with the reason named. MSR dropped with warning on downgrade.
  - CRC-32/ISO-HDLC hand-rolled (the existing crc module is CRC-32C for VHDX,
    wrong polynomial for GPT); check value tested.
- Two test bugs caught by the suite before commit (both test-side, code right):
  protective-MBR clamp expectation, and converting an already resized-to-end
  MBR (tail overlaps the GPT backup area -- correctly refused).
- Next: Tier 4 chunk 18 (universal restore: offline DISM driver injection),
  then Tier 5 (NAS/cloud + MagpieCraft) or Tier 6 per Sandra's call.
