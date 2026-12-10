# Tier 5 plan: NAS/cloud targets + MagpieCraft link (researched 2026-12-09)

## Finding 1: the rustic side is already solved, only the routing is missing

`rustic_backend 0.8` ships local/rclone/rest/opendal backends and enables
all of them by default (verified in the vendored sources + `cargo tree`:
`opendal 0.59.5` is already in our lockfile via `rustic_backend`).
`choose.rs` dispatches on URL scheme today.

The only gap is ours: `lifeboat-repo/src/filerepo.rs::repository_backends`
hardcodes `LocalBackend::new` (with a comment about URL parsing misreading
`C:/` drive prefixes). Tier 5 chunk 20 is therefore small and safe:

- Keep the direct `LocalBackend` path for Windows drive paths (the `C:/`
  misparse is real; do not "fix" it by routing everything through URLs).
- Route anything else (`opendal:`, `rclone:`, `rest:`, UNC paths) through
  `rustic_backend`'s URL dispatch.
- Credentials come from env vars, never files (same rule as `password_env`).
- SMB/NAS needs no new code at all: a UNC path is a local backend.
  S3/SFTP/WebDAV go through the OpenDAL backend.

No new dependencies. No Cargo changes. No license questions (see below).

## Finding 2: the chunk store (FileStore) needs the OpenDAL wrapper, not rclone

`lifeboat-image::store::FileStore` is our own format on local paths. For
S3/SFTP/WebDAV it needs a protocol layer. Decision: **OpenDAL directly**,
not the rclone binary:

- OpenDAL already covers all four PRD targets (fs, s3, sftp, webdav) with
  one `Operator` API; it is already compiled into our tree.
- rclone would add an external-binary wrappee story (install, version pin,
  PATH discovery) for zero additional backends. Keep it as the documented
  fallback if a backend OpenDAL lacks is ever needed.
- Licenses are clean either way (OpenDAL Apache-2.0, rclone MIT), so this
  decision is purely architectural, not legal.

Work (chunk 21): a `RemoteStore` that maps chunk put/get onto an OpenDAL
`Operator`, constructed from the same URL+env scheme as chunk 20. Chunk
payloads stay zstd/BLAKE3/AES-GCM; the transport sees only sealed bytes,
so provider trust is minimal by construction.

## Finding 3: MagpieCraft has no contract yet — the MCP surface is the contract

`magpiecraft` contains no lifeboat integration code (one pillar comment, no
calls). Do not build a bespoke bridge: the stable contract is LifeboatCraft's
MCP tools (`repo_*`, `image_*`, `schedule_*`, `rescue_*`, `clone_plan`).
Chunk 22 is documentation + a Magpie-side client of that surface, then
`multi-backup-mcp` retires.

## Sequence

- Chunk 20: repo URL backends (**done** 2026-12-09, live `opendal:fs` proof).
- Chunk 21: FileStore OpenDAL remote (**done** 2026-12-09, `ChunkStore`
  trait + `RemoteStore`, live fs proof; S3/WebDAV explicitly untested).
- Chunk 22: MCP contract doc + MagpieCraft client (`backup.lifeboat321`, plan-only) done 2026-12-10; `multi-backup-mcp` retirement needs owner go-ahead (active repo, left untouched).
- Out of scope for Tier 5: BitLocker (Tier 6), Server targets (Tier 6),
  rescue-env GUI (Tier 3 remainder).
