//! Config-space boundary/stability micro-probe — the silicon/RAM-leakage
//! boundary mapper. Verdict encoded in docs/KNOWN-BUGS.md: positions 0-2 are
//! silicon (config word, backup OSCCAL, unimplemented 0x3FD), deeper is
//! firmware RAM. Also serves as the no-chip control probe (run with empty socket).
use minipro_core::{find_device, DatabasePaths, Device, MiniproHandle};
use std::sync::Arc;
use std::time::Duration;

fn le32(buf: &mut [u8], v: u32) {
    buf[0] = (v & 0xff) as u8;
    buf[1] = ((v >> 8) & 0xff) as u8;
    buf[2] = ((v >> 16) & 0xff) as u8;
    buf[3] = ((v >> 24) & 0xff) as u8;
}

fn raw_read(handle: &MiniproHandle, dev: &Device, items: u8) -> Vec<u8> {
    let mut pkt = [0u8; 8];
    pkt[0] = 0x08; // CMD_READ_FUSES
    pkt[1] = dev.protocol_id;
    pkt[2] = items;
    le32(&mut pkt[4..8], dev.code_memory_size);
    handle.usb.msg_send(&pkt).unwrap();
    let resp = handle.usb.msg_recv_probe(64, Duration::from_secs(3));
    loop {
        if handle
            .usb
            .msg_recv_probe(64, Duration::from_millis(150))
            .is_empty()
        {
            break;
        }
    }
    resp
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let part = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "PIC12F508".into());
    let mut handle = MiniproHandle::open()?;
    let db = DatabasePaths::resolve(None, None, None)?;
    let device = Arc::new(find_device(&db, &part, handle.info.model)?);
    handle.begin_transaction(device.clone())?;
    let dev = handle.device()?.clone();

    println!("=== items=3 boundary ===");
    let r = raw_read(&handle, &dev, 3);
    println!("raw: {:02x?}", &r[8.min(r.len())..r.len().min(20)]);

    println!("=== items=2 x 12 rapid repeats ===");
    for i in 0..12 {
        let r = raw_read(&handle, &dev, 2);
        let d = &r[8.min(r.len())..r.len().min(12)];
        println!("  #{i:2}: {:02x?}", d);
    }

    println!("=== items=6, focus first 6 words ===");
    for i in 0..4 {
        let r = raw_read(&handle, &dev, 6);
        let d = &r[8.min(r.len())..r.len().min(20)];
        println!("  #{i}: {:02x?}", d);
    }

    let _ = handle.end_transaction();
    Ok(())
}
