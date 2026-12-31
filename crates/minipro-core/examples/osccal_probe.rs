//! OSCCAL reachability probe — memory-transfer-path experiments.
//!
//! VERDICT (2026-12, see docs/KNOWN-BUGS.md): the memory-transfer path
//! cannot reach the OSCCAL word — reads are non-deterministic noise,
//! writes splatter in alias patterns. Kept as the re-validation tool
//! for the same questions on other programmer models.
//!
//! Round 3 showed isolated 2-byte block writes splatter/alias — but the
//! product never writes that way; it writes full sequential tiled images.
//! This round uses the verbatim production write path (write_chip_bytes)
//! on an inflated device clone — exactly what a real OSCCAL implementation
//! would do.
//!
//!   Phase W: erase (normal transaction); re-begin inflated; production
//!     write of a crafted 1024-byte image (word 0 = aa 0b marker, word 511
//!     = 66 0c calibration-shaped, rest blank); production sweep read-back.
//!     PASS: word 511 == 66 0c, word 0 intact, no splatter anywhere else.
//!   Phase X: control — normal (non-inflated) production write of a
//!     1022-byte image, then inflated sweep: does a normal write ever
//!     disturb word 511? (Expected: no — the map exclusion's purpose.)
//!   Ends with the chip erased blank.
//!
//! Usage:
//!   MINIPRO_HOME=<repo>/data cargo run --release --example osccal_probe -- [PART]

use minipro_core::operations::SizeMismatch;
use minipro_core::protocol::DataSet;
use minipro_core::{find_device, operations, DatabasePaths, Device, MiniproHandle};
use std::sync::Arc;

fn open_handle(part: &str) -> Result<(MiniproHandle, Arc<Device>), Box<dyn std::error::Error>> {
    let mut handle = MiniproHandle::open()?;
    let db = DatabasePaths::resolve(None, None, None)?;
    handle.db_paths = Some(DatabasePaths::resolve(None, None, None)?);
    let device = Arc::new(find_device(&db, part, handle.info.model)?);
    Ok((handle, device))
}

fn read_full(handle: &MiniproHandle, dev: &Device, size: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(size);
    let read_size = if dev.read_buffer_size > 0 {
        dev.read_buffer_size as usize
    } else {
        size
    };
    let mut offset = 0usize;
    while offset < size {
        let block = read_size.min(size - offset);
        let address = (offset as u32) >> 1;
        let mut ds = DataSet {
            data: vec![0u8; block],
            address,
            block_count: (block / 64) as u32,
            page_type: 0x00,
            init: offset == 0,
            total_blocks: 1,
        };
        handle
            .protocol
            .read_block(&handle.usb, dev, &mut ds)
            .map_err(|e| format!("read at {offset:#x}: {e}"))?;
        out.extend_from_slice(&ds.data);
        offset += block;
    }
    Ok(out)
}

fn print_nonblank(img: &[u8], label: &str) {
    let mut count = 0;
    for w in 0..img.len() / 2 {
        let lo = img[w * 2];
        let hi = img[w * 2 + 1];
        if !(lo == 0xff && hi == 0x0f) {
            println!("  [{label}] word {w} ({w:#x}): {lo:02x} {hi:02x}");
            count += 1;
        }
    }
    println!("  [{label}] non-blank words: {count}");
}

fn begin_inflated(
    handle: &mut MiniproHandle,
    device: &Arc<Device>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut inflated = (**device).clone();
    inflated.code_memory_size += 2;
    handle.begin_transaction(Arc::new(inflated))?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let part = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "PIC12F508".into());
    let (mut handle, device) = open_handle(&part)?;

    // erase first in a normal transaction
    handle.begin_transaction(device.clone())?;
    {
        let dev = handle.device()?.clone();
        handle.protocol.erase(&handle.usb, &dev, 1, false)?;
        println!("erase sent.");
    }
    let _ = handle.end_transaction();

    // ── Phase W: production write through inflated map ─────────────────
    println!("\n=== PHASE W: production write_chip_bytes through inflated map ===");
    begin_inflated(&mut handle, &device)?;
    let dev = handle.device()?.clone();
    let size = dev.code_memory_size as usize;
    let osc = (size / 2) - 1;

    let mut image = vec![0xffu8; size];
    image[0] = 0xaa;
    image[1] = 0x0b; // word 0 marker
    image[osc * 2] = 0x66;
    image[osc * 2 + 1] = 0x0c; // word 511 calibration-shaped
    println!("writing {size}-byte image: word 0 = aa 0b, word {osc} = 66 0c, rest blank");

    match operations::write_chip_bytes(
        &mut handle,
        image,
        0x00,
        SizeMismatch::Ignore,
        false,
        0,
        None,
    ) {
        Ok(stats) => println!("write completed: {:?}", stats),
        Err(e) => println!("write errored: {e}"),
    }

    let img = read_full(&handle, &dev, size)?;
    println!("post-write inflated sweep:");
    print_nonblank(&img, "W");
    let _ = handle.end_transaction();

    // ── Phase X: does a NORMAL production write disturb word 511? ──────
    println!("\n=== PHASE X: control — normal write, inflated readback ===");
    handle.begin_transaction(device.clone())?;
    {
        let devn = handle.device()?.clone();
        handle.protocol.erase(&handle.usb, &devn, 1, false)?;
        let normal_size = devn.code_memory_size as usize;
        let mut img_norm = vec![0xffu8; normal_size];
        img_norm[0] = 0x55;
        img_norm[1] = 0x05; // different marker for this phase
        println!("normal write of {normal_size}-byte image: word 0 = 55 05");
        match operations::write_chip_bytes(
            &mut handle,
            img_norm,
            0x00,
            SizeMismatch::Ignore,
            false,
            0,
            None,
        ) {
            Ok(_) => println!("normal write completed"),
            Err(e) => println!("normal write errored: {e}"),
        }
    }
    let _ = handle.end_transaction();

    begin_inflated(&mut handle, &device)?;
    let dev2 = handle.device()?.clone();
    let img2 = read_full(&handle, &dev2, size)?;
    println!("inflated sweep after normal write:");
    print_nonblank(&img2, "X");
    let _ = handle.end_transaction();

    // ── cleanup: erase back to blank ───────────────────────────────────
    println!("\n=== cleanup: erase blank ===");
    handle.begin_transaction(device.clone())?;
    {
        let devn = handle.device()?.clone();
        handle.protocol.erase(&handle.usb, &devn, 1, false)?;
        println!("erase sent — chip left blank.");
    }
    let _ = handle.end_transaction();
    println!("\ndone.");
    Ok(())
}
