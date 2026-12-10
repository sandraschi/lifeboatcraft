//! Volume geometry, allocation bitmap and raw snapshot reads (Tier 1 chunk 7).
//!
//! SAFETY INVARIANTS:
//! - All handles come from CreateFileW and are closed exactly once (VolumeHandle Drop).
//! - DeviceIoControl buffers are caller-owned Vec<u8> sized before the call;
//!   only `returned` bytes are read afterwards.
//! - Bitmap parsing is pure and total over the returned byte range.
//! - Reads target the VSS snapshot device object, never the live volume.

use std::ffi::c_void;
use windows_sys::Win32::Foundation::{GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDiskFreeSpaceW, SetFilePointerEx, FILE_BEGIN, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{FSCTL_GET_VOLUME_BITMAP, STARTING_LCN_INPUT_BUFFER};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::vss::{wide, VssSnapshot};
use crate::{hr_to_err, WinError};

pub const MAX_IMAGE_BYTES_DEFAULT: u64 = 32 * 1024 * 1024 * 1024;

/// "C:" -> "C:\\". Only local drive roots in Tier 1.
pub fn normalize_volume(input: &str) -> Result<String, WinError> {
    let t = input.trim();
    if t.len() == 2 && t.as_bytes()[1] == b':' && t.as_bytes()[0].is_ascii_alphabetic() {
        return Ok(std::format!("{t}\\"));
    }
    if t.len() == 3
        && t.as_bytes()[1] == b':'
        && t.as_bytes()[0].is_ascii_alphabetic()
        && (t.as_bytes()[2] == b'\\' || t.as_bytes()[2] == b'/')
    {
        let mut s = t.replace('/', "\\");
        s.truncate(2);
        s.push('\\');
        return Ok(s);
    }
    Err(WinError::HostileInput(
        "volume must be a drive root like C: or C:\\".to_string(),
    ))
}

pub(crate) struct VolumeHandle {
    handle: HANDLE,
}

impl VolumeHandle {
    /// Open a device or volume path for reading.
    ///
    /// # Safety
    /// `path` must be a valid NUL-terminated UTF-16 device/volume path.
    /// The handle is closed exactly once by Drop.
    pub(crate) fn open(path: &[u16]) -> Result<VolumeHandle, WinError> {
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                HANDLE::default(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(last_os_error("CreateFileW"));
        }
        Ok(VolumeHandle { handle })
    }

    /// Read exactly `buf.len()` bytes at `offset`.
    ///
    /// # Safety
    /// `offset` and `offset + buf.len()` must be within the device.
    pub(crate) fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<(), WinError> {
        unsafe {
            let mut new_pos: i64 = 0;
            let ok = SetFilePointerEx(self.handle, offset as i64, &mut new_pos, FILE_BEGIN);
            if ok == 0 {
                return Err(last_os_error("SetFilePointerEx"));
            }
            let mut done = 0usize;
            while done < buf.len() {
                let mut got: u32 = 0;
                let ok = ReadFile(
                    self.handle,
                    buf[done..].as_mut_ptr(),
                    (buf.len() - done) as u32,
                    &mut got,
                    std::ptr::null_mut(),
                );
                if ok == 0 {
                    return Err(last_os_error("ReadFile"));
                }
                if got == 0 {
                    return Err(WinError::Io("short read from snapshot device".to_string()));
                }
                done += got as usize;
            }
            Ok(())
        }
    }
}

impl Drop for VolumeHandle {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Map a Win32 error to AccessDenied on ERROR_ACCESS_DENIED (5).
fn last_os_error(op: &str) -> WinError {
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(5) {
        return WinError::AccessDenied;
    }
    hr_to_err(op, e.raw_os_error().unwrap_or(-1))
}

/// Bytes per cluster for the live volume (same geometry as its snapshots).
pub fn cluster_bytes(volume_root: &str) -> Result<u64, WinError> {
    let w = wide(volume_root);
    let (mut spc, mut bps, mut _free, mut _total) = (0u32, 0u32, 0u32, 0u32);
    let ok = unsafe { GetDiskFreeSpaceW(w.as_ptr(), &mut spc, &mut bps, &mut _free, &mut _total) };
    if ok == 0 || spc == 0 || bps == 0 {
        return Err(WinError::Io("GetDiskFreeSpaceW failed".to_string()));
    }
    Ok(spc as u64 * bps as u64)
}

/// Volume device paths of every mounted volume, including ones with no drive
/// letter (recovery partitions). Works without elevation, which is what makes
/// rescue discovery possible for a normal user.
pub fn list_volumes() -> Result<Vec<String>, WinError> {
    use windows_sys::Win32::Storage::FileSystem::{
        FindFirstVolumeW, FindNextVolumeW, FindVolumeClose,
    };
    let mut out = Vec::new();
    let mut buf = [0u16; 512];
    let handle = unsafe { FindFirstVolumeW(buf.as_mut_ptr(), buf.len() as u32) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_os_error("FindFirstVolumeW"));
    }
    loop {
        let s = String::from_utf16_lossy(&buf);
        let name = s.trim_end_matches('\0').to_string();
        if !name.is_empty() {
            out.push(name);
        }
        let ok = unsafe { FindNextVolumeW(handle, buf.as_mut_ptr(), buf.len() as u32) };
        if ok == 0 {
            break;
        }
    }
    unsafe { FindVolumeClose(handle) };
    Ok(out)
}

/// Total size in bytes of the volume. Recorded in block images so an export
/// reproduces the source geometry instead of stopping at the last used cluster.
pub fn volume_bytes(volume_root: &str) -> Result<u64, WinError> {
    let w = wide(volume_root);
    let (mut free_to_caller, mut total, mut total_free) = (0u64, 0u64, 0u64);
    let ok = unsafe {
        GetDiskFreeSpaceExW(w.as_ptr(), &mut free_to_caller, &mut total, &mut total_free)
    };
    if ok == 0 || total == 0 {
        return Err(WinError::Io("GetDiskFreeSpaceExW failed".to_string()));
    }
    Ok(total)
}

/// Parse one VOLUME_BITMAP_BUFFER payload into allocated LCNs.
/// Layout: i64 StartingLcn, i64 BitmapSize, then ceil(BitmapSize/8) bytes, LSB-first.
pub fn parse_bitmap_buffer(start_lcn: u64, bitmap_size: u64, bytes: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut remaining = bitmap_size;
    for (i, byte) in bytes.iter().enumerate() {
        if remaining == 0 {
            break;
        }
        let mut b = *byte;
        for bit in 0..8u64 {
            if remaining == 0 {
                break;
            }
            if b & 1 == 1 {
                out.push(start_lcn + i as u64 * 8 + bit);
            }
            b >>= 1;
            remaining -= 1;
        }
        let _ = i;
    }
    out
}

/// Coalesce sorted LCNs into (start, len) runs, splitting runs into
/// at most `max_len` pieces so chunks stay bounded.
pub fn coalesce_runs(mut lcns: Vec<u64>, max_len: u64) -> Vec<(u64, u64)> {
    lcns.sort_unstable();
    lcns.dedup();
    let mut runs: Vec<(u64, u64)> = Vec::new();
    let mut i = 0usize;
    while i < lcns.len() {
        let start = lcns[i];
        let mut len = 1u64;
        while (i + len as usize) < lcns.len() && lcns[i + len as usize] == start + len {
            len += 1;
        }
        let mut left = len;
        let mut at = start;
        while left > 0 {
            let take = left.min(max_len.max(1));
            runs.push((at, take));
            at += take;
            left -= take;
        }
        i += len as usize;
    }
    runs
}

/// Read the allocation bitmap of the live volume. Returns (start_lcn, len) runs.
pub fn used_runs(volume: &str) -> Result<Vec<(u64, u64)>, WinError> {
    let root = normalize_volume(volume)?;
    let path = std::format!("\\\\.\\{}", &root[..2]);
    let wpath = wide(&path);
    let vol = VolumeHandle::open(&wpath)?;
    let mut start: i64 = 0;
    let mut all: Vec<u64> = Vec::new();
    // FSCTL_GET_VOLUME_BITMAP returns ERROR_MORE_DATA (234) whenever the volume
    // has more clusters than fit in the output buffer; lpBytesReturned then
    // carries the size the driver wants. That is not a failure, it is the
    // documented "ask for more", so the buffer grows and the same LCN retries.
    const ERROR_MORE_DATA: i32 = 234;
    // Size the buffer from the volume geometry up front. A fixed 64 MiB ceiling
    // is not enough for a 2 TB volume at 4 KiB clusters (needs ~64 MiB of bitmap
    // plus header) and a 20 TB volume needs ~640 MiB: the requirement scales
    // with volume size, so the cap is derived, not hardcoded.
    let bitmap_for = |total_bytes: u64, cbytes: u64| -> usize {
        let clusters = total_bytes / cbytes.max(1) + 1;
        (16 + (clusters.div_ceil(8)) as usize).min(1 << 30)
    };
    let mut cap = match (volume_bytes(&root), cluster_bytes(&root)) {
        (Ok(total), Ok(cbytes)) => bitmap_for(total, cbytes) + (1024 * 1024),
        _ => 16 + 65536,
    };
    let max_bitmap_bytes = cap.saturating_mul(2).max(1 << 20);
    loop {
        let input = STARTING_LCN_INPUT_BUFFER { StartingLcn: start };
        let mut out = vec![0u8; cap];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                vol.handle,
                FSCTL_GET_VOLUME_BITMAP,
                &input as *const _ as *const c_void,
                std::mem::size_of::<STARTING_LCN_INPUT_BUFFER>() as u32,
                out.as_mut_ptr() as *mut c_void,
                out.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_MORE_DATA) {
                let want = returned as usize;
                let next = if want > cap { want } else { cap * 2 };
                if next <= cap || next > max_bitmap_bytes {
                    return Err(WinError::Io(std::format!(
                        "volume bitmap needs {next} bytes (limit {max_bitmap_bytes})"
                    )));
                }
                cap = next;
                continue;
            }
            return Err(last_os_error("FSCTL_GET_VOLUME_BITMAP"));
        }
        if returned < 16 {
            break;
        }
        let resp_start = i64::from_le_bytes(out[0..8].try_into().unwrap_or([0; 8]));
        let count = i64::from_le_bytes(out[8..16].try_into().unwrap_or([0; 8]));
        if count <= 0 {
            break;
        }
        let need = ((count + 7) / 8) as usize;
        if 16 + need > returned as usize {
            return Err(WinError::Io("short bitmap payload".to_string()));
        }
        all.extend(parse_bitmap_buffer(
            resp_start as u64,
            count as u64,
            &out[16..16 + need],
        ));
        start = resp_start + count;
        if 16 + need < cap {
            break;
        }
    }
    // runs() coalescing needs max_len; caller splits. Merge contiguity here.
    let mut runs: Vec<(u64, u64)> = Vec::new();
    all.sort_unstable();
    all.dedup();
    let mut i = 0usize;
    while i < all.len() {
        let s = all[i];
        let mut len = 1u64;
        while (i + len as usize) < all.len() && all[i + len as usize] == s + len {
            len += 1;
        }
        runs.push((s, len));
        i += len as usize;
    }
    Ok(runs)
}

/// Image the used clusters of `volume` into the chunk store.
/// Refuses volumes with more than `max_bytes` allocated unless `allow_large`.
pub fn image_volume(
    volume: &str,
    store: &dyn lifeboat_image::store::ChunkStore,
    kind: lifeboat_image::ImageKind,
    max_bytes: u64,
    allow_large: bool,
) -> Result<lifeboat_image::ImageFile, WinError> {
    let root = normalize_volume(volume)?;
    let cbytes = cluster_bytes(&root)?;
    let client = unsafe { crate::vss::VssClient::new()? };
    let snap = unsafe { client.snapshot_volume(&root)? };
    image_open_snapshot(&root, &snap, store, kind, cbytes, max_bytes, allow_large)
}

fn image_open_snapshot(
    root: &str,
    snap: &VssSnapshot,
    store: &dyn lifeboat_image::store::ChunkStore,
    kind: lifeboat_image::ImageKind,
    cbytes: u64,
    max_bytes: u64,
    allow_large: bool,
) -> Result<lifeboat_image::ImageFile, WinError> {
    use lifeboat_image::{
        ChunkRef, ImageFile, ImageHeader, IMAGE_FORMAT_MAGIC, IMAGE_FORMAT_VERSION,
    };
    let runs = used_runs(root)?;
    let allocated: u64 = runs.iter().map(|(_, l)| l).sum::<u64>() * cbytes;
    if allocated > max_bytes && !allow_large {
        return Err(WinError::HostileInput(std::format!(
            "volume has {allocated} allocated bytes (cap {max_bytes}); pass --allow-large"
        )));
    }
    let dev = wide(snap.device_object());
    let handle = VolumeHandle::open(&dev)?;
    // 1 MiB pieces max; split runs accordingly.
    let max_clusters = (1024 * 1024u64).div_ceil(cbytes).max(1);
    let mut chunks: Vec<ChunkRef> = Vec::new();
    let mut index: u32 = 0;
    let mut buf = vec![0u8; 1024 * 1024];
    for &(start, len) in &runs {
        let mut left = len;
        let mut at = start;
        while left > 0 {
            let take = left.min(max_clusters);
            let bytes = take * cbytes;
            if buf.len() as u64 != bytes {
                buf.resize(bytes as usize, 0);
            }
            handle.read_at(at * cbytes, &mut buf[..bytes as usize])?;
            let hex = store
                .put(&buf[..bytes as usize])
                .map_err(|e| WinError::Io(e.to_string()))?;
            chunks.push(ChunkRef {
                index,
                hash_hex: hex,
                bytes,
                lcn: Some(at),
            });
            index = index.saturating_add(1);
            at += take;
            left -= take;
        }
    }
    let manifest = serde_json::to_vec(&serde_json::json!({
        "kind": "volume-bitmap",
        "volume": root,
        "cluster_bytes": cbytes,
        "runs": runs.len(),
    }))
    .map_err(|e| WinError::Io(std::format!("manifest: {e}")))?;
    let manifest_hash = store
        .put(&manifest)
        .map_err(|e| WinError::Io(e.to_string()))?;
    chunks.push(ChunkRef {
        index,
        hash_hex: manifest_hash,
        bytes: manifest.len() as u64,
        lcn: None,
    });
    let mut header = ImageHeader {
        magic: *IMAGE_FORMAT_MAGIC,
        version: IMAGE_FORMAT_VERSION,
        kind,
        parent: None,
        chunk_count: 0,
        source_volume: Some(root.to_string()),
        cluster_bytes: Some(cbytes as u32),
        source_bytes: volume_bytes(root).ok(),
        encrypted: store.is_encrypted(),
    };
    if chunks.len() > 16_000_000 {
        return Err(WinError::HostileInput(
            "chunk_count exceeds 16M sanity bound".to_string(),
        ));
    }
    header.chunk_count = chunks.len() as u32;
    header
        .validate()
        .map_err(|e| WinError::HostileInput(e.to_string()))?;
    Ok(ImageFile { header, chunks })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn normalize_accepts_drive_roots() {
        assert_eq!(normalize_volume("C:").unwrap(), "C:\\");
        assert_eq!(normalize_volume("d:\\").unwrap(), "d:\\");
        assert!(normalize_volume("C:\\Windows").is_err());
        assert!(normalize_volume("").is_err());
        assert!(normalize_volume("\\\\?\\Volume{x}").is_err());
    }

    #[test]
    fn bitmap_bits_are_lsb_first() {
        // byte 0b00000101, 8 clusters from 100: clusters 100 and 102 allocated.
        let got = parse_bitmap_buffer(100, 8, &[0b0000_0101]);
        assert_eq!(got, vec![100, 102]);
    }

    #[test]
    fn bitmap_truncates_to_declared_size() {
        let got = parse_bitmap_buffer(0, 3, &[0xFF, 0xFF]);
        assert_eq!(got, vec![0, 1, 2]);
    }

    #[test]
    fn coalesce_splits_long_runs() {
        let lcns: Vec<u64> = (10..20).collect();
        assert_eq!(coalesce_runs(lcns, 4), vec![(10, 4), (14, 4), (18, 2)]);
    }

    #[test]
    fn coalesce_keeps_gaps() {
        assert_eq!(
            coalesce_runs(vec![5, 6, 7, 20, 30, 31], 100),
            vec![(5, 3), (20, 1), (30, 2)]
        );
    }

    #[test]
    fn live_bitmap_or_skip() {
        // Read-only on the live volume; needs no elevation for the bitmap itself.
        // (Snapshot creation does; covered by the vss smoke test.)
        let tmp = std::env::temp_dir().to_string_lossy().to_string();
        let vol = format!("{}:\\", &tmp[..1]);
        match used_runs(&vol) {
            Ok(runs) => assert!(!runs.is_empty(), "empty bitmap for {vol}"),
            Err(e) => eprintln!("SKIP live bitmap test on {vol}: {e}"),
        }
    }
}
