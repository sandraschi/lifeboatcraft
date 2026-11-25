#![forbid(unsafe_code)]
//! Content-addressed chunk store: zstd compression, BLAKE3 identity.
//! Chunk files are `<store>/<64-hex>.zst` written via temp + atomic rename,
//! so an interrupted backup never corrupts the store.

use std::io::Read as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    HostileInput(String),
    Io(String),
    Corrupt(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::HostileInput(m) => write!(f, "hostile input: {m}"),
            StoreError::Io(m) => write!(f, "io: {m}"),
            StoreError::Corrupt(m) => write!(f, "corrupt chunk: {m}"),
        }
    }
}

/// Maximum decompressed size per chunk (zip-bomb bound, 256 MiB).
pub const MAX_CHUNK_BYTES: u64 = 256 * 1024 * 1024;

pub fn blake3_hex(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

pub fn compress(data: &[u8]) -> Result<Vec<u8>, StoreError> {
    zstd::encode_all(data, 3).map_err(|e| StoreError::Io(std::format!("compress: {e}")))
}

pub fn decompress(data: &[u8]) -> Result<Vec<u8>, StoreError> {
    let out = zstd::decode_all(data.take(MAX_CHUNK_BYTES.saturating_add(1)))
        .map_err(|e| StoreError::Corrupt(std::format!("decompress: {e}")))?;
    if out.len() as u64 > MAX_CHUNK_BYTES {
        return Err(StoreError::Corrupt("chunk exceeds size bound".to_string()));
    }
    Ok(out)
}

fn valid_hash(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

pub struct FileStore {
    dir: PathBuf,
}

impl FileStore {
    pub fn open(dir: &Path) -> Result<FileStore, StoreError> {
        if dir.to_string_lossy().len() > 512 {
            return Err(StoreError::HostileInput(
                "store path must be 1..=512 chars".to_string(),
            ));
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| StoreError::Io(std::format!("create store dir: {e}")))?;
        Ok(FileStore {
            dir: dir.to_path_buf(),
        })
    }

    fn chunk_path(&self, hex: &str) -> Result<PathBuf, StoreError> {
        if !valid_hash(hex) {
            return Err(StoreError::HostileInput(
                "chunk hash must be 64 hex chars".to_string(),
            ));
        }
        Ok(self.dir.join(std::format!("{hex}.zst")))
    }

    /// Store bytes, return their BLAKE3 hex. Idempotent: existing chunks are kept.
    pub fn put(&self, data: &[u8]) -> Result<String, StoreError> {
        if data.len() as u64 > MAX_CHUNK_BYTES {
            return Err(StoreError::HostileInput(
                "chunk exceeds size bound".to_string(),
            ));
        }
        let hex = blake3_hex(data);
        let path = self.chunk_path(&hex)?;
        if path.exists() {
            return Ok(hex);
        }
        let compressed = compress(data)?;
        let tmp = self.dir.join(std::format!("{hex}.tmp"));
        std::fs::write(&tmp, &compressed)
            .map_err(|e| StoreError::Io(std::format!("write chunk: {e}")))?;
        std::fs::rename(&tmp, &path)
            .map_err(|e| StoreError::Io(std::format!("commit chunk: {e}")))?;
        Ok(hex)
    }

    /// Load and verify a chunk by hash. Any mismatch or corruption is an error, never data.
    pub fn get(&self, hex: &str) -> Result<Vec<u8>, StoreError> {
        let path = self.chunk_path(hex)?;
        let compressed =
            std::fs::read(&path).map_err(|e| StoreError::Io(std::format!("read chunk: {e}")))?;
        let data = decompress(&compressed)?;
        let check = blake3_hex(&data);
        if check != hex.to_lowercase() {
            return Err(StoreError::Corrupt(std::format!("hash mismatch for {hex}")));
        }
        Ok(data)
    }

    pub fn chunk_count(&self) -> Result<usize, StoreError> {
        let mut n = 0;
        let entries = std::fs::read_dir(&self.dir)
            .map_err(|e| StoreError::Io(std::format!("list store: {e}")))?;
        for e in entries {
            let e = e.map_err(|e| StoreError::Io(std::format!("list store: {e}")))?;
            if e.path().extension().and_then(|x| x.to_str()) == Some("zst") {
                n += 1;
            }
        }
        Ok(n)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tmp_store(tag: &str) -> (PathBuf, FileStore) {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-store-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        let store = FileStore::open(&dir).unwrap();
        (dir, store)
    }

    #[test]
    fn put_get_round_trip() {
        let (_dir, store) = tmp_store("roundtrip");
        let data = vec![7u8; 100_000];
        let hex = store.put(&data).unwrap();
        assert_eq!(hex.len(), 64);
        assert_eq!(store.get(&hex).unwrap(), data);
        let _ = std::fs::remove_dir_all(&_dir);
    }

    #[test]
    fn put_is_idempotent_and_deduplicating() {
        let (_dir, store) = tmp_store("dedupe");
        let hex1 = store.put(b"same bytes").unwrap();
        let hex2 = store.put(b"same bytes").unwrap();
        assert_eq!(hex1, hex2);
        assert_eq!(store.chunk_count().unwrap(), 1);
        let _ = std::fs::remove_dir_all(&_dir);
    }

    #[test]
    fn compression_actually_compresses() {
        let raw = vec![42u8; 1_000_000];
        let compressed = compress(&raw).unwrap();
        assert!(compressed.len() < raw.len() / 10, "{}", compressed.len());
        assert_eq!(decompress(&compressed).unwrap(), raw);
    }

    #[test]
    fn tampered_chunk_is_rejected_not_returned() {
        let (dir, store) = tmp_store("tamper");
        let hex = store.put(b"precious bytes").unwrap();
        let path = dir.join(std::format!("{hex}.zst"));
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        assert!(store.get(&hex).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hostile_hashes_rejected() {
        let (_dir, store) = tmp_store("hostile");
        assert!(store.get("").is_err());
        assert!(store.get("../evil").is_err());
        assert!(store.get(&"zz".repeat(32)).is_err());
        assert!(store.get(&"ab".repeat(32)).is_err());
        let _ = std::fs::remove_dir_all(&_dir);
    }

    #[test]
    fn truncated_chunk_is_rejected() {
        let (dir, store) = tmp_store("truncated");
        let hex = store.put(&vec![9u8; 50_000]).unwrap();
        let path = dir.join(std::format!("{hex}.zst"));
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        assert!(store.get(&hex).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
