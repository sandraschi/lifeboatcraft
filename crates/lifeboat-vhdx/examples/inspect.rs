//! Oracle probe: parse a real VHDX and check checksum semantics.
//! Run: cargo run -p lifeboat-vhdx --example inspect -- <path>
//! Used once to lock the writer's constants against Docker/Windows images.

use lifeboat_vhdx::crc::crc32c;

fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn u64le(b: &[u8]) -> u64 {
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}
fn guid_str(b: &[u8]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn check_block(tag: &str, bytes: &[u8], scope: usize) {
    let stored = u32le(&bytes[4..8]);
    let mut zeroed = bytes[..scope].to_vec();
    zeroed[4..8].copy_from_slice(&[0, 0, 0, 0]);
    let plain = crc32c(&zeroed);
    println!(
        "{tag}: stored={stored:08x} plain={plain:08x} match={} complement_match={}",
        plain == stored,
        !plain == stored
    );
}

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            eprintln!("usage: inspect <file.vhdx>");
            std::process::exit(2);
        }
    };
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("read vhdx: {e}");
            std::process::exit(1);
        }
    };
    println!("size={} magic={:?}", data.len(), &data[..8]);
    check_block("header1@0x10000", &data[0x10000..0x11000], 4096);
    check_block("header2@0x20000", &data[0x20000..0x21000], 4096);
    check_block("region1@0x30000", &data[0x30000..0x40000], 65536);
    let entries = u32le(&data[0x30000 + 8..0x30000 + 12]);
    println!("region entries={entries}");
    let mut bat_off = 0usize;
    let mut meta_off = 0usize;
    for i in 0..entries.min(8) as usize {
        let off = 0x30000 + 16 + i * 32;
        let g = guid_str(&data[off..off + 16]);
        let ro = u64le(&data[off + 16..off + 24]) as usize;
        let rl = u32le(&data[off + 24..off + 28]) as usize;
        let req = u32le(&data[off + 28..off + 32]);
        println!("  region[{i}] guid={g} off={ro:#x} len={rl:#x} req={req}");
        if g.starts_with("2dc27766") {
            bat_off = ro;
        }
        if g.starts_with("8b7ca206") {
            meta_off = ro;
        }
    }
    if meta_off != 0 && &data[meta_off..meta_off + 8] == b"metadata" {
        let n = u16::from_le_bytes([data[meta_off + 10], data[meta_off + 11]]);
        println!("metadata at {meta_off:#x}, entries={n}");
        for i in 0..n.min(8) as usize {
            let off = meta_off + 32 + i * 32;
            println!(
                "  meta[{i}] id={} off={:#x} len={} flags={:#x}",
                guid_str(&data[off..off + 16]),
                u32le(&data[off + 16..off + 20]),
                u32le(&data[off + 20..off + 24]),
                u64le(&data[off + 24..off + 32]),
            );
        }
        let po = meta_off + 0x10000;
        println!("  payload blocksize={:#x}", u32le(&data[po..po + 4]));
        println!("  payload disksize={:#x}", u64le(&data[po + 8..po + 16]));
        println!(
            "  payload logical_sector={}",
            u32le(&data[po + 32..po + 36])
        );
        println!(
            "  payload physical_sector={}",
            u32le(&data[po + 36..po + 40])
        );
    } else {
        println!("no metadata table at region offset");
    }
    if bat_off != 0 {
        println!("BAT samples:");
        for i in 0..4usize {
            let o = bat_off + i * 8;
            println!("  bat[{i}] = {:#018x}", u64le(&data[o..o + 8]));
        }
    }
    let seq1 = u64le(&data[0x10000 + 8..0x10000 + 16]);
    let seq2 = u64le(&data[0x20000 + 8..0x20000 + 16]);
    println!("seq1={seq1} seq2={seq2}");
    println!(
        "log: guid={} ver={} len={:#x} off={:#x}",
        guid_str(&data[0x10000 + 48..0x10000 + 64]),
        u16::from_le_bytes([data[0x10000 + 64], data[0x10000 + 65]]),
        u32le(&data[0x10000 + 68..0x10000 + 72]),
        u64le(&data[0x10000 + 72..0x10000 + 80]),
    );
}
