#![forbid(unsafe_code)]
//! Image retention (Tier 2 chunk 10): keep newest N descriptors in a directory,
//! delete the rest, then garbage-collect unreferenced chunk files.
//!
//! Images are self-contained (every descriptor lists all its chunks; the store
//! dedupes identical bytes by hash), so a descriptor can be deleted as soon as
//! no retention window needs it. Shared chunks survive until NO kept descriptor
//! references them. The last descriptor is never deleted (keep >= 1 enforced).

use std::path::{Path, PathBuf};

use crate::{store::FileStore, ImageFile};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ForgetReport {
    pub kept: usize,
    pub removed_descriptors: usize,
    pub removed_chunks: usize,
    pub freed_bytes: u64,
}

fn is_descriptor(name: &str) -> bool {
    name.ends_with(".image.json")
}

fn read_descriptor(path: &Path) -> Option<ImageFile> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Keep the newest `keep` descriptors in `dir`, GC the rest out of `store`.
pub fn forget_keep_last(
    dir: &Path,
    store: &FileStore,
    keep: usize,
) -> Result<ForgetReport, String> {
    if keep == 0 || keep > 10_000 {
        return Err("keep must be 1..=10000".to_string());
    }
    if !dir.is_dir() {
        return Err("descriptors dir must exist".to_string());
    }
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let read = std::fs::read_dir(dir).map_err(|e| std::format!("list dir: {e}"))?;
    for e in read {
        let e = e.map_err(|e| std::format!("list dir: {e}"))?;
        let p = e.path();
        if p.is_file()
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_descriptor)
        {
            let mtime = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            entries.push((mtime, p));
        }
    }
    entries.sort_by_key(|b| std::cmp::Reverse(b.0));
    let mut kept_hashes: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut removed_descriptors = 0usize;
    for (i, (_, path)) in entries.iter().enumerate() {
        if i < keep {
            if let Some(image) = read_descriptor(path) {
                kept_hashes.extend(image.chunks.iter().map(|c| c.hash_hex.clone()));
            }
        } else {
            if std::fs::remove_file(path).is_ok() {
                removed_descriptors += 1;
            }
        }
    }
    // GC: delete chunk files no kept descriptor references.
    let store_dir = store.dir();
    let mut removed_chunks = 0usize;
    let mut freed_bytes = 0u64;
    let read = std::fs::read_dir(store_dir).map_err(|e| std::format!("list store: {e}"))?;
    for e in read {
        let e = e.map_err(|e| std::format!("list store: {e}"))?;
        let p = e.path();
        let is_chunk = matches!(
            p.extension().and_then(|x| x.to_str()),
            Some("zst") | Some("enc")
        );
        if !is_chunk {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_lowercase();
        if kept_hashes.contains(&stem) {
            continue;
        }
        // Never delete the salt or temp files (salt has no extension match anyway).
        if let Ok(meta) = e.metadata() {
            freed_bytes += meta.len();
        }
        if std::fs::remove_file(&p).is_ok() {
            removed_chunks += 1;
        }
    }
    Ok(ForgetReport {
        kept: entries.len().min(keep),
        removed_descriptors,
        removed_chunks,
        freed_bytes,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ImageKind;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(std::format!("lifeboat-ret-{tag}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn image_of(dir: &Path, store: &FileStore, files: &[(&str, &str)]) -> ImageFile {
        let src = dir.join("src");
        let _ = std::fs::remove_dir_all(&src);
        std::fs::create_dir_all(&src).unwrap();
        for (name, content) in files {
            std::fs::write(src.join(name), content).unwrap();
        }
        crate::create_image_from_dir(&src, store, ImageKind::Full, None).unwrap()
    }

    fn write_desc(dir: &Path, name: &str, image: &ImageFile) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, serde_json::to_string_pretty(image).unwrap()).unwrap();
        // Ensure distinct mtimes for ordering (filesystem granularity).
        std::thread::sleep(std::time::Duration::from_millis(15));
        p
    }

    #[test]
    fn forget_keeps_newest_and_gc_unreferenced() {
        let base = tmp_dir("forget");
        let store = FileStore::open(&base.join("store")).unwrap();
        let a = image_of(&base, &store, &[("a.txt", "aaa"), ("b.txt", "bbb")]);
        let pa = write_desc(&base, "a.image.json", &a);
        let _ = std::fs::remove_dir_all(base.join("src"));
        let b = image_of(
            &base,
            &store,
            &[("a.txt", "aaa"), ("b.txt", "bbb"), ("c.txt", "ccc")],
        );
        let _pb = write_desc(&base, "b.image.json", &b);
        assert!(pa.exists());
        let before = store.chunk_count().unwrap();
        assert!(before >= 4);
        let rep = forget_keep_last(&base, &store, 1).unwrap();
        assert_eq!(rep.kept, 1);
        assert_eq!(rep.removed_descriptors, 1);
        assert!(!pa.exists());
        // Shared chunks (a, b, manifest of b if identical...) survive; unique-to-A chunks are gone.
        assert!(rep.removed_chunks >= 1, "{rep:?}");
        assert!(rep.freed_bytes > 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn forget_never_deletes_the_last_descriptor() {
        let base = tmp_dir("last");
        let store = FileStore::open(&base.join("store")).unwrap();
        let a = image_of(&base, &store, &[("a.txt", "aaa")]);
        write_desc(&base, "only.image.json", &a);
        assert!(forget_keep_last(&base, &store, 0).is_err());
        let rep = forget_keep_last(&base, &store, 5).unwrap();
        assert_eq!(rep.kept, 1);
        assert_eq!(rep.removed_descriptors, 0);
        assert_eq!(rep.removed_chunks, 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn forget_rejects_garbage() {
        let base = tmp_dir("garbage");
        let store = FileStore::open(&base.join("store")).unwrap();
        assert!(forget_keep_last(&base.join("nope"), &store, 3).is_err());
        assert!(forget_keep_last(&base, &store, 0).is_err());
        assert!(forget_keep_last(&base, &store, 10_001).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
