# HANDOVER 2026-12-09 - Tier 5 chunk 21: OpenDAL remote chunk stores (spark)

- Status: chunk 21 done. Tree green, 182 tests, clippy clean.
- What: `ChunkStore` trait (put/get/is_encrypted/gc); `FileStore` refactored
  onto a shared `Sealer` (no behavior change); `AnyStore` union routes local
  paths vs `opendal:` URLs; new `RemoteStore` over the OpenDAL blocking API
  (fs/s3/webdav/memory) with FileStore-compatible salt + naming, so local
  and remote stores stay interoperable.
- Safety kept: `valid_hash` gate on every get; BLAKE3 verify on read;
  plaintext-open refuses encrypted stores (both backends); credentials via
  env only; transports see sealed bytes.
- Exit evidence (live, unelevated): `opendal:fs` CLI create/check/export
  round-trip; `.enc` files verified at rest; wrong password fails honestly;
  remote GC removes only unreferenced chunks (verified by re-get).
- Explicitly NOT claimed: S3/WebDAV against real servers (no servers here).
- Next: chunk 22 (Magpie contract + multi-backup-mcp retirement).
