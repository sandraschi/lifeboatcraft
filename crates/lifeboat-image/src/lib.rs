#![forbid(unsafe_code)]
//! lifeboat-image: own chunked image format (Tier 1 chunk 6: live store).
//! Full spec: docs/IMAGE_FORMAT.md. Compression (zstd) and hashing (BLAKE3)
//! are live; AES-256-GCM lands in Tier 2. Block sources (VSS) land in chunk 7;
//! this chunk proves the format on real bytes via directory trees.

pub mod retention;
pub mod store;

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

pub const IMAGE_FORMAT_MAGIC: &[u8; 8] = b"LBOATIMG";
pub const IMAGE_FORMAT_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageHeader {
    pub magic: [u8; 8],
    pub version: u16,
    pub kind: ImageKind,
    pub parent: Option<String>,
    pub chunk_count: u32,
    /// Source volume for block images (e.g. "C:"); None for stream images.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_volume: Option<String>,
    /// Bytes per cluster for block images; None for stream images.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_bytes: Option<u32>,
    /// Total size in bytes of the source volume/disk for block images. Export
    /// needs this: sizing a VHDX from the highest allocated cluster truncates
    /// any volume whose tail is free, and NTFS then refuses to mount it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_bytes: Option<u64>,
    /// True when chunk payloads are AES-256-GCM encrypted (Argon2id key).
    #[serde(default, skip_serializing_if = "is_false")]
    pub encrypted: bool,
}

fn is_false(b: &bool) -> bool {
    !b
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
    /// Starting logical cluster number for block images; None for stream chunks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lcn: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    BadMagic,
    HostileInput(String),
    Io(String),
    NotImplemented(String),
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageError::BadMagic => write!(f, "bad image magic"),
            ImageError::HostileInput(m) => write!(f, "hostile input: {m}"),
            ImageError::Io(m) => write!(f, "io: {m}"),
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
            source_volume: None,
            cluster_bytes: None,
            source_bytes: None,
            encrypted: false,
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

/// Tier 0 placeholder hash (FNV-1a 64, hex). BLAKE3 lives in store.rs;
/// this stays for shape-level tests that must not pull the store.
pub fn placeholder_chunk_hash(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    std::format!("{h:016x}")
}

/// Bytes per chunk for image streams (1 MiB; matches VHDX-friendly alignment).
pub const CHUNK_BYTES: usize = 1024 * 1024;

/// Serializable image descriptor: header + ordered chunk index.
/// Chunk bytes live in the FileStore, keyed by hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageFile {
    pub header: ImageHeader,
    pub chunks: Vec<ChunkRef>,
}

fn io_err(context: &str, e: impl std::fmt::Display) -> ImageError {
    ImageError::Io(std::format!("{context}: {e}"))
}

/// Feed one byte stream into the store in CHUNK_BYTES pieces.
pub fn write_stream<R: Read>(
    reader: R,
    store: &dyn store::ChunkStore,
    kind: ImageKind,
    parent: Option<String>,
) -> Result<ImageFile, ImageError> {
    let mut chunks: Vec<ChunkRef> = Vec::new();
    let mut buf = vec![0u8; CHUNK_BYTES];
    let mut reader = reader;
    let mut index: u32 = 0;
    loop {
        let mut filled = 0;
        while filled < CHUNK_BYTES {
            match reader.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => return Err(io_err("read stream", e)),
            }
        }
        if filled == 0 {
            break;
        }
        let hash_hex = store
            .put(&buf[..filled])
            .map_err(|e| ImageError::Io(e.to_string()))?;
        chunks.push(ChunkRef {
            index,
            hash_hex,
            bytes: filled as u64,
            lcn: None,
        });
        index = index.saturating_add(1);
        if index == u32::MAX {
            return Err(ImageError::HostileInput(
                "image exceeds chunk count bound".to_string(),
            ));
        }
    }
    // Manifest trailer (empty for raw streams): every image ends with one,
    // so extraction always drops the last chunk.
    let manifest_json =
        serde_json::to_vec(&Vec::<(String, u64)>::new()).map_err(|e| io_err("manifest", e))?;
    let manifest_hash = store
        .put(&manifest_json)
        .map_err(|e| ImageError::Io(e.to_string()))?;
    chunks.push(ChunkRef {
        index,
        hash_hex: manifest_hash,
        bytes: manifest_json.len() as u64,
        lcn: None,
    });
    let mut header = ImageHeader {
        magic: *IMAGE_FORMAT_MAGIC,
        version: IMAGE_FORMAT_VERSION,
        kind,
        parent,
        chunk_count: 0,
        source_volume: None,
        cluster_bytes: None,
        source_bytes: None,
        encrypted: store.is_encrypted(),
    };
    if chunks.len() > 16_000_000 {
        return Err(ImageError::HostileInput(
            "chunk_count exceeds 16M sanity bound".to_string(),
        ));
    }
    header.chunk_count = chunks.len() as u32;
    header.validate()?;
    Ok(ImageFile { header, chunks })
}

/// Recursively image a directory tree (sorted for determinism) into the store.
/// The last chunk is a JSON manifest of (relative path, byte length) pairs,
/// so the file set is recoverable without a catalogue.
pub fn create_image_from_dir(
    dir: &Path,
    store: &dyn store::ChunkStore,
    kind: ImageKind,
    parent: Option<String>,
) -> Result<ImageFile, ImageError> {
    if !dir.is_dir() {
        return Err(ImageError::HostileInput(
            "source must be an existing directory".to_string(),
        ));
    }
    let mut files: Vec<PathBuf> = Vec::new();
    collect_files(dir, &mut files)?;
    files.sort();
    let mut chunks: Vec<ChunkRef> = Vec::new();
    let mut index: u32 = 0;
    let mut manifest: Vec<(String, u64)> = Vec::new();
    for path in &files {
        let rel = path
            .strip_prefix(dir)
            .map_err(|e| io_err("relativize", e))?
            .to_string_lossy()
            .replace('\\', "/");
        let data = std::fs::read(path).map_err(|e| io_err("read file", e))?;
        manifest.push((rel, data.len() as u64));
        for piece in data.chunks(CHUNK_BYTES) {
            let hash_hex = store
                .put(piece)
                .map_err(|e| ImageError::Io(e.to_string()))?;
            chunks.push(ChunkRef {
                index,
                hash_hex,
                bytes: piece.len() as u64,
                lcn: None,
            });
            index = index.saturating_add(1);
        }
    }
    let manifest_json = serde_json::to_vec(&manifest).map_err(|e| io_err("manifest", e))?;
    let manifest_hash = store
        .put(&manifest_json)
        .map_err(|e| ImageError::Io(e.to_string()))?;
    chunks.push(ChunkRef {
        index,
        hash_hex: manifest_hash,
        bytes: manifest_json.len() as u64,
        lcn: None,
    });
    let mut header = ImageHeader {
        magic: *IMAGE_FORMAT_MAGIC,
        version: IMAGE_FORMAT_VERSION,
        kind,
        parent,
        chunk_count: 0,
        source_volume: None,
        cluster_bytes: None,
        source_bytes: None,
        encrypted: store.is_encrypted(),
    };
    if chunks.len() > 16_000_000 {
        return Err(ImageError::HostileInput(
            "chunk_count exceeds 16M sanity bound".to_string(),
        ));
    }
    header.chunk_count = chunks.len() as u32;
    header.validate()?;
    Ok(ImageFile { header, chunks })
}

use std::path::PathBuf;

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ImageError> {
    let read = std::fs::read_dir(dir).map_err(|e| io_err("walk dir", e))?;
    let mut entries: Vec<PathBuf> = Vec::new();
    for e in read {
        let e = e.map_err(|e| io_err("walk dir", e))?;
        entries.push(e.path());
    }
    entries.sort();
    for path in entries {
        let kind = std::fs::symlink_metadata(&path)
            .map_err(|e| io_err("stat", e))?
            .file_type();
        if kind.is_symlink() {
            continue;
        } else if kind.is_dir() {
            collect_files(&path, out)?;
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Re-hash every chunk. Returns verified payload bytes. Any failure is an error.
pub fn verify_image(image: &ImageFile, store: &dyn store::ChunkStore) -> Result<u64, ImageError> {
    image.header.validate()?;
    if image.chunks.len() as u32 != image.header.chunk_count {
        return Err(ImageError::HostileInput(
            "chunk index length differs from header count".to_string(),
        ));
    }
    let mut bytes = 0u64;
    for (i, c) in image.chunks.iter().enumerate() {
        if c.index as usize != i {
            return Err(ImageError::HostileInput(
                "chunk index out of order".to_string(),
            ));
        }
        let data = store
            .get(&c.hash_hex)
            .map_err(|e| ImageError::Io(e.to_string()))?;
        if data.len() as u64 != c.bytes {
            return Err(ImageError::Io(std::format!(
                "chunk {} size mismatch",
                c.index
            )));
        }
        bytes = bytes.saturating_add(data.len() as u64);
    }
    Ok(bytes)
}

/// Concatenate all data chunks (minus the trailing manifest) into `writer`.
/// Returns bytes written.
pub fn extract_image<W: Write>(
    image: &ImageFile,
    store: &dyn store::ChunkStore,
    writer: &mut W,
) -> Result<u64, ImageError> {
    verify_image(image, store)?;
    if image.chunks.is_empty() {
        return Err(ImageError::HostileInput("image has no chunks".to_string()));
    }
    let mut bytes = 0u64;
    for c in &image.chunks[..image.chunks.len() - 1] {
        let data = store
            .get(&c.hash_hex)
            .map_err(|e| ImageError::Io(e.to_string()))?;
        writer
            .write_all(&data)
            .map_err(|e| io_err("write stream", e))?;
        bytes = bytes.saturating_add(data.len() as u64);
    }
    Ok(bytes)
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
    fn old_descriptors_without_lcn_still_parse() {
        // Chunk-6 descriptors have no lcn/source_volume/cluster_bytes.
        let old = r#"{"header":{"magic":[76,66,79,65,84,73,77,71],"version":1,"kind":"full","parent":null,"chunk_count":1},"chunks":[{"index":0,"hash_hex":"aa","bytes":3}]}"#;
        let image: ImageFile = serde_json::from_str(old).unwrap();
        assert_eq!(image.chunks[0].lcn, None);
        assert_eq!(image.header.source_volume, None);
        assert_eq!(image.header.cluster_bytes, None);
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

    fn tmp_store(tag: &str) -> (std::path::PathBuf, store::FileStore) {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-img-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        let store = store::FileStore::open(&dir).unwrap();
        (dir, store)
    }

    #[test]
    fn stream_round_trip_multi_chunk() {
        let (_dir, store) = tmp_store("stream");
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let image = write_stream(&data[..], &store, ImageKind::Full, None).unwrap();
        assert!(image.chunks.len() >= 3, "{}", image.chunks.len());
        // Verified bytes include the 2-byte `[]` manifest trailer.
        let verified = verify_image(&image, &store).unwrap() as usize;
        assert!(verified >= data.len() && verified - data.len() < 16);
        let mut out: Vec<u8> = Vec::new();
        extract_image(&image, &store, &mut out).unwrap();
        // Extraction drops the manifest trailer: output equals input.
        assert_eq!(out, data);
        let _ = std::fs::remove_dir_all(&_dir);
    }

    #[test]
    fn dir_image_round_trip() {
        let (dir, store) = tmp_store("dirimg");
        let src = std::env::temp_dir().join("lifeboat-img-src");
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), "hello image").unwrap();
        std::fs::write(src.join("sub").join("b.bin"), vec![3u8; 10_000]).unwrap();
        let image = create_image_from_dir(&src, &store, ImageKind::Full, None).unwrap();
        let bytes = verify_image(&image, &store).unwrap();
        assert!(bytes > 10_000, "{bytes}");
        let loaded: ImageFile =
            serde_json::from_str(&serde_json::to_string(&image).unwrap()).unwrap();
        assert_eq!(loaded, image);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&src);
    }

    #[test]
    fn count_mismatch_rejected() {
        let (_dir, store) = tmp_store("mismatch");
        let data = b"some bytes here";
        let mut image = write_stream(&data[..], &store, ImageKind::Full, None).unwrap();
        image.header.chunk_count += 1;
        assert!(verify_image(&image, &store).is_err());
        let _ = std::fs::remove_dir_all(&_dir);
    }
}
