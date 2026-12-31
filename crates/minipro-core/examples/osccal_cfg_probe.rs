//! Config-space reach probe — hunting the backup OSCCAL copy.
//!
//! The PIC12F508 keeps a backup copy of the factory calibration word in
//! configuration memory (word 0x3FE, adjacent to the config word at 0x3FF).
//! Backup copies survive bulk erase — this chip was only ever bulk-erased,
//! so the factory value may still be present even though the main OSCCAL
//! word (0x1FF, user flash) is long gone.
//!
//! The fuse-read firmware command takes an items_count parameter and always
//! returns a 64-byte response with up to 56 bytes of payload — the normal
//! read keeps only 2. This probe varies items_count and dumps the FULL raw
//! response, looking for any non-erased word anywhere in config space.
//!
//! Chip state: fully erased (verified). Any non-ff-0f word in a response is
//! therefore a positive signal — either the backup copy or a read artifact
//! (distinguished by stability across repeats and plausibility of shape:
//! a baseline MOVLW reads as bytes `K 0c`).
//!
//! Usage:
//!   MINIPRO_HOME=<repo>/data cargo run --release --example osccal_cfg_probe -- [PART]

use minipro_core::{find_device, DatabasePaths, Device, MiniproHandle};
use std::sync::Arc;
use std::time::Duration;

const CMD_READ_USER: u8 = 0x06;
const CMD_READ_FUSES: u8 = 0x08;
const CMD_READ_LOCK: u8 = 0x15;

fn le32(buf: &mut [u8], v: u32) {
    buf[0] = (v & 0xff) as u8;
    buf[1] = ((v >> 8) & 0xff) as u8;
    buf[2] = ((v >> 16) & 0xff) as u8;
    buf[3] = ((v >> 24) & 0xff) as u8;
}

fn raw_fuse_read(
    handle: &MiniproHandle,
    dev: &Device,
    cmd: u8,
    items: u8,
) -> Result<Vec<u8>, String> {
    let mut pkt = [0u8; 8];
    pkt[0] = cmd;
    pkt[1] = dev.protocol_id;
    pkt[2] = items;
    le32(&mut pkt[4..8], dev.code_memory_size);
    handle
        .usb
        .msg_send(&pkt)
        .map_err(|e| format!("send: {e}"))?;
    let resp = handle.usb.msg_recv_probe(64, Duration::from_secs(3));
    // drain stragglers
    loop {
        let extra = handle.usb.msg_recv_probe(64, Duration::from_millis(200));
        if extra.is_empty() {
            break;
        }
    }
    if resp.is_empty() {
        Err("no response".into())
    } else {
        Ok(resp)
    }
}

fn dump_response(label: &str, resp: &[u8]) {
    // fuse data starts at offset 8; show word-pairs with indices
    print!("{label}: hdr={:02x?} data:", &resp[..8.min(resp.len())]);
    let mut nonblank = Vec::new();
    let data = &resp[8.min(resp.len())..];
    for i in 0..data.len() / 2 {
        let (lo, hi) = (data[i * 2], data[i * 2 + 1]);
        if !(lo == 0xff && hi == 0x0f) && !(lo == 0xff && hi == 0xff) {
            nonblank.push((i, lo, hi));
        }
    }
    if nonblank.is_empty() {
        println!(" (all erased-shaped)");
    } else {
        println!();
        for (i, lo, hi) in &nonblank {
            let w = (((*hi as u16) << 8) | *lo as u16) & 0xfff;
            println!("    word[{i}]: {lo:02x} {hi:02x}  (12-bit value {w:#05x})");
        }
    }
    // full hex for context, compact
    print!("    raw[8..]:");
    for b in data.iter().take(24) {
        print!(" {b:02x}");
    }
    println!();
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let part = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "PIC12F508".into());
    let mut handle = MiniproHandle::open()?;
    println!("programmer: {:?}", handle.info.model);
    let db = DatabasePaths::resolve(None, None, None)?;
    handle.db_paths = Some(DatabasePaths::resolve(None, None, None)?);
    let device = Arc::new(find_device(&db, &part, handle.info.model)?);
    handle.begin_transaction(device.clone())?;
    let dev = handle.device()?.clone();

    println!("=== cfg reads (CMD 0x08), varying items_count ===");
    for items in [1u8, 2, 4, 8, 16, 32] {
        match raw_fuse_read(&handle, &dev, CMD_READ_FUSES, items) {
            Ok(resp) => dump_response(&format!("cfg items={items:2}"), &resp),
            Err(e) => println!("cfg items={items:2}: {e}"),
        }
    }

    println!("\n=== user-id reads (CMD 0x06), varying items_count ===");
    for items in [1u8, 4, 8, 16, 32] {
        match raw_fuse_read(&handle, &dev, CMD_READ_USER, items) {
            Ok(resp) => dump_response(&format!("user items={items:2}"), &resp),
            Err(e) => println!("user items={items:2}: {e}"),
        }
    }

    println!("\n=== lock reads (CMD 0x15) ===");
    for items in [1u8, 4] {
        match raw_fuse_read(&handle, &dev, CMD_READ_LOCK, items) {
            Ok(resp) => dump_response(&format!("lock items={items:2}"), &resp),
            Err(e) => println!("lock items={items:2}: {e}"),
        }
    }

    // repeat the most interesting cfg read for stability
    println!("\n=== stability: cfg items=32 x3 ===");
    for i in 0..3 {
        match raw_fuse_read(&handle, &dev, CMD_READ_FUSES, 32) {
            Ok(resp) => dump_response(&format!("cfg32 #{i}"), &resp),
            Err(e) => println!("cfg32 #{i}: {e}"),
        }
    }

    let _ = handle.end_transaction();
    println!("\ndone.");
    Ok(())
}
