# LifeboatCraft MCP contract (v1) — for backup planners (MagpieCraft 3-2-1)

This document is the stable integration surface for any agent or planner
(MagpieCraft's 3-2-1 planner first among them) that drives LifeboatCraft
instead of building its own backup engine. It is versioned: additive changes
keep the version; breaking changes bump it with migration notes.

## Transport

- MCP stdio server: `lifeboat-mcp mcp` (MCP 2024-11-05, stdout = pure JSON-RPC).
- Every tool accepts both `name` and `name` with dots (`repo_init` / `repo.init`).
- Errors are always `{"error": "<human sentence>"}`. No fake success: every
  mutating tool verifies before it reports.

## Safety model (non-negotiable, enforced server-side)

- Every mutating MCP tool requires `{"confirm": true}`.
- MCP **plans restores, clones, table edits, driver injections, and VM gates
  but never executes them**. The execute paths exist on the CLI (interactive
  human = the confirmation) and are absent from the MCP surface on purpose.
- The running system disk can never be a restore/clone target outside rescue
  media (`RunningDiskGuard`).
- Credentials travel via env vars (`password_env` names the var) or per-call
  `opts`. Never in files, never in descriptors.

## Backend locations (chunk 20/21)

- File repos (`repo_*`) and image chunk stores accept a **location string**:
  local drive path, UNC share (`\\NAS\share\...`), or a URL:
  `opendal:<service>`, `rclone:<remote>:<path>`, `rest:<url>`.
- Options travel in the `opts` object (`{"root": "...", "bucket": "...",
  "endpoint": "...", "region": "..."}`); secrets for S3-style backends come
  from env vars (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, or the
  provider's equivalents) or explicit opts — never committed anywhere.
- Live and covered: local paths (all backends), `opendal:fs` (fs, memory in
  tests). S3/WebDAV reach real servers only with credentials + network;
  untested live, fail honestly and fast when unreachable.

## Tool groups

**Inventory**: `repo_bundles`, `schedule_list`, `rescue_find`,
`system_describe`, `volume_bitmap` (read-only, no confirm needed).

**Back up**: `repo_init`, `backup_files` (repo into file-repos),
`image_create` (full|incremental|differential + parent),
`image_from_volume` (needs elevation), `image_system` (boot set),
`schedule_add` (prints the schtasks line; registration is the caller's job).

**Verify**: `repo_check`, `image_check` (re-hashes every chunk),
`schedule_run_due` (dry-run default; `execute:true` + confirm runs it).

**Plan a restore (never execute via MCP)**: `image_restore_plan`,
`volume_snapshot` (proof only, deleted on exit), `rescue_plan`,
`rescue_boot_gate_plan`, `rescue_boot_repair`, `clone_plan`,
`partition_convert_plan`, `partition_resize_plan`, `driver_list`,
`driver_inject_plan`.

**Retention**: `image_forget` (keep newest N + GC unreferenced chunks, works
on remote stores), `repo_forget`, `schedule_rm`.

**Known gap (not hidden)**: scheduled tasks (`schedule_run_due --execute`)
currently run with empty backend options, so a *scheduled* backup to a remote
URL that needs `opts` (e.g. S3 `bucket`/`endpoint`) will fail honestly with
"no backend options" rather than silently writing nowhere. Interactive and
MCP-direct calls support `opts` today; scheduled remote backups are chunk 23.

**Rescue media**: `rescue_find`, `rescue_stage` (copies the image; no boot
changes), `rescue_boot_gate_plan`.

## Worked example: 3-2-1 for one directory

1. `repo_init {repo: "D:/backups/site", password_env: "LB_PW"}` (+confirm).
2. `backup_files {bundle, path, repo: "D:/backups/site", ...}` — copy 1 (local).
3. Same call with `repo: "//NAS/backups/site"` — copy 2 (NAS; a UNC path is a
   local backend, no new code path).
4. Same call with `repo: "opendal:s3", opts: {bucket, endpoint, region}` —
   copy 3 (offsite). S3 creds from env.
5. `repo_check` each copy. `schedule_add` for the nightly run.

## Stability promise

- Additive tools/fields/opts: no version bump, announced in CHANGELOG.
- Any rename, removal, or semantic change: contract v2 + migration notes +
  the old shape keeps working for one release line.
- This file is the contract. If code and this file disagree, the file wins
  and the code is the bug — file it as one.
