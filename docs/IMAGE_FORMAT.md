# LifeboatCraft image format (own format, Tier 0 spec)

Magic `LBOATIMG` (8 bytes), version u16 (=1), kind (full/incremental/differential),
parent id (for incremental/differential), chunk count u32 (sanity bound 16M).

Each chunk: zstd-compressed allocated clusters, BLAKE3 hash (Tier 1; Tier 0 uses a
documented FNV-1a placeholder only in tests, never on disk), AES-256-GCM optional
with Argon2id key (Tier 2). Header + chunk index are JSON-described for the catalogue;
chunk bytes are the only opaque part.

Rules: write to temp + atomic rename (never damage the previous chain), `check`
re-hashes every chunk, incremental stores only changed hashes (no kernel CBI driver).
