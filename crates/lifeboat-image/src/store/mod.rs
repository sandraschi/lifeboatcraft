#![forbid(unsafe_code)]
//! Content-addressed chunk store: zstd compression, BLAKE3 identity.
//! Local files live in [`FileStore`] (`<store>/<64-hex>.zst`, written via temp +
//! atomic rename, so an interrupted backup never corrupts the store).
//! Remote backends (S3, WebDAV, SFTP-via-rclone, NAS paths) live in
//! [`remote::RemoteStore`] behind the same [`ChunkStore`] trait.

pub mod remote;

use aes_gcm::{aead::Aead as _, Aes256Gcm, KeyInit as _};
use argon2::{Algorithm, Argon2, Params, Version};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Argon2id salt length (bytes) stored in `<store>/salt`.
pub(crate) const SALT_LEN: usize = 32;
/// AES-GCM nonce length (bytes), prepended to every encrypted chunk.
const NONCE_LEN: usize = 12;

fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32], StoreError> {
    if password.is_empty() || password.len() > 1024 {
        return Err(StoreError::HostileInput(
            "password must be 1..=1024 chars".to_string(),
        ));
    }
    let params = Params::default();
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| StoreError::Io(std::format!("argon2id: {e}")))?;
    Ok(key)
}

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

pub(crate) fn object_name(hex: &str, encrypted: bool) -> Result<String, StoreError> {
    if !valid_hash(hex) {
        return Err(StoreError::HostileInput(
            "chunk hash must be 64 hex chars".to_string(),
        ));
    }
    let ext = if encrypted { "enc" } else { "zst" };
    Ok(std::format!("{hex}.{ext}"))
}

/// The chunk-store contract: content-addressed put/get plus an encryption flag.
/// Implemented by [`FileStore`] (local disk) and [`remote::RemoteStore`]
/// (OpenDAL backends). Same bytes, same hashes, either transport.
pub trait ChunkStore {
    /// Store bytes, return their BLAKE3 hex. Idempotent: existing chunks are kept.
    fn put(&self, data: &[u8]) -> Result<String, StoreError>;
    /// Load, decrypt and verify a chunk by hash. Any mismatch is an error, never data.
    fn get(&self, hex: &str) -> Result<Vec<u8>, StoreError>;
    /// True when chunk payloads are AES-256-GCM sealed.
    fn is_encrypted(&self) -> bool;
    /// Delete every chunk object not named in `keep` (lowercase hex without
    /// extension). Returns (removed count, freed bytes).
    fn gc(&self, keep: &std::collections::HashSet<String>) -> Result<(usize, u64), StoreError>;
}

/// Compression + optional AES-256-GCM. Shared by every store backend so a
/// chunk sealed locally verifies identically after a remote round-trip.
#[derive(Debug, Clone)]
pub struct Sealer {
    key: Option<[u8; 32]>,
}

impl Sealer {
    pub fn plain() -> Sealer {
        Sealer { key: None }
    }

    pub fn encrypted(password: &str, salt: &[u8]) -> Result<Sealer, StoreError> {
        Ok(Sealer {
            key: Some(derive_key(password, salt)?),
        })
    }

    pub fn is_encrypted(&self) -> bool {
        self.key.is_some()
    }

    pub fn seal(&self, data: &[u8]) -> Result<Vec<u8>, StoreError> {
        if data.len() as u64 > MAX_CHUNK_BYTES {
            return Err(StoreError::HostileInput(
                "chunk exceeds size bound".to_string(),
            ));
        }
        let compressed = compress(data)?;
        let Some(key) = &self.key else {
            return Ok(compressed);
        };
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|e| StoreError::Io(std::format!("aes key: {e}")))?;
        let nonce_bytes: [u8; NONCE_LEN] = rand::random();
        let nonce = aes_gcm::Nonce::from(nonce_bytes);
        let mut out = nonce.to_vec();
        out.extend(
            cipher
                .encrypt(&nonce, compressed.as_ref())
                .map_err(|e| StoreError::Io(std::format!("encrypt: {e}")))?,
        );
        Ok(out)
    }

    pub fn unseal(&self, raw: &[u8]) -> Result<Vec<u8>, StoreError> {
        let compressed = match &self.key {
            None => raw.to_vec(),
            Some(key) => {
                if raw.len() < NONCE_LEN {
                    return Err(StoreError::Corrupt("truncated encrypted chunk".to_string()));
                }
                let cipher = Aes256Gcm::new_from_slice(key)
                    .map_err(|e| StoreError::Io(std::format!("aes key: {e}")))?;
                let nonce = aes_gcm::Nonce::try_from(&raw[..NONCE_LEN])
                    .map_err(|_| StoreError::Corrupt("bad nonce length".to_string()))?;
                cipher.decrypt(&nonce, &raw[NONCE_LEN..]).map_err(|_| {
                    StoreError::Corrupt(
                        "decrypt failed: wrong password or tampered chunk".to_string(),
                    )
                })?
            }
        };
        decompress(&compressed)
    }

    /// Verify bytes just read for `hex`: unseal, then BLAKE3 must match.
    /// A mismatch is corruption, never data.
    pub fn verify(&self, hex: &str, raw: &[u8]) -> Result<Vec<u8>, StoreError> {
        let data = self.unseal(raw)?;
        if data.len() as u64 > MAX_CHUNK_BYTES {
            return Err(StoreError::Corrupt("chunk exceeds size bound".to_string()));
        }
        let check = blake3_hex(&data);
        if check != hex.to_lowercase() {
            return Err(StoreError::Corrupt(std::format!("hash mismatch for {hex}")));
        }
        Ok(data)
    }
}

pub struct FileStore {
    dir: PathBuf,
    sealer: Sealer,
}

impl FileStore {
    fn salt_path(dir: &Path) -> PathBuf {
        dir.join("salt")
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn open(dir: &Path) -> Result<FileStore, StoreError> {
        if dir.to_string_lossy().len() > 512 {
            return Err(StoreError::HostileInput(
                "store path must be 1..=512 chars".to_string(),
            ));
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| StoreError::Io(std::format!("create store dir: {e}")))?;
        if Self::salt_path(dir).exists() {
            return Err(StoreError::Io(
                "store is encrypted: use open_encrypted".to_string(),
            ));
        }
        Ok(FileStore {
            dir: dir.to_path_buf(),
            sealer: Sealer::plain(),
        })
    }

    /// Open (or initialize) an encrypted store. The salt is created once and
    /// stored as `<store>/salt`; the key itself never touches disk.
    pub fn open_encrypted(dir: &Path, password: &str) -> Result<FileStore, StoreError> {
        if dir.to_string_lossy().len() > 512 {
            return Err(StoreError::HostileInput(
                "store path must be 1..=512 chars".to_string(),
            ));
        }
        std::fs::create_dir_all(dir)
            .map_err(|e| StoreError::Io(std::format!("create store dir: {e}")))?;
        let salt_path = Self::salt_path(dir);
        let salt: Vec<u8> = if salt_path.exists() {
            let raw = std::fs::read(&salt_path)
                .map_err(|e| StoreError::Io(std::format!("read salt: {e}")))?;
            if raw.len() != SALT_LEN {
                return Err(StoreError::Corrupt("bad salt length".to_string()));
            }
            raw
        } else {
            let salt: Vec<u8> = rand::random::<[u8; SALT_LEN]>().to_vec();
            let tmp = dir.join("salt.tmp");
            std::fs::write(&tmp, &salt)
                .map_err(|e| StoreError::Io(std::format!("write salt: {e}")))?;
            std::fs::rename(&tmp, &salt_path)
                .map_err(|e| StoreError::Io(std::format!("commit salt: {e}")))?;
            salt
        };
        Ok(FileStore {
            dir: dir.to_path_buf(),
            sealer: Sealer::encrypted(password, &salt)?,
        })
    }

    fn chunk_path(&self, hex: &str) -> Result<PathBuf, StoreError> {
        Ok(self.dir.join(object_name(hex, self.is_encrypted())?))
    }

    pub fn chunk_count(&self) -> Result<usize, StoreError> {
        let mut n = 0;
        let entries = std::fs::read_dir(&self.dir)
            .map_err(|e| StoreError::Io(std::format!("list store: {e}")))?;
        for e in entries {
            let e = e.map_err(|e| StoreError::Io(std::format!("list store: {e}")))?;
            if let Some(ext) = e.path().extension().and_then(|x| x.to_str()) {
                if ext == "zst" || ext == "enc" {
                    n += 1;
                }
            }
        }
        Ok(n)
    }
}

impl ChunkStore for FileStore {
    fn put(&self, data: &[u8]) -> Result<String, StoreError> {
        let hex = blake3_hex(data);
        let path = self.chunk_path(&hex)?;
        if path.exists() {
            return Ok(hex);
        }
        let sealed = self.sealer.seal(data)?;
        let tmp = self.dir.join(std::format!("{hex}.tmp"));
        std::fs::write(&tmp, &sealed)
            .map_err(|e| StoreError::Io(std::format!("write chunk: {e}")))?;
        std::fs::rename(&tmp, &path)
            .map_err(|e| StoreError::Io(std::format!("commit chunk: {e}")))?;
        Ok(hex)
    }

    fn get(&self, hex: &str) -> Result<Vec<u8>, StoreError> {
        let path = self.chunk_path(hex)?;
        let raw =
            std::fs::read(&path).map_err(|e| StoreError::Io(std::format!("read chunk: {e}")))?;
        self.sealer.verify(hex, &raw)
    }

    fn is_encrypted(&self) -> bool {
        self.sealer.is_encrypted()
    }

    fn gc(&self, keep: &std::collections::HashSet<String>) -> Result<(usize, u64), StoreError> {
        let mut removed = 0usize;
        let mut freed = 0u64;
        let entries = std::fs::read_dir(&self.dir)
            .map_err(|e| StoreError::Io(std::format!("list store: {e}")))?;
        for e in entries {
            let e = match e {
                Ok(e) => e,
                Err(_) => continue,
            };
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if !is_chunk_name(&name) || keep.contains(&name[..64]) {
                continue;
            }
            // Never delete the salt or temp files (no extension match anyway).
            if let Ok(meta) = e.metadata() {
                freed += meta.len();
            }
            if std::fs::remove_file(e.path()).is_ok() {
                removed += 1;
            }
        }
        Ok((removed, freed))
    }
}

/// `<64-hex>.<zst|enc>` and nothing else. Salt, temp and manifest-adjacent
/// files never match.
fn is_chunk_name(name: &str) -> bool {
    name.len() == 68
        && (name.ends_with(".zst") || name.ends_with(".enc"))
        && name[..64].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Either store backend behind one handle. The CLI/MCP open functions return
/// this; every engine function takes `&dyn ChunkStore`, so call sites never
/// branch on the variant.
pub enum AnyStore {
    Local(FileStore),
    Remote(remote::RemoteStore),
}

impl ChunkStore for AnyStore {
    fn put(&self, data: &[u8]) -> Result<String, StoreError> {
        match self {
            AnyStore::Local(s) => s.put(data),
            AnyStore::Remote(s) => s.put(data),
        }
    }

    fn get(&self, hex: &str) -> Result<Vec<u8>, StoreError> {
        match self {
            AnyStore::Local(s) => s.get(hex),
            AnyStore::Remote(s) => s.get(hex),
        }
    }

    fn is_encrypted(&self) -> bool {
        match self {
            AnyStore::Local(s) => s.is_encrypted(),
            AnyStore::Remote(s) => s.is_encrypted(),
        }
    }

    fn gc(&self, keep: &std::collections::HashSet<String>) -> Result<(usize, u64), StoreError> {
        match self {
            AnyStore::Local(s) => s.gc(keep),
            AnyStore::Remote(s) => s.gc(keep),
        }
    }
}

/// Windows drive path or UNC share: a local store, no URL parsing.
fn is_local_store(location: &str) -> bool {
    let b = location.as_bytes();
    if location.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return true;
    }
    if location.starts_with(r"\\") {
        return true;
    }
    std::path::Path::new(location).is_dir()
}

/// Open a chunk store by path (local dir, created) or `opendal:` URL.
/// `password`: None or Some("") means plaintext; anything else enables
/// AES-256-GCM. `options` carries backend settings (`root`, `bucket`,
/// `endpoint`, ...).
pub fn open_any(
    location: &str,
    password: Option<&str>,
    options: &std::collections::BTreeMap<String, String>,
) -> Result<AnyStore, StoreError> {
    if location.trim().is_empty() || location.len() > 1024 {
        return Err(StoreError::HostileInput(
            "store location must be 1..=1024 chars".to_string(),
        ));
    }
    if is_local_store(location) {
        let dir = std::path::Path::new(location);
        return Ok(match password {
            Some(pw) if !pw.is_empty() => AnyStore::Local(FileStore::open_encrypted(dir, pw)?),
            _ => AnyStore::Local(FileStore::open(dir)?),
        });
    }
    Ok(AnyStore::Remote(remote::RemoteStore::open(
        location, options, password,
    )?))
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
    fn sealer_round_trips() {
        let s = Sealer::plain();
        let data = vec![9u8; 10_000];
        assert_eq!(s.unseal(&s.seal(&data).unwrap()).unwrap(), data);
        let enc = Sealer::encrypted("pw", &[3u8; 32]).unwrap();
        assert_eq!(enc.unseal(&enc.seal(&data).unwrap()).unwrap(), data);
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

    fn tmp_enc_store(tag: &str, pw: &str) -> (std::path::PathBuf, FileStore) {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-enc-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        let store = FileStore::open_encrypted(&dir, pw).unwrap();
        assert!(store.is_encrypted());
        (dir, store)
    }

    #[test]
    fn encrypted_round_trip() {
        let (dir, store) = tmp_enc_store("roundtrip", "correct-horse-1");
        let hex = store.put(b"secret bytes here").unwrap();
        assert_eq!(store.get(&hex).unwrap(), b"secret bytes here");
        // Ciphertext on disk, never plaintext.
        let raw = std::fs::read(dir.join(std::format!("{hex}.enc"))).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"secret"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wrong_password_fails_at_read() {
        let (dir, store) = tmp_enc_store("wrongpw", "right-password");
        let hex = store.put(b"data").unwrap();
        drop(store);
        let wrong = FileStore::open_encrypted(&dir, "wrong-password").unwrap();
        assert!(wrong.get(&hex).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let (dir, store) = tmp_enc_store("tamper", "pw-tamper");
        let hex = store.put(&vec![5u8; 1000]).unwrap();
        let path = dir.join(std::format!("{hex}.enc"));
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        std::fs::write(&path, &bytes).unwrap();
        assert!(store.get(&hex).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plaintext_open_refuses_encrypted_store() {
        let (dir, _enc) = tmp_enc_store("mixed", "pw-mixed");
        assert!(FileStore::open(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_password_refused() {
        let dir = std::env::temp_dir().join("lifeboat-enc-empty");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(FileStore::open_encrypted(&dir, "").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
