//! Post-erase readback check from the memory-path experiments.
//!
//! VERDICT (2026-12, see docs/KNOWN-BUGS.md): the premise here was
//! disproven — apparent word-511 content was non-deterministic firmware
//! noise, not silicon. Whether erase touches OSCCAL remains unknown;
//! treat it as destructive.
use minipro_core::protocol::DataSet;
use minipro_core::{find_device, DatabasePaths, Device, MiniproHandle};
use std::sync::Arc;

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let part = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "PIC12F508".into());
    let mut handle = MiniproHandle::open()?;
    let db = DatabasePaths::resolve(None, None, None)?;
    handle.db_paths = Some(DatabasePaths::resolve(None, None, None)?);
    let device = Arc::new(find_device(&db, &part, handle.info.model)?);
    let mut inflated = (*device).clone();
    inflated.code_memory_size += 2;
    handle.begin_transaction(Arc::new(inflated))?;
    let dev = handle.device()?.clone();
    let size = dev.code_memory_size as usize;
    let osc = (size / 2) - 1;
    for pass in 0..2 {
        let img = read_full(&handle, &dev, size)?;
        let mut count = 0;
        println!("pass {pass}: non-blank words:");
        for w in 0..img.len() / 2 {
            let (lo, hi) = (img[w * 2], img[w * 2 + 1]);
            if !(lo == 0xff && hi == 0x0f) {
                println!("  word {w} ({w:#x}): {lo:02x} {hi:02x}");
                count += 1;
            }
        }
        println!(
            "  total non-blank: {count}, word {osc} = {:02x} {:02x}",
            img[osc * 2],
            img[osc * 2 + 1]
        );
    }
    let _ = handle.end_transaction();
    Ok(())
}
