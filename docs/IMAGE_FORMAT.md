# LifeboatCraft image format (own format, Tier 0 spec)

Magic `LBOATIMG` (8 bytes), version u16 (=1), kind (full/incremental/differential),
parent id (for incremental/differential), chunk count u32 (sanity bound 16M).

Each chunk: zstd-compressed allocated clusters, BLAKE3 hash, AES-256-GCM optional
with Argon2id key (Tier 2, live since chunk 9). Encrypted stores keep a random 32-byte
salt in `<store>/salt`; chunk files use `.enc` instead of `.zst`, each with a fresh
96-bit nonce prepended to the ciphertext. The store refuses cross-mode opens; a wrong
password fails at GCM decrypt with a clean error, never with data. Header +
chunk index are JSON-described for the catalogue; chunk bytes are the only opaque part.

Rules: write to temp + atomic rename (never damage the previous chain), `check`
re-hashes every chunk, incremental stores only changed hashes (no kernel CBI driver).
