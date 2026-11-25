#![forbid(unsafe_code)]
//! lifeboat-image: own chunked image format (Tier 0: spec types only).
//! Full spec: docs/IMAGE_FORMAT.md. Compression (zstd), hashing (BLAKE3) and
//! encryption (AES-256-GCM) land in Tier 1. This crate defines the header and
//! chunk index so the catalogue, CLI and MCP can agree on shapes early.

use serde::{Deserialize, Serialize};

pub const IMAGE_FORMAT_MAGIC: &[u8; 8] = b"LBOATIMG";
pub const IMAGE_FORMAT_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageHeader {
    pub magic: [u8; 8],
    pub version: u16,
    pub kind: ImageKind,
    pub parent: Option<String>,
    pub chunk_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    Full,
    Incremental,
    Differential,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChunkRef {
    pub index: u32,
    pub hash_hex: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    BadMagic,
    HostileInput(String),
    NotImplemented(String),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::BadMagic => write!(f, "bad image magic"),
            ImageError::HostileInput(m) => write!(f, "hostile input: {m}"),
            ImageError::NotImplemented(m) => write!(f, "not_implemented: {m}"),
        }
    }
}

impl ImageHeader {
    pub fn new_full() -> ImageHeader {
        ImageHeader {
            magic: *IMAGE_FORMAT_MAGIC,
            version: IMAGE_FORMAT_VERSION,
            kind: ImageKind::Full,
            parent: None,
            chunk_count: 0,
        }
    }

    pub fn validate(&self) -> Result<(), ImageError> {
        if self.magic != *IMAGE_FORMAT_MAGIC {
            return Err(ImageError::BadMagic);
        }
        if self.chunk_count > 16_000_000 {
            return Err(ImageError::HostileInput(
                "chunk_count exceeds 16M sanity bound".to_string(),
            ));
        }
        if let Some(p) = &self.parent {
            if p.is_empty() || p.len() > 256 {
                return Err(ImageError::HostileInput(
                    "parent id must be 1..=256 chars".to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// Tier 0 placeholder hash (FNV-1a 64, hex). BLAKE3 lands in Tier 1.
/// Kept so chunk-index round trips are testable without new deps.
pub fn placeholder_chunk_hash(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    std::format!("{h:016x}")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trip() {
        let h = ImageHeader::new_full();
        assert!(h.validate().is_ok());
        let s = serde_json::to_string(&h).unwrap();
        let back: ImageHeader = serde_json::from_str(&s).unwrap();
        assert_eq!(h, back);
    }

    #[test]
    fn bad_magic_rejected() {
        let mut h = ImageHeader::new_full();
        h.magic = *b"NOPE!!!!";
        assert!(matches!(h.validate(), Err(ImageError::BadMagic)));
    }

    #[test]
    fn hostile_chunk_count_rejected() {
        let mut h = ImageHeader::new_full();
        h.chunk_count = u32::MAX;
        assert!(matches!(h.validate(), Err(ImageError::HostileInput(_))));
    }

    #[test]
    fn placeholder_hash_stable() {
        assert_eq!(
            placeholder_chunk_hash(b"lifeboat"),
            placeholder_chunk_hash(b"lifeboat")
        );
        assert_ne!(
            placeholder_chunk_hash(b"lifeboat"),
            placeholder_chunk_hash(b"lifeboau")
        );
    }
}
