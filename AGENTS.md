# LifeboatCraft agent rules (Tier 0). Fleet parent: mcp-central-docs/standards/AGENTS.md
# Status: scaffold. PRD: mcp-central-docs/projects/lifeboatcraft/PRD.md (sec 5 + 11 + 14 binding).

- Pure-Rust ArtCraft workspace: L1 lifeboat-core/image/win/vhdx/repo/rescue/store, L2 lifeboat-mcp, L3 lifeboat-app.
- Build rule (PRD 13): lifeboat-core, -image, -win, -repo MUST NOT depend on lifeboat-app or eframe. CI enforces via scripts/check-no-app-deps.ps1.
- Lints: deny unwrap_used, expect_used, panic, todo, unimplemented. Tests use #[allow(clippy::unwrap_used)] on the test module only.
- forbid(unsafe_code) in every crate root. VSS/COM unsafe (Tier 1) is confined to lifeboat-win with documented invariants.
- Command bus: every capability is a Command variant; CLI subcommands and MCP tools/call share dispatch(). Tool names accept both underscore and dot aliases.
- Safety: restore/clone are plan-first (type-the-disk-id), never target the running disk outside rescue, MCP plans but never executes restores/clones. Never test destructive ops on real disks; VHDX-backed virtual disks or Hyper-V VMs only.
- Clean room: Hasleo is behaviour-spec only. No decompiling, no format/UI/string copying. Own image format (docs/IMAGE_FORMAT.md).
- No em dash in code, docs, commits. LF only. Max 10 files per commit.
- Every work block ends with HANDOVER.md + session-log entry + CHANGELOG line.


## Fleet rules: line endings and branches

- Line endings are LF only (UTF-8, no BOM); only `.bat` and `.cmd` keep CRLF. The repo's
  `.gitattributes` (`* text=auto eol=lf`) and `.editorconfig` enforce this; do not remove or
  loosen them. If a tool wrote CRLF, convert your own files back to LF before committing, and
  never commit a whole-file line-ending diff.
- One trunk: work on the default branch. Do not leave `agent/*`, feature or WIP branches behind.
  If a risky change needs isolation, use a short-lived branch or worktree, rebase it onto the
  trunk, merge it and delete it before you finish.
- Before pushing, `git fetch` and rebase onto the remote trunk. Never force-push the trunk.
- Full rules: `mcp-central-docs/templates/agent_kit/AGENTS.md` and
  `mcp-central-docs/standards/GIT_AND_GITHUB.md`.
