# HELP - LifeboatCraft (Tier 0 skeleton, full content Tier 1 per PRD sec 14)

## Get Started
Tier 1: first backup of a test folder to VHDX (5-step tour). Tier 0: `lifeboat-mcp status`.

## Functions
Image backup (system/disk/partition/file), file repos (rustic), clone, rescue, VHDX export, test-boot.

## Usage (GUI, CLI and MCP)
- CLI: `lifeboat-mcp status --json`, `disks --json`, `volumes --json`, `images --json`, `mcp` (stdio).
- MCP: `initialize` then `tools/list` then `tools/call` (stdout is pure JSON-RPC).
- GUI: Tier 1 egui workstation.

## Tips and Tricks
Dry-run the repo farm report first. Verify with `restic check`.

## Common Pitfalls and Safety
Plan-first restores, type-the-disk-id, never target the running disk outside rescue, MCP plans but never executes restores/clones. See docs/DATA_LOSS_MODEL.md.

## Planned Extensions
Tier 1-6 per README matrix and PRD tiers.

## Other Crafts
MagpieCraft (backup planner), vmcraft/virtualization-mcp (test-boot), wincraft (host ops), multi-backup-mcp (retired after Tier 5).
