//! Config-write validation: does cfg-read word[0] track a written config value?
//! Raw wire-level drive of CMD_WRITE_FUSES / CMD_READ_FUSES.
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

fn cfg_read(handle: &MiniproHandle, dev: &Device, items: u8) -> Vec<u8> {
    let mut pkt = [0u8; 8];
    pkt[0] = CMD_READ_FUSES;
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
    resp[8.min(resp.len())..].to_vec()
}

fn cfg_write(handle: &MiniproHandle, dev: &Device, data: &[u8]) {
    let mut pkt = [0u8; 64];
    pkt[0] = CMD_WRITE_FUSES;
    pkt[1] = dev.protocol_id;
    pkt[2] = 1; // one cfg word
    le32(&mut pkt[4..8], dev.code_memory_size.wrapping_sub(0x38));
    pkt[8..8 + data.len()].copy_from_slice(data);
    handle.usb.msg_send(&pkt).unwrap();
    // write_fuses reads no response, but drain anything that arrives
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
        "baseline cfg items=3: {:02x?}",
        &cfg_read(&handle, &dev, 3)[..6]
    );

    println!("writing config word = fb 0f (WDTE cleared only)...");
    cfg_write(&handle, &dev, &[0xfb, 0x0f]);
    println!(
        "post-write cfg items=1: {:02x?}",
        &cfg_read(&handle, &dev, 1)[..2]
    );
    println!(
        "post-write cfg items=3: {:02x?}",
        &cfg_read(&handle, &dev, 3)[..6]
    );

    println!("restoring config word = ff 0f...");
    cfg_write(&handle, &dev, &[0xff, 0x0f]);
    println!(
        "restored  cfg items=1: {:02x?}",
        &cfg_read(&handle, &dev, 1)[..2]
    );
    println!(
        "restored  cfg items=3: {:02x?}",
        &cfg_read(&handle, &dev, 3)[..6]
    );

    let _ = handle.end_transaction();
    println!("done.");
    Ok(())
}
