//! Raw fuse/config-section probe for MCU devices: reads the cfg and lock
//! sections with NO normalization (the display read path fills out-of-mask
//! bits with 1s, hiding the silicon's actual behavior), and optionally
//! writes raw section bytes for readback-validation experiments.
//!
//! This is a validation tool, not a user feature: writes bypass every
//! normalization and verification layer the product paths apply. It exists
//! to gather per-family readback semantics empirically (Phase 2 of the
//! config provenance rework) — e.g. whether out-of-mask bits read stably,
//! and whether writing them has any effect.
//!
//! Usage:
//!   fuse_probe [PART]                    — read raw cfg + lock sections
//!   fuse_probe PART lock 0x3b            — write raw lock section bytes
//!   fuse_probe PART cfg  0x62,0x9f,0xff  — write raw cfg section bytes
//!
//!   MINIPRO_HOME=<repo>/data cargo run --release --example fuse_probe -- ATTINY85V@DIP8

use minipro_core::{find_device, operations, DatabasePaths, MiniproHandle};
use std::sync::Arc;

fn parse_bytes(s: &str) -> Vec<u8> {
    s.split(',')
        .map(|x| {
            let hex = x.trim().trim_start_matches("0x").trim_start_matches("0X");
            u8::from_str_radix(hex, 16).expect("bytes must be comma-separated hex")
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let part = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "ATTINY85V@DIP8".into());
    let section = std::env::args().nth(2);
    let write_bytes = std::env::args().nth(3).map(|s| parse_bytes(&s));

    let mut handle = MiniproHandle::open()?;
    let db = DatabasePaths::resolve(None, None, None)?;
    handle.db_paths = Some(DatabasePaths::resolve(None, None, None)?);
    let device = Arc::new(find_device(&db, &part, handle.info.model)?);
    handle.begin_transaction(device)?;
    let dev = handle.device()?.clone();

    let config = match dev.config.as_ref() {
        Some(minipro_core::device::ChipConfig::Mcu(fc)) => fc.clone(),
        _ => {
            println!("device has no MCU config section");
            return Ok(());
        }
    };
    let element_size = operations::fuse_element_size(&config.name);
    let cfg_len = config.fuses.len() * element_size;
    let lock_len = config.locks.len() * element_size;

    let read_sections = |handle: &MiniproHandle| {
        let cfg = handle
            .protocol
            .read_fuses(
                &handle.usb,
                &dev,
                operations::MP_FUSE_CFG,
                cfg_len,
                config.fuses.len() as u8,
            )
            .map(|b| format!("{:02x?}", b))
            .unwrap_or_else(|e| format!("err: {e}"));
        let lock = if lock_len > 0 {
            handle
                .protocol
                .read_fuses(
                    &handle.usb,
                    &dev,
                    operations::MP_FUSE_LOCK,
                    lock_len,
                    element_size as u8,
                )
                .map(|b| format!("{:02x?}", b))
                .unwrap_or_else(|e| format!("err: {e}"))
        } else {
            "(none declared)".into()
        };
        (cfg, lock)
    };

    let (cfg, lock) = read_sections(&handle);
    println!(
        "config {} ({} fuse elements x {}B, {} lock elements)",
        config.name,
        config.fuses.len(),
        element_size,
        config.locks.len()
    );
    println!("cfg  raw: {cfg}");
    println!("lock raw: {lock}");
    match operations::read_chip_calibration(&mut handle) {
        Ok(b) if !b.is_empty() => println!("calibytes: {:02x?}", b),
        Ok(_) => println!("calibytes: (none)"),
        Err(e) => println!("calibytes: err: {e}"),
    }

    if let (Some(which), Some(bytes)) = (section.as_deref(), write_bytes) {
        let (ft, len, count) = match which {
            "cfg" => (operations::MP_FUSE_CFG, cfg_len, config.fuses.len() as u8),
            "lock" => (operations::MP_FUSE_LOCK, lock_len, element_size as u8),
            other => {
                println!("unknown section {other:?} — use cfg or lock");
                return Ok(());
            }
        };
        if bytes.len() != len {
            println!(
                "length mismatch: section is {len} bytes, got {}",
                bytes.len()
            );
            return Ok(());
        }
        println!("== RAW write {which} = {:02x?} ==", bytes);
        handle
            .protocol
            .write_fuses(&handle.usb, &dev, ft, len, count, &bytes)?;
        let (cfg2, lock2) = read_sections(&handle);
        println!("cfg  raw: {cfg2}");
        println!("lock raw: {lock2}");
    }

    let _ = handle.end_transaction();
    Ok(())
}
