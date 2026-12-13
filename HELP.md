# LifeboatCraft Help

LifeboatCraft backs up machines you own or administer: disk, partition, system and file images
with incremental and differential chains, encryption, VHDX export, clone, restore, rescue media
from WinRE, and deduplicated file repositories. It is an alpha (v0.2.0); `docs/STATUS.md` has the
feature-by-feature verdict.

## Get Started

### First steps

1. **Start the workstation** (`lifeboat-app`) or check the engine with `lifeboat-mcp status`.
2. **Dry-run a backup** of a test folder: `lifeboat-mcp backup dry-run --bundle <bundle> --path
   D:\Test`. It lists what would be backed up and writes nothing; `lifeboat-mcp repo bundles`
   lists the bundles.
3. **Make a first image** of that folder into a chunk store:
   `lifeboat-mcp image create --from D:\Test --store D:\LB\store --out D:\LB\test.image.json`.
4. **Check it**: `lifeboat-mcp image check --image D:\LB\test.image.json --store D:\LB\store``n   re-hashes every chunk.
5. **Export it as VHDX** (`image export`) and mount it to see the files.

## Functions

- **File images** of folders, and **volume images** of used clusters through VSS (needs
  elevation).
- **System images**: the boot set (ESP, MSR, Windows) of a disk.
- **Chains**: full, incremental and differential, with retention (`image forget --keep-last`).
- **Encryption**: AES-256-GCM with Argon2id, password from an environment variable.
- **Check, VHDX export, restore plan and restore.**
- **Clone** with delta re-clone; **partition** table conversion and resize (on files).
- **Rescue media** from the local WinRE image; **driver injection** for universal restore.
- **Schedules** and **file repositories** (rustic), including remote stores.

## Usage (GUI, CLI & MCP)

### In the window

`lifeboat-app` shows status, the Sources treemap (click to set a rule), Settings, the chat dock
and the Help Center.

### On the command line

```powershell
lifeboat-mcp status --json
lifeboat-mcp repo bundles
lifeboat-mcp image create --from D:\Test --store D:\LB\store --out D:\LB\test.image.json --password-env LB_PASS
lifeboat-mcp image restore-plan --image D:\LB\test.image.json --store D:\LB\store --to-file D:\LB\restore.vhdx
```

`lifeboat-mcp <command> --help` shows every option.

### For agents (MCP)

`lifeboat-mcp mcp` serves the engine over stdio (stdout is pure JSON-RPC). Mutating tools need a
confirm; restores and clones are only planned over MCP, never executed.

## Tips & Tricks

- Always dry-run first; it writes nothing.
- Run `image check` after every backup you might need.
- Use `restore-plan` before any restore; it shows source, target model, serial and size.
- Keep secrets (`.env` files) only in encrypted repositories.
- Prove a backup by test-booting its VHDX in Hyper-V (VMCraft or virtualization-mcp).

## Common Pitfalls & Safety

- **Restoring to the wrong disk loses data.** Restores are plan-first, need the typed disk id,
  and refuse the running disk outside rescue.
- **Agents cannot restore or clone.** MCP plans; applying needs the CLI with the disk id.
- **Lost passwords mean lost images.** Encrypted stores cannot be opened without the password.
- **An unverified image is not a backup.** Every image shows verified or unverified.
- **Alpha software**: the live device-path resize, S3 and WebDAV stores are not proven yet; keep
  your existing backup tool until LifeboatCraft has restored your data once.
- **ISO and USB rescue writing is plan-only** by design.
- `docs/DATA_LOSS_MODEL.md` lists every known way to lose data and its test.

## Planned Extensions

From the README feature matrix (as of 2026-12-13):

- Tier 5 (in progress): remote stores beyond `opendal:fs` (S3, WebDAV untested), the
  MagpieCraft link, retiring multi-backup-mcp after the owner's go-ahead.
- Tier 4 remainder: live device-path and NTFS grow.
- Tier 6: BitLocker, ARM64, restore to a smaller disk, server polish.
- An installer.

## Other Crafts

- **MagpieCraft** plans backups (`backup.lifeboat321`) through LifeboatCraft's planner client.
- **VMCraft** and **virtualization-mcp** test-boot exported VHDX images.
- **WinCraft** handles host operations.
- **multi-backup-mcp** is to be retired after Tier 5.

## Reference

The skeleton that follows was the whole of this file before 2026-12-13 and is kept as it was.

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
