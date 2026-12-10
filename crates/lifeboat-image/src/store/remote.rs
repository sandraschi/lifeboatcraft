//! OpenDAL-backed chunk store (Tier 5 chunk 21): same content-addressed,
//! BLAKE3-verified, optionally AES-GCM-sealed chunks as [`super::FileStore`],
//! but the bytes travel over an OpenDAL service (fs, S3, WebDAV, ...) instead
//! of the local disk.
//!
//! URL form: `opendal:<service>` plus an options map (`root`, `bucket`,
//! `endpoint`, `region`, credentials, ...). Credentials travel via env vars
//! or the options map, never in files. Transports only ever see sealed bytes:
//! plaintext never leaves the machine unencrypted when a password is set.

use std::collections::BTreeMap;

use super::{blake3_hex, object_name, ChunkStore, Sealer, StoreError, SALT_LEN};

/// Tokio runtime for OpenDAL's blocking operator, which requires a runtime
/// handle at construction (same pattern as rustic_backend's global runtime).
/// A build failure here means no threads at all: unrecoverable by design.
#[allow(clippy::unwrap_used, clippy::expect_used)]
fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime for opendal")
    })
}

/// Open a blocking OpenDAL operator for `opendal:<service>` with `options`.
/// Unknown services fail here with the operator's own error, never later.
pub fn open_operator(
    url: &str,
    options: &BTreeMap<String, String>,
) -> Result<opendal::blocking::Operator, StoreError> {
    let scheme = url
        .strip_prefix("opendal:")
        .ok_or_else(|| {
            StoreError::HostileInput(
                "remote store URL must look like opendal:<service>".to_string(),
            )
        })?
        .split(['/', '?'])
        .next()
        .unwrap_or("");
    if scheme.trim().is_empty() {
        return Err(StoreError::HostileInput(
            "remote store URL must look like opendal:<service>".to_string(),
        ));
    }
    let map: Vec<(String, String)> = options
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let op = opendal::Operator::via_iter(scheme, map)
        .map_err(|e| StoreError::Io(std::format!("opendal backend {scheme}: {e}")))?;
    opendal::blocking::Operator::new(op)
        .map_err(|e| StoreError::Io(std::format!("opendal blocking: {e}")))
}

fn is_not_found(e: &opendal::Error) -> bool {
    e.kind() == opendal::ErrorKind::NotFound
}

pub struct RemoteStore {
    op: opendal::blocking::Operator,
    sealer: Sealer,
}

impl RemoteStore {
    /// Open (or initialize) a remote store. Reads `salt` (creating it when
    /// absent); with a password the key is derived the same way as
    /// [`super::FileStore`], so local and remote stores are interchangeable
    /// for identical passwords.
    pub fn open(
        url: &str,
        options: &BTreeMap<String, String>,
        password: Option<&str>,
    ) -> Result<RemoteStore, StoreError> {
        let _guard = runtime().enter();
        if url.len() > 1024 {
            return Err(StoreError::HostileInput(
                "remote store URL must be 1..=1024 chars".to_string(),
            ));
        }
        // An explicitly empty password means plaintext, matching open_any's
        // local behavior. A missing password against an encrypted store
        // still fails below.
        let password = password.filter(|p| !p.is_empty());
        let op = open_operator(url, options)?;
        let existing: Option<Vec<u8>> = match op.read("salt") {
            Ok(buf) => Some(buf.to_vec()),
            Err(e) if is_not_found(&e) => None,
            Err(e) => {
                return Err(StoreError::Io(std::format!("read remote salt: {e}")));
            }
        };
        let had_existing = existing.is_some();
        let salt: Vec<u8> = match existing {
            Some(raw) => {
                if raw.len() != SALT_LEN {
                    return Err(StoreError::Corrupt("bad salt length".to_string()));
                }
                raw
            }
            None => {
                let salt: Vec<u8> = rand::random::<[u8; SALT_LEN]>().to_vec();
                op.write("salt", salt.clone())
                    .map_err(|e| StoreError::Io(std::format!("write remote salt: {e}")))?;
                salt
            }
        };
        // Mirrors FileStore::open refusing an encrypted store: a salt written
        // by an earlier encrypted open means this store is encrypted.
        // (A salt written just now by this call is plaintext by construction.)
        let sealer = match (password, had_existing) {
            (Some(pw), _) => Sealer::encrypted(pw, &salt)?,
            (None, false) => Sealer::plain(),
            (None, true) => {
                return Err(StoreError::Io(
                    "store is encrypted: supply a password".to_string(),
                ));
            }
        };
        Ok(RemoteStore { op, sealer })
    }
}

impl ChunkStore for RemoteStore {
    fn put(&self, data: &[u8]) -> Result<String, StoreError> {
        let _guard = runtime().enter();
        let hex = blake3_hex(data);
        let name = object_name(&hex, self.is_encrypted())?;
        if self
            .op
            .exists(&name)
            .map_err(|e| StoreError::Io(std::format!("remote stat: {e}")))?
        {
            return Ok(hex);
        }
        let sealed = self.sealer.seal(data)?;
        self.op
            .write(&name, sealed)
            .map_err(|e| StoreError::Io(std::format!("remote write: {e}")))?;
        Ok(hex)
    }

    fn get(&self, hex: &str) -> Result<Vec<u8>, StoreError> {
        let _guard = runtime().enter();
        let name = object_name(hex, self.is_encrypted())?;
        let raw = self.op.read(&name).map_err(|e| {
            if is_not_found(&e) {
                StoreError::Io(std::format!("remote chunk {hex} not found"))
            } else {
                StoreError::Io(std::format!("remote read: {e}"))
            }
        })?;
        self.sealer.verify(hex, &raw.to_vec())
    }

    fn is_encrypted(&self) -> bool {
        self.sealer.is_encrypted()
    }

    fn gc(&self, keep: &std::collections::HashSet<String>) -> Result<(usize, u64), StoreError> {
        let _guard = runtime().enter();
        // Never delete the salt object (it has no chunk extension anyway).
        let mut removed = 0usize;
        let mut freed = 0u64;
        let entries = self
            .op
            .list("")
            .map_err(|e| StoreError::Io(std::format!("remote list: {e}")))?;
        for e in entries {
            let name = e.name().to_ascii_lowercase();
            if name.len() != 68
                || !(name.ends_with(".zst") || name.ends_with(".enc"))
                || !name[..64].bytes().all(|b| b.is_ascii_hexdigit())
                || keep.contains(&name[..64])
            {
                continue;
            }
            freed += e.metadata().content_length();
            self.op
                .delete(e.path())
                .map_err(|e| StoreError::Io(std::format!("remote delete: {e}")))?;
            removed += 1;
        }
        Ok((removed, freed))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn mem_opts() -> BTreeMap<String, String> {
        BTreeMap::new()
    }

    #[test]
    fn memory_round_trip() {
        let store = RemoteStore::open("opendal:memory", &mem_opts(), None).unwrap();
        assert!(!store.is_encrypted());
        let data = vec![7u8; 100_000];
        let hex = store.put(&data).unwrap();
        assert_eq!(hex.len(), 64);
        // Idempotent like FileStore.
        assert_eq!(store.put(&data).unwrap(), hex);
        assert_eq!(store.get(&hex).unwrap(), data);
    }

    #[test]
    fn memory_encrypted_round_trip() {
        let store =
            RemoteStore::open("opendal:memory", &mem_opts(), Some("right-password")).unwrap();
        assert!(store.is_encrypted());
        let hex = store.put(b"secret bytes").unwrap();
        assert_eq!(store.get(&hex).unwrap(), b"secret bytes");
    }

    #[test]
    fn memory_missing_chunk_is_an_error_not_data() {
        let store = RemoteStore::open("opendal:memory", &mem_opts(), None).unwrap();
        assert!(store.get(&"ab".repeat(32)).is_err());
    }

    fn fs_opts(tag: &str) -> (std::path::PathBuf, BTreeMap<String, String>) {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-remote-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut opts = BTreeMap::new();
        opts.insert("root".to_string(), dir.to_string_lossy().into_owned());
        (dir, opts)
    }

    #[test]
    fn plaintext_open_refuses_encrypted_remote() {
        // Same contract as FileStore::open on an encrypted dir.
        let (dir, opts) = fs_opts("refuse");
        let enc = RemoteStore::open("opendal:fs", &opts, Some("pw-1")).unwrap();
        let hex = enc.put(b"data").unwrap();
        drop(enc);
        assert!(RemoteStore::open("opendal:fs", &opts, None).is_err());
        let ok = RemoteStore::open("opendal:fs", &opts, Some("pw-1")).unwrap();
        assert_eq!(ok.get(&hex).unwrap(), b"data");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wrong_password_fails_at_read() {
        let (dir, opts) = fs_opts("wrongpw");
        let store = RemoteStore::open("opendal:fs", &opts, Some("right")).unwrap();
        let hex = store.put(b"data").unwrap();
        drop(store);
        let wrong = RemoteStore::open("opendal:fs", &opts, Some("wrong")).unwrap();
        assert!(wrong.get(&hex).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_password_means_plaintext() {
        // Matches open_any's local behavior: only a non-empty password
        // enables encryption.
        let store = RemoteStore::open("opendal:memory", &mem_opts(), Some("")).unwrap();
        assert!(!store.is_encrypted());
    }

    #[test]
    fn fs_service_round_trip() {
        let dir = std::env::temp_dir().join("lifeboat-remote-fs");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut opts = BTreeMap::new();
        opts.insert("root".to_string(), dir.to_string_lossy().into_owned());
        let store = RemoteStore::open("opendal:fs", &opts, None).unwrap();
        let data = b"filesystem backend bytes".to_vec();
        let hex = store.put(&data).unwrap();
        assert_eq!(store.get(&hex).unwrap(), data);
        // Layout matches FileStore naming so stores stay interoperable.
        assert!(dir.join(std::format!("{hex}.zst")).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remote_gc_keeps_referenced_chunks() {
        let (dir, opts) = fs_opts("gc");
        let store = RemoteStore::open("opendal:fs", &opts, None).unwrap();
        let keep_hex = store.put(b"keep me").unwrap();
        let drop_hex = store.put(b"drop me").unwrap();
        let mut keep = std::collections::HashSet::new();
        keep.insert(keep_hex.clone());
        let (removed, freed) = store.gc(&keep).unwrap();
        assert_eq!(removed, 1);
        assert!(freed > 0);
        assert!(store.get(&keep_hex).is_ok());
        assert!(store.get(&drop_hex).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_scheme_fails_at_open() {
        assert!(RemoteStore::open("opendal:no-such-service-xyz", &mem_opts(), None).is_err());
        assert!(RemoteStore::open("not-a-url", &mem_opts(), None).is_err());
        assert!(RemoteStore::open("opendal:", &mem_opts(), None).is_err());
    }

    #[test]
    fn hostile_hash_rejected() {
        let store = RemoteStore::open("opendal:memory", &mem_opts(), None).unwrap();
        assert!(store.get("../evil").is_err());
        assert!(store
            .put(&vec![0u8; (super::super::MAX_CHUNK_BYTES + 1) as usize])
            .is_err());
    }
}
