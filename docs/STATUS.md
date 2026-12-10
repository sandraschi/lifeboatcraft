# LifeboatCraft — status vs Hasleo parity (2026-11-30)

LifeboatCraft is a clean-room, pure-Rust rebuild of a Hasleo Backup
Suite-class Windows imaging tool: backup, clone, rescue media, universal
restore. It replaces `multi-backup-mcp` (and the PowerShell repo-backup
scripts); its engine is meant to serve MagpieCraft's 3-2-1 planner.
Behaviour is the spec; nothing of Hasleo's is copied.

Legend: **Live** = proven on real hardware. **Partial** = engine exists,
live proof incomplete. **Planned** = not built.

| # | Hasleo-parity feature | Status | Evidence / notes | Drawbacks & gaps |
|---|---|---|---|---|
| 1 | System backup (all boot partitions) | **Live** | `image system`: GPT/MBR discovery, ESP/MSR/Windows per-partition images + manifest; proven on Goliath hardware | System *restore* from rescue media not yet exercised live |
| 2 | Disk / partition backup via VSS | **Live** | `image from-volume`: real shadow copy → 467M-cluster bitmap on 2 TB C: → chunk store → export → mount → 13/13 SHA-256 identical, chkdsk clean | — |
| 3 | File backup (repos) | **Live** | rustic-backed file repos, Tier 1 | — |
| 4 | Full / incremental / differential chains | **Live** | Parent links, hash-deduped storage, retention GC; round-trip proven incl. forget | No cross-image verify sweep yet |
| 5 | Schedules + retention policies | **Live** | JSON schedules + run-due executor, confirm-gated MCP | No schtasks registration (prints the line; user registers). No task import/export yet |
| 6 | Encryption AES-256 | **Live** | AES-256-GCM + Argon2id, wrong-password/tamper tested | AES-128 not offered (Hasleo has both; 256-only is a defensible subset) |
| 7 | Compression | **Live** | zstd throughout | No compression-level tuning UI |
| 8 | Image check | **Live** | `image check` re-hashes every chunk (69 MB verified in proof) | Split / merge / direct-mount of our own format not built (VHDX export covers mount) |
| 9 | Disk/partition/system clone | **Partial** | File + guarded device paths implemented; file clone proven live (50 MB, 1.7 s) | Device-path clone has zero live reps; system-disk clone untestable by design (running-disk guard) |
| 10 | Delta clone + delta restore | **Partial** | Delta clone proven live (93% skip no-change); delta restore engine + test + live file proof | Delta restore device path unproven; stream images shift offsets so delta helps block images most |
| 11 | Universal restore (driver injection) | **Partial** | 785 real DriverStore packages enumerated; DISM Error 740 surfaced honestly; running Windows refused | Mounted-WIM inject success (driver actually committed) still open; needs one elevated run |
| 12 | MBR↔GPT conversion | **Partial** | File conversion + round trip proven live with CRC-verify; device entry points coded | Device conversion unproven; >4 partitions / >2 TiB / extended refused by design |
| 13 | Resize to larger targets | **Partial** | Table resize exact on files (100,000 → 407,519); device code written | NTFS filesystem grow (ExtendVolume) unproven; filesystem keeps old size until extended — stated in every report, never silent |
| 14 | BitLocker preserved after restore | **Planned** | Tier 6 | Encrypted-volume imaging is the riskiest remaining item; needs research, not just code |
| 15 | Bootable WinPE/WinRE rescue media | **Partial** | Real 751 MB WinRE found unelevated, staged byte-exact, plan-first bcdedit/oscdimg/format steps | ISO build + USB write are plan-only by design (never auto-executed); rescue-env GUI pending |
| 16 | Hyper-V restore-and-boot gate | **Live** | Throwaway Gen1 VM reached Running, `vm_removed: True`, no leftovers | Data images can't OS-boot (no bootloader) — gate judges attach+start+cleanup, honestly |
| 17 | ARM64 build | **Planned** | Tier 6 | x64-only today |
| 18 | Email notifications | **Planned** | — | Not started |
| 19 | Windows Server support | **Planned** | Untested anywhere; client-only so far | Needs a Server target to prove anything |
| 20 | GUI: skins / help / chat / LLM / settings | **Partial** | egui workstation with Tier-1 slice per PRD §14 | Rescue-environment GUI is the gap; desktop app is ahead of rescue |
| 21 | Cushion treemap selective backup | **Live** | Vendored `egui_treemap`, zero lifeboat deps | — |
| 22 | Rule bundles + dev-repo-farm | **Live** | Tier 1; backs up what GitHub cannot restore per repo | — |
| 23 | NAS / cloud targets + MagpieCraft link | **Nearly done** | Repo URLs (20) + remote chunk stores via opendal:fs (21) + scheduled remote backups live; `docs/MCP_CONTRACT.md` v1 published; Magpie `backup.lifeboat321` planner client live (22); S3/WebDAV untested, `multi-backup-mcp` retirement pending owner go-ahead |
| 24 | Safety model (plan-first, confirm gates, MCP never executes restores) | **Live** | Enforced in engine + CLI + MCP surface, tested | Slows down agent-driven restores by design |

## Net assessment (2026-11-30)

Backup-side is done and hardware-proven. The restore/clone side is
engine-complete but thin on live device reps — everything destructive was
deliberately proven on files/VHDXs/VMs, never real disks, so the remaining
proofs all need elevated throwaway-disk runs. Tier 5 (NAS/cloud) is the one
that could still surprise us; everything else is execution, not research —
except BitLocker, which is research.

## Can it replace Hasleo today?

No — with one qualified yes. As a *secondary* backup maker (file repos, data
volumes, system images you export to VHDX and can mount), it is usable now.
As *the* tool you trust with bare-metal recovery of your boot disk, it is not
there yet: a rescue-media boot followed by a real system restore has never
happened, BitLocker is untouched, and there is no release binary (runs from
source; no tags, no installer). The single highest-value proof remaining is
booting rescue media on a scratch machine and restoring C:.
