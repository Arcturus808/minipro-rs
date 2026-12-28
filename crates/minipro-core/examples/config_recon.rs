//! Database-only config-family reconnaissance — no hardware needed.
//! Prints the MCU config family, fuse/lock layouts and masks for the
//! given parts, for planning validation matrices.
//!
//! Usage: MINIPRO_HOME=<repo>/data cargo run --release --example config_recon -- PIC12F1822@DIP8 PIC16F628A@DIP18

use minipro_core::{find_device, DatabasePaths, ProgrammerModel};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = DatabasePaths::resolve(None, None, None)?;
    for part in std::env::args().skip(1) {
        let device = find_device(&db, &part, ProgrammerModel::T48)?;
        println!("=== {} ===", device.name);
        println!(
            "  protocol 0x{:02x}  variant 0x{:04x}  code_mem {}  data_mem {}  data2_mem {}",
            device.protocol_id,
            device.variant,
            device.code_memory_size,
            device.data_memory_size,
            device.data_memory2_size
        );
        println!(
            "  flags: can_erase={}  protect_off_before={}  chip_info 0x{:08x}",
            device.flags.can_erase, device.flags.off_protect_before, device.chip_info
        );
        match device.config.as_ref() {
            Some(minipro_core::device::ChipConfig::Mcu(mc)) => {
                println!("  config family: {}", mc.name);
                println!("  fuses ({} entries):", mc.fuses.len());
                for f in &mc.fuses {
                    println!(
                        "    {:?}: mask 0x{:04x}  value 0x{:04x}",
                        f.name, f.mask, f.default
                    );
                }
                println!("  locks ({} entries):", mc.locks.len());
                for f in &mc.locks {
                    println!(
                        "    {:?}: mask 0x{:04x}  value 0x{:04x}",
                        f.name, f.mask, f.default
                    );
                }
                println!("  num_calibytes={} num_uids={} config_addr=0x{:x} osccal_save=0x{:x} eep_addr=0x{:x}", mc.num_calibytes, mc.num_uids, mc.config_addr, mc.osccal_save, mc.eep_addr);
            }
            Some(other) => println!("  non-MCU config variant: {:?}", other),
            None => println!("  no config section"),
        }
        println!();
    }
    Ok(())
}
