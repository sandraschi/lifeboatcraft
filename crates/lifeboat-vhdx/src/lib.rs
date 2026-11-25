#![forbid(unsafe_code)]
//! lifeboat-vhdx: VHDX writer for export (Tier 1 chunk 8).
//! Dynamic VHDX per MS-VHDX: identifier, twin headers (seq 1 + zeroed spare),
//! twin region tables (BAT + metadata), metadata table with the 5 required
//! items, BAT with NOT_PRESENT / FULLY_PRESENT / PARTIALLY_PRESENT + 256-byte
//! sector bitmaps, 1 MiB-aligned data slots. No log region (LogLength = 0;
//! Windows mounts log-less images; a journal lands only if mount demands it).
//!
//! Block images map chunks by LCN; stream chunks (lcn None) are laid out
//! sequentially from byte 0. The manifest trailer chunk is never exported.

pub mod crc;
pub mod writer;

pub use writer::{export_image, ExportStats, EXPORT_SIZE_CAP_DEFAULT};
