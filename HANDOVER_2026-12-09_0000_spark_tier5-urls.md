# HANDOVER 2026-12-09 - Tier 5 chunk 20: repo URL backends (spark)

- Status: chunk 20 done. Tree green, 164 tests (was 160: +opendal:fs round
  trip, +unknown-scheme rejection, +new coverage from signatures), clippy clean.
- Exit evidence (live, Goliath, unelevated):
  - Local path round-trip unchanged (regression green).
  - `opendal:fs` + `--opt root=...`: init, snapshot, list, check ok:true,
    restore 2 files / 50,015 bytes. URL dispatch proven without network.
  - Unknown scheme (`nosuchbackend:foo`): honest unsupported-backend error.
  - Unreachable REST (`127.0.0.1:9`): fast connection-refused, no hang.
  - MCP `repo_snapshots` with `opts` object returns the opendal snapshot.
- Design kept: Windows drive paths and UNC bypass URL parsing (the `C:/`
  misread is real); everything else goes through rustic_backend dispatch.
  Credentials travel via env vars (documented) or `--opt` (explicit).
- Next: chunk 21 (FileStore OpenDAL remote), chunk 22 (Magpie contract +
  multi-backup-mcp retirement).
