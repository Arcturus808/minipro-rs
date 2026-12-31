//! Erase-kill isolation probe: what destroys the backup OSCCAL copy?
//! Modes (each runs a fresh session):
//!   restore        — rewrite backup word (items=2 write), verify, exit
//!   erasebare      — raw CMD_ERASE with NO prior cfg read, then check backup
//!   eraseafterread — extended cfg read (items=2) FIRST, then raw erase, check backup
//!   check          — read-only: report cfg words
use minipro_core::{find_device, DatabasePaths, Device, MiniproHandle};
use std::sync::Arc;
use std::time::Duration;

const CMD_READ_FUSES: u8 = 0x08;
const CMD_WRITE_FUSES: u8 = 0x09;
const CMD_ERASE: u8 = 0x0E;

fn le32(buf: &mut [u8], v: u32) {
    buf[0] = (v & 0xff) as u8;
    buf[1] = ((v >> 8) & 0xff) as u8;
    buf[2] = ((v >> 16) & 0xff) as u8;
    buf[3] = ((v >> 24) & 0xff) as u8;
}

fn drain(handle: &MiniproHandle) {
    std::thread::sleep(Duration::from_millis(200));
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

fn cfg_write_backup(handle: &MiniproHandle, dev: &Device) {
    let mut pkt = [0u8; 64];
    pkt[0] = CMD_WRITE_FUSES;
    pkt[1] = dev.protocol_id;
    pkt[2] = 2;
    le32(&mut pkt[4..8], dev.code_memory_size.wrapping_sub(0x38));
    pkt[8..12].copy_from_slice(&[0xff, 0x0f, 0x66, 0x0c]);
    handle.usb.msg_send(&pkt).unwrap();
    drain(handle);
}

fn raw_erase(handle: &MiniproHandle, num_fuses: u8) {
    let mut msg = [0u8; 15];
    msg[0] = CMD_ERASE;
    msg[2] = num_fuses;
    msg[4] = 0;
    handle.usb.msg_send(&msg).unwrap();
    let _ = handle.usb.msg_recv_probe(64, Duration::from_secs(10));
    drain(handle);
}

fn mem_read(handle: &MiniproHandle, addr: u32, len: u16) {
    // production framing: response is (len + 16) bytes via read_payload
    let mut msg = [0u8; 8];
    msg[0] = 0x0D; // CMD_READ_CODE
    msg[2] = (len & 0xff) as u8;
    msg[3] = ((len >> 8) & 0xff) as u8;
    le32(&mut msg[4..8], addr);
    handle.usb.msg_send(&msg).unwrap();
    let resp = handle
        .usb
        .read_payload(len as usize + 16)
        .unwrap_or_default();
    println!(
        "  mem_read@{addr} [{} bytes]: {:02x?}",
        resp.len(),
        &resp[..resp.len().min(8)]
    );
}

fn report(handle: &MiniproHandle, dev: &Device, tag: &str) {
    let d = cfg_read(handle, dev, 2);
    println!(
        "{tag}: cfg[0]={:02x} {:02x}  backup={:02x} {:02x}",
        d[0], d[1], d[2], d[3]
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "check".into());
    let part = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "PIC12F508".into());
    let mut handle = MiniproHandle::open()?;
    let db = DatabasePaths::resolve(None, None, None)?;
    let device = Arc::new(find_device(&db, &part, handle.info.model)?);
    handle.begin_transaction(device.clone())?;
    let dev = handle.device()?.clone();

    match mode.as_str() {
        "restore" => {
            report(&handle, &dev, "pre-restore ");
            cfg_write_backup(&handle, &dev);
            report(&handle, &dev, "post-restore");
        }
        "erasebare" => {
            // NO cfg read before the erase — pure control condition
            raw_erase(&handle, 1);
            report(&handle, &dev, "post-erase  ");
        }
        "eraseafterread" => {
            // extended read first — the suspected kill condition
            report(&handle, &dev, "pre-erase   ");
            raw_erase(&handle, 1);
            report(&handle, &dev, "post-erase  ");
        }
        "rescue" => {
            // kill setup: extended cfg read, then memory-read chaser, then erase
            report(&handle, &dev, "pre-erase   ");
            mem_read(&handle, 0, 48);
            raw_erase(&handle, 1);
            report(&handle, &dev, "post-erase  ");
        }
        "read1kill" => {
            // normal fuse read (items=1) only, then erase — hazard scoping test
            let d = cfg_read(&handle, &dev, 1);
            println!("pre-erase   : cfg[0]={:02x} {:02x}", d[0], d[1]);
            raw_erase(&handle, 1);
            report(&handle, &dev, "post-erase  ");
        }
        "cycle" => {
            // extended read, then full end/begin transaction cycle, then erase
            report(&handle, &dev, "pre-erase   ");
            let _ = handle.end_transaction();
            handle.begin_transaction(device.clone())?;
            let dev2 = handle.device()?.clone();
            let _ = &dev2;
            raw_erase(&handle, 1);
            report(&handle, &dev, "post-erase  ");
        }
        "chaser1" => {
            // extended read, then items=1 re-read chaser, then erase
            report(&handle, &dev, "pre-erase   ");
            let d = cfg_read(&handle, &dev, 1);
            println!("  chaser    : cfg[0]={:02x} {:02x}", d[0], d[1]);
            raw_erase(&handle, 1);
            report(&handle, &dev, "post-erase  ");
        }
        _ => {
            report(&handle, &dev, "check       ");
        }
    }

    let _ = handle.end_transaction();
    Ok(())
}
