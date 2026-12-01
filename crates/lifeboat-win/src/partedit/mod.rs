//! Partition-table conversion + resize on file targets (Tier 4 chunk 17).
//!
//! MBR<->GPT conversion rewrites both GPT copies (primary + backup) and zeroes
//! stale tables, then re-parses to verify. Resize is table-level only. Device
//! paths are refused; raw disks go through a guarded path in a later chunk.

pub mod crc32;
pub mod gpt;
pub mod mbr;
pub mod ops;

pub use ops::{
    convert_device_to_gpt, convert_device_to_mbr, convert_to_gpt, convert_to_mbr,
    plan_convert_to_gpt, plan_convert_to_mbr, plan_resize_to_end, resize_device, resize_to_end,
    ConvertReport, ResizeReport,
};
