//! `minipro` — CLI front-end for minipro-rs.
//!
//! Usage mirrors the upstream C `minipro` program:
//!
//!   minipro -p DEVICE -r file.bin        # read
//!   minipro -p DEVICE -w file.bin        # write
//!   minipro -p DEVICE -m file.bin        # verify
//!   minipro -p DEVICE -E                 # erase
//!   minipro -p DEVICE -b                 # blank check
//!   minipro -p DEVICE -D                 # read chip ID
//!   minipro -l [filter]                  # list devices
//!   minipro --info                       # show programmer info
//!   minipro --generate-completions bash  # print bash completions to stdout

use std::{path::PathBuf, process::ExitCode, sync::Arc};

use anyhow::{Context, Result};
use clap::{ArgAction, CommandFactory, Parser};
use clap_complete::{generate, shells};
use clap_mangen::Man;
use indicatif::{ProgressBar, ProgressStyle};
use minipro_core::{
    chip_id_mismatch_note,
    device::ProgrammerModel,
    error::MiniproError,
    find_device, find_device_any, list_devices, list_devices_for_model,
    operations::normalize_chip_id,
    operations::{
        blank_check, check_chip_id, check_ovc, describe_backup_calibration, erase_chip,
        firmware_update, hardware_check, health_check, logic_auto_find, logic_ic_test,
        pin_contact_check, read_chip, read_chip_calibration, read_file, read_fuses,
        spi_autodetect_and_lookup, sram_test, verify_chip, write_chip_bytes, write_fuses,
        FuseValue, SizeMismatch,
    },
    DatabasePaths, MiniproHandle,
};

// Cli struct is shared with build.rs for shell completion generation.
include!("cli.rs");

/// Print the erase-time calibration recovery note when the erase returned
/// backup bytes (baseline osccal_save PICs only).
fn note_calibration_backup(backup: &[u8]) {
    if backup.is_empty() {
        return;
    }
    eprintln!(
        "Note: backup factory calibration recovered before erase: {} — erase destroys the main calibration word irreversibly; record this constant, it cannot be rewritten with this software.",
        describe_backup_calibration(backup)
    );
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Parse an erase-value string: accepts "0xFF", "0x00", "255", "0", etc.
/// Parse a byte-count/offset string: decimal by default, hex with a `0x`
/// prefix, and binary K/M/G suffixes (1K = 1024). Examples: `0x100000`,
/// `1048576`, `1M`, `512k`.
fn parse_size(s: &str) -> Result<usize> {
    let s = s.trim();
    let (digits, mult) = match s.as_bytes().last() {
        Some(b'K') | Some(b'k') => (&s[..s.len() - 1], 1usize << 10),
        Some(b'M') | Some(b'm') => (&s[..s.len() - 1], 1usize << 20),
        Some(b'G') | Some(b'g') => (&s[..s.len() - 1], 1usize << 30),
        _ => (s, 1),
    };
    let base = if let Some(hex) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        usize::from_str_radix(hex, 16)
    } else {
        digits.parse::<usize>()
    }
    .map_err(|e| anyhow::anyhow!("invalid size '{s}': {e}"))?;
    Ok(base * mult)
}

/// Print an informational note when an operation's projected transfer time
/// is long enough that the user should know what they signed up for. CLI
/// surface, so a note rather than an interactive confirmation — scripting
/// must never block. The estimate uses the conservative universal
/// throughput constant (measured on SPI flash; parallel parts are faster),
/// so treat it as order-of-magnitude.
fn warn_if_slow(size_bytes: usize, passes: u32, op: &str) {
    use minipro_core::operations::{
        estimate_transfer_seconds, format_duration_estimate, format_size_iec,
    };
    let total = size_bytes as u64 * passes.max(1) as u64;
    let secs = estimate_transfer_seconds(total);
    if secs >= 120 {
        let pass_note = if passes > 1 {
            format!(" ({} passes)", passes)
        } else {
            String::new()
        };
        eprintln!(
            "Note: {} of {}{} will take {} at typical throughput.",
            op,
            format_size_iec(total),
            pass_note,
            format_duration_estimate(secs)
        );
    }
}

/// Resolve `--offset`/`--length` against the device (page) size into a
/// byte range. Returns `None` when neither flag is given — the operation
/// then covers the whole device exactly as before.
fn resolve_range(
    offset: &Option<String>,
    length: &Option<String>,
    size: usize,
) -> Result<Option<std::ops::Range<usize>>> {
    if offset.is_none() && length.is_none() {
        return Ok(None);
    }
    let start = match offset {
        Some(o) => parse_size(o)?,
        None => 0,
    };
    if start >= size {
        anyhow::bail!("--offset {start:#x} is at or beyond the device size {size:#x}");
    }
    let end = match length {
        Some(l) => {
            let len = parse_size(l)?;
            if len == 0 {
                anyhow::bail!("--length must be greater than zero");
            }
            start
                .checked_add(len)
                .ok_or_else(|| anyhow::anyhow!("--offset + --length overflows"))?
        }
        None => size,
    };
    if end > size {
        anyhow::bail!("range {start:#x}..{end:#x} extends past the device size {size:#x}");
    }
    Ok(Some(start..end))
}

fn parse_erase_value(s: &str) -> Result<u8> {
    let s = s.trim();
    let val = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16)
    } else {
        s.parse::<u8>()
    }
    .map_err(|e| anyhow::anyhow!("invalid erase-value '{s}': {e}"))?;
    Ok(val)
}

/// Parse a u8 from decimal or hex (0x-prefixed).
fn parse_u8(s: &str) -> Result<u8> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16)
    } else {
        s.parse::<u8>()
    }
    .map_err(|e| anyhow::anyhow!("invalid value '{s}': {e}"))
}

/// Parse a u64 from decimal or hex (0x-prefixed).
fn parse_u64(s: &str) -> Result<u64> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16)
    } else {
        s.parse::<u64>()
    }
    .map_err(|e| anyhow::anyhow!("invalid value '{s}': {e}"))
}

/// Parse a usize from decimal or hex (0x-prefixed).
fn parse_usize(s: &str) -> Result<usize> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16)
    } else {
        s.parse::<usize>()
    }
    .map_err(|e| anyhow::anyhow!("invalid value '{s}': {e}"))
}

/// Format a `LogicTestResult` as colored text, matching the upstream C
/// minipro output format.  Each row is a test vector; each column is a pin.
/// Errors are shown in red with a dash suffix.
fn format_logic_test_output(result: &minipro_core::LogicTestResult) -> String {
    const PSTATE: &[u8] = b"01LHCZXGV";
    let pin_count = result.pin_count as usize;
    let vec_count = result.vector_count as usize;
    let has_two_pass = !result.step2.is_empty();

    let mut out = String::new();
    out.push_str("      ");
    for pin in 1..=pin_count {
        out.push_str(&format!("{:<3}", pin));
    }
    out.push('\n');

    for v in 0..vec_count {
        out.push_str(&format!("{:04}: ", v));
        for p in 0..pin_count {
            let idx = v * pin_count + p;
            let state = result.vectors[idx];
            let s1 = result.step1[idx];
            let s2 = if has_two_pass { result.step2[idx] } else { 0 };
            let err = if has_two_pass {
                match state {
                    2 => s1 != 0 || s2 != 0, // LOGIC_L
                    3 => s1 == 0 || s2 == 0, // LOGIC_H
                    5 => s1 == 0 || s2 != 0, // LOGIC_Z
                    _ => false,
                }
            } else {
                match state {
                    2 => s1 != 0,     // LOGIC_L
                    3 | 5 => s1 == 0, // LOGIC_H, LOGIC_Z
                    _ => false,
                }
            };
            let ch = PSTATE.get(state as usize).copied().unwrap_or(b'?') as char;
            if err {
                out.push_str(&format!("\x1b[0;91m{}- ", ch));
            } else {
                out.push_str(&format!("\x1b[0m{}  ", ch));
            }
        }
        out.push('\n');
    }
    out
}

/// Format a `HealthReport` as human-readable text: verdict banner, chip-ID
/// summary, per-pass CRCs, disagreement map, and characterization notes.
fn format_health_report(report: &minipro_core::HealthReport) -> String {
    use minipro_core::HealthVerdict as HV;
    let mut out = String::new();
    out.push_str(&format!("Health check: {}\n", report.device_name));
    out.push_str(&format!("Verdict: {}\n", report.verdict.label()));
    out.push_str(&format!(
        "Read passes: {}/{} completed ({} bytes each)\n",
        report.read_passes_completed, report.read_passes_requested, report.size
    ));
    if !report.chip_ids.is_empty() {
        let mut unique = report.chip_ids.clone();
        unique.sort_unstable();
        unique.dedup();
        let seen: Vec<String> = unique.iter().map(|id| format!("0x{:06x}", id)).collect();
        out.push_str(&format!(
            "Chip IDs ({} reads): {}{}\n",
            report.chip_ids.len(),
            seen.join(", "),
            match report.chip_id_expected {
                Some(e) => format!(" (expected 0x{:06x})", e),
                None => String::new(),
            }
        ));
    }
    for (i, crc) in report.pass_crcs.iter().enumerate() {
        out.push_str(&format!("  pass {}: CRC-32 {:08x}\n", i + 1, crc));
    }
    for e in &report.pass_errors {
        out.push_str(&format!("  ERROR: {}\n", e));
    }
    for e in &report.chip_id_errors {
        out.push_str(&format!("  ID ERROR: {}\n", e));
    }
    if let Some(n) = report.reference_mismatches {
        out.push_str(&format!("Reference mismatches: {}\n", n));
    }
    if report.unstable_bytes > 0 {
        out.push_str(&format!(
            "Unstable bytes: {} of {}\n",
            report.unstable_bytes, report.size
        ));
        // Show the worst regions (top 10).
        let mut regions = report.regions.clone();
        regions.sort_by_key(|r| std::cmp::Reverse(r.unstable));
        for r in regions.iter().take(10) {
            out.push_str(&format!(
                "  0x{:06x}..0x{:06x}: {} unstable\n",
                r.start,
                r.start + r.len - 1,
                r.unstable
            ));
        }
        if regions.len() > 10 {
            out.push_str(&format!("  ... and {} more regions\n", regions.len() - 10));
        }
        out.push_str(&format!(
            "Bit flips: {} (0→1), {} (1→0)\n",
            report.flips_up, report.flips_down
        ));
        if let Some(d) = report.periodicity {
            out.push_str(&format!("Dominant spacing: every {} bytes\n", d));
        }
    }
    for n in &report.notes {
        out.push_str(&format!("  {}\n", n));
    }
    if report.verdict == HV::Stable {
        out.push_str("Chip appears healthy — all read passes identical.\n");
    }
    out
}

/// `--download-algorithms`: fetch XGPro archives, generate algorithm.xml,
/// extract firmware images. Runs entirely before any USB access.
fn run_download_algorithms(cli: &Cli) -> Result<()> {
    use minipro_core::xgpro_fetch::{fetch, FetchOptions, Progress};

    // Progress: one indicatif bar for the download phase, plain stderr
    // lines for stages and written files — stdout stays clean.
    let mut bar: Option<ProgressBar> = None;
    let mut progress = |ev: Progress| -> bool {
        match ev {
            Progress::DownloadStart { archive, total } => {
                let b = match total {
                    Some(t) => ProgressBar::new(t),
                    None => ProgressBar::new_spinner(),
                };
                if total.is_some() {
                    b.set_style(
                        ProgressStyle::with_template("{msg} {bar:40} {bytes}/{total_bytes}")
                            .expect("valid template")
                            .progress_chars("=>-"),
                    );
                }
                b.set_message(archive);
                bar = Some(b);
            }
            Progress::DownloadBytes { received, .. } => {
                if let Some(b) = &bar {
                    b.set_position(received);
                }
            }
            Progress::DownloadFinished { archive } => {
                if let Some(b) = bar.take() {
                    b.finish_and_clear();
                }
                eprintln!("{archive}: downloaded");
            }
            Progress::Stage { archive, stage } => {
                if let Some(b) = bar.take() {
                    b.finish_and_clear();
                }
                eprintln!("{archive}: {stage}");
            }
            Progress::Processed { done, total, .. } => {
                eprint!("\r  algorithms: {done}/{total} ");
                if done == total {
                    eprintln!();
                }
            }
            Progress::Written { path } => {
                if let Some(b) = &bar {
                    b.println(format!("  wrote {}", path.display()));
                } else {
                    eprintln!("  wrote {}", path.display());
                }
            }
        }
        true
    };

    let mut opts = FetchOptions {
        output_dir: cli.output.clone(),
        input_files: &cli.from_file,
        url_base: cli.xgpro_url.as_deref(),
        progress: Some(&mut progress),
    };

    let out = fetch(&mut opts)?;

    for w in &out.warnings {
        eprintln!("warning: {w}");
    }
    println!(
        "algorithm.xml (required for T56/T76 chip operations): \
         {} T56 + {} T76 algorithms (verified) -> {}",
        out.t56_algorithms,
        out.t76_algorithms,
        out.xml_path.display()
    );
    println!("firmware images (for -F firmware update):");
    for fw in &out.firmware {
        println!("  {} {} -> {}", fw.model, fw.version, fw.path.display());
    }

    // Informational only: if a programmer is connected, say which bundled
    // image corresponds to it. Never suggests or performs a firmware
    // update — cross-revision flashing can brick the device.
    if let Ok(handle) = MiniproHandle::open() {
        let model = handle.info.model;
        let fw_model = match model {
            ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => "TL866A",
            ProgrammerModel::Tl866iiPlus => "TL866II+",
            ProgrammerModel::T48 => "T48",
            ProgrammerModel::T56 => "T56",
            ProgrammerModel::T76 => "T76",
        };
        eprintln!(
            "connected programmer: {model} firmware {}",
            handle.info.firmware_str
        );
        // TL866A/CS get two bundled images (6.82 and 6.85) — the choice is
        // deliberate, see the anti-clone warning above.
        for fw in out.firmware.iter().filter(|f| f.model == fw_model) {
            eprintln!("  bundled image for this model: {}", fw.path.display());
        }
    }
    Ok(())
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    let default_level = if cli.verbose { "info" } else { "warn" };
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or(default_level))
        .init();

    // ── Shell completions ─────────────────────────────────────────────────────
    if let Some(ref shell_name) = cli.generate_completions {
        let mut cmd = Cli::command();
        let mut stdout = std::io::stdout();
        match shell_name.to_ascii_lowercase().as_str() {
            "bash" => generate(shells::Bash, &mut cmd, "minipro", &mut stdout),
            "zsh" => generate(shells::Zsh, &mut cmd, "minipro", &mut stdout),
            "fish" => generate(shells::Fish, &mut cmd, "minipro", &mut stdout),
            "powershell" => generate(shells::PowerShell, &mut cmd, "minipro", &mut stdout),
            other => {
                anyhow::bail!("unknown shell '{other}'; supported: bash, zsh, fish, powershell")
            }
        }
        return Ok(());
    }

    // ── Man page ──────────────────────────────────────────────────────────────
    if cli.generate_man {
        generate_man_page()?;
        return Ok(());
    }

    // ── List devices ─────────────────────────────────────────────────────────
    if let Some(list_arg) = cli.list {
        let filter = list_arg.as_deref();
        let db_paths = DatabasePaths::resolve(
            cli.infoic_path.as_deref(),
            cli.logicic_path.as_deref(),
            cli.algorithms_path.as_deref(),
        )?;
        let names = if let Some(ref model_str) = cli.programmer {
            let model: ProgrammerModel =
                model_str.parse().map_err(|e: String| anyhow::anyhow!(e))?;
            list_devices_for_model(&db_paths, filter, model)?
        } else {
            list_devices(&db_paths, filter)?
        };
        for item in &names {
            println!("{}", item.name);
        }
        println!("{} devices found.", names.len());
        return Ok(());
    }

    // ── Device info (no USB needed) ───────────────────────────────────────────
    if let Some(ref device_name) = cli.get_info {
        let db_paths = DatabasePaths::resolve(
            cli.infoic_path.as_deref(),
            cli.logicic_path.as_deref(),
            cli.algorithms_path.as_deref(),
        )?;
        let dev = find_device_any(&db_paths, device_name)?;
        let model = cli
            .programmer
            .as_deref()
            .map(|s| {
                s.parse::<ProgrammerModel>()
                    .map_err(|e: String| anyhow::anyhow!(e))
            })
            .transpose()?;
        print_device_info(&dev, model);
        return Ok(());
    }

    // ── Query supported programmer models ─────────────────────────────────────
    if cli.query_supported {
        println!("Supported programmers:");
        for model in [
            ProgrammerModel::Tl866cs,
            ProgrammerModel::Tl866a,
            ProgrammerModel::Tl866iiPlus,
            ProgrammerModel::T48,
            ProgrammerModel::T56,
            ProgrammerModel::T76,
        ] {
            println!("  {model}");
        }
        return Ok(());
    }

    // ── Diff two firmware files (no USB needed) ──────────────────────────────
    if let Some(ref diff_files) = cli.diff {
        let files = diff_files;
        let file_a = &files[0];
        let file_b = &files[1];

        // Parse erase value (hex or decimal)
        let erase_value = parse_erase_value(&cli.erase_value)?;

        // Read both files as raw binary (no format parsing — diff compares bytes)
        let buf_a = std::fs::read(file_a).with_context(|| format!("cannot read {:?}", file_a))?;
        let buf_b = std::fs::read(file_b).with_context(|| format!("cannot read {:?}", file_b))?;

        let result = minipro_core::smart_diff(&buf_a, &buf_b, erase_value);
        let report = minipro_core::format_diff_report(&result, erase_value);
        print!("{report}");

        return if result.summary.is_equal {
            Ok(())
        } else {
            // Exit code 1 on mismatch (like diff(1))
            Err(anyhow::anyhow!("files differ"))
        };
    }

    // ── Download algorithm databases + firmware (no USB needed) ──────────────
    if cli.download_algorithms {
        return run_download_algorithms(&cli);
    }

    // ── Operations that need USB ──────────────────────────────────────────────
    // Firmware update also opens a device left in bootloader mode by an
    // interrupted update — it is the recovery path, not just the cause.
    let mut handle = if cli.firmware_update.is_some() {
        MiniproHandle::open_allowing_bootloader()
    } else {
        MiniproHandle::open()
    }
    .context("failed to open programmer")?;
    // ICSP mode: -i enables ICSP with VCC, -I enables ICSP without VCC.
    // The bitmask (0x80=enable, 0x01=VCC) is sent in begin_transaction.
    if cli.icsp {
        handle.set_icsp(true);
    } else if cli.icsp_no_vcc {
        handle.set_icsp(false);
    }

    // ── Programmer info ───────────────────────────────────────────────────────
    if cli.info {
        println!("{}", handle.info_string());
        return Ok(());
    }

    // ── Presence check ────────────────────────────────────────────────────────
    if cli.presence_check {
        println!(
            "Found {} firmware {}",
            handle.info.model, handle.info.firmware_str
        );
        return Ok(());
    }

    // ── Firmware update (no device / begin_transaction needed) ────────────────
    if let Some(ref fw_path) = cli.firmware_update {
        eprintln!(
            "WARNING: Firmware update is experimental and has not been validated on real hardware."
        );
        eprintln!("Do NOT disconnect the device during the update. Use at your own risk.");
        let fw_data = std::fs::read(fw_path)
            .with_context(|| format!("cannot read firmware file {:?}", fw_path))?;
        eprintln!(
            "Updating firmware from {:?} ({} bytes)...",
            fw_path,
            fw_data.len()
        );
        firmware_update(&mut handle, &fw_data, &mut std::io::stderr(), None)?;
        return Ok(());
    }

    // ── Hardware self-test ────────────────────────────────────────────────────
    if cli.hardware_check {
        if cli.verbose {
            eprintln!("Running hardware self-test...");
        } else {
            eprint!("Running hardware self-test... ");
        }
        hardware_check(&mut handle)?;
        eprintln!("PASS");
        return Ok(());
    }

    // ── SPI autodetect (no device context needed) ────────────────────────────
    if let Some(id_type_opt) = cli.spi_autodetect {
        if cli.part.is_none() {
            let id_type = id_type_opt.unwrap_or(0);
            let db_paths = DatabasePaths::resolve(
                cli.infoic_path.as_deref(),
                cli.logicic_path.as_deref(),
                cli.algorithms_path.as_deref(),
            )?;
            let result = spi_autodetect_and_lookup(&mut handle, &db_paths, id_type)?;
            eprintln!("Autodetecting device (ID:0x{:04X})", result.jedec_id);
            if result.matches.is_empty() {
                if result.jedec_id == 0 {
                    eprintln!("No SPI chip detected.");
                } else {
                    eprintln!("No device found.");
                }
            } else {
                for item in &result.matches {
                    println!("{}", item.name);
                }
                eprintln!("{} device(s) found.", result.matches.len());
            }
            return Ok(());
        }
    }

    // ── Logic IC identify (no device context needed) ────────────────────────
    if cli.logic_identify {
        let pin_count = cli
            .pin_count
            .context("--logic-identify requires --pin-count (8, 14, 16, 20, 24, 28, or 40)")?;
        if ![8, 14, 16, 20, 24, 28, 40].contains(&pin_count) {
            anyhow::bail!(
                "Invalid pin count {pin_count}. Supported values: 8, 14, 16, 20, 24, 28, 40"
            );
        }
        let db_paths = DatabasePaths::resolve(
            cli.infoic_path.as_deref(),
            cli.logicic_path.as_deref(),
            cli.algorithms_path.as_deref(),
        )?;
        let vcc = cli.vcc.as_deref();
        let model = handle.info.model;
        eprintln!("Identifying logic IC (pin count {pin_count})...");
        let pb = ProgressBar::new(0);
        pb.set_style(
            ProgressStyle::with_template("Identifying [{bar:40}] {pos}/{len}  {msg}")
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
        );
        let mut progress = |done: usize, total: usize| {
            if pb.length().unwrap_or(0) != total as u64 {
                pb.set_length(total as u64);
            }
            pb.set_position(done as u64);
        };
        let results = logic_auto_find(
            &mut handle,
            &db_paths,
            pin_count,
            vcc,
            model,
            Some(&mut progress),
        )?;
        pb.finish_and_clear();

        let matches: Vec<_> = results.iter().filter(|r| r.pass).collect();
        if matches.is_empty() {
            eprintln!("No matching logic ICs found.");
        } else {
            for r in &matches {
                println!("{:<20} {}", r.name, r.manufacturer);
            }
            eprintln!("{} match(es) found.", matches.len());
        }
        return Ok(());
    }

    // ── Device required from here on ─────────────────────────────────────────
    let part = cli
        .part
        .as_deref()
        .context("no device specified (-p DEVICE)")?;

    let db_paths = DatabasePaths::resolve(
        cli.infoic_path.as_deref(),
        cli.logicic_path.as_deref(),
        cli.algorithms_path.as_deref(),
    )?;
    let mut device = find_device(&db_paths, part, handle.info.model)?;

    // Database-entry selection warnings (e.g. the TMS2716 wrong-pinout
    // clone) — before overrides, so they fire even when an early return
    // path is taken below.
    for w in device.warnings() {
        eprintln!("Warning: {w}");
    }

    // Capture the database-default VCC code so we can warn if the user
    // overrides it to a value that may produce unreliable results.
    let default_vcc = device.voltages.vcc;
    let is_logic = device.chip_type == minipro_core::device::ChipType::Logic as u32;
    let model = handle.info.model;

    apply_overrides(&mut device, &collect_overrides(&cli), model)?;

    // Warn if VCC was overridden away from the database default.
    if device.voltages.vcc != default_vcc {
        let table = minipro_core::device::vcc_voltage_table(
            model,
            device.chip_type,
            device.flags.custom_protocol,
        );
        let default_name = table
            .and_then(|t| minipro_core::device::voltage_name(t, default_vcc))
            .unwrap_or("?");
        let override_name = table
            .and_then(|t| minipro_core::device::voltage_name(t, device.voltages.vcc))
            .unwrap_or("?");
        eprintln!(
            "WARNING: VCC overridden from {default_name}V to {override_name}V; \
             results may be unreliable for this chip."
        );
        if !is_logic {
            eprintln!(
                "  The database default is {default_name}V. Reading or blank-checking \
                 at a different VCC may produce false results (e.g. all 0xFF)."
            );
        }
    }

    let device = Arc::new(device);

    // Auto-activate ICSP for ICSP-only chips; force ZIF for ZIF-only chips.
    // Matches upstream C minipro main.c logic.
    use minipro_core::device::{MP_ICSP_ONLY, MP_ZIF_ONLY};
    if device.flags.prog_support == MP_ICSP_ONLY {
        handle.set_icsp(true);
        eprintln!("Activating ICSP...");
    } else if device.flags.prog_support == MP_ZIF_ONLY {
        if handle.icsp != 0 {
            eprintln!("Warning: ICSP is not supported by this chip.");
        }
        handle.icsp = 0;
    }

    // Populate db_paths on the handle so begin_transaction can look up
    // T56/T76 FPGA algorithm bitstreams from algorithm.xml.
    handle.db_paths = Some(db_paths.clone());

    // Fail write-side ops on read-only devices before the chip is powered —
    // the bit-bang PROM path has no program/erase capability by design.
    if device.flags.prog_support == minipro_core::device::MP_READ_ONLY
        && (cli.write.is_some() || cli.erase)
    {
        anyhow::bail!(
            "{} is a read-only device — write and erase are not supported",
            device.name
        );
    }

    handle
        .begin_transaction(device.clone())
        .context("begin_transaction failed")?;

    let result = do_operations(&cli, &mut handle, part, &db_paths);

    // Always send end_transaction regardless of success/failure
    let _ = handle.end_transaction();

    result
}

// ── Page type ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum PageType {
    Code,
    Data,
    Config,
    User,
    Calibration,
}

impl PageType {
    /// Returns the protocol page_type byte, or None for pages that use
    /// dedicated protocol commands (config = fuse ops, calibration = special).
    fn as_protocol_page(self) -> Option<u8> {
        match self {
            Self::Code => Some(0x00),
            Self::Data => Some(0x01),
            Self::User => Some(0x02),
            Self::Config | Self::Calibration => None,
        }
    }
}

fn parse_page(s: &str) -> Result<PageType> {
    match s.to_ascii_lowercase().as_str() {
        "0" | "code" => Ok(PageType::Code),
        "1" | "data" => Ok(PageType::Data),
        "2" | "config" => Ok(PageType::Config),
        "3" | "user" => Ok(PageType::User),
        "4" | "calibration" => Ok(PageType::Calibration),
        _ => anyhow::bail!(
            "unknown page type '{s}'; expected: code, data, config, user, calibration, or 0-4"
        ),
    }
}

/// Determine the effective page type, giving `--fuses`/`--uid`/`--lock` priority
/// over `--page` / `-c`.  Errors if more than one shortcut flag is set at once.
fn resolve_page(cli: &Cli) -> Result<PageType> {
    let shortcuts = [
        (cli.fuses, "config", "--fuses"),
        (cli.uid, "user", "--uid"),
        (cli.lock, "config", "--lock"),
    ];
    let active: Vec<&str> = shortcuts
        .iter()
        .filter(|(f, _, _)| *f)
        .map(|(_, _, n)| *n)
        .collect();
    match active.len() {
        0 => parse_page(&cli.page),
        1 => parse_page(shortcuts.iter().find(|(f, _, _)| *f).unwrap().1),
        _ => anyhow::bail!("{} cannot be used together", active.join(", ")),
    }
}

fn do_operations(
    cli: &Cli,
    handle: &mut MiniproHandle,
    _part: &str,
    db_paths: &DatabasePaths,
) -> Result<()> {
    let page = resolve_page(cli)?;
    let proto_page: u8 = page.as_protocol_page().unwrap_or(0x00);

    // ── Reject -x/--skip-id in write/erase mode (upstream parity) ────────────
    // Upstream minipro explicitly forbids skipping the ID check for write and
    // erase actions.  Use -y/--continue-id to warn-but-continue on mismatch.
    if cli.skip_id && (cli.write.is_some() || cli.erase) {
        if cli.continue_id {
            anyhow::bail!(
                "-x / --skip-id is not permitted for write or erase actions.\n\
                 Remove -x / --skip-id from the command; -y / --continue-id\n\
                 is already set and will handle the ID mismatch."
            );
        } else {
            anyhow::bail!(
                "-x / --skip-id is not permitted for write or erase actions.\n\
                 Remove -x / --skip-id from the command. To continue despite a\n\
                 chip ID mismatch, use -y / --continue-id."
            );
        }
    }

    // ── Chip ID ────────────────────────────────────────────────────────────────
    if cli.device_id {
        let device = handle
            .device
            .as_ref()
            .context("no device selected")?
            .clone();
        // begin_transaction is required before get_chip_id on T76 NAND/eMMC
        // devices — it powers the socket adapter, uploads the FPGA bitstream,
        // and sends NAND geometry setup. Without it, READID returns 0x00000000.
        // Matches the C minipro flow where -D falls through to check_chip_id,
        // which calls begin_transaction before get_chip_id.
        handle.protocol.begin_transaction(&handle.usb, &device, 0)?;
        let (_, chip_id) = handle.protocol.get_chip_id(&handle.usb, &device)?;
        handle.protocol.end_transaction(&handle.usb)?;
        println!("Chip ID: {:#010x}", chip_id);
        // Same suggestion as the check gate: on a mismatch against a
        // nonzero expected ID — or an unexpected nonzero ID on a device
        // with no expected value — name what the read ID matches.
        let is_mismatch =
            device.chip_id != 0 && normalize_chip_id(chip_id) != normalize_chip_id(device.chip_id);
        if is_mismatch || (device.chip_id == 0 && chip_id != 0) {
            if let Some(note) = chip_id_mismatch_note(
                db_paths,
                chip_id,
                device.package_details.pin_count,
                handle.info.model,
            ) {
                eprintln!("{note}");
            }
        }
        return Ok(());
    }

    // ── Pin contact check ─────────────────────────────────────────────────────
    // When -z is passed, the pin contact test runs before any operation.
    // If the test fails, the operation is aborted. If no other operation is
    // selected, the test runs standalone and exits. This matches upstream
    // minipro's behavior where -z doubles as both a standalone test and a
    // pre-operation gate (main.c line 3523-3537).
    if cli.pin_check {
        if handle.icsp != 0 {
            eprintln!("Pin test is not supported in ICSP mode.");
            return Ok(());
        }
        // TL866II+ (upstream bit-bang), T48 (0x3E contact bitmap —
        // ported from XGPro USB captures; upstream never implemented
        // it), and T76 (0x3E 32-byte contact bitmap — upstream MR !304
        // captures; plain DIP packages only — the device check happens
        // inside pin_test_t76). Other models return UnsupportedOperation.
        if !matches!(
            handle.info.model,
            ProgrammerModel::Tl866iiPlus | ProgrammerModel::T48 | ProgrammerModel::T76
        ) {
            eprintln!("Pin test is not supported on this programmer model.");
            return Ok(());
        }
        if cli.verbose {
            eprintln!("Running pin contact check...");
        } else {
            eprint!("Running pin contact check... ");
        }
        let result = pin_contact_check(handle, &db_paths.infoic)?;
        if !result.ran() {
            // No contact-test data for this device — pin_contact_check
            // already reported it unavailable; nothing was measured.
        } else if result.bad_pins.is_empty() {
            if cli.verbose {
                eprintln!("Pin test passed.");
            } else {
                eprintln!("OK");
            }
        } else {
            if !cli.verbose {
                eprintln!();
            }
            // Bad pins are device pin numbers; annotate each with the ZIF
            // socket position the user needs to inspect (right-column pins
            // differ on 40-pin sockets, and all of them differ under
            // T56/T76 bottom-justified insertion).
            let spec = minipro_core::zif::zif_spec(handle.info.model);
            let pin_count = handle
                .device()
                .map(|d| d.package_details.pin_count as usize)
                .unwrap_or(0);
            for pin in &result.bad_pins {
                match minipro_core::zif::device_to_zif(&spec, *pin as usize, pin_count) {
                    Some(zif_pin) => {
                        eprintln!("Bad contact on pin: {} (ZIF pin {})", pin, zif_pin)
                    }
                    None => eprintln!("Bad contact on pin: {}", pin),
                }
            }
            // Every expected pin open almost always means no chip is
            // seated — say so rather than implying N bad contacts.
            if result.all_expected_open() {
                eprintln!("All expected pins are open — is a chip seated in the socket?");
            }
            return Err(anyhow::anyhow!(
                "Pin contact test failed: {} bad pin(s)",
                result.bad_pins.len()
            ));
        }
        // Fall through to operation handlers below. If -z is the only flag,
        // no operation blocks match and do_operations returns Ok(()).
    }

    // ── Logic IC test ─────────────────────────────────────────────────────────
    if cli.logic_test {
        let result = logic_ic_test(handle);
        match result {
            Ok(test_result) => {
                // Format the structured result as text, matching the
                // upstream C minipro output format with ANSI colors.
                let formatted = format_logic_test_output(&test_result);
                if let Some(ref out_path) = cli.logicic_out {
                    let mut f = std::fs::File::create(out_path).with_context(|| {
                        format!("cannot create logicic output file '{}'", out_path.display())
                    })?;
                    use std::io::Write;
                    f.write_all(formatted.as_bytes())?;
                } else {
                    print!("{}", formatted);
                }
                if test_result.pass {
                    eprintln!("Logic test successful.");
                } else {
                    eprintln!(
                        "Logic test failed: {} errors encountered.",
                        test_result.errors
                    );
                    std::process::exit(1);
                }
            }
            Err(e) => return Err(e.into()),
        }
        return Ok(());
    }

    // ── Health check (read-only stability test) ──────────────────────────────
    if let Some(passes) = cli.health_check {
        if let Ok(device) = handle.device() {
            let cs = handle.protocol.effective_code_size(device) as usize;
            warn_if_slow(cs, passes, "health-check read");
        }
        warn_volatile_sram(handle.device()?, "health check");
        let passes = (passes as usize).clamp(2, 64);
        const ID_RUNS: usize = 20;
        let pb = ProgressBar::new((ID_RUNS + passes) as u64);
        pb.set_style(
            ProgressStyle::with_template("{msg} {pos}/{len}")
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
        );
        pb.set_message("Health check");
        let mut cb = |done: usize, total: usize| {
            pb.set_length(total as u64);
            pb.set_position(done as u64);
        };
        let reference = match &cli.reference {
            Some(path) => {
                let dev = handle.device()?;
                let size = handle.protocol.effective_code_size(dev) as usize;
                Some(read_file(path, "auto", size, dev.blank_value as u8)?)
            }
            None => None,
        };
        let report = health_check(handle, passes, ID_RUNS, reference.as_deref(), Some(&mut cb))?;
        pb.finish_and_clear();
        print!("{}", format_health_report(&report));
        if let Some(consensus) = &report.consensus {
            if let Some(ref out) = cli.consensus_out {
                std::fs::write(out, consensus)
                    .with_context(|| format!("cannot write consensus dump '{}'", out.display()))?;
                eprintln!("Consensus dump written to {}", out.display());
            } else {
                eprintln!(
                    "Consensus (majority-vote) reconstruction available — re-run with \
                     --consensus-out FILE to save it."
                );
            }
        }
        use minipro_core::HealthVerdict as HV;
        std::process::exit(match report.verdict {
            HV::Stable => 0,
            HV::MarginalId => 2,
            HV::MarginalData => 3,
            HV::Incomplete => 4,
            HV::ReferenceMismatch => 5,
            HV::TransportError => 1,
        });
    }

    // ── SRAM test (powered write+verify for volatile parts) ─────────────────
    // Standalone like --health-check: volatile SRAM has no chip ID to gate
    // on, and the test writes the chip — it must not combine with other ops.
    if cli.sram_test {
        {
            let device = handle.device()?;
            if !device.is_volatile_sram() {
                if device.name.contains("(RW)") {
                    anyhow::bail!(
                        "'{}' is the battery-backed entry for an NVRAM part — if its backup \
                         cell is dead or removed, select the \"(TEST)\" entry to test the raw \
                         SRAM array. Otherwise --sram-test would overwrite stored data.",
                        device.name
                    );
                }
                anyhow::bail!(
                    "'{}' is not a volatile-SRAM device — --sram-test would overwrite its contents",
                    device.name
                );
            }
        }
        let pb = ProgressBar::new(0);
        pb.set_style(
            ProgressStyle::with_template("SRAM test [{bar:40}] {percent}%  {bytes}/{total_bytes}")
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
        );
        let mut cb = |done: usize, total: usize| {
            pb.set_length(total as u64);
            pb.set_position(done as u64);
        };
        let report = sram_test(handle, Some(&mut cb))?;
        pb.finish_and_clear();
        let mut failures = 0usize;
        for p in &report.patterns {
            match &p.mismatch {
                None => eprintln!("  {} — OK", p.name),
                Some((addr, exp, act)) => {
                    failures += 1;
                    eprintln!(
                        "  {} — FAIL at {:#06x}: expected {:#04x}, got {:#04x}",
                        p.name, addr, exp, act
                    );
                }
            }
        }
        eprintln!(
            "SRAM test: {}/{} patterns passed ({} bytes each)",
            report.patterns.len() - failures,
            report.patterns.len(),
            report.bytes
        );
        std::process::exit(if failures == 0 { 0 } else { 2 });
    }

    // ── Chip ID verification (single check before all ops) ───────────────────
    // Upstream minipro has one check_chip_id call in the main flow (main.c
    // line 3563), not per-operation checks.  We do the same here: one check
    // that handles -x (skip), -y (warn + continue), and the default (error).
    if !cli.skip_id
        && (cli.write.is_some() || cli.read.is_some() || cli.erase || cli.verify.is_some())
    {
        match check_chip_id(handle) {
            Ok(()) => {}
            Err(e @ MiniproError::ChipIdMismatch { actual, .. }) => {
                let pin_count = handle
                    .device()
                    .map(|d| d.package_details.pin_count)
                    .unwrap_or(0);
                let note = chip_id_mismatch_note(db_paths, actual, pin_count, handle.info.model);
                if cli.continue_id {
                    eprintln!("WARNING: {e} — continuing");
                    if let Some(ref n) = note {
                        eprintln!("{n}");
                    }
                } else if let Some(n) = note {
                    return Err(anyhow::anyhow!("{e}\n{n}"));
                } else {
                    return Err(e.into());
                }
            }
            Err(e) => return Err(e.into()),
        }
    }

    // ── Erase ─────────────────────────────────────────────────────────────────
    if cli.erase {
        let can_erase = handle.device().map(|d| d.flags.can_erase).unwrap_or(false);
        if can_erase {
            let pb = ProgressBar::new_spinner();
            pb.set_style(
                ProgressStyle::with_template("{spinner} Erasing...")
                    .unwrap_or_else(|_| ProgressStyle::default_spinner()),
            );
            pb.enable_steady_tick(std::time::Duration::from_millis(80));
            let backup = erase_chip(handle)?;
            pb.finish_with_message("Erasing... done.");
            note_calibration_backup(&backup);
        } else {
            eprintln!("This chip does not support electrical erase (use UV light for UV EPROMs).");
        }
    }

    // ── Blank check ───────────────────────────────────────────────────────────
    if cli.blank_check {
        if cli.verbose {
            eprintln!("Checking blank...");
        } else {
            eprint!("Checking blank... ");
        }
        blank_check(handle)?;
        eprintln!("BLANK.");
    }

    // ── Write ─────────────────────────────────────────────────────────────────
    if let Some(ref path) = cli.write {
        // ── Batch mode ───────────────────────────────────────────────────────
        if let Some(batch_count) = cli.batch {
            if page == PageType::Config || page == PageType::Calibration {
                anyhow::bail!("batch mode is not supported for config/calibration pages");
            }

            let count = if batch_count == 0 {
                None
            } else {
                Some(batch_count)
            };

            let size_mismatch = if cli.size_ignore {
                SizeMismatch::Ignore
            } else if cli.size_warn {
                SizeMismatch::Warn
            } else {
                SizeMismatch::Error
            };

            let config = minipro_core::BatchConfig {
                path: path.clone(),
                page: proto_page,
                format: cli.format.clone(),
                size_mismatch,
                skip_blank: cli.skip_blank,
                erase: !cli.no_erase,
                verify: !cli.no_verify,
                count,
                unprotect_before: cli.protect_off,
                protect_after_op: cli.protect_on,
            };

            // ── Parse serial number config (if --serial-start is given) ──────
            let serial_cfg = if let Some(ref start_str) = cli.serial_start {
                let start = parse_u64(start_str)
                    .with_context(|| format!("invalid --serial-start value '{start_str}'"))?;
                let addr_str = cli.serial_addr.as_ref().ok_or_else(|| {
                    anyhow::anyhow!("--serial-addr is required when --serial-start is given")
                })?;
                let address = parse_usize(addr_str)
                    .with_context(|| format!("invalid --serial-addr value '{addr_str}'"))?;
                let cfg = minipro_core::SerialConfig {
                    start,
                    address,
                    width: cli.serial_width,
                    format: minipro_core::SerialFormat::parse(&cli.serial_format)?,
                    endian: minipro_core::SerialEndian::parse(&cli.serial_endian)?,
                    step: cli.serial_step,
                    checksum: minipro_core::SerialChecksum::parse(&cli.serial_checksum)?,
                };
                eprintln!(
                    "Serial: start={}, addr=0x{:X}, width={}, format={:?}, step={}",
                    cfg.start, cfg.address, cfg.width, cfg.format, cfg.step
                );

                // Check for serial overflow before starting the batch
                if let Some((chip, value)) = cfg.check_overflow(count) {
                    return Err(anyhow::anyhow!(
                        "serial overflow: chip {} value 0x{:X} exceeds {}-byte max 0x{:X} — reduce count, lower start, increase width, or decrease step",
                        chip, value, cfg.width, cfg.max_value()
                    ));
                }

                Some(cfg)
            } else {
                None
            };

            let serial_cfg_ref = serial_cfg.as_ref();
            let mut on_ready = |chip_num: usize| -> bool {
                eprint!(
                    "\nInsert chip {} and press Enter (Ctrl+C to abort)... ",
                    chip_num
                );
                let mut line = String::new();
                match std::io::stdin().read_line(&mut line) {
                    Ok(0) => false, // EOF — abort
                    Ok(_) => true,
                    Err(_) => false,
                }
            };
            let mut on_patch_buffer = |chip_num: usize, buf: &mut Vec<u8>| {
                if let Some(sc) = serial_cfg_ref {
                    let value = sc.value_for_chip(chip_num);
                    match minipro_core::patch_serial(buf, sc, chip_num) {
                        Ok(()) => {
                            eprintln!(
                                "  Chip {}: serial = 0x{:0>width$X}",
                                chip_num,
                                value,
                                width = sc.width * 2
                            );
                        }
                        Err(e) => {
                            eprintln!("  Chip {}: serial patch failed: {}", chip_num, e);
                        }
                    }
                }
            };
            let mut callbacks = minipro_core::BatchCallbacks {
                on_progress: None,
                on_chip_complete: None,
                on_ready: Some(&mut on_ready),
                on_patch_buffer: if serial_cfg_ref.is_some() {
                    Some(&mut on_patch_buffer)
                } else {
                    None
                },
            };

            eprintln!(
                "Batch mode: programming {} chip(s) with {}",
                count
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "unlimited".into()),
                path.display()
            );

            let summary = minipro_core::batch_write(handle, &config, &mut callbacks)?;

            eprintln!("\n{}", "─".repeat(40));
            eprintln!(
                "Batch complete: {} programmed, {} passed, {} failed{}",
                summary.total,
                summary.passed,
                summary.failed,
                if summary.aborted { " (aborted)" } else { "" }
            );

            for r in &summary.results {
                if r.success {
                    eprintln!("  Chip {}: PASS", r.chip_number);
                } else if let Some(ref err) = r.error {
                    eprintln!("  Chip {}: FAIL — {}", r.chip_number, err);
                }
            }

            return Ok(());
        }

        if page == PageType::Config {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read config file {:?}", path))?;
            let values = parse_fuse_file(&text)?;
            write_fuses(handle, &values)?;
            eprintln!("Config written.");
        } else if page == PageType::Calibration {
            anyhow::bail!("calibration page is read-only");
        } else {
            // Read the input file before touching the chip: a missing or
            // unreadable file must fail fast, not erase the device first.
            let (buf, size_mismatch) = {
                let device = handle.device()?.clone();
                let code_size = handle.protocol.effective_code_size(&device) as usize;
                let size = match proto_page {
                    0x01 => device.data_memory_size as usize,
                    _ => code_size,
                };
                let buf = read_file(path, &cli.format, size, device.blank_value as u8)?;
                let size_mismatch = if cli.size_ignore {
                    SizeMismatch::Ignore
                } else if cli.size_warn {
                    SizeMismatch::Warn
                } else {
                    SizeMismatch::Error
                };
                (buf, size_mismatch)
            };

            // ── Validate everything that can fail the write BEFORE any erase ──
            // Historically the size-mismatch check lived inside the write
            // operation, downstream of the auto-erase — a failing write left
            // the chip erased but unwritten. All write-failing validation now
            // happens here, before the hardware is touched destructively.
            if cli.length.is_some() {
                anyhow::bail!(
                    "--length is not meaningful for write — the file length determines the write (use --offset to place it, or truncate the file first)"
                );
            }
            let write_offset = match &cli.offset {
                Some(o) => parse_size(o)?,
                None => 0,
            };
            // The CLI parses the file itself and passes raw bytes to
            // write_chip_bytes, so the core never sees the format — the
            // hex+offset rejection must happen here. Hex formats carry
            // their own zero-based addresses that do not compose with
            // device write offsets.
            if write_offset > 0
                && matches!(
                    minipro_core::operations::effective_format(&cli.format, path),
                    "ihex" | "srec" | "jedec"
                )
            {
                anyhow::bail!(
                    "--offset is binary-only: hex formats carry their own zero-based addresses that do not compose with device write offsets — write as binary"
                );
            }
            {
                let device = handle.device()?.clone();
                let code_size = handle.protocol.effective_code_size(&device) as usize;
                let dev_size = match proto_page {
                    0x01 => device.data_memory_size as usize,
                    _ => code_size,
                };
                if write_offset >= dev_size {
                    anyhow::bail!(
                        "--offset {write_offset:#x} is at or beyond the device size {dev_size:#x}"
                    );
                }
                // Bail only on the hard-error case; the Warn/Notice output is
                // produced inside the write operation itself (it runs the
                // same shared check) so it is not printed twice.
                if let Err(e) = minipro_core::operations::check_write_size(
                    buf.len(),
                    dev_size - write_offset,
                    write_offset,
                    "buffer",
                    size_mismatch,
                ) {
                    anyhow::bail!(e);
                }
            }

            // Cost note before the slow part begins. The write transfers the
            // file rounded to device transfer granularity, and auto-verify
            // re-reads the same placement — two passes unless suppressed.
            warn_if_slow(buf.len(), if cli.no_verify { 1 } else { 2 }, "write");

            // ── Protect off (before erase/write) ──────────────────────────────
            // T76 + off_protect_before: auto-unprotect regardless of -u flag.
            // The firmware needs this before erase for protected parallel-NOR.
            // Non-T76: only unprotect if -u flag AND off_protect_before.
            let off_protect = handle
                .device()
                .map(|d| d.flags.off_protect_before)
                .unwrap_or(false);
            let is_t76 = handle.info.model == ProgrammerModel::T76;
            if off_protect && (is_t76 || cli.protect_off) {
                eprint!("Protect off... ");
                handle.protocol.protect_off(&handle.usb)?;
                eprintln!("OK");
                // T76 needs a transaction reset after protect_off for the
                // change to take effect before erase.
                if is_t76 {
                    let device_arc = handle
                        .device
                        .clone()
                        .expect("device is set during an active transaction");
                    handle.end_transaction()?;
                    handle.begin_transaction(device_arc)?;
                }
            }

            // Warning if chip may be write-protected and user didn't request unprotect.
            if off_protect && !cli.protect_off && !is_t76 {
                eprintln!(
                    "Note: This chip may be write-protected. Use -u to unprotect before writing."
                );
            }

            // Auto-erase before write (unless suppressed or chip doesn't
            // support electrical erase — e.g. UV EPROMs).
            if !cli.no_erase {
                let can_erase = handle.device().map(|d| d.flags.can_erase).unwrap_or(false);
                if can_erase {
                    let pb = ProgressBar::new_spinner();
                    pb.set_style(
                        ProgressStyle::with_template("{spinner} Erasing...")
                            .unwrap_or_else(|_| ProgressStyle::default_spinner()),
                    );
                    pb.enable_steady_tick(std::time::Duration::from_millis(80));
                    let backup = erase_chip(handle)?;
                    pb.finish_with_message("Erasing... done.");
                    note_calibration_backup(&backup);
                    // The firmware requires a transaction reset after erase before
                    // writing (same as the C reference: end_transaction then
                    // begin_transaction).
                    let device_arc = handle
                        .device
                        .clone()
                        .expect("device is set during an active transaction");
                    handle.end_transaction()?;
                    handle.begin_transaction(device_arc)?;
                }
            }

            let pb = ProgressBar::new(0);
            pb.set_style(
                ProgressStyle::with_template(
                    "Writing  [{bar:40}] {percent}%  {bytes}/{total_bytes}",
                )
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
            );
            let stats = write_chip_bytes(
                handle,
                buf,
                proto_page,
                size_mismatch,
                cli.skip_blank,
                write_offset,
                Some(&mut |done, total| {
                    pb.set_length(total as u64);
                    pb.set_position(done as u64);
                }),
            )?;
            pb.finish_and_clear();
            let src_label = if path.to_str() == Some("-") {
                "stdin".to_string()
            } else {
                format!("{:?}", path)
            };
            eprintln!(
                "Written {}  ({} bytes, CRC-32: {:#010x})",
                src_label, stats.bytes, stats.crc32
            );

            if !cli.no_ovc_check {
                check_ovc(handle)?;
            }

            // C write_page_file does end_transaction + begin_transaction between
            // write and verify so the firmware flushes/commits written data.
            // Volatile SRAM has no flush semantics — writes latch on the
            // WE pulse — and the repower would drop the data verify is about to
            // read, so the boundary is skipped for it (the GUI and TUI already
            // run write→verify in one powered session for all devices).
            {
                let device_arc = handle.device.clone().expect("device set");
                if !device_arc.is_volatile_sram() {
                    handle.end_transaction()?;
                    handle.begin_transaction(device_arc)?;
                }
            }

            // Auto-verify after write (unless suppressed)
            if !cli.no_verify {
                let pb = ProgressBar::new(0);
                pb.set_style(
                    ProgressStyle::with_template(
                        "Verifying [{bar:40}] {percent}%  {bytes}/{total_bytes}",
                    )
                    .unwrap_or_else(|_| ProgressStyle::default_bar()),
                );
                // Verify covers the same placement the write used: file
                // byte 0 compares against the device byte at the write
                // offset. The file length (rounded up exactly as the write
                // rounds) determines the coverage.
                let verify_range = if write_offset > 0 {
                    let dev = handle.device()?.clone();
                    let cs = handle.protocol.effective_code_size(&dev) as usize;
                    let dsize = match proto_page {
                        0x01 => dev.data_memory_size as usize,
                        _ => cs,
                    };
                    Some(write_offset..dsize)
                } else {
                    None
                };
                verify_chip(
                    handle,
                    path,
                    proto_page,
                    &cli.format,
                    verify_range,
                    Some(&mut |done, total| {
                        pb.set_length(total as u64);
                        pb.set_position(done as u64);
                    }),
                )?;
                pb.finish_and_clear();
                eprintln!("Verified OK.");
            }

            // ── Protect on (after write + verify) ─────────────────────────────
            // Only if -P flag AND protect_after flag are both set.
            let protect_after = handle
                .device()
                .map(|d| d.flags.protect_after)
                .unwrap_or(false);
            if cli.protect_on && protect_after {
                eprint!("Protect on...");
                handle.protocol.protect_on(&handle.usb)?;
                eprintln!("OK");
            } else if protect_after && !cli.protect_on {
                eprintln!("Note: Use -P if you want to write-protect this chip.");
            }
        }
    }

    // ── Read ──────────────────────────────────────────────────────────────────
    if let Some(ref path) = cli.read {
        if page == PageType::Config {
            let values = read_fuses(handle)?;
            let mut text = String::new();
            for fv in &values {
                text.push_str(&format!(
                    "{}={}\n",
                    fv.name,
                    format_fuse_value(fv.value, fuse_value_item_size(handle, &fv.name))
                ));
            }
            std::fs::write(path, &text)
                .with_context(|| format!("cannot write config file {:?}", path))?;
            eprintln!("Config saved to {:?}", path);
        } else if page == PageType::Calibration {
            let calib = read_chip_calibration(handle)?;
            if calib.is_empty() {
                anyhow::bail!(
                    "no backup calibration data recoverable for this device                      (baseline osccal_save PICs only; midrange 12F629/675 unsupported)"
                );
            }
            std::fs::write(path, &calib)
                .with_context(|| format!("cannot write calibration file {:?}", path))?;
            eprintln!(
                "Backup factory calibration (config-memory copy, survives erase) saved to {:?}: {}",
                path,
                calib
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        } else {
            warn_volatile_sram(handle.device()?, "read");
            let pb = ProgressBar::new(0);
            pb.set_style(
                ProgressStyle::with_template(
                    "Reading  [{bar:40}] {percent}%  {bytes}/{total_bytes}",
                )
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
            );
            let (range, dsize) = {
                let dev = handle.device()?.clone();
                let cs = handle.protocol.effective_code_size(&dev) as usize;
                let dsize = match proto_page {
                    0x01 => dev.data_memory_size as usize,
                    _ => cs,
                };
                (resolve_range(&cli.offset, &cli.length, dsize)?, dsize)
            };
            warn_if_slow(
                match &range {
                    Some(r) => r.end - r.start,
                    None => dsize,
                },
                1,
                "read",
            );
            let stats = read_chip(
                handle,
                path,
                proto_page,
                &cli.format,
                range,
                Some(&mut |done, total| {
                    pb.set_length(total as u64);
                    pb.set_position(done as u64);
                }),
            )?;
            pb.finish_and_clear();
            let dst_label = if path.to_str() == Some("-") {
                "stdout".to_string()
            } else {
                format!("{:?}", path)
            };
            eprintln!(
                "Saved {}  ({} bytes, CRC-32: {:#010x})",
                dst_label, stats.bytes, stats.crc32
            );

            if !cli.no_ovc_check {
                check_ovc(handle)?;
            }
        }
    }

    // ── Verify ────────────────────────────────────────────────────────────────
    if let Some(ref path) = cli.verify {
        if matches!(page, PageType::Config | PageType::Calibration) {
            anyhow::bail!(
                "verify is not supported for the '{}' page; use -r to read and compare manually",
                cli.page
            );
        }
        warn_volatile_sram(handle.device()?, "verify");
        let pb = ProgressBar::new(0);
        pb.set_style(
            ProgressStyle::with_template("Verifying [{bar:40}] {percent}%  {bytes}/{total_bytes}")
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
        );
        let (range, dsize) = {
            let dev = handle.device()?.clone();
            let cs = handle.protocol.effective_code_size(&dev) as usize;
            let dsize = match proto_page {
                0x01 => dev.data_memory_size as usize,
                _ => cs,
            };
            (resolve_range(&cli.offset, &cli.length, dsize)?, dsize)
        };
        // Verify is a full device read of the covered range.
        warn_if_slow(
            match &range {
                Some(r) => r.end - r.start,
                None => dsize,
            },
            1,
            "verify",
        );
        verify_chip(
            handle,
            path,
            proto_page,
            &cli.format,
            range,
            Some(&mut |done, total| {
                pb.set_length(total as u64);
                pb.set_position(done as u64);
            }),
        )?;
        pb.finish_and_clear();
        eprintln!("Verified OK.");
    }

    // ── Read fuses ────────────────────────────────────────────────────────────
    if let Some(ref out_path) = cli.read_fuses {
        let values = read_fuses(handle)?;
        let mut text = String::new();
        for fv in &values {
            text.push_str(&format!(
                "{}={}\n",
                fv.name,
                format_fuse_value(fv.value, fuse_value_item_size(handle, &fv.name))
            ));
        }
        match out_path {
            Some(path) => {
                std::fs::write(path, &text)?;
                eprintln!("Fuses written to {:?}", path);
            }
            None => print!("{text}"),
        }
    }

    // ── Write fuses ───────────────────────────────────────────────────────────
    if let Some(ref path) = cli.write_fuses {
        let text = std::fs::read_to_string(path)?;
        let values = parse_fuse_file(&text)?;
        write_fuses(handle, &values)?;
        eprintln!("Fuses written.");
    }

    // ── SPI status register ───────────────────────────────────────────────────
    if cli.spi_status || cli.spi_status_write.is_some() {
        if handle.device()?.protocol_id != minipro_core::operations::SPI_NOR_PROTOCOL_ID {
            anyhow::bail!(
                "--spi-status is only supported for 25-series SPI NOR devices \
                 (this chip uses protocol {:#04x})",
                handle.device()?.protocol_id
            );
        }
        let sr = if let Some(ref raw) = cli.spi_status_write {
            let value = parse_u8(raw).with_context(|| {
                format!("invalid --spi-status-write byte '{raw}' (use 0xNN for hex)")
            })?;
            eprint!("Writing SPI status register {value:#04x}... ");
            let readback = minipro_core::spi_status_write(handle, value)?;
            eprintln!("done, verify passed.");
            readback
        } else {
            minipro_core::spi_status_read(handle)?
        };
        print_spi_status(&sr);
    }

    // ── SPI autodetect ────────────────────────────────────────────────────────
    if let Some(id_type_opt) = cli.spi_autodetect {
        let id_type = id_type_opt.unwrap_or(0);
        let result = spi_autodetect_and_lookup(handle, db_paths, id_type)?;
        eprintln!("Autodetecting device (ID:0x{:04X})", result.jedec_id);
        if result.matches.is_empty() {
            if result.jedec_id == 0 {
                eprintln!("No SPI chip detected.");
            } else {
                eprintln!("No device found.");
            }
        } else {
            for item in &result.matches {
                println!("{}", item.name);
            }
            eprintln!("{} device(s) found.", result.matches.len());
        }
    }

    Ok(())
}

// ── Device info printer ───────────────────────────────────────────────────────

fn fmt_bytes(n: u32) -> String {
    if n == 0 {
        return "0 bytes".to_string();
    }
    if n % (1024 * 1024) == 0 {
        format!("{} MB ({} bytes)", n / (1024 * 1024), n)
    } else if n % 1024 == 0 {
        format!("{} KB ({} bytes)", n / 1024, n)
    } else {
        format!("{} bytes", n)
    }
}

/// Standalone reads/verifies/health-checks on volatile SRAM ("(TEST)"
/// protocol class) return the chip's power-on signature, not stored data —
/// the chip is unpowered before the op begins.  `(TEST)` entries are the
/// test-profile variant of battery-backed parts and get the "(RW)" pointer.
fn warn_volatile_sram(dev: &minipro_core::Device, op: &str) {
    if !dev.is_volatile_sram() {
        return;
    }
    eprintln!(
        "Warning: {} is volatile SRAM — a standalone {op} returns the chip's \
         power-on signature, not stored data. Use write+verify to test.",
        dev.name
    );
    if dev.name.contains("(TEST)") {
        eprintln!(
            "Note: battery-backed part — if its backup cell is live, the \"(RW)\" entry is the better choice."
        );
    }
}

fn print_device_info(dev: &minipro_core::Device, model: Option<ProgrammerModel>) {
    println!("Device:       {}", dev.name);
    println!("Code memory:  {}", fmt_bytes(dev.code_memory_size));
    if dev.data_memory_size > 0 {
        println!("Data memory:  {}", fmt_bytes(dev.data_memory_size));
    }
    if dev.data_memory2_size > 0 {
        println!("Data memory2: {}", fmt_bytes(dev.data_memory2_size));
    }
    if dev.page_size > 0 {
        println!("Page size:    {} bytes", dev.page_size);
    }
    if dev.pages_per_block > 0 {
        println!("Pages/block:  {}", dev.pages_per_block);
    }
    if dev.chip_id != 0 {
        println!(
            "Chip ID:      {:#010x} ({} byte{})",
            dev.chip_id,
            dev.chip_id_bytes_count,
            if dev.chip_id_bytes_count == 1 {
                ""
            } else {
                "s"
            }
        );
    }
    println!("Protocol ID:  {:#04x}", dev.protocol_id);

    let icsp_class = dev.package_details.icsp;
    if icsp_class != 0 {
        // Same reference string upstream C minipro prints.
        println!("ICSP:         ICP{icsp_class:03}.JPG");
        match model {
            Some(m) => match minipro_core::icsp::icsp_wiring(m, icsp_class) {
                Some(w) => print_icsp_wiring(m, w),
                None => println!("              (no verified ICSP wiring diagram for {m} yet)"),
            },
            None => println!("              (pass --programmer MODEL for a wiring diagram)"),
        }
    }

    print_zif_placement(dev, model);
}

/// Print a one-line ZIF insertion hint for direct-DIP devices.  Skipped
/// for ICSP-only devices, which never sit in the socket; adapter-based
/// packages get a note instead of a position.
fn print_zif_placement(dev: &minipro_core::Device, model: Option<ProgrammerModel>) {
    use minipro_core::device::MP_ICSP_ONLY;
    use minipro_core::zif;

    let pin_count = dev.package_details.pin_count as usize;
    if dev.flags.prog_support == MP_ICSP_ONLY {
        return;
    }
    // Same rule as the GUI diagram: the @ suffix is authoritative —
    // package_details can't distinguish SOP/TSSOP/etc. (adapter index is
    // 0 for some adapter packages) — bare names fall back to the PLCC
    // flag, matching package_type_name() in the GUI.
    let suffix = dev.name.split('@').nth(1).map(str::to_ascii_uppercase);
    let is_dip = match &suffix {
        Some(s) => s.starts_with("DIP"),
        None => !dev.package_details.plcc,
    };
    if !is_dip {
        let pkg = suffix.unwrap_or_else(|| format!("PLCC{pin_count}"));
        println!("ZIF placement: {pkg} requires an adapter — no direct-socket position");
        return;
    }
    let Some(model) = model else {
        println!("ZIF placement: (pass --programmer MODEL for insertion position)");
        return;
    };
    let spec = zif::zif_spec(model);
    let occupied = zif::occupied_zif_pins(&spec, pin_count);
    if occupied.is_empty() {
        return;
    }
    let pin1 = zif::device_to_zif(&spec, 1, pin_count).unwrap_or(0);
    if occupied.len() == spec.pins {
        println!(
            "ZIF placement ({model}): DIP-{pin_count} fills the socket \
             (chip pin 1 at ZIF pin {pin1})"
        );
        return;
    }
    // `occupied` is device-order: left column pins first, then right —
    // each a contiguous range.
    let (left, right) = occupied.split_at(pin_count / 2);
    let range = |r: &[usize]| {
        if r.len() == 1 {
            format!("{}", r[0])
        } else {
            format!("{}-{}", r[0], r[r.len() - 1])
        }
    };
    let end = match spec.insertion {
        zif::ZifInsertion::Top => "top",
        zif::ZifInsertion::Bottom => "bottom",
    };
    println!(
        "ZIF placement ({model}): {end} of socket — occupies ZIF {} + {} \
         (chip pin 1 at ZIF pin {pin1})",
        range(left),
        range(right)
    );
}

/// Render an ASCII wiring table: header pin → signal → chip pin (or signal
/// name for generic MCU targets where `numbered` is false).
fn print_icsp_wiring(model: ProgrammerModel, w: &minipro_core::icsp::IcspWiring) {
    println!("ICSP wiring ({model}) — {}:", w.title);
    for wire in w.wires {
        let label = w
            .chip_labels
            .get(wire.chip_pin as usize - 1)
            .copied()
            .unwrap_or("");
        if w.numbered {
            println!(
                "  header pin {:>2}  {:<10} → chip pin {:>2}  {}",
                wire.header_pin, wire.signal, wire.chip_pin, label
            );
        } else {
            println!(
                "  header pin {:>2}  {:<10} → {}",
                wire.header_pin, wire.signal, label
            );
        }
    }
    for note in w.notes {
        println!("  note: {note}");
    }
}

// ── Fuse file parser ──────────────────────────────────────────────────────────
// Each non-blank, non-comment line must have the form `NAME=VALUE` where
// VALUE is a decimal or `0x`-prefixed hex integer.

/// Get the fuse element size (1 or 2 bytes) from the handle's device config.
/// PIC configs use 2-byte elements; all others use 1-byte.
fn fuse_element_size_from_handle(handle: &MiniproHandle) -> usize {
    handle
        .device()
        .ok()
        .and_then(|d| d.config.as_ref())
        .and_then(|c| match c {
            minipro_core::device::ChipConfig::Mcu(fc) => {
                Some(minipro_core::operations::fuse_element_size(&fc.name))
            }
            _ => None,
        })
        .unwrap_or(1)
}

/// Element width for a single config-file entry. `user_idN` rows follow
/// the chip's data organization (upstream's `data_org ? 2 : 1`), which can
/// differ from the fuse element size — AVR fuses are 1 byte while the same
/// chip's user ids are 16-bit words.
fn fuse_value_item_size(handle: &MiniproHandle, name: &str) -> usize {
    if name.starts_with("user_id") {
        if let Ok(dev) = handle.device() {
            return minipro_core::operations::uid_element_size(dev);
        }
    }
    fuse_element_size_from_handle(handle)
}

/// Format a fuse value as hex, using 2 digits for 1-byte elements and 4 digits
/// for 2-byte elements (PIC config words).
fn format_fuse_value(value: u16, element_size: usize) -> String {
    if element_size == 2 {
        format!("{:#06x}", value)
    } else {
        format!("{:#04x}", value)
    }
}

/// Print the SPI status register with a best-effort bit decode. The names
/// follow the common 25-series SR1 layout (Winbond-style BP0–BP2 in bits
/// 2–4); parts like the MX25L8006E extend BP through bit 5 and name bit 7
/// SRWD — the datasheet is authoritative.
fn print_spi_status(bytes: &[u8]) {
    if bytes.is_empty() {
        println!("SPI status register: (no data reported by this programmer/chip)");
        return;
    }
    let sr = bytes[0];
    let mut bits = String::new();
    for i in (0..8).rev() {
        let name = minipro_core::SPI_SR1_BIT_NAMES[i];
        let set = sr & (1 << i) != 0;
        let ro = minipro_core::SPI_SR1_READ_ONLY & (1 << i) != 0;
        bits.push_str(&format!(
            "{name}={}{}{}",
            u8::from(set),
            if ro { "(RO)" } else { "" },
            if i == 0 { "" } else { "  " }
        ));
    }
    println!("SPI status register: {sr:#04x}");
    println!("  {bits}");
    if sr & 0x7c != 0 {
        println!("  -> block-protect bits set: the chip may refuse erase/write");
    }
    if bytes.len() > 1 {
        println!(
            "  additional bytes: {}",
            bytes[1..]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}

fn parse_fuse_file(text: &str) -> anyhow::Result<Vec<FuseValue>> {
    let mut values = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, raw) = line.split_once('=').ok_or_else(|| {
            anyhow::anyhow!(
                "fuse file line {}: expected NAME=VALUE, got {:?}",
                lineno + 1,
                line
            )
        })?;
        let raw = raw.trim();
        let value = if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
            u16::from_str_radix(hex, 16).map_err(|_| {
                anyhow::anyhow!("fuse file line {}: invalid hex value {:?}", lineno + 1, raw)
            })?
        } else {
            raw.parse::<u16>().map_err(|_| {
                anyhow::anyhow!(
                    "fuse file line {}: invalid decimal value {:?}",
                    lineno + 1,
                    raw
                )
            })?
        };
        values.push(FuseValue {
            name: name.trim().to_string(),
            value,
        });
    }
    Ok(values)
}

// ── Man page generation ───────────────────────────────────────────────────────

/// Apply `-o KEY=VALUE` overrides to a device before `begin_transaction`.
///
/// Supported keys:
/// - `vpp=V`   — VPP programming voltage (e.g. `"12.0"`)
/// - `vdd=V`   — VDD write voltage (e.g. `"5.0"`)
/// - `vcc=V`   — VCC verify voltage (e.g. `"3.3"`); for logic ICs this sets the
///   logic-test supply voltage (valid: 1.8, 2.5, 3.3, 5)
/// - `pulse=N` — write pulse delay in microseconds (0–65535)
/// - `spi_clock=N` — SPI clock index (raw u8)
/// - `address=N`   — I²C slave address (0–255)
/// - `ovc_level=N` — VCC over-current trip level 0–9 (0 = firmware default;
///   T48/T56/TL866II+/T76 only — raises the trip point for in-circuit work)
///
/// Voltage names are validated against the firmware encoding table for the
/// connected programmer model (see `vcc_voltage_table`/`vpp_voltage_table` in
/// minipro-core).
///
/// Merge individual long-form override flags (--vpp, --vcc, etc.) with any
/// `-o KEY=VALUE` entries into a single list for `apply_overrides`.
fn collect_overrides(cli: &Cli) -> Vec<String> {
    let mut all = cli.overrides.clone();
    if let Some(ref v) = cli.vpp {
        all.push(format!("vpp={v}"));
    }
    if let Some(ref v) = cli.vcc {
        all.push(format!("vcc={v}"));
    }
    if let Some(ref v) = cli.vdd {
        all.push(format!("vdd={v}"));
    }
    if let Some(ref v) = cli.pulse {
        all.push(format!("pulse={v}"));
    }
    if let Some(ref v) = cli.spi_clock {
        all.push(format!("spi_clock={v}"));
    }
    if let Some(ref v) = cli.address {
        all.push(format!("address={v}"));
    }
    all
}

fn apply_overrides(
    device: &mut minipro_core::device::Device,
    overrides: &[String],
    model: ProgrammerModel,
) -> Result<()> {
    use minipro_core::device::{
        lookup_voltage, vcc_voltage_table, voltage_table_names, vpp_voltage_table,
    };

    for raw in overrides {
        let (key, value) = raw
            .split_once('=')
            .with_context(|| format!("invalid override '{raw}': expected KEY=VALUE"))?;
        let key = key.to_ascii_lowercase();
        match key.as_str() {
            // Voltage overrides use the per-model firmware encoding tables
            // from upstream database.c.  Logic ICs only support vcc, from the
            // 4-entry logic table (1.8/2.5/3.3/5 V).
            key @ ("vpp" | "vdd" | "vcc") => {
                let is_logic =
                    device.chip_type == minipro_core::device::ChipType::Logic as u32;
                let table = match key {
                    "vpp" => {
                        vpp_voltage_table(model, device.chip_type, device.flags.custom_protocol)
                    }
                    // vdd shares the VCC table, but logic ICs only support vcc
                    // (upstream has no vdd table for logic devices).
                    "vdd" if is_logic => None,
                    _ => vcc_voltage_table(model, device.chip_type, device.flags.custom_protocol),
                }
                .with_context(|| {
                    if is_logic {
                        format!(
                            "'{key}' is not applicable to logic ICs; only 'vcc' is supported \
                             (valid values: {})",
                            voltage_table_names(minipro_core::device::LOGIC_VCC_VOLTAGES)
                        )
                    } else {
                        format!("'{key}' override is not supported for this device on {model}")
                    }
                })?;
                let code = lookup_voltage(table, value).with_context(|| {
                    format!(
                        "invalid {key} voltage '{value}'; valid values: {}",
                        voltage_table_names(table)
                    )
                })?;
                match key {
                    "vpp" => device.voltages.vpp = code,
                    "vdd" => device.voltages.vdd = code,
                    _ => device.voltages.vcc = code,
                }
            }
            "pulse" => {
                let n: u32 = value
                    .parse()
                    .with_context(|| format!("invalid pulse value '{value}': expected integer 0–65535"))?;
                anyhow::ensure!(n <= 65535, "pulse value {n} out of range (max 65535)");
                device.pulse_delay = n;
            }
            "spi_clock" => {
                let n: u8 = value
                    .parse()
                    .with_context(|| format!("invalid spi_clock value '{value}': expected integer 0–255"))?;
                device.spi_clock = n;
            }
            "address" => {
                let n: u8 = if let Some(hex) = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")) {
                    u8::from_str_radix(hex, 16)
                        .with_context(|| format!("invalid address value '{value}': expected hex like 0xA0"))?
                } else {
                    value
                        .parse()
                        .with_context(|| format!("invalid address value '{value}': expected integer 0–255 or hex 0xNN"))?
                };
                device.i2c_address = n;
            }
            "ovc_level" => {
                let n: u8 = value.parse().with_context(|| {
                    format!("invalid ovc_level value '{value}': expected integer 0–9")
                })?;
                anyhow::ensure!(n <= 9, "ovc_level value {n} out of range (max 9)");
                device.ovc_level = n;
            }
            other => anyhow::bail!(
                "unknown override key '{other}'; valid keys: vpp, vdd, vcc, pulse, spi_clock, address, ovc_level"
            ),
        }
    }
    Ok(())
}

fn generate_man_page() -> Result<()> {
    use std::io::Write;

    let cmd = Cli::command();
    let man = Man::new(cmd).date("2026-05-18");

    let mut out = std::io::stdout();

    // Auto-generated sections: title, name, synopsis, description, options.
    man.render_title(&mut out)?;
    man.render_name_section(&mut out)?;
    man.render_synopsis_section(&mut out)?;
    man.render_description_section(&mut out)?;
    man.render_options_section(&mut out)?;

    // Extended sections adapted from the upstream DavidGriffith/minipro man page.
    out.write_all(
        br#"
.SH NOTES ON FILE FORMATS
If the
.B \-\-format
option is not used when reading, the resulting file will be saved as a
raw binary file.
.P
If the ihex format is chosen and the data size is 64 kilobytes or smaller,
the file will be saved in ihex8 format.
If the data size exceeds 64 kilobytes, the ihex32 format is used.
.P
When writing chips, the format is automatically detected.
It is therefore not necessary to use the
.B \-\-format
option.

.SH NOTES ON MEMORY TYPES
The
.B \-\-page
option selects which memory region to operate on:
.TP
.B \-\-page 0
Code (flash/ROM) memory \(em the default.
.TP
.B \-\-page 1
Data (EEPROM) memory, where available.
.P
When
.B \-\-page
is omitted,
.B \-r
reads code memory and
.B \-w
writes code memory.
.P
Fuse and configuration bits are handled separately via
.B \-\-read\-fuses
and
.B \-\-write\-fuses .
.P
The following shorthand options select a named page without specifying a number:
.TP
.B \-\-fuses
Equivalent to
.BR "\-\-page config" .
Selects the fuse/configuration byte region.
.TP
.B \-\-uid
Equivalent to
.BR "\-\-page user" .
Selects the user/UID byte region (where available).
.TP
.B \-\-lock
Equivalent to
.BR "\-\-page config" .
Selects the lock-bit region.
Only one of
.BR \-\-fuses ", " \-\-uid ", " \-\-lock ", or " \-\-page
may be used at a time.

.SH DATABASE FILES
.I minipro
reads chip definitions from three XML files:
.TP
.B infoic.xml
Chip database (MCUs, memory chips, etc.).
.TP
.B logicic.xml
Logic IC database (for logic IC testing with
.BR \-\-logic\-test ).
.TP
.B algorithm.xml
FPGA bitstream algorithm descriptions (T56/T76 only).
.P
File paths can be overridden explicitly with
.BR \-\-infoic\-path ,
.BR \-\-logicic\-path ,
and
.BR \-\-algorithms .
Otherwise, files are searched in the following order:
.RS
.IP 1. 4
Current working directory.
.IP 2. 4
Directory containing the
.I minipro
executable.
.IP 3. 4
.B MINIPRO_HOME
environment variable.
.IP 4. 4
.B %PROGRAMDATA%\\eminipro\\e
(Windows) or
.B /usr/share/minipro/
(Unix).
.RE

.SH ALGORITHMS
The
.B \-\-algorithms
option specifies the path to
.IR algorithm.xml ,
which describes the FPGA bitstream algorithms used by the T56 and T76 programmers.
This file is only required for devices that use algorithm-based programming;
it is ignored for all other programmer models.
If not specified, the file is searched in the same four locations as
.I infoic.xml
(see
.B DATABASE FILES
above).

.SH UPDATING FIRMWARE
Firmware update files can be obtained from the manufacturer's website:
.nf
.B http://www.xgecu.com/en/
.fi
.P
For the TL866A/CS, use the "update.dat" file.
.P
For the TL866II+ and T48, use the "UpdateII.dat" file.
.P
For the T76, use the "updateT76.dat" file.

.SH EXAMPLES
.TP
.B minipro \-p ATMEGA48 \-D
Read the chip ID from the device inserted in the ZIF socket.
The
.B \-p
option is required because the programmer must configure socket voltages and
pin mapping before it can issue the ID read sequence.
.TP
.B minipro \-p ATMEGA48 \-r atmega48.bin
Read the contents of an ATmega48 into a file.
.TP
.B minipro \-p ATMEGA48 \-w atmega48.bin
Write the contents of a file to an ATmega48.
.TP
.B minipro \-p \(dqAT29C256@DIP28\(dq \-w foobar.bin
Write to an AT29C256 EEPROM.
Remember to put quotes around device names containing the @ sign.
.TP
.B minipro \-p \(dqW25Q128@SOIC8\(dq \-r flash.bin
Read a 16 MiB SPI NOR flash chip.
.TP
.B minipro \-p 7404 \-\-logic\-test
Check whether a 74(LS/HC/...)04 hex NOT gate chip works correctly.
.TP
.B minipro \-p ATMEGA48 \-r fuses.bin \-\-fuses
Read the fuse/configuration bytes of an ATmega48 into a file.
.TP
.B minipro \-p ATMEGA48 \-r uid.bin \-\-uid
Read the user/UID byte region of an ATmega48.
.TP
.B minipro \-p ATMEGA48 \-w flash.bin \-\-vpp 12.0 \-\-vcc 5.0
Write to an ATmega48 with explicit programming and supply voltages.
.TP
.B minipro \-p W25Q128@SOIC8 \-r flash.bin \-\-spi_clock 2
Read a SPI NOR flash with a lower SPI clock divisor.
.TP
.B minipro \-p 7404 \-\-logic\-test \-\-logicic\-out results.txt
Test a 74xx04 hex inverter and save the result table to a file.
.TP
.B minipro \-p ATMEGA48 \-r dump.bin \-I
Read an ATmega48 using ICSP without supplying VCC \(em the target board
provides its own power.
.TP
.B minipro \-l AT89
List all devices whose name contains "AT89".

.SH ENVIRONMENT
.TP
.B MINIPRO_HOME
Directory searched for the chip database files; see
.B DATABASE FILES
above for the full search order.
.TP
.B MINIPRO_SERIAL_OVERRIDE
When set to a non\-empty value, replaces the programmer serial number
shown in
.B \-\-info
output and the TUI/GUI info displays. The real serial is still read from
the device; only the displayed string changes. Intended for screenshots
and shared diagnostics where the unit's serial should not appear. The
GUI offers the same via Settings \(-> Privacy \(-> "Mask serial number".

.SH CAVEATS
The TL866A and TL866CS programmers appear to have a firmware bug such that
if not quite enough current is provided to them from a USB port, then the
programmer will fail to initialize itself or reset itself after an operation.
This problem seems to go hand\-in\-hand with newer USB 3.0 / xHCI ports and
can be avoided by using a powered hub.
.P
On Windows, the WinUSB driver must be installed via Zadig before the
programmer can be used.
Replug the device after driver installation.

.SH AUTHOR
.I minipro
was created by Valentin Dudouyt in 2014.
Many others have contributed code and bug reports.
Development of the original C project is coordinated by David Griffith.
.I minipro\-rs
is a Rust reimplementation by the minipro\-rs contributors.

.SH DISTRIBUTION
The canonical repository for
.I minipro\-rs
is at GitLab:
.nf
.B https://gitlab.com/arcturus8081/minipro\-rs/
.fi
.P
It is distributed under the GNU General Public License version 3 or
(at your option) any later version.
.nf
.B https://www.gnu.org/licenses/gpl\-3.0.en.html
.fi
"#,
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use minipro_core::device::{ChipType, Device};

    fn logic_device() -> Device {
        Device {
            chip_type: ChipType::Logic as u32,
            ..Default::default()
        }
    }

    fn memory_device() -> Device {
        Device {
            chip_type: ChipType::Memory as u32,
            ..Default::default()
        }
    }

    #[test]
    fn test_logic_vcc_override_accepted() {
        // The 4-entry logic table: 1.8/2.5/3.3/5 V (firmware encodings 3/2/1/0).
        for (value, code) in [("1.8", 0x03), ("2.5", 0x02), ("3.3", 0x01), ("5", 0x00)] {
            let mut dev = logic_device();
            apply_overrides(
                &mut dev,
                &[format!("vcc={value}")],
                ProgrammerModel::Tl866iiPlus,
            )
            .unwrap();
            assert_eq!(dev.voltages.vcc, code, "vcc={value}");
        }
        // 'V' suffix and .0 forms are tolerated.
        let mut dev = logic_device();
        apply_overrides(&mut dev, &["vcc=5V".into()], ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.voltages.vcc, 0x00);
    }

    #[test]
    fn test_logic_vcc_override_rejects_invalid() {
        // Values from the old (wrong) 16-entry table must now be rejected.
        for value in ["1.9", "2.7", "4.8", "5.3", "7.0"] {
            let mut dev = logic_device();
            let err = apply_overrides(
                &mut dev,
                &[format!("vcc={value}")],
                ProgrammerModel::Tl866iiPlus,
            )
            .unwrap_err();
            assert!(
                err.to_string().contains("1.8, 2.5, 3.3, 5"),
                "error should list valid logic voltages: {err:#}"
            );
        }
    }

    #[test]
    fn test_logic_vpp_vdd_rejected() {
        for key in ["vpp", "vdd"] {
            let mut dev = logic_device();
            let err = apply_overrides(
                &mut dev,
                &[format!("{key}=12")],
                ProgrammerModel::Tl866iiPlus,
            )
            .unwrap_err();
            assert!(
                err.to_string().contains("not applicable to logic ICs"),
                "{key}: {err:#}"
            );
        }
    }

    #[test]
    fn test_tl866iiplus_memory_voltage_encoding() {
        // Firmware-encoded values, not sequential indices.
        let mut dev = memory_device();
        apply_overrides(
            &mut dev,
            &["vcc=6.5".into(), "vdd=3.3".into(), "vpp=12.5".into()],
            ProgrammerModel::Tl866iiPlus,
        )
        .unwrap();
        assert_eq!(dev.voltages.vcc, 0x05);
        assert_eq!(dev.voltages.vdd, 0x01);
        assert_eq!(dev.voltages.vpp, 0x60);

        // 7.0 V does not exist on the TL866II+.
        let mut dev = memory_device();
        assert!(
            apply_overrides(&mut dev, &["vcc=7.0".into()], ProgrammerModel::Tl866iiPlus).is_err()
        );
    }

    #[test]
    fn test_t48_memory_voltage_encoding() {
        let mut dev = memory_device();
        apply_overrides(&mut dev, &["vcc=1.2".into()], ProgrammerModel::T48).unwrap();
        assert_eq!(dev.voltages.vcc, 0x09);
    }

    #[test]
    fn test_non_voltage_overrides_unchanged() {
        let mut dev = memory_device();
        apply_overrides(
            &mut dev,
            &[
                "pulse=500".into(),
                "spi_clock=2".into(),
                "address=0xA0".into(),
            ],
            ProgrammerModel::Tl866iiPlus,
        )
        .unwrap();
        assert_eq!(dev.pulse_delay, 500);
        assert_eq!(dev.spi_clock, 2);
        assert_eq!(dev.i2c_address, 0xA0);
    }

    #[test]
    fn test_ovc_level_override() {
        let mut dev = memory_device();
        apply_overrides(&mut dev, &["ovc_level=5".into()], ProgrammerModel::T76).unwrap();
        assert_eq!(dev.ovc_level, 5);
    }

    #[test]
    fn test_ovc_level_rejects_over_9() {
        let mut dev = memory_device();
        let err =
            apply_overrides(&mut dev, &["ovc_level=10".into()], ProgrammerModel::T76).unwrap_err();
        assert!(err.to_string().contains("out of range"), "{err:#}");
    }
    #[test]
    fn parse_size_decimal_hex_suffixes() {
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("0x1000").unwrap(), 0x1000);
        assert_eq!(parse_size("0X1000").unwrap(), 0x1000);
        assert_eq!(parse_size("1K").unwrap(), 1024);
        assert_eq!(parse_size("512k").unwrap(), 512 * 1024);
        assert_eq!(parse_size("1M").unwrap(), 1024 * 1024);
        assert_eq!(parse_size("2G").unwrap(), 2 << 30);
        assert_eq!(parse_size("0x10K").unwrap(), 0x10 * 1024);
        assert!(parse_size("").is_err());
        assert!(parse_size("xyz").is_err());
    }

    #[test]
    fn resolve_range_defaults_and_validation() {
        let size = 8 * 1024 * 1024;
        // Neither flag: whole device, no range object.
        assert_eq!(resolve_range(&None, &None, size).unwrap(), None);
        // Length only: from zero.
        assert_eq!(
            resolve_range(&None, &Some("1M".into()), size).unwrap(),
            Some(0..1024 * 1024)
        );
        // Offset only: to end of device.
        assert_eq!(
            resolve_range(&Some("4M".into()), &None, size).unwrap(),
            Some(4 * 1024 * 1024..size)
        );
        // Both.
        assert_eq!(
            resolve_range(&Some("0x1000".into()), &Some("0x2000".into()), size).unwrap(),
            Some(0x1000..0x3000)
        );
        // End exactly at device size is legal.
        assert_eq!(
            resolve_range(&Some("4M".into()), &Some("4M".into()), size).unwrap(),
            Some(4 * 1024 * 1024..size)
        );
        // Offset beyond the device.
        assert!(resolve_range(&Some("16M".into()), &None, size).is_err());
        // Range extending past the end.
        assert!(resolve_range(&Some("4M".into()), &Some("8M".into()), size).is_err());
        // Zero length.
        assert!(resolve_range(&None, &Some("0".into()), size).is_err());
    }
}
