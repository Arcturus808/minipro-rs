// This file is shared between build.rs (for shell completion generation) and
// main.rs (at runtime) via `include!`.  Keep it free of `use` statements — the
// including file is responsible for bringing the necessary items into scope:
//   use std::path::PathBuf;
//   use clap::{ArgAction, Parser};

#[derive(Debug, Parser)]
#[command(
    name    = "minipro",
    version,
    about   = "Open-source programmer for XGecu TL866xx/T48/T56/T76 chip programmers",
    long_about = "Open-source programmer for XGecu TL866xx/T48/T56/T76 chip programmers.\n\nSource + docs: https://gitlab.com/arcturus8081/minipro-rs\nReleases:      https://github.com/Arcturus808/minipro-rs/releases\nMan page:      minipro --generate-man (packaged in .deb/.rpm and release tarballs)",
)]
struct Cli {
    /// Target device name (e.g. AT28C256, PIC16F628A, W25Q128)
    #[arg(short = 'p', long = "part", value_name = "DEVICE")]
    part: Option<String>,

    /// Read device memory to FILE ("-" writes to stdout)
    #[arg(short = 'r', long = "read", value_name = "FILE")]
    read: Option<PathBuf>,

    /// Write FILE to device memory ("-" reads from stdin)
    #[arg(short = 'w', long = "write", value_name = "FILE")]
    write: Option<PathBuf>,

    /// Verify device memory against FILE ("-" reads from stdin)
    #[arg(short = 'm', long = "verify", value_name = "FILE")]
    verify: Option<PathBuf>,

    /// Erase device
    #[arg(short = 'E', long = "erase", action = ArgAction::SetTrue)]
    erase: bool,

    /// Blank-check device
    #[arg(short = 'b', long = "blank-check", action = ArgAction::SetTrue)]
    blank_check: bool,

    /// Read chip ID from the inserted device.
    /// Requires -p to select the device so the programmer knows how to
    /// configure the socket before issuing the ID read sequence.
    #[arg(short = 'D', long = "device-id", action = ArgAction::SetTrue)]
    device_id: bool,

    /// List supported devices (optional filter substring).
    /// Use -L <FILTER> (uppercase) as a short alias for -l <FILTER> (upstream compat).
    #[arg(short = 'l', short_alias = 'L', long = "list", value_name = "FILTER")]
    list: Option<Option<String>>,

    /// Select programmer model for model-scoped output: restricts -l/--list
    /// and adds the ICSP wiring table + ZIF placement hint to -d
    /// (TL866A, TL866CS, TL866II+, T48, T56, T76)
    #[arg(short = 'q', long = "programmer", value_name = "MODEL")]
    programmer: Option<String>,

    /// Show device information from the database (no programmer needed).
    /// Add -q <MODEL> for the per-model ICSP wiring table and ZIF placement hint
    #[arg(short = 'd', long = "get-info", value_name = "DEVICE")]
    get_info: Option<String>,

    /// Show programmer info and exit
    #[arg(long = "info", action = ArgAction::SetTrue)]
    info: bool,

    /// Check if a programmer is connected and print model + firmware version
    #[arg(short = 'k', long = "presence-check", action = ArgAction::SetTrue)]
    presence_check: bool,

    /// Skip over-current check
    #[arg(long = "no-ovc-check", action = ArgAction::SetTrue)]
    no_ovc_check: bool,

    /// Enable ICSP with VCC (in-circuit serial programming)
    #[arg(short = 'i', long = "icsp", action = ArgAction::SetTrue)]
    icsp: bool,

    /// Enable ICSP without VCC (in-circuit serial programming)
    #[arg(short = 'I', long = "icsp-no-vcc", action = ArgAction::SetTrue)]
    icsp_no_vcc: bool,

    /// Override path to infoic.xml chip database
    #[arg(long = "infoic", alias = "infoic-path", value_name = "PATH")]
    infoic_path: Option<PathBuf>,

    /// Override path to logicic.xml logic IC database
    #[arg(long = "logicic", alias = "logicic-path", value_name = "PATH")]
    logicic_path: Option<PathBuf>,

    /// Override path to algorithm.xml FPGA bitstream database (T56/T76)
    #[arg(long = "algorithms", value_name = "PATH")]
    algorithms_path: Option<PathBuf>,

    /// Memory page: code (default), data, config, user, calibration, or 0-4
    #[arg(short = 'c', long = "page", default_value = "code", value_name = "PAGE")]
    page: String,

    /// Select the fuses/config-bits page (equivalent to -c config)
    #[arg(long = "fuses", action = ArgAction::SetTrue)]
    fuses: bool,

    /// Select the user-ID / user-row page (equivalent to -c user)
    #[arg(long = "uid", action = ArgAction::SetTrue)]
    uid: bool,

    /// Select the lock-bits page (equivalent to -c config; lock bits and
    /// user-id rows are included in fuse output on devices that have them)
    #[arg(long = "lock", action = ArgAction::SetTrue)]
    lock: bool,

    /// Verbose output
    #[arg(long = "verbose", action = ArgAction::SetTrue)]
    verbose: bool,

    /// Do NOT erase device before write (matches upstream -e / --skip_erase)
    #[arg(short = 'e', long = "skip-erase", alias = "no-erase", action = ArgAction::SetTrue)]
    no_erase: bool,

    /// Do NOT verify after write (matches upstream -v / --skip_verify)
    #[arg(short = 'v', long = "skip-verify", alias = "no-verify", action = ArgAction::SetTrue)]
    no_verify: bool,

    /// Skip writing blank pages (pages that are all 0xFF)
    #[arg(short = 'B', long = "skip-blank", action = ArgAction::SetTrue)]
    skip_blank: bool,

    /// Disable write protection before operation
    #[arg(short = 'u', long = "protect-off", alias = "unprotect", action = ArgAction::SetTrue)]
    protect_off: bool,

    /// Enable write protection after operation
    #[arg(short = 'P', long = "protect-on", alias = "protect", action = ArgAction::SetTrue)]
    protect_on: bool,

    /// File format override: auto | bin | ihex | srec | jedec  [default: auto]
    #[arg(short = 'f', long = "format", default_value = "auto", value_name = "FORMAT")]
    format: String,

    /// Device offset for read/write/verify operations (hex 0x.. or decimal,
    /// optional K/M/G binary suffix — e.g. 0x100000, 1M, 512K). The operation
    /// covers [offset, offset+length) instead of the whole device. Alignment
    /// to the device's natural granularity (flash pages, eMMC 512-byte
    /// sectors) is the user's responsibility; aligned ranges are exact.
    /// Partial writes do not erase — erase behavior is unchanged (-E/-e).
    #[arg(long = "offset", value_name = "N")]
    offset: Option<String>,

    /// Number of bytes read/verify operations cover (default: to end of
    /// device). Not meaningful for write — the file length determines the
    /// write.
    #[arg(long = "length", value_name = "N")]
    length: Option<String>,

    /// Skip chip ID verification (read mode only; rejected for write/erase)
    #[arg(short = 'x', long = "skip-id", alias = "skip_id", action = ArgAction::SetTrue)]
    skip_id: bool,

    /// Warn but continue on chip ID mismatch
    #[arg(short = 'y', long = "continue-id", alias = "no_id_error", action = ArgAction::SetTrue)]
    continue_id: bool,

    /// Test a logic IC against its built-in test vectors
    #[arg(short = 'T', long = "logic-test", alias = "logic_test", action = ArgAction::SetTrue)]
    logic_test: bool,

    /// Write logic IC test vector results to FILE instead of stdout
    #[arg(long = "logicic-out", alias = "logicic_out", value_name = "FILE")]
    logicic_out: Option<PathBuf>,

    /// Chip read-stability health check: repeat chip-ID and full-memory
    /// reads N times, then report how the results disagree. Read-only —
    /// detects marginal/degrading chips. [default: 5 passes]
    #[arg(long = "health-check", alias = "health_check", num_args = 0..=1, default_missing_value = "5", value_name = "PASSES")]
    health_check: Option<u32>,

    /// Write the majority-vote consensus buffer to FILE when the health
    /// check finds instability (best-effort recovery dump).
    #[arg(long = "consensus-out", alias = "consensus_out", value_name = "FILE")]
    consensus_out: Option<PathBuf>,

    /// With --health-check: compare the read image against FILE (known-good
    /// reference, e.g. the image that was written). Catches consistent
    /// corruption that stability analysis can't.
    #[arg(long = "reference", alias = "reference", value_name = "FILE")]
    reference: Option<PathBuf>,

    /// Powered SRAM diagnostic for volatile-memory devices (generic SRAM
    /// like 628512, "(TEST)" entries): writes and verifies several fill
    /// patterns while the chip stays powered — the meaningful test for
    /// parts a standalone read can't check. Overwrites the chip.
    #[arg(long = "sram-test", alias = "sram_test", action = ArgAction::SetTrue)]
    sram_test: bool,

    /// Identify an unknown logic IC by testing all database entries
    /// with the given pin count. Requires --pin-count.
    #[arg(long = "logic-identify", action = ArgAction::SetTrue)]
    logic_identify: bool,

    /// Pin count for --logic-identify (8, 14, 16, 20, 24, 28, or 40)
    #[arg(long = "pin-count", value_name = "N")]
    pin_count: Option<u8>,

    /// Update programmer firmware from binary file (update.dat / UpdateII.dat / updateT76.dat).
    /// TL866A/CS: firmware 03.2.86+ is reported to brick counterfeit units — see
    /// --download-algorithms output for the bundled 03.2.85/03.2.86 images.
    #[arg(short = 'F', long = "firmware-update", alias = "update", value_name = "FILE")]
    firmware_update: Option<PathBuf>,

    /// Read fuse/config bits — including user-id and lock entries on
    /// devices that have them — and print to stdout (or write to FILE)
    #[arg(long = "read-fuses", value_name = "FILE")]
    read_fuses: Option<Option<PathBuf>>,

    /// Write fuse/config bits (and user-id entries, when present) from a
    /// key=value text file
    #[arg(long = "write-fuses", value_name = "FILE")]
    write_fuses: Option<PathBuf>,

    /// Read the SPI status register and decode its bits (25-series NOR only)
    #[arg(long = "spi-status", action = ArgAction::SetTrue)]
    spi_status: bool,

    /// Write BYTE (hex or decimal) to the SPI status register, then read it
    /// back for verification. WARNING: BP/SRP bits are non-volatile on most
    /// parts — they survive power cycles and can leave the chip protected.
    /// -u / protect-off clears the BP bits.
    #[arg(long = "spi-status-write", value_name = "BYTE")]
    spi_status_write: Option<String>,

    /// Auto-detect SPI flash chip JEDEC ID (0 = 8-pin, 1 = 16-pin) [default: 0]
    #[arg(short = 'a', long = "spi-autodetect", alias = "auto_detect", value_name = "TYPE")]
    spi_autodetect: Option<Option<u8>>,

    /// Generate shell completions and print to stdout (bash|zsh|fish|powershell)
    #[arg(long = "generate-completions", value_name = "SHELL", hide = true)]
    generate_completions: Option<String>,

    /// Print the man page in groff format to stdout
    #[arg(long = "generate-man", hide = true)]
    generate_man: bool,

    /// Run the programmer's built-in hardware self-test
    #[arg(short = 't', long = "hardware-check", action = ArgAction::SetTrue)]
    hardware_check: bool,

    /// Test pin contact of the chip in the ZIF socket (TL866II+, T48, and T76 DIP parts).
    /// With an operation, runs first and aborts it on bad pins; failures
    /// are annotated with the ZIF socket position
    #[arg(short = 'z', long = "pin-check", action = ArgAction::SetTrue)]
    pin_check: bool,

    /// Warn (but continue) if input file size doesn't match device size (binary only)
    #[arg(short = 's', long = "size-error", action = ArgAction::SetTrue)]
    size_warn: bool,

    /// Silently ignore file size mismatch (binary only)
    #[arg(short = 'S', long = "no-size-error", action = ArgAction::SetTrue)]
    size_ignore: bool,

    /// List supported programmer models and exit
    #[arg(short = 'Q', long = "query-supported", action = ArgAction::SetTrue)]
    query_supported: bool,

    /// Override a device parameter: KEY=VALUE.
    /// Supported keys: vpp=<V>, vdd=<V>, vcc=<V>, pulse=<us>, spi_clock=<N>, address=<N>.
    /// Valid voltages depend on the programmer model; logic ICs accept vcc of 1.8, 2.5, 3.3, 5.
    /// May be repeated for multiple overrides.
    #[arg(short = 'o', long = "override", value_name = "KEY=VALUE", action = ArgAction::Append)]
    overrides: Vec<String>,

    /// Set the programming voltage (VPP). Equivalent to -o vpp=<V>.
    #[arg(long = "vpp", value_name = "V")]
    vpp: Option<String>,

    /// Set the VCC verify voltage (logic-test supply voltage for logic ICs).
    /// Equivalent to -o vcc=<V>.
    #[arg(long = "vcc", value_name = "V")]
    vcc: Option<String>,

    /// Set the VDD write voltage. Equivalent to -o vdd=<V>.
    #[arg(long = "vdd", value_name = "V")]
    vdd: Option<String>,

    /// Set the programming pulse delay in microseconds. Equivalent to -o pulse=<us>.
    #[arg(long = "pulse", value_name = "US")]
    pulse: Option<String>,

    /// Set the SPI clock frequency in MHz. Equivalent to -o spi_clock=<N>.
    #[arg(long = "spi_clock", alias = "spi-clock", value_name = "N")]
    spi_clock: Option<String>,

    /// Set the I2C slave address (T76 only), e.g. 0xA0. Equivalent to -o address=<hex>.
    #[arg(long = "address", value_name = "HEX")]
    address: Option<String>,

    /// Download official XGPro/MiniPro resources: FPGA bitstreams required
    /// for T56/T76 chip operations (generates algorithm.xml) and firmware
    /// images for -F update — TL866A/CS (both 03.2.85 and 03.2.86), TL866II+,
    /// T48, T56, T76. TL866A/CS, TL866II+, and T48 have no FPGA and need
    /// nothing downloaded for normal chip use. No programmer hardware
    /// required.
    #[arg(
        long = "download-algorithms",
        visible_alias = "download-resources",
        action = ArgAction::SetTrue
    )]
    download_algorithms: bool,

    /// Output directory for --download-algorithms
    /// (default: per-user data directory).
    #[arg(long = "output", value_name = "DIR")]
    output: Option<PathBuf>,

    /// Use a local XGPro/MiniPro archive instead of downloading — accepts
    /// the outer .rar, the setup .exe, or the inner RAR; role is
    /// auto-detected. May be given up to four times (once per archive).
    #[arg(long = "from-file", value_name = "FILE", action = ArgAction::Append)]
    from_file: Vec<PathBuf>,

    /// Override the XGPro download URL base for mirrors.
    /// The pinned SHA-256 checksums are still enforced.
    #[arg(long = "xgpro-url", value_name = "URL")]
    xgpro_url: Option<String>,

    /// Compare two firmware files (byte-aligned diff with trailing-padding handling).
    /// Pass two file paths: --diff fileA.bin fileB.bin
    /// No programmer hardware required.
    #[arg(long = "diff", num_args = 2, value_names = ["FILE_A", "FILE_B"])]
    diff: Option<Vec<PathBuf>>,

    /// Erase value for --diff padding detection (default: 0xFF).
    /// Use 0x00 for EEPROM/NAND that erase to zero.
    #[arg(long = "erase-value", value_name = "BYTE", default_value = "0xFF")]
    erase_value: String,

    /// Batch mode: program multiple identical chips with the same firmware.
    /// After each successful write + verify, prompt to insert the next chip.
    /// Use with -w FILE. Requires -p DEVICE.
    /// Optional count: --batch 50 programs up to 50 chips.
    #[arg(long = "batch", num_args = 0..=1, default_missing_value = "0")]
    batch: Option<usize>,

    /// Serial number start value (use with --batch). Hex (0x...) or decimal.
    /// e.g. --serial-start 1 or --serial-start 0x0001
    #[arg(long = "serial-start", value_name = "VALUE")]
    serial_start: Option<String>,

    /// Target address for serial number in chip memory (hex). e.g. --serial-addr 0x1FF0
    #[arg(long = "serial-addr", value_name = "OFFSET")]
    serial_addr: Option<String>,

    /// Serial number byte width: 1, 2, 4, or 8 (default: 4).
    #[arg(long = "serial-width", value_name = "N", default_value = "4")]
    serial_width: usize,

    /// Serial number format: bin, ascii, or bcd (default: bin).
    #[arg(long = "serial-format", value_name = "FORMAT", default_value = "bin")]
    serial_format: String,

    /// Serial number byte order: little or big (default: little). Binary format only.
    #[arg(long = "serial-endian", value_name = "ENDIAN", default_value = "little")]
    serial_endian: String,

    /// Serial number increment per chip (default: 1).
    #[arg(long = "serial-step", value_name = "N", default_value = "1")]
    serial_step: u64,

    /// Serial number checksum: none, xor, or crc8 (default: none).
    #[arg(long = "serial-checksum", value_name = "TYPE", default_value = "none")]
    serial_checksum: String,
}
