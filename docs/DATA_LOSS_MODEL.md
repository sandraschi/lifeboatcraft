# Data-loss model (every way a backup or restore can lose data, with its test)

1. Restore to the wrong disk -> plan-first (source, target model/serial/size), type-the-disk-id, running-disk guard (lifeboat-win test).
2. Interruption corrupts the chain -> write-to-temp + atomic rename; previous chain untouched (Tier 1 test: kill mid-backup, old chain checks green).
3. Silent bit rot -> `check` re-hashes every chunk (Tier 1 test on a flipped byte).
4. Wrong parent chain -> parent id + kind validated, hostile chunk_count bound (lifeboat-image tests).
5. Secrets in plaintext targets -> `.env*` and secrets only into encrypted repos, never plaintext (repo farm bundle rule, Tier 1 dry-run test).
6. Unverified image trusted blindly -> every image shows verified/unverified; release gate requires a green Hyper-V restore-and-boot run.
7. MCP/agent executes a destructive op -> MCP plans but never executes restores/clones; apply requires CLI confirm with disk id (Tier 2+ test).
