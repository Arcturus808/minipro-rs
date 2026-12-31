//! Backup-write probe: can the erased backup OSCCAL copy (cfg-space word[1])
//! be rewritten through CMD_WRITE_FUSES with items_count=2?
//! Uses distinctive byte pairs so any landing position is identifiable.
use minipro_core::{find_device, DatabasePaths, Device, MiniproHandle};
use std::sync::Arc;
use std::time::Duration;

const CMD_READ_FUSES: u8 = 0x08;
const CMD_WRITE_FUSES: u8 = 0x09;

fn le32(buf: &mut [u8], v: u32) {
    buf[0] = (v & 0xff) as u8;
    buf[1] = ((v >> 8) & 0xff) as u8;
    buf[2] = ((v >> 16) & 0xff) as u8;
    buf[3] = ((v >> 24) & 0xff) as u8;
}

fn drain(handle: &MiniproHandle) {
    std::thread::sleep(Duration::from_millis(300));
    loop {
        if handle
            .usb
            .msg_recv_probe(64, Duration::from_millis(150))
            .is_empty()
        {
            break;
        }
    }
}

fn cfg_read(handle: &MiniproHandle, dev: &Device, items: u8) -> Vec<u8> {
    let mut pkt = [0u8; 8];
    pkt[0] = CMD_READ_FUSES;
    pkt[1] = dev.protocol_id;
    pkt[2] = items;
    le32(&mut pkt[4..8], dev.code_memory_size);
    handle.usb.msg_send(&pkt).unwrap();
    let resp = handle.usb.msg_recv_probe(64, Duration::from_secs(3));
    drain(handle);
    resp[8.min(resp.len())..].to_vec()
}

fn cfg_write(handle: &MiniproHandle, dev: &Device, items: u8, data: &[u8]) {
    let mut pkt = [0u8; 64];
    pkt[0] = CMD_WRITE_FUSES;
    pkt[1] = dev.protocol_id;
    pkt[2] = items;
    le32(&mut pkt[4..8], dev.code_memory_size.wrapping_sub(0x38));
    pkt[8..8 + data.len()].copy_from_slice(data);
    handle.usb.msg_send(&pkt).unwrap();
    drain(handle);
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

    println!(
        "baseline   cfg items=3: {:02x?}",
        &cfg_read(&handle, &dev, 3)[..6]
    );

    // distinctive: bytes 0-1 = aa 04 (config-word candidate), bytes 2-3 = 66 0c (backup candidate)
    // NOTE: aa 04 keeps upper bits low so if it lands in config it is still a sane-ish erased-ish word,
    // and 66 0c is the known factory backup value being restored.
    println!("writing items=2 data=[aa 04, 66 0c]...");
    cfg_write(&handle, &dev, 2, &[0xaa, 0x04, 0x66, 0x0c]);
    println!(
        "post-write cfg items=4: {:02x?}",
        &cfg_read(&handle, &dev, 4)[..8]
    );

    // restore config word to erased state regardless of where aa 04 landed
    println!("restoring items=1 config word = ff 0f...");
    cfg_write(&handle, &dev, 1, &[0xff, 0x0f]);
    println!(
        "post-rest cfg items=4: {:02x?}",
        &cfg_read(&handle, &dev, 4)[..8]
    );

    let _ = handle.end_transaction();
    println!("done.");
    Ok(())
}
