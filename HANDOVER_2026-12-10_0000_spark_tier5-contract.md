# HANDOVER 2026-12-10 - Tier 5 chunk 22: contract + Magpie planner client (spark)

- Status: chunk 22 code complete on both sides; `multi-backup-mcp` retirement
  explicitly deferred (active repo + dirty tree + no owner handover).
- LifeboatCraft side (this repo): `docs/MCP_CONTRACT.md` v1 (stable surface,
  plan-only semantics, URL scheme, 3-2-1 example, additive-only promise);
  scheduled tasks carry backend `opts`, so `run-due` works against remote
  stores (the gap the contract first documented is now closed).
- MagpieCraft side (commit dfef8f0 in magpiecraft): new
  `magpiecraft-core::lifeboat` module (`plan_321` + `parse_opts`), new
  `Command::Lifeboat321` wired through dispatch, CLI `backup-lifeboat321`,
  MCP `media_health` op `backup_lifeboat321`. Pure plan data, never executes.
  4 new unit tests; full magpie suite green (315); CLI + MCP probe verified.
- Claim discipline: filed `craft-claim-muse-2026-12-09-lifeboatcraft-magpie-client.md`
  citing Sandra's go-ahead; musespark's M3 claim left untouched; scope was
  kept to lifeboat-integration files only (no M3 areas).
- Next: multi-backup-mcp retirement needs an explicit owner go-ahead (its
  repo is active with uncommitted changes). Then Tier 6 or the elevated
  device-path + WIM-inject proofs, which remain the only unverified live
  items fleet-wide.
