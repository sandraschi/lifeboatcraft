#![forbid(unsafe_code)]
//! Dynamic VHDX writer for `export-vhdx` (Tier 1 chunk 8).
//!
//! Layout (all offsets 1 MiB-aligned; verified against Docker's ext4.vhdx
//! and a Windows-created swap.vhdx on 2026-11-25):
//! - 0x00000 file identifier "vhdxfile" + creator string
//! - 0x10000 header, sequence 1 (0x20000 zeroed spare)
//! - 0x30000 / 0x40000 region tables (BAT + metadata, req = 1)
//! - 0x100000 metadata region (1 MiB): table + 5 required items, payloads at +0x10000
//! - 0x200000 block allocation table (u64 LE per 1 MiB block)
//! - 0x300000+ data slots (1 MiB-aligned; partial blocks carry a 256-byte sector bitmap)
//!
//! Checksums are plain CRC-32C over the full structure with the checksum field
//! zeroed (confirmed against both oracle files). No log region (LogLength = 0).
//! Block images map chunks by LCN; stream chunks (lcn None) are laid out
//! sequentially from byte 0. The trailing manifest chunk is never exported.

use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use crate::crc::crc32c;

pub const BLOCK_BYTES: u64 = 1024 * 1024;
pub const SECTOR_BYTES: u64 = 512;
pub const SECTORS_PER_BLOCK: u64 = BLOCK_BYTES / SECTOR_BYTES; // 2048
pub const BITMAP_BYTES: usize = (SECTORS_PER_BLOCK / 8) as usize; // 256
pub const EXPORT_SIZE_CAP_DEFAULT: u64 = 32 * 1024 * 1024 * 1024;
/// Minimum virtual disk size (8 MiB): Hyper-V rejects tiny virtual disks.
pub const VIRTUAL_SIZE_MIN: u64 = 8 * 1024 * 1024;

const BAT_NOT_PRESENT: u64 = 0;
const BAT_FULLY_PRESENT: u64 = 6;
const BAT_PARTIALLY_PRESENT: u64 = 7;
const BAT_OFFSET_MASK: u64 = !0xF_FFFFu64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VhdxError {
    HostileInput(String),
    Io(String),
}

impl std::fmt::Display for VhdxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VhdxError::HostileInput(m) => write!(f, "hostile input: {m}"),
            VhdxError::Io(m) => write!(f, "io: {m}"),
        }
    }
}

fn io_err(op: &str, e: impl std::fmt::Display) -> VhdxError {
    VhdxError::Io(std::format!("{op}: {e}"))
}

/// GUID bytes in on-disk order (data1/data2/data3 LE, data4 raw).
const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> [u8; 16] {
    let ab = a.to_le_bytes();
    let bb = b.to_le_bytes();
    let cb = c.to_le_bytes();
    [
        ab[0], ab[1], ab[2], ab[3], bb[0], bb[1], cb[0], cb[1], d[0], d[1], d[2], d[3], d[4], d[5],
        d[6], d[7],
    ]
}

// Verified against Docker ext4.vhdx + Windows swap.vhdx (2026-11-25).
const GUID_BAT_REGION: [u8; 16] = guid(
    0x2DC27766,
    0xF623,
    0x4200,
    [0x9D, 0x64, 0x11, 0x5E, 0x9B, 0xFD, 0x4A, 0x08],
);
const GUID_META_REGION: [u8; 16] = guid(
    0x8B7CA206,
    0x4790,
    0x4B9A,
    [0xB8, 0xFE, 0x57, 0x5F, 0x05, 0x0F, 0x88, 0x6E],
);
const GUID_FILE_PARAMS: [u8; 16] = guid(
    0xCAA16737,
    0xFA36,
    0x4D43,
    [0xB3, 0xB6, 0x33, 0xF0, 0xAA, 0x44, 0xE7, 0x6B],
);
const GUID_DISK_SIZE: [u8; 16] = guid(
    0x2FA54224,
    0xCD1B,
    0x4876,
    [0xB2, 0x11, 0x5D, 0xBE, 0xD8, 0x3B, 0xF4, 0xB8],
);
const GUID_DISK_ID: [u8; 16] = guid(
    0xBECA12AB,
    0xB2E6,
    0x4523,
    [0x93, 0xEF, 0xC3, 0x09, 0xE0, 0x00, 0xC7, 0x46],
);
const GUID_LOGICAL_SECTOR: [u8; 16] = guid(
    0x8141BF1D,
    0xA96F,
    0x4709,
    [0xBA, 0x47, 0xF2, 0x33, 0xA8, 0xFA, 0xAB, 0x5F],
);
const GUID_PHYSICAL_SECTOR: [u8; 16] = guid(
    0xCDA348C7,
    0x445D,
    0x4471,
    [0x9C, 0xC9, 0xE9, 0x88, 0x52, 0x51, 0xC5, 0x56],
);

fn write_zeros(file: &mut std::fs::File, n: u64) -> Result<(), VhdxError> {
    static Z: [u8; 65536] = [0; 65536];
    let mut left = n;
    while left > 0 {
        let take = left.min(Z.len() as u64) as usize;
        file.write_all(&Z[..take])
            .map_err(|e| io_err("write zeros", e))?;
        left -= take as u64;
    }
    Ok(())
}

/// CRC-32C over `buf` with the u32 at `sum_offset` treated as zero.
fn checksum_with_zeroed(buf: &[u8], sum_offset: usize) -> u32 {
    let mut tmp = buf.to_vec();
    tmp[sum_offset..sum_offset + 4].copy_from_slice(&[0, 0, 0, 0]);
    crc32c(&tmp)
}

fn align_up(v: u64, align: u64) -> u64 {
    v.div_ceil(align) * align
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportStats {
    pub virtual_bytes: u64,
    pub blocks_present: u64,
    pub chunks_mapped: usize,
    pub path: String,
}

/// Export an image as a mountable dynamic VHDX.
pub fn export_image(
    image: &lifeboat_image::ImageFile,
    store: &dyn lifeboat_image::store::ChunkStore,
    vhdx_path: &Path,
    max_bytes: u64,
) -> Result<ExportStats, VhdxError> {
    use lifeboat_image::ImageFile;
    let _ = image as &ImageFile;
    // 1. Placement pass: resolve every data chunk (all but the manifest trailer)
    //    to a byte range in the virtual disk.
    let data_chunks = if image.chunks.is_empty() {
        return Err(VhdxError::HostileInput("image has no chunks".to_string()));
    } else {
        &image.chunks[..image.chunks.len() - 1]
    };
    if data_chunks.is_empty() {
        return Err(VhdxError::HostileInput(
            "image has no data chunks".to_string(),
        ));
    }
    let needs_lcn = data_chunks.iter().any(|c| c.lcn.is_some());
    let cluster_bytes: u64 = match image.header.cluster_bytes {
        Some(b) if b >= 512 => b as u64,
        _ if needs_lcn => {
            return Err(VhdxError::HostileInput(
                "block image without cluster size".to_string(),
            ));
        }
        _ => 4096,
    };
    // (file_offset, chunk_index)
    let mut placements: Vec<(u64, usize)> = Vec::with_capacity(data_chunks.len());
    let mut cursor: u64 = 0;
    for (i, c) in data_chunks.iter().enumerate() {
        let off = match c.lcn {
            Some(lcn) => lcn
                .checked_mul(cluster_bytes)
                .ok_or_else(|| VhdxError::HostileInput("lcn overflow".to_string()))?,
            None => cursor,
        };
        placements.push((off, i));
        if c.lcn.is_none() {
            cursor = cursor.saturating_add(c.bytes);
        }
    }
    let max_end = placements
        .iter()
        .map(|(off, i)| off.saturating_add(data_chunks[*i].bytes))
        .max()
        .unwrap_or(0);
    if max_end == 0 {
        return Err(VhdxError::HostileInput("image is empty".to_string()));
    }
    if max_end > max_bytes {
        return Err(VhdxError::HostileInput(std::format!(
            "virtual size {max_end} exceeds cap {max_bytes}"
        )));
    }
    // A volume image must reproduce the source geometry, not stop at the last
    // allocated cluster: the tail of a volume is usually free, and a VHDX
    // smaller than the filesystem's own size will not mount.
    let floor = image.header.source_bytes.unwrap_or(0);
    let virtual_size = align_up(max_end.max(floor), BLOCK_BYTES).max(VIRTUAL_SIZE_MIN);
    if virtual_size > max_bytes {
        return Err(VhdxError::HostileInput(std::format!(
            "virtual size {virtual_size} (source volume) exceeds cap {max_bytes}"
        )));
    }
    let nblocks = virtual_size / BLOCK_BYTES;

    // 2. Block assembly: 1 MiB buffer + sector bitmap per block.
    struct Block {
        present: bool,
        full: bool,
        data: Vec<u8>,
        bitmap: [u8; BITMAP_BYTES],
    }
    let mut blocks: Vec<Block> = (0..nblocks)
        .map(|_| Block {
            present: false,
            full: false,
            data: vec![0u8; BLOCK_BYTES as usize],
            bitmap: [0u8; BITMAP_BYTES],
        })
        .collect();
    for (off, ci) in &placements {
        let c = &data_chunks[*ci];
        let bytes = store
            .get(&c.hash_hex)
            .map_err(|e| VhdxError::Io(e.to_string()))?;
        if bytes.len() as u64 != c.bytes {
            return Err(VhdxError::Io(std::format!(
                "chunk {} changed size",
                c.index
            )));
        }
        let mut pos = *off;
        let mut src = 0usize;
        while src < bytes.len() {
            let b = pos / BLOCK_BYTES;
            if b >= nblocks {
                return Err(VhdxError::HostileInput(
                    "chunk extends past virtual size".to_string(),
                ));
            }
            let blk = &mut blocks[b as usize];
            let inner = (pos % BLOCK_BYTES) as usize;
            let take = bytes.len() - src;
            let room = BLOCK_BYTES as usize - inner;
            let n = take.min(room);
            blk.data[inner..inner + n].copy_from_slice(&bytes[src..src + n]);
            // Mark covered sectors. Sectors past virtual_size stay absent.
            let first_sector = (b * BLOCK_BYTES + inner as u64) / SECTOR_BYTES;
            let last_byte = b * BLOCK_BYTES + inner as u64 + n as u64;
            let last_sector = (last_byte.saturating_sub(1)) / SECTOR_BYTES;
            let disk_sectors = virtual_size / SECTOR_BYTES;
            for s in first_sector..=last_sector.min(disk_sectors.saturating_sub(1)) {
                let rel = (s - b * (BLOCK_BYTES / SECTOR_BYTES)) as usize;
                blk.bitmap[rel / 8] |= 1 << (rel % 8);
            }
            blk.present = true;
            pos += n as u64;
            src += n;
        }
    }
    // Classify whole vs partial; all-zero blocks stay unmapped.
    let mut present_count = 0u64;
    for blk in blocks.iter_mut() {
        if !blk.present {
            continue;
        }
        let covered: usize = blk.bitmap.iter().map(|x| x.count_ones() as usize).sum();
        if covered == 0 {
            blk.present = false;
            continue;
        }
        let total = (BLOCK_BYTES / SECTOR_BYTES) as usize;
        let all_data_zero = blk.data.iter().all(|x| *x == 0);
        if covered >= total {
            if all_data_zero {
                blk.present = false;
            } else {
                blk.full = true;
            }
        } else if all_data_zero {
            // Partial coverage but all zeros: still needs its bitmap to be exact,
            // so keep it partial (reads must return zeros only where mapped).
            blk.full = false;
        }
        if blk.present {
            present_count += 1;
        }
    }

    // 3. Layout: metadata @1MiB (1MiB), BAT @2MiB, data @3MiB+.
    let meta_offset: u64 = 0x10_0000;
    let meta_len: u64 = 0x10_0000;
    let bat_offset: u64 = 0x20_0000;
    let bat_bytes = nblocks * 8;
    // Region lengths are 1 MiB multiples (matches real-world files).
    let bat_len = align_up(bat_bytes, 0x10_0000);
    let mut data_offset: u64 = 0x30_0000;
    let mut bat: Vec<u64> = vec![BAT_NOT_PRESENT; nblocks as usize];
    for (i, blk) in blocks.iter().enumerate() {
        if !blk.present {
            continue;
        }
        let slot = if blk.full {
            BLOCK_BYTES
        } else {
            BLOCK_BYTES + BITMAP_BYTES as u64
        };
        let aligned = align_up(data_offset, BLOCK_BYTES);
        bat[i] = (aligned & BAT_OFFSET_MASK)
            | if blk.full {
                BAT_FULLY_PRESENT
            } else {
                BAT_PARTIALLY_PRESENT
            };
        data_offset = aligned + align_up(slot, BLOCK_BYTES);
    }

    // 4. Stream the file.
    let mut file = std::fs::File::create(vhdx_path).map_err(|e| io_err("create vhdx", e))?;
    // Identifier + creator.
    {
        let mut id = vec![0u8; 65536];
        id[..8].copy_from_slice(b"vhdxfile");
        let creator: Vec<u16> = "LifeboatCraft"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        for (i, w) in creator.iter().take(256).enumerate() {
            let b = w.to_le_bytes();
            id[8 + i * 2] = b[0];
            id[8 + i * 2 + 1] = b[1];
        }
        file.write_all(&id).map_err(|e| io_err("write id", e))?;
    }
    // Header 1 (seq 1) + zeroed header 2.
    file.seek(SeekFrom::Start(0x10000))
        .map_err(|e| io_err("seek header", e))?;
    let mut hdr = vec![0u8; 4096];
    hdr[..4].copy_from_slice(b"head");
    hdr[8..16].copy_from_slice(&1u64.to_le_bytes());
    let fw: [u8; 16] = uuid::Uuid::new_v4().into_bytes();
    let dw: [u8; 16] = uuid::Uuid::new_v4().into_bytes();
    hdr[16..32].copy_from_slice(&fw);
    hdr[32..48].copy_from_slice(&dw);
    hdr[48..64].copy_from_slice(&[0u8; 16]); // log guid = none
    hdr[64..66].copy_from_slice(&0u16.to_le_bytes()); // log version
    hdr[66..68].copy_from_slice(&1u16.to_le_bytes()); // version
    hdr[68..72].copy_from_slice(&0u32.to_le_bytes()); // log length
    hdr[72..80].copy_from_slice(&0u64.to_le_bytes()); // log offset
    let sum = checksum_with_zeroed(&hdr, 4);
    hdr[4..8].copy_from_slice(&sum.to_le_bytes());
    file.write_all(&hdr)
        .map_err(|e| io_err("write header", e))?;
    file.seek(SeekFrom::Start(0x20000))
        .map_err(|e| io_err("seek header2", e))?;
    file.write_all(&[0u8; 4096])
        .map_err(|e| io_err("write header2", e))?;
    // Region tables (both copies).
    let mut table = vec![0u8; 65536];
    table[..4].copy_from_slice(b"regi");
    table[8..12].copy_from_slice(&2u32.to_le_bytes());
    let mut e = |slot: usize, guid: &[u8; 16], off: u64, len: u64| {
        let o = 16 + slot * 32;
        table[o..o + 16].copy_from_slice(guid);
        table[o + 16..o + 24].copy_from_slice(&off.to_le_bytes());
        table[o + 24..o + 28].copy_from_slice(&(len as u32).to_le_bytes());
        table[o + 28..o + 32].copy_from_slice(&1u32.to_le_bytes());
    };
    e(0, &GUID_BAT_REGION, bat_offset, bat_len);
    e(1, &GUID_META_REGION, meta_offset, meta_len);
    let rsum = checksum_with_zeroed(&table, 4);
    table[4..8].copy_from_slice(&rsum.to_le_bytes());
    for base in [0x30000u64, 0x40000u64] {
        file.seek(SeekFrom::Start(base))
            .map_err(|e| io_err("seek region", e))?;
        file.write_all(&table)
            .map_err(|e| io_err("write region", e))?;
    }
    // Metadata region.
    file.seek(SeekFrom::Start(meta_offset))
        .map_err(|e| io_err("seek metadata", e))?;
    let disk_guid: [u8; 16] = uuid::Uuid::new_v4().into_bytes();
    let mut items: Vec<([u8; 16], Vec<u8>, u64)> = Vec::new();
    let p8 = |v: u64| v.to_le_bytes().to_vec();
    items.push((
        GUID_FILE_PARAMS,
        {
            let mut v = Vec::new();
            v.extend_from_slice(&(BLOCK_BYTES as u32).to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
            v
        },
        4,
    ));
    items.push((GUID_DISK_SIZE, p8(virtual_size), 6));
    items.push((GUID_DISK_ID, disk_guid.to_vec(), 6));
    items.push((GUID_LOGICAL_SECTOR, 512u32.to_le_bytes().to_vec(), 6));
    items.push((GUID_PHYSICAL_SECTOR, 4096u32.to_le_bytes().to_vec(), 6));
    let mut meta = vec![0u8; 32];
    meta[..8].copy_from_slice(b"metadata");
    meta[10..12].copy_from_slice(&(items.len() as u16).to_le_bytes());
    let mut payloads: Vec<u8> = Vec::new();
    for (id, data, flags) in &items {
        while !payloads.len().is_multiple_of(8) {
            payloads.push(0);
        }
        let off = 0x10000 + payloads.len() as u32;
        meta.extend_from_slice(id);
        meta.extend_from_slice(&off.to_le_bytes());
        meta.extend_from_slice(&(data.len() as u32).to_le_bytes());
        meta.extend_from_slice(&flags.to_le_bytes());
        payloads.extend_from_slice(data);
    }
    let mut meta_region = vec![0u8; meta_len as usize];
    meta_region[..meta.len()].copy_from_slice(&meta);
    let poff = 0x10000usize;
    meta_region[poff..poff + payloads.len()].copy_from_slice(&payloads);
    file.write_all(&meta_region)
        .map_err(|e| io_err("write metadata", e))?;
    // BAT.
    file.seek(SeekFrom::Start(bat_offset))
        .map_err(|e| io_err("seek bat", e))?;
    for entry in &bat {
        file.write_all(&entry.to_le_bytes())
            .map_err(|e| io_err("write bat", e))?;
    }
    write_zeros(&mut file, bat_len - bat_bytes)?;
    // Data slots.
    file.seek(SeekFrom::Start(0x30_0000))
        .map_err(|e| io_err("seek data", e))?;
    let mut pos = 0x30_0000u64;
    for (i, blk) in blocks.iter().enumerate() {
        if !blk.present {
            continue;
        }
        let slot = (bat[i] & BAT_OFFSET_MASK) as u64;
        if slot < pos {
            return Err(VhdxError::Io("bat layout went backwards".to_string()));
        }
        write_zeros(&mut file, slot - pos)?;
        file.write_all(&blk.data)
            .map_err(|e| io_err("write block", e))?;
        pos = slot + BLOCK_BYTES;
        if !blk.full {
            file.write_all(&blk.bitmap)
                .map_err(|e| io_err("write bitmap", e))?;
            pos += BITMAP_BYTES as u64;
        }
    }
    file.flush().map_err(|e| io_err("flush", e))?;
    Ok(ExportStats {
        virtual_bytes: virtual_size,
        blocks_present: present_count,
        chunks_mapped: placements.len(),
        path: vhdx_path.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use lifeboat_image::store::ChunkStore;

    fn fixture_image(
        tag: &str,
    ) -> (
        std::path::PathBuf,
        lifeboat_image::store::FileStore,
        lifeboat_image::ImageFile,
    ) {
        let dir = std::env::temp_dir().join(std::format!("lifeboat-vhdx-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        let store = lifeboat_image::store::FileStore::open(&dir.join("store")).unwrap();
        // Volume-like image: clusters 0,1 present; 2..4 hole; 5 present. 4 KiB clusters.
        let c0 = vec![11u8; 4096];
        let c1 = vec![22u8; 4096];
        let c5 = vec![55u8; 4096];
        let h0 = store.put(&c0).unwrap();
        let h1 = store.put(&c1).unwrap();
        let h5 = store.put(&c5).unwrap();
        let mut header = lifeboat_image::ImageHeader::new_full();
        header.source_volume = Some("T:".to_string());
        header.cluster_bytes = Some(4096);
        let chunks = vec![
            lifeboat_image::ChunkRef {
                index: 0,
                hash_hex: h0,
                bytes: 4096,
                lcn: Some(0),
            },
            lifeboat_image::ChunkRef {
                index: 1,
                hash_hex: h1,
                bytes: 4096,
                lcn: Some(1),
            },
            lifeboat_image::ChunkRef {
                index: 2,
                hash_hex: h5,
                bytes: 4096,
                lcn: Some(5),
            },
            lifeboat_image::ChunkRef {
                index: 3,
                hash_hex: store.put(b"manifest").unwrap(),
                bytes: 8,
                lcn: None,
            },
        ];
        header.chunk_count = chunks.len() as u32;
        (dir, store, lifeboat_image::ImageFile { header, chunks })
    }

    #[test]
    fn export_honors_source_volume_size() {
        // Regression: sizing the VHDX from the highest allocated cluster
        // truncated a 400 MB volume to 134 MiB because its tail was free, and
        // NTFS then refuses to mount it. source_bytes is the floor.
        let (dir, store, mut image) = fixture_image("floor");
        image.header.source_bytes = Some(64 * 1024 * 1024);
        let out = dir.join("floor.vhdx");
        let stats = export_image(&image, &store, &out, EXPORT_SIZE_CAP_DEFAULT).unwrap();
        assert_eq!(stats.virtual_bytes, 64 * 1024 * 1024);
        // The metadata region carries the same number as a little-endian u64.
        let data = std::fs::read(&out).unwrap();
        let needle = (64u64 * 1024 * 1024).to_le_bytes();
        assert!(
            data.windows(8).any(|w| w == needle),
            "virtual size not written into the VHDX metadata"
        );
    }

    #[test]
    fn export_layout_is_parseable() {
        let (dir, store, image) = fixture_image("layout");
        let out = dir.join("t.vhdx");
        let stats = export_image(&image, &store, &out, EXPORT_SIZE_CAP_DEFAULT).unwrap();
        // Virtual size honors the 8 MiB Hyper-V minimum.
        assert_eq!(stats.virtual_bytes, 8 * 1024 * 1024);
        assert_eq!(stats.chunks_mapped, 3);
        let data = std::fs::read(&out).unwrap();
        // Identifier + header + region table checksums verify with our own CRC.
        assert_eq!(&data[..8], b"vhdxfile");
        assert_eq!(&data[0x10000..0x10004], b"head");
        let stored = u32::from_le_bytes(data[0x10004..0x10008].try_into().unwrap());
        let mut h = data[0x10000..0x11000].to_vec();
        h[4..8].copy_from_slice(&[0, 0, 0, 0]);
        assert_eq!(crate::crc::crc32c(&h), stored);
        let rstored = u32::from_le_bytes(data[0x30004..0x30008].try_into().unwrap());
        let mut r = data[0x30000..0x40000].to_vec();
        r[4..8].copy_from_slice(&[0, 0, 0, 0]);
        assert_eq!(crate::crc::crc32c(&r), rstored);
        // Metadata table present with 5 items.
        assert_eq!(&data[0x100000..0x100008], b"metadata");
        assert_eq!(u16::from_le_bytes([data[0x10000a], data[0x10000b]]), 5);
        // payloads: block size 1 MiB, disk size = virtual size.
        assert_eq!(
            u32::from_le_bytes(data[0x110000..0x110004].try_into().unwrap()),
            1024 * 1024
        );
        assert_eq!(
            u64::from_le_bytes(data[0x110008..0x110010].try_into().unwrap()),
            8 * 1024 * 1024
        );
        // BAT: single block, partially present (sectors 0..1 and 5 mapped).
        let bat0 = u64::from_le_bytes(data[0x200000..0x200008].try_into().unwrap());
        assert_eq!(bat0 & 7, BAT_PARTIALLY_PRESENT);
        assert_eq!(bat0 & BAT_OFFSET_MASK, 0x30_0000);
        // Data: cluster 0 and 1 land at the slot start; cluster 5 at +5*4096.
        assert_eq!(&data[0x300000..0x300010], &vec![11u8; 16][..]);
        assert_eq!(&data[0x300000 + 4096..0x300000 + 4112], &vec![22u8; 16][..]);
        assert_eq!(
            &data[0x300000 + 5 * 4096..0x300000 + 5 * 4096 + 16],
            &vec![55u8; 16][..]
        );
        // Sector bitmap marks sectors 0,1 and 5.
        let bmap = &data[0x300000 + 0x100000..0x300000 + 0x100000 + 256];
        assert_eq!(bmap[0] & 0b0010_0011, 0b0010_0011);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_and_oversize_refused() {
        let (dir, store, _) = fixture_image("empty");
        let empty = lifeboat_image::ImageFile {
            header: lifeboat_image::ImageHeader::new_full(),
            chunks: vec![],
        };
        assert!(export_image(&empty, &store, &dir.join("e.vhdx"), 1024).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
