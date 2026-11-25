# Changelog

## 2026-11-25 - Tier 1 chunks 1-7 (file repos, treemap, workstation, image store, VSS)
- Chunk 1: rule engine, bundles, gitignore honoring, farm dry-run. Chunk 2: CLI+MCP backup dry-run.
- Chunk 3: egui_treemap crate (squarified + cushion). Chunk 4: egui workstation (skins, Help, chat, LLM, Settings).
- Chunk 5: rustic file repos init/snapshot/list/restore/check/forget. Chunk 6: chunk store + image create/verify.
- Chunk 7: hand-rolled VSS COM (IDL-verified), bitmap reader, LCN-indexed block images.
- 78 tests green; clippy + fmt clean. VSS elevated proof run pending on Goliath.

## 2026-11-25 - Tier 0 scaffold
- Workspace (9 crates), clippy deny gates, command bus shapes, MCP stdio loop, store smoke test.
- Docs: IMAGE_FORMAT.md, DATA_LOSS_MODEL.md, HELP.md skeleton.
- Tests: Tier 0 gate (workspace green target, 20+ tests).
