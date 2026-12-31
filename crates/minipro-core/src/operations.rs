//! High-level chip operations.
//!
//! Implements read, write, verify, erase, blank-check and chip-id operations
//! using `MiniproHandle` and the `Protocol` trait.

use std::{
    io::{BufWriter, Read, Write},
    path::Path,
};

use log::info;

use crate::{
    device::{ChipType, DataOrg, Device, ProgrammerModel},
    error::{MiniproError, Result},
    format::{ihex, jedec, srec},
    handle::MiniproHandle,
    protocol::{t48, t56, t76, tl866a, tl866iiplus, DataSet},
};

/// When the file is smaller than the device, byte-programmable chips (UV
/// EPROMs, flash, etc.) only need the file's bytes written — the remainder
/// is already blank from erase.  Reduce the transfer size to `min(file_len,
/// device_size)`, rounded up to a multiple of `read_buffer_size` to match
/// upstream C minipro behavior (see `write_page_file` in `main.c`).
fn effective_transfer_size(file_len: usize, device_size: usize, read_buffer_size: u16) -> usize {
    if file_len >= device_size {
        return device_size;
    }
    let buf = read_buffer_size as usize;
    if buf == 0 {
        return file_len;
    }
    let rem = file_len % buf;
    if rem == 0 {
        file_len
    } else {
        (file_len + buf - rem).min(device_size)
    }
}

/// Compute the effective read/write block size for a device.
///
/// For NAND chips this is the erase-block size (`write_buffer_size` *
/// `pages_per_block`).  For eMMC it is the fixed 64 KiB firmware block.
/// For all other chip types it falls back to the database `buffer_size` field.
fn effective_block_size(device: &Device, buffer_size: u16) -> usize {
    if device.flags.custom_protocol {
        // Bit-bang PROM reads re-run the data-pin/CE setup per block, and
        // mask-ROM CE/CS probing (`is_empty`) must see the whole image —
        // force a single block via the callers' `.min(size - offset)`.
        return usize::MAX;
    }
    if device.chip_type == ChipType::Nand as u32 && device.pages_per_block > 0 {
        (buffer_size as usize) * (device.pages_per_block as usize)
    } else if device.chip_type == ChipType::Emmc as u32 {
        0x10000
    } else {
        buffer_size as usize
    }
}

/// Controls how a file-size mismatch between the input file and the device
/// memory is handled in [`write_chip`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeMismatch {
    /// Return an error (default).
    Error,
    /// Print a warning to stderr but continue, padding or truncating as needed.
    Warn,
    /// Silently pad or truncate without any message.
    Ignore,
}

/// Statistics returned by [`read_chip`] and [`write_chip`].
#[derive(Debug, Clone, Copy)]
pub struct OpStats {
    /// Number of bytes transferred.
    pub bytes: usize,
    /// CRC-32 (ISO-HDLC / PKZIP) of the data buffer.
    pub crc32: u32,
}

impl OpStats {
    /// Stats for an in-memory buffer (e.g. a stability-checked read that
    /// bypasses `read_chip`).
    pub fn from_buffer(buf: &[u8]) -> Self {
        let crc32 = crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC).checksum(buf);
        Self {
            bytes: buf.len(),
            crc32,
        }
    }
}

/// Resolve the effective file format: use `fmt` unless it is `"auto"`, in
/// which case infer from the file extension.
pub fn effective_format<'a>(fmt: &'a str, path: &Path) -> &'a str {
    if fmt != "auto" {
        return fmt;
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("hex") => "ihex",
        Some("srec") | Some("mot") => "srec",
        Some("jed") => "jedec",
        _ => "bin",
    }
}

/// Read a buffer from a file, or from stdin when `path` is `"-"`.
///
/// `format` is one of `"auto"` (detect from extension), `"bin"`, `"ihex"`,
/// `"srec"`, or `"jedec"`.  When reading from stdin and format is `"auto"`,
/// binary is assumed; pass an explicit format to decode text formats.
pub fn read_file(path: &Path, format: &str, size: usize, blank_value: u8) -> Result<Vec<u8>> {
    if path == Path::new("-") {
        let stdin = std::io::stdin();
        let mut reader = std::io::BufReader::new(stdin.lock());
        return match effective_format(format, Path::new("stdin")) {
            "ihex" => ihex::read_from(&mut reader, size, blank_value),
            "srec" => srec::read_from(&mut reader, size, blank_value),
            "jedec" => jedec::read_from(&mut reader, size),
            _ => {
                let mut buf = Vec::new();
                match reader.read_to_end(&mut buf) {
                    Ok(_) => Ok(buf),
                    Err(e) => Err(e.into()),
                }
            }
        }
        .map_err(|e| reclassify_file_error(e, "cannot read", Path::new("stdin")));
    }
    match effective_format(format, path) {
        "ihex" => ihex::read(path, size, blank_value),
        "srec" => srec::read(path, size, blank_value),
        "jedec" => jedec::read(path, size),
        _ => std::fs::read(path).map_err(Into::into),
    }
    .map_err(|e| reclassify_file_error(e, "cannot read", path))
}

/// Rewrap file I/O errors that were routed into the `Usb` variant by the
/// blanket `From<io::Error>` impl (`nusb::Error` is an `io::Error` alias, so
/// every io error — including a missing input file — lands in
/// `MiniproError::Usb` and gets reported as "USB error: file not found").
/// Reclassifies them with the actual file path and operation.
fn reclassify_file_error(e: MiniproError, op: &str, path: &Path) -> MiniproError {
    match e {
        MiniproError::Usb(io) => MiniproError::FileFormat(format!("{op} {path:?}: {io}")),
        other => other,
    }
}

/// Write a buffer to a file, or to stdout when `path` is `"-"`.
///
/// `format` is one of `"auto"` (detect from extension), `"bin"`, `"ihex"`,
/// `"srec"`, or `"jedec"`.  When writing to stdout and format is `"auto"`,
/// binary is assumed; pass an explicit format to encode text formats.
pub fn write_file(path: &Path, format: &str, data: &[u8], device_name: Option<&str>) -> Result<()> {
    if path == Path::new("-") {
        let stdout = std::io::stdout();
        let mut writer = BufWriter::new(stdout.lock());
        return match effective_format(format, Path::new("stdout")) {
            "ihex" => ihex::write_to(&mut writer, data),
            "srec" => srec::write_to(&mut writer, data),
            "jedec" => jedec::write_to(&mut writer, data, device_name),
            _ => {
                if let Err(e) = writer.write_all(data) {
                    return Err(e.into());
                }
                Ok(())
            }
        }
        .map_err(|e| reclassify_file_error(e, "cannot write", Path::new("stdout")));
    }
    match effective_format(format, path) {
        "ihex" => ihex::write(path, data),
        "srec" => srec::write(path, data),
        "jedec" => jedec::write(path, data, device_name),
        _ => std::fs::write(path, data).map_err(Into::into).map(|_| ()),
    }
    .map_err(|e| reclassify_file_error(e, "cannot write", path))
}

/// Everything knowable about one read pass beyond its bytes — the
/// foundation of memory-flat multi-pass stability checking.
///
/// Memory cost of producing one is O(one read block) regardless of device
/// size. Divergence detection across passes needs no hashes: the first
/// completed pass is already resident (it is the output image), so
/// comparison passes byte-compare directly against it — exact, and
/// cheaper than hashing at memory bandwidth.
pub(crate) struct StreamPassOutcome {
    /// CRC-32 (ISO-HDLC) of the whole image, computed incrementally —
    /// bit-identical to checksumming the assembled buffer.
    pub crc32: u32,
    /// `Some(v)` when every byte of the pass was the same value `v`
    /// (the blank-chip / not-responding signature).
    pub uniform: Option<u8>,
    /// Read-block granularity the pass was tiled with.
    pub read_size: usize,
    /// Total image size in bytes.
    pub size: usize,
}

/// Block-at-a-time consumer for the streaming read engine: invoked with
/// `(absolute_offset, block_bytes)` as each block arrives.
type BlockSink<'a> = dyn FnMut(usize, &[u8]) -> Result<()> + 'a;

/// Streaming read engine: one pass over the chip, block by block, invoking
/// `sink` with `(absolute_offset, block_bytes)` as each block arrives.
///
/// The engine itself never materializes the image — whether the data ends
/// up in memory, in a file, or nowhere (hash-only comparison passes) is
/// the sink's choice. Sink errors abort the pass.
///
/// `range` restricts the pass to a device byte range (`start..end`,
/// end-exclusive); `None` reads the whole page. Blocks tile from
/// `start` exactly as given — the engine imposes no alignment of its
/// own, so device-natural granularity (flash pages, eMMC 512-byte
/// sectors, word organisation) is the caller's responsibility; aligned
/// ranges are exact on every device class. Sink offsets and CRC/uniform
/// accounting are relative to the range, and progress reports
/// `(bytes_done_within_range, range_len)`.
pub(crate) fn read_pass_streaming(
    handle: &mut MiniproHandle,
    page: u8,
    range: Option<std::ops::Range<usize>>,
    mut sink: Option<&mut BlockSink<'_>>,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<StreamPassOutcome> {
    let device = handle.device()?.clone();
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };

    let (start, end) = match range {
        Some(r) => {
            if r.start >= r.end || r.end > size {
                return Err(MiniproError::Protocol(format!(
                    "read range {:#x}..{:#x} outside device size {:#x}",
                    r.start, r.end, size
                )));
            }
            (r.start, r.end)
        }
        None => (0, size),
    };
    let span = end - start;
    // Word-organised devices are addressed by word, so byte ranges must be
    // word-aligned — an odd start would silently shift every byte by one
    // (the device cannot start a transfer mid-word), and an odd end would
    // truncate the final word's high byte in a hardware-dependent way.
    if device.flags.data_org == DataOrg::Words && page == 0x00 && (start % 2 != 0 || end % 2 != 0) {
        return Err(MiniproError::Protocol(
            "word-organised device: range start and length must be even (word-aligned)".to_string(),
        ));
    }

    let read_size = if device.read_buffer_size > 0 {
        effective_block_size(&device, device.read_buffer_size)
    } else {
        span
    };

    info!("Reading {} bytes...", span);
    let total_blocks = if read_size > 0 {
        span.div_ceil(read_size)
    } else {
        1
    } as u32;
    let use_word_addr = device.flags.data_org == DataOrg::Words && page == 0x00;

    let crc32 = crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC);
    let mut crc32_digest = crc32.digest();
    let mut uniform_value = 0u8;
    let mut uniform_intact = true;
    let mut any_bytes = false;
    let mut offset = start;
    while offset < end {
        let block = (read_size).min(end - offset);
        let address = if use_word_addr {
            (offset as u32) >> 1
        } else {
            offset as u32
        };
        let mut ds = DataSet {
            data: vec![0u8; block],
            address,
            block_count: (block / 64) as u32,
            page_type: page,
            init: offset == start,
            total_blocks,
        };
        handle.protocol.read_block(&handle.usb, &device, &mut ds)?;

        crc32_digest.update(&ds.data);
        if uniform_intact && !ds.data.is_empty() {
            if !any_bytes {
                uniform_value = ds.data[0];
                any_bytes = true;
            }
            if ds.data.iter().any(|&b| b != uniform_value) {
                uniform_intact = false;
            }
        }
        if let Some(ref mut s) = sink {
            s(offset, &ds.data)?;
        }
        offset += block;
        if let Some(ref mut f) = progress {
            f(offset - start, span);
        }
    }

    Ok(StreamPassOutcome {
        crc32: crc32_digest.finalize(),
        uniform: if any_bytes && uniform_intact {
            Some(uniform_value)
        } else {
            None
        },
        read_size,
        size: span,
    })
}

/// Read chip memory and save to `path`.
///
/// `format` controls the output file format: `"auto"` (default, detect from
/// extension), `"bin"`, `"ihex"`, `"srec"`, or `"jedec"`.
///
/// Binary output is streamed block-by-block through a temporary sibling
/// file renamed into place only on success — memory stays flat at any
/// device size, and a failed read never leaves a partial image
/// masquerading as a complete one (the target is only replaced after the
/// read completes, matching the durability of the old write-at-end path).
/// Text formats (`ihex`/`srec`/`jedec`) still buffer the whole image —
/// their encoders need it, and they are small-device formats in practice.
///
/// `range` restricts the read to a device byte range (`start..end`,
/// end-exclusive); `None` reads the whole page. The output contains exactly
/// the range bytes. Alignment to the device's natural granularity (flash
/// pages, eMMC 512-byte sectors, word organisation) is the caller's
/// responsibility — aligned ranges are exact on every device class.
///
/// `progress` is an optional callback invoked after each block with
/// `(bytes_done, total_bytes)`. Pass `None` to disable.
pub fn read_chip(
    handle: &mut MiniproHandle,
    path: &Path,
    page: u8,
    format: &str,
    range: Option<std::ops::Range<usize>>,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<OpStats> {
    let device_name = handle.device()?.name.clone();
    let stdout = path == Path::new("-");
    let probe = if stdout { Path::new("stdout") } else { path };
    let text_format = matches!(effective_format(format, probe), "ihex" | "srec" | "jedec");

    if text_format {
        if range.is_some() {
            return Err(MiniproError::FileFormat(
                "partial ranges are binary-only: hex formats (ihex/srec/jedec) write zero-based addresses that would misrepresent where the range data belongs — read as binary, or implement base-address output first"
 .to_string(),
            ));
        }
        let buf = read_chip_buffer(handle, page, range, progress)?;
        write_file(path, format, &buf, Some(&device_name))?;
        return Ok(OpStats::from_buffer(&buf));
    }

    // Binary streaming path. stdout has no rename semantics — stream it
    // directly (partial output on mid-read failure is inherent to streams).
    if stdout {
        let stdout_lock = std::io::stdout();
        let mut writer = BufWriter::new(stdout_lock.lock());
        let outcome = read_pass_streaming(
            handle,
            page,
            range,
            Some(&mut |_offset, data| {
                writer.write_all(data).map_err(|e| {
                    reclassify_file_error(e.into(), "cannot write", Path::new("stdout"))
                })
            }),
            progress,
        )?;
        writer
            .flush()
            .map_err(|e| reclassify_file_error(e.into(), "cannot write", Path::new("stdout")))?;
        return Ok(OpStats {
            bytes: outcome.size,
            crc32: outcome.crc32,
        });
    }

    // File output: stream into a temp sibling, rename on success.
    let mut tmp_name = path.as_os_str().to_os_string();
    tmp_name.push(".minipro-partial");
    let tmp_path = Path::new(&tmp_name).to_path_buf();

    let result = (|| -> Result<StreamPassOutcome> {
        let file = std::fs::File::create(&tmp_path)
            .map_err(|e| reclassify_file_error(e.into(), "cannot write", &tmp_path))?;
        let mut writer = BufWriter::new(file);
        let outcome = read_pass_streaming(
            handle,
            page,
            range,
            Some(&mut |_offset, data| {
                writer
                    .write_all(data)
                    .map_err(|e| reclassify_file_error(e.into(), "cannot write", &tmp_path))
            }),
            progress,
        )?;
        writer
            .flush()
            .map_err(|e| reclassify_file_error(e.into(), "cannot write", &tmp_path))?;
        Ok(outcome)
    })();

    match result {
        Ok(outcome) => {
            // Replace the target only after the read fully succeeded.
            // Windows rename refuses an existing target — remove it first;
            // this post-success window matches the old truncate-on-write
            // durability exactly.
            if path.exists() {
                std::fs::remove_file(path)
                    .map_err(|e| reclassify_file_error(e.into(), "cannot write", path))?;
            }
            std::fs::rename(&tmp_path, path)
                .map_err(|e| reclassify_file_error(e.into(), "cannot write", path))?;
            Ok(OpStats {
                bytes: outcome.size,
                crc32: outcome.crc32,
            })
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp_path);
            Err(e)
        }
    }
}

/// Read chip memory `passes` times, comparing passes for read-path
/// stability (the Read-panel counterpart of [`health_check`]).
///
/// Returns the effective image plus a [`crate::health::HealthReport`]:
/// the consistent buffer when all completed passes agree, or the
/// majority-vote consensus (`report.consensus`) when they disagree.
/// Errors only when no pass completes; a partial run returns the
/// completed subset with `report.verdict == Incomplete`.
///
/// `progress` reports cumulative `(bytes_done, bytes_total)` across all
/// passes.
pub fn read_chip_stable(
    handle: &mut MiniproHandle,
    page: u8,
    passes: usize,
    range: Option<std::ops::Range<usize>>,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<(Vec<u8>, crate::health::HealthReport)> {
    let device = handle.device()?.clone();
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let page_size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };
    let (range_start, range_end) = match range {
        Some(ref r) => {
            if r.start >= r.end || r.end > page_size {
                return Err(MiniproError::Protocol(format!(
                    "read range {:#x}..{:#x} outside device size {:#x}",
                    r.start, r.end, page_size
                )));
            }
            (r.start, r.end)
        }
        None => (0, page_size),
    };
    let pass_size = range_end - range_start;
    let total = pass_size.saturating_mul(passes);
    let blank = device.blank_value as u8;

    // Memory-flat multi-pass checking. The first completed pass streams
    // into the output image (the consumer's inherent floor); every later
    // pass byte-compares each block against that image as the data
    // streams past, retaining only blocks that diverged. Steady-state
    // cost is one image plus the divergent volume — replacing the old
    // all-passes-resident design that held 5x device capacity before the
    // analysis even started.
    let mut image = vec![blank; pass_size];
    let mut completed = 0usize;
    let mut pass_crcs = Vec::new();
    let mut pass_uniforms = Vec::new();
    let mut pass_errors = Vec::new();
    let mut first_error = None;
    let mut divergent: std::collections::HashMap<(usize, usize), Vec<u8>> =
        std::collections::HashMap::new();
    let mut read_size = pass_size.max(1);
    // Sparse retention is memory-flat only while divergence is sparse — a
    // chip flaky enough that most blocks diverge most passes accumulates
    // back toward passes×capacity. The budget caps retention; hitting it
    // aborts the operation's remaining passes (see DivergenceBudget).
    let mut budget = crate::health::DivergenceBudget::from_env();
    let mut divergence_capped = false;

    for i in 0..passes {
        let base = i * pass_size;
        let first = completed == 0;
        let compacted = completed;
        let has_progress = progress.is_some();
        let mut progress_forward = |done: usize, _t: usize| {
            if let Some(f) = progress.as_mut() {
                f(base + done, total);
            }
        };
        let result = if first {
            // Not yet captured: stream this pass into the image buffer.
            // A failure partway leaves partial data, but the first
            // *completed* pass overwrites every block, so the buffer is
            // never partially stale.
            read_pass_streaming(
                handle,
                page,
                range.clone(),
                Some(&mut |offset, data: &[u8]| {
                    image[offset - range_start..offset - range_start + data.len()]
                        .copy_from_slice(data);
                    Ok(())
                }),
                if has_progress {
                    Some(&mut progress_forward)
                } else {
                    None
                },
            )
        } else {
            // Comparison pass: byte-compare each block against the
            // captured image as it arrives, retaining divergent blocks.
            // Retention is per-pass until the pass completes — a pass
            // that fails partway contributes nothing to the analysis
            // (the dense design never saw failed passes either).
            let mut pass_retained: std::collections::HashMap<(usize, usize), Vec<u8>> =
                std::collections::HashMap::new();
            let mut cap_hit = false;
            // Per-pass accounting: retention is validated against the cap
            // as it accumulates but committed to the budget only when the
            // pass completes — a pass failing partway drops its blocks,
            // and the budget must not keep charging for dropped memory.
            let mut pass_reserved = 0usize;
            let r = read_pass_streaming(
                handle,
                page,
                range.clone(),
                Some(&mut |offset, data: &[u8]| {
                    let rel = offset - range_start;
                    if image[rel..rel + data.len()] != data[..] {
                        if budget.fits(pass_reserved + data.len()) {
                            pass_reserved += data.len();
                            pass_retained.insert((compacted, rel / read_size), data.to_vec());
                        } else {
                            cap_hit = true;
                            return Err(MiniproError::Protocol(
                                "divergence retention cap exceeded".to_string(),
                            ));
                        }
                    }
                    Ok(())
                }),
                if has_progress {
                    Some(&mut progress_forward)
                } else {
                    None
                },
            );
            if r.is_ok() {
                budget.commit(pass_reserved);
                divergent.extend(pass_retained);
            }
            if cap_hit {
                divergence_capped = true;
            }
            r
        };
        match result {
            Ok(outcome) => {
                if first {
                    read_size = outcome.read_size;
                }
                pass_crcs.push(outcome.crc32);
                pass_uniforms.push(outcome.uniform);
                completed += 1;
            }
            Err(e) => {
                // A cap abort is a deliberate stop, not a pass failure —
                // the pass error list stays clean for real read errors.
                if !divergence_capped {
                    pass_errors.push(format!("read pass {}: {}", i + 1, e));
                    if first_error.is_none() {
                        first_error = Some(e);
                    }
                }
                if let Some(f) = progress.as_mut() {
                    f(base + pass_size, total);
                }
            }
        }
        if divergence_capped {
            break;
        }
    }
    if completed == 0 {
        return Err(first_error
            .unwrap_or_else(|| MiniproError::Protocol("no read passes completed".to_string())));
    }
    let mut notes = Vec::new();
    if divergence_capped {
        notes.push(format!(
 "divergence retention cap ({:.0} MB) exceeded — this chip is too unstable for exact analysis, so the remaining passes were skipped. The image is the first completed pass; treat the chip as unreadably unstable and reseat or replace it rather than trusting any read.",
 budget.cap() as f64 / 1048576.0
        ));
    }
    let mut sparse = crate::health::SparsePasses {
        size: pass_size,
        block_size: read_size,
        pass1: image,
        divergent,
        pass_count: completed,
        pass_crcs,
        pass_uniforms,
    };
    let report = crate::health::build_report_sparse(
        device.name.clone(),
        pass_size,
        passes,
        Vec::new(),
        if device.chip_id != 0 {
            Some(device.chip_id)
        } else {
            None
        },
        Vec::new(),
        &sparse,
        pass_errors,
        None,
        notes,
    );
    // The effective image: majority-vote consensus when unstable (the
    // report owns that copy), otherwise the first pass verbatim — moved
    // back out of the sparse observation rather than cloned.
    let data = match report.consensus {
        Some(ref c) => c.clone(),
        None => std::mem::take(&mut sparse.pass1),
    };
    Ok((data, report))
}

/// Read chip memory into a buffer (no file output).
///
/// Shared by `read_chip` and `health_check` — repeated reads need the raw
/// data, not a file.
pub fn read_chip_buffer(
    handle: &mut MiniproHandle,
    page: u8,
    range: Option<std::ops::Range<usize>>,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<Vec<u8>> {
    let device = handle.device()?.clone();
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };
    let (start, end) = match range {
        Some(ref r) => {
            if r.start >= r.end || r.end > size {
                return Err(MiniproError::Protocol(format!(
                    "read range {:#x}..{:#x} outside device size {:#x}",
                    r.start, r.end, size
                )));
            }
            (r.start, r.end)
        }
        None => (0, size),
    };
    let mut buf = vec![device.blank_value as u8; end - start];
    read_pass_streaming(
        handle,
        page,
        range,
        Some(&mut |offset, data| {
            buf[offset - start..offset - start + data.len()].copy_from_slice(data);
            Ok(())
        }),
        progress,
    )?;
    Ok(buf)
}

/// Conservative transfer-throughput constant for cost estimates:
/// 0.7 MB/s, measured on a T48 reading SPI flash (W25Q64BV, 2026-12).
/// Protocol transaction overhead dominates USB2 bulk bandwidth on every
/// programmer family, so this is orders of magnitude below the USB pipe —
/// and deliberately universal rather than per-device: estimates are for
/// "this is how long your coffee break is" warnings, not benchmarks.
pub const ESTIMATED_TRANSFER_BYTES_PER_SEC: u64 = 700_000;

/// Estimated seconds for a transfer of `bytes`, rounded up.
pub fn estimate_transfer_seconds(bytes: u64) -> u64 {
    bytes.div_ceil(ESTIMATED_TRANSFER_BYTES_PER_SEC)
}

/// Format a byte count for cost warnings (e.g. `256 MB`, `1.5 GB`).
pub fn format_size_iec(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.0} MB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

/// Format a duration for cost warnings (e.g. `about 4 minutes`,
/// `about 2 hours`).
pub fn format_duration_estimate(seconds: u64) -> String {
    if seconds >= 5400 {
        format!("about {:.1} hours", seconds as f64 / 3600.0)
    } else if seconds >= 90 {
        format!("about {} minutes", seconds.div_ceil(60))
    } else {
        format!("about {} seconds", seconds)
    }
}

/// Evaluate the write size-mismatch policy for `buf_len` bytes written at
/// `offset` into `avail` bytes of remaining device space. Shared by the
/// write operations and the CLI's pre-erase validation — the check must run
/// before the CLI's auto-erase, not only inside the write where it
/// historically lived (a failing write otherwise left the chip erased but
/// unwritten).
///
/// With an offset the file is explicitly placed, so being smaller than the
/// remaining space is the normal case and only overflowing the device end
/// counts as a mismatch. Returns `Err` for the `Error` policy with a
/// mismatch, `Ok(Some(warning))` for `Warn` with a mismatch (the caller
/// decides when to surface it), `Ok(None)` otherwise.
pub fn check_write_size(
    buf_len: usize,
    avail: usize,
    offset: usize,
    noun: &str,
    policy: SizeMismatch,
) -> Result<Option<String>> {
    let mismatched = if offset > 0 {
        buf_len > avail
    } else {
        buf_len != avail
    };
    if !mismatched {
        return Ok(None);
    }
    match policy {
        SizeMismatch::Error => {
            let what = if offset > 0 {
                "remaining device space"
            } else {
                "device size"
            };
            Err(MiniproError::FileFormat(format!(
                "{} size {} does not match {} {}. Set Size Diff to 'Warn' or 'Ignore' to proceed.",
                noun, buf_len, what, avail
            )))
        }
        SizeMismatch::Warn => Ok(Some(format!(
            "Warning: {} size {} does not match device size {}; padding/truncating",
            noun, buf_len, avail
        ))),
        SizeMismatch::Ignore => Ok(None),
    }
}

/// Write `path` to chip memory.
///
/// `format` controls how the input file is parsed: `"auto"` (default, detect
/// from extension), `"bin"`, `"ihex"`, `"srec"`, or `"jedec"`.
///
/// `progress` is an optional callback invoked after each block with
/// `(bytes_done, total_bytes)`. Pass `None` to disable.
#[allow(clippy::too_many_arguments)]
pub fn write_chip(
    handle: &mut MiniproHandle,
    path: &Path,
    page: u8,
    format: &str,
    size_mismatch: SizeMismatch,
    skip_blank: bool,
    offset: usize,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<OpStats> {
    let device = handle.device()?.clone();
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };
    if offset >= size {
        return Err(MiniproError::Protocol(format!(
            "write offset {:#x} outside device size {:#x}",
            offset, size
        )));
    }
    // Word-organised devices are addressed by word — an odd byte offset
    // would silently shift every written byte by one.
    if device.flags.data_org == DataOrg::Words && page == 0x00 && offset % 2 != 0 {
        return Err(MiniproError::Protocol(
            "word-organised device: write offset must be even (word-aligned)".to_string(),
        ));
    }
    // Space available for the write. With offset 0 this is the whole device,
    // making the size-mismatch policy byte-identical to the pre-range
    // behavior; with an offset it is the remaining space, so the same
    // padding/truncation policy applies relative to what actually fits.
    let avail = size - offset;

    if offset > 0 && matches!(effective_format(format, path), "ihex" | "srec" | "jedec") {
        return Err(MiniproError::FileFormat(
            "partial ranges are binary-only: hex formats carry their own zero-based addresses that do not compose with device write offsets — write as binary"
 .to_string(),
        ));
    }

    let mut buf = read_file(path, format, size, device.blank_value as u8)?;

    // Size mismatch check (most relevant for raw binary files) — the
    // policy logic is shared with the CLI's pre-erase validation; see
    // check_write_size.
    if let Some(warning) = check_write_size(buf.len(), avail, offset, "file", size_mismatch)? {
        crate::outln!("{}", warning);
    }

    // When the file is smaller than the device, only write the file's bytes
    // (rounded up to read_buffer_size).  UV EPROMs and similar byte-
    // programmable chips don't need the blank padding programmed — the erase
    // already left those bytes at blank_value.  This matches upstream C
    // minipro's `write_page_file` size reduction.
    let actual_size = effective_transfer_size(buf.len(), avail, device.read_buffer_size);
    buf.resize(actual_size, device.blank_value as u8);

    info!("Writing {} bytes...", actual_size);

    let write_size = if device.write_buffer_size > 0 {
        effective_block_size(&device, device.write_buffer_size)
    } else {
        actual_size
    };

    let total_blocks = if write_size > 0 {
        actual_size.div_ceil(write_size)
    } else {
        1
    } as u32;
    let blank = device.blank_value as u8;
    // Convert byte offset to word address when device uses 16-bit word
    // organisation for code memory (matches C write_page_ram address shift).
    let use_word_addr = device.flags.data_org == DataOrg::Words && page == 0x00;
    let mut written = 0usize;
    let mut has_written = false;
    let mut skipped = 0usize;
    while written < actual_size {
        let block = write_size.min(actual_size - written);
        let pos = offset + written;
        let address = if use_word_addr {
            (pos as u32) >> 1
        } else {
            pos as u32
        };
        let page_data = &buf[written..written + block];
        let is_blank = page_data.iter().all(|&b| b == blank);
        if skip_blank && is_blank {
            skipped += block;
        } else {
            let ds = DataSet {
                data: page_data.to_vec(),
                address,
                block_count: (block / 64) as u32,
                page_type: page,
                init: !has_written,
                total_blocks,
            };
            handle.protocol.write_block(&handle.usb, &device, &ds)?;
            // Per-block OVC/verify check. T76 doesn't support calling
            // get_ovc_status during read/write loops — the T76 write_block
            // sends its own 0x39 commit internally, and an extra 0x39 would
            // desync the USB stream. (Matches C minipro: "T76 doesn't support
            // calling get_ovc_status while read/write".)
            if handle.info.model != ProgrammerModel::T76 {
                let (wstatus, ovc) = handle.protocol.get_ovc_status(&handle.usb, &device)?;
                if ovc != 0 {
                    return Err(MiniproError::Overcurrent {
                        address: wstatus.address,
                    });
                }
                if wstatus.error != 0 {
                    // The status word carries no byte detail — c1/c2 are
                    // current-sense readings, not expected/actual data.
                    return Err(MiniproError::WriteFailed {
                        address: wstatus.address,
                        code: wstatus.error,
                    });
                }
            }
            has_written = true;
        }
        written += block;
        if let Some(ref mut f) = progress {
            f(written, actual_size);
        }
    }
    if skipped > 0 {
        info!("Skipped {} blank bytes", skipped);
    }
    let crc32 = crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC).checksum(&buf);
    Ok(OpStats {
        bytes: actual_size,
        crc32,
    })
}

/// Write `buf` (raw bytes) to chip memory.
///
/// Same as [`write_chip`] but takes an in-memory buffer instead of a file path.
/// The buffer is padded with the device's blank value or truncated to match the
/// selected memory page size.
#[allow(clippy::too_many_arguments)]
pub fn write_chip_bytes(
    handle: &mut MiniproHandle,
    mut buf: Vec<u8>,
    page: u8,
    size_mismatch: SizeMismatch,
    skip_blank: bool,
    offset: usize,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<OpStats> {
    let device = handle.device()?.clone();
    if device.flags.custom_protocol {
        // Bit-bang PROMs are read-only — fuse blowing needs current pulses
        // the hardware can't generate (upstream bb_write_block is
        // "Unimplemented" the same way).
        return Err(MiniproError::Protocol(format!(
            "{} is a read-only bit-bang device — writing is not supported",
            device.name
        )));
    }
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };

    if offset >= size {
        return Err(MiniproError::Protocol(format!(
            "write offset {:#x} outside device size {:#x}",
            offset, size
        )));
    }
    // Word-organised devices are addressed by word — an odd byte offset
    // would silently shift every written byte by one.
    if device.flags.data_org == DataOrg::Words && page == 0x00 && offset % 2 != 0 {
        return Err(MiniproError::Protocol(
            "word-organised device: write offset must be even (word-aligned)".to_string(),
        ));
    }
    // Space available for the write — see write_chip.
    let avail = size - offset;

    // Size mismatch check — shared policy logic, see check_write_size.
    if let Some(warning) = check_write_size(buf.len(), avail, offset, "buffer", size_mismatch)? {
        crate::outln!("{}", warning);
    }

    // Reduce transfer size when buffer is smaller than device (see write_chip).
    let actual_size = effective_transfer_size(buf.len(), avail, device.read_buffer_size);
    buf.resize(actual_size, device.blank_value as u8);

    info!("Writing {} bytes...", actual_size);

    let write_size = if device.write_buffer_size > 0 {
        effective_block_size(&device, device.write_buffer_size)
    } else {
        actual_size
    };

    let total_blocks = if write_size > 0 {
        actual_size.div_ceil(write_size)
    } else {
        1
    } as u32;
    let blank = device.blank_value as u8;
    let use_word_addr = device.flags.data_org == DataOrg::Words && page == 0x00;
    let mut written = 0usize;
    let mut has_written = false;
    let mut skipped = 0usize;
    while written < actual_size {
        let block = write_size.min(actual_size - written);
        let pos = offset + written;
        let address = if use_word_addr {
            (pos as u32) >> 1
        } else {
            pos as u32
        };
        let page_data = &buf[written..written + block];
        let is_blank = page_data.iter().all(|&b| b == blank);
        if skip_blank && is_blank {
            skipped += block;
        } else {
            let ds = DataSet {
                data: page_data.to_vec(),
                address,
                block_count: (block / 64) as u32,
                page_type: page,
                init: !has_written,
                total_blocks,
            };
            handle.protocol.write_block(&handle.usb, &device, &ds)?;
            // Per-block OVC/verify check. T76 doesn't support calling
            // get_ovc_status during read/write loops (see write_chip above).
            if handle.info.model != ProgrammerModel::T76 {
                let (wstatus, ovc) = handle.protocol.get_ovc_status(&handle.usb, &device)?;
                if ovc != 0 {
                    return Err(MiniproError::Overcurrent {
                        address: wstatus.address,
                    });
                }
                if wstatus.error != 0 {
                    // See write_chip: c1/c2 are current-sense readings,
                    // not expected/actual data.
                    return Err(MiniproError::WriteFailed {
                        address: wstatus.address,
                        code: wstatus.error,
                    });
                }
            }
            has_written = true;
        }
        written += block;
        if let Some(ref mut f) = progress {
            f(written, actual_size);
        }
    }
    if skipped > 0 {
        info!("Skipped {} blank bytes", skipped);
    }
    let crc32 = crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC).checksum(&buf);
    Ok(OpStats {
        bytes: actual_size,
        crc32,
    })
}

/// Verify chip memory against `path`.
///
/// `format` controls how the reference file is parsed: `"auto"` (default),
/// `"bin"`, `"ihex"`, `"srec"`, or `"jedec"`.
///
/// `progress` is an optional callback invoked after each block with
/// `(bytes_done, total_bytes)`. Pass `None` to disable.
pub fn verify_chip(
    handle: &mut MiniproHandle,
    path: &Path,
    page: u8,
    format: &str,
    range: Option<std::ops::Range<usize>>,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<()> {
    let device = handle.device()?.clone();
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };
    let (start, end) = match range {
        Some(ref r) => {
            if r.start >= r.end || r.end > size {
                return Err(MiniproError::Protocol(format!(
                    "verify range {:#x}..{:#x} outside device size {:#x}",
                    r.start, r.end, size
                )));
            }
            (r.start, r.end)
        }
        None => (0, size),
    };
    let range_len = end - start;
    if range.is_some() && matches!(effective_format(format, path), "ihex" | "srec" | "jedec") {
        return Err(MiniproError::FileFormat(
            "partial ranges are binary-only: hex formats carry their own zero-based addresses that do not compose with device ranges — verify as binary"
 .to_string(),
        ));
    }
    let mut expected = read_file(path, format, size, device.blank_value as u8)?;
    // When the file is smaller than the device, only verify the file's bytes
    // (rounded up to read_buffer_size).  This matches the reduced write size
    // in write_chip and the upstream C minipro verify-after-write behavior.
    // With an explicit range the file represents content *for that range*:
    // file byte 0 compares against the device byte at the range start, and
    // the coverage is capped by the range length.
    let actual_size = effective_transfer_size(expected.len(), range_len, device.read_buffer_size);
    expected.resize(actual_size, device.blank_value as u8);
    info!("Verifying {} bytes...", actual_size);

    let use_word_addr = device.flags.data_org == DataOrg::Words && page == 0x00;
    read_pass_streaming(
        handle,
        page,
        Some(start..start + actual_size),
        Some(&mut |offset, data| {
            let rel = offset - start;
            if let Some(i) =
                first_verify_mismatch(&device, use_word_addr, data, &expected[rel..], offset)
            {
                return Err(MiniproError::VerifyFailed {
                    address: (offset + i) as u32,
                    expected: expected[rel + i],
                    actual: data[i],
                });
            }
            Ok(())
        }),
        progress,
    )?;
    Ok(())
}

/// Per-byte compare mask for word-organised code memory. Bits above the
/// device's real word width are physically absent (baseline/midrange PICs
/// store 12/14-bit words in 16-bit cells — reads return 0x0FFF/0x3FFF
/// while files and loaders pad to 0xFFFF), so they must not participate in
/// verify or blank comparisons. Byte-organised memory masks with
/// `device.compare_mask` (upstream `compare_memory` behaviour — 0x0f on
/// 4-bit PROMs so the un-driven upper nibble can't false-fail; 0xff on
/// everything else, which is a no-op).
fn code_byte_mask(device: &Device, byte_offset: usize, word_org: bool) -> u8 {
    if word_org {
        (device.word_compare_mask >> (8 * (byte_offset & 1))) as u8
    } else {
        // Upstream `compare_memory` masks byte memory with compare_mask
        // (0x0f on 4-bit PROMs so the un-driven upper nibble can't
        // false-fail); a zero mask means full width, as in
        // `compare_word_memory`'s `if (compare_mask == 0)` fallback.
        match device.compare_mask {
            0 => 0xff,
            m => m.min(0xff) as u8,
        }
    }
}

/// First index where `got` differs from `want` in significant bits, or
/// `None`. With `word_org`, bytes at even/odd absolute positions get the
/// low/high byte of `device.word_compare_mask` (`base` is the absolute
/// offset of `got[0]`); padding bits above the real word width are ignored.
fn first_verify_mismatch(
    device: &Device,
    word_org: bool,
    got: &[u8],
    want: &[u8],
    base: usize,
) -> Option<usize> {
    got.iter()
        .zip(want.iter())
        .enumerate()
        .find_map(|(i, (&g, &w))| {
            let m = code_byte_mask(device, base + i, word_org);
            (g & m != w & m).then_some(i)
        })
}

/// Verify chip memory against `expected` (raw bytes).
///
/// Same as [`verify_chip`] but takes an in-memory buffer instead of a file path.
pub fn verify_chip_bytes(
    handle: &mut MiniproHandle,
    mut expected: Vec<u8>,
    page: u8,
    range: Option<std::ops::Range<usize>>,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<()> {
    let device = handle.device()?.clone();
    let code_size = handle.protocol.effective_code_size(&device) as usize;
    let size = match page {
        0x00 => code_size,
        0x01 => device.data_memory_size as usize,
        _ => code_size,
    };
    let (start, end) = match range {
        Some(ref r) => {
            if r.start >= r.end || r.end > size {
                return Err(MiniproError::Protocol(format!(
                    "verify range {:#x}..{:#x} outside device size {:#x}",
                    r.start, r.end, size
                )));
            }
            (r.start, r.end)
        }
        None => (0, size),
    };
    let range_len = end - start;
    // Reduce transfer size when buffer is smaller than device (see verify_chip).
    let actual_size = effective_transfer_size(expected.len(), range_len, device.read_buffer_size);
    expected.resize(actual_size, device.blank_value as u8);
    info!("Verifying {} bytes...", actual_size);

    let use_word_addr = device.flags.data_org == DataOrg::Words && page == 0x00;
    read_pass_streaming(
        handle,
        page,
        Some(start..start + actual_size),
        Some(&mut |offset, data| {
            let rel = offset - start;
            if let Some(i) =
                first_verify_mismatch(&device, use_word_addr, data, &expected[rel..], offset)
            {
                return Err(MiniproError::VerifyFailed {
                    address: (offset + i) as u32,
                    expected: expected[rel + i],
                    actual: data[i],
                });
            }
            Ok(())
        }),
        progress,
    )?;
    Ok(())
}

/// One fill pattern exercised by [`sram_test`].
enum SramPattern {
    Fill(u8),
    AddressAsData,
}

impl SramPattern {
    const ALL: &[Self] = &[
        Self::Fill(0x00),
        Self::Fill(0xFF),
        Self::Fill(0x55),
        Self::Fill(0xAA),
        Self::AddressAsData,
    ];

    fn name(&self) -> String {
        match self {
            Self::Fill(v) => format!("0x{v:02x}"),
            Self::AddressAsData => "address-as-data".to_string(),
        }
    }

    fn buffer(&self, size: usize) -> Vec<u8> {
        match self {
            Self::Fill(v) => vec![*v; size],
            Self::AddressAsData => (0..size).map(|i| (i & 0xff) as u8).collect(),
        }
    }
}

/// Outcome for one [`sram_test`] pattern.
#[derive(Debug)]
pub struct SramPatternResult {
    /// Pattern label, e.g. `"0x55"` or `"address-as-data"`.
    pub name: String,
    /// First verify mismatch `(address, expected, actual)` when the
    /// pattern failed; `None` when it verified cleanly.
    pub mismatch: Option<(u32, u8, u8)>,
}

/// Result of [`sram_test`].
#[derive(Debug)]
pub struct SramTestReport {
    /// Bytes written+verified per pattern (effective code-memory size).
    pub bytes: usize,
    /// One entry per pattern, in test order.
    pub patterns: Vec<SramPatternResult>,
}

/// Powered SRAM diagnostic for volatile-memory ("(TEST)" protocol-class)
/// devices — writes each pattern to the whole code memory and verifies it
/// back **within the caller's transaction**, so the chip stays powered
/// between write and verify and volatile contents are actually exercised.
/// Unlike a file-based write+verify, the march-style pattern set
/// (all-`0x00`, all-`0xFF`, `0x55`/`0xAA` checkerboards, address-as-data)
/// also catches stuck cells, shorted data lines and address-decode faults.
///
/// Refuses non-volatile devices — the test overwrites the whole chip, so
/// it must not run on parts whose contents the user may want to keep.
///
/// `progress` reports `(bytes_done, total_bytes)` across the whole test:
/// each pattern contributes `size` write bytes plus `size` verify bytes.
pub fn sram_test(
    handle: &mut MiniproHandle,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<SramTestReport> {
    let device = handle.device()?.clone();
    if !device.is_volatile_sram() {
        return Err(MiniproError::UnsupportedOperation);
    }
    let size = handle.protocol.effective_code_size(&device) as usize;
    let total_steps = 2 * size * SramPattern::ALL.len();
    let mut patterns = Vec::with_capacity(SramPattern::ALL.len());
    for (i, pat) in SramPattern::ALL.iter().enumerate() {
        let buf = pat.buffer(size);
        let base = 2 * i * size;
        {
            let mut cb = |done: usize, _total: usize| {
                if let Some(f) = progress.as_deref_mut() {
                    f(base + done, total_steps);
                }
            };
            write_chip_bytes(
                handle,
                buf.clone(),
                0x00,
                SizeMismatch::Error,
                false,
                0,
                Some(&mut cb),
            )?;
        }
        let result = {
            let mut cb = |done: usize, _total: usize| {
                if let Some(f) = progress.as_deref_mut() {
                    f(base + size + done, total_steps);
                }
            };
            verify_chip_bytes(handle, buf, 0x00, None, Some(&mut cb))
        };
        match result {
            Ok(()) => patterns.push(SramPatternResult {
                name: pat.name(),
                mismatch: None,
            }),
            Err(MiniproError::VerifyFailed {
                address,
                expected,
                actual,
            }) => patterns.push(SramPatternResult {
                name: pat.name(),
                mismatch: Some((address, expected, actual)),
            }),
            Err(e) => return Err(e),
        }
        info!("SRAM test {}: {}", i + 1, pat.name());
    }
    Ok(SramTestReport {
        bytes: size,
        patterns,
    })
}

/// Blank-check the chip.
pub fn blank_check(handle: &mut MiniproHandle) -> Result<()> {
    let device = handle.device()?.clone();
    let size = handle.protocol.effective_code_size(&device) as usize;
    let blank = device.blank_value as u8;
    let word_org = device.flags.data_org == DataOrg::Words;

    let read_size = if device.read_buffer_size > 0 {
        effective_block_size(&device, device.read_buffer_size)
    } else {
        size
    };

    info!(
        "blank_check: device={} size={} blank=0x{:02x} read_buffer_size={} read_size={}",
        device.name, size, blank, device.read_buffer_size, read_size
    );

    let total_blocks = if read_size > 0 {
        size.div_ceil(read_size)
    } else {
        1
    } as u32;
    let mut offset = 0usize;
    while offset < size {
        let block = read_size.min(size - offset);
        info!(
            "blank_check: reading block offset={} block={} total_blocks={}",
            offset, block, total_blocks
        );
        let mut ds = DataSet {
            data: vec![0u8; block],
            address: offset as u32,
            block_count: (block / 64) as u32,
            page_type: 0x00,
            init: offset == 0,
            total_blocks,
        };
        handle.protocol.read_block(&handle.usb, &device, &mut ds)?;
        for (i, &b) in ds.data.iter().enumerate() {
            // Bits above the real word width are physically absent on
            // word-org devices (14-bit PIC blank words read 0x3FFF) —
            // compare only significant bits.
            let m = code_byte_mask(&device, offset + i, word_org);
            if b & m != blank & m {
                return Err(MiniproError::NotBlank {
                    address: (offset + i) as u32,
                });
            }
        }
        offset += block;
    }
    Ok(())
}

/// Describe backup factory-calibration bytes in human terms (baseline PIC
/// MOVLW form). Shared by frontends for erase-time recovery notes and
/// calibration displays.
pub fn describe_backup_calibration(bytes: &[u8]) -> String {
    let lo = u16::from(bytes.first().copied().unwrap_or(0xff));
    let hi = u16::from(bytes.get(1).copied().unwrap_or(0xff));
    let word = ((hi << 8) | lo) & 0xfff;
    if word == 0xfff {
        "erased — the backup copy is gone".to_string()
    } else if (word & 0xf00) == 0xc00 {
        format!("MOVLW 0x{:02X}", word & 0xff)
    } else {
        format!("unrecognized form (word 0x{word:03X}) — expected a baseline MOVLW")
    }
}

/// Erase the chip.
///
/// Silently returns `Ok` if the device does not support electrical erase
/// (`can_erase` is false, e.g. UV EPROMs). This matches upstream minipro's
/// `erase_device()` which checks `device->flags.can_erase` before erasing.
///
/// Returns the backup factory-calibration bytes when the device is a
/// baseline osccal_save PIC — read *before* erasing, because although the
/// backup copy empirically survives bulk erase, an erase variant that
/// touches user-ID memory would destroy it. Erase destroys the main OSCCAL
/// word irreversibly regardless (silicon behavior, any programmer), so the
/// recovered constant is the only calibration artifact that can ever exist
/// for the chip — frontends should surface non-empty bytes to the user.
/// Empty for other devices. The recovery read itself is non-fatal: it never
/// blocks an erase.
pub fn erase_chip(handle: &mut MiniproHandle) -> Result<Vec<u8>> {
    let device = handle.device()?.clone();

    if device.flags.custom_protocol {
        return Err(MiniproError::Protocol(format!(
            "{} is a read-only bit-bang device — erase is not supported",
            device.name
        )));
    }

    // Not all chips can be erased (e.g. UV EPROMs require UV light, not
    // electrical erase).  Skip silently — matches upstream behavior.
    if !device.flags.can_erase {
        return Ok(vec![]);
    }

    // Recover the backup calibration constant before erasing (non-fatal).
    let backup = read_chip_calibration(handle).unwrap_or_default();

    let num_fuses = device
        .config
        .as_ref()
        .map(|c| match c {
            crate::device::ChipConfig::Mcu(fc) => fc.fuses.len() as u8,
            crate::device::ChipConfig::Pld(_) => 0,
        })
        .unwrap_or(0);
    handle
        .protocol
        .erase(&handle.usb, &device, num_fuses, device.chip_type == 0x03)?;

    Ok(backup)
}

/// Left-align a chip ID so the most-significant non-zero byte sits at bit 31.
/// This allows comparison across programmer models that pack bytes differently.
pub fn normalize_chip_id(id: u32) -> u32 {
    if id == 0 {
        return 0;
    }
    let masks = [0xff_u32, 0xff00, 0xff_0000, 0xff00_0000];
    for (i, &m) in masks.iter().enumerate().rev() {
        if id & m != 0 {
            let shift = (3 - i) * 8;
            return id << shift;
        }
    }
    id << 24
}

/// Read chip ID and compare against expected value.
///
/// Always attempts the ID read when the device claims ID support (`has_chip_id`).
/// If the database has an expected value, compares against it. If the database has
/// no expected value (`chip_id == 0`) but a non-zero/blank ID is read, the chip
/// is present but of an unknown/wrong type — still report mismatch.
pub fn check_chip_id(handle: &mut MiniproHandle) -> Result<()> {
    let device = handle.device()?.clone();
    if !device.flags.has_chip_id {
        return Ok(());
    }
    let (_id_type, actual) = handle.protocol.get_chip_id(&handle.usb, &device)?;
    let expected_norm = normalize_chip_id(device.chip_id);
    let actual_norm = normalize_chip_id(actual);
    if device.chip_id == 0 {
        // No expected ID in database, but the chip supports ID read.
        // A non-zero/blank response means a chip is present; we can't verify
        // it's the right one, so warn and let the caller decide.
        if actual_norm != 0 {
            return Err(MiniproError::ChipIdMismatch {
                expected: 0,
                actual,
            });
        }
        info!(
            "Chip ID read returned {:#010x}; database has no expected value for this device",
            actual
        );
    } else if chip_id_device_match(&device, actual) {
        if actual_norm != expected_norm {
            info!(
                "Chip ID OK: {:#010x} — same device as expected {:#010x}, silicon revision {:#04x}",
                actual,
                device.chip_id,
                actual & chip_id_rev_mask(&device)
            );
        } else {
            info!("Chip ID OK: {:#010x}", actual);
        }
    } else {
        return Err(MiniproError::ChipIdMismatch {
            expected: device.chip_id,
            actual,
        });
    }
    Ok(())
}

/// Mask covering the chip-ID bits that encode silicon revision rather than
/// device identity (`chip_id_rev_bits`, PIC families; 0 → no masking).
fn chip_id_rev_mask(device: &Device) -> u32 {
    (1u32 << device.chip_id_rev_bits.min(31)) - 1
}

/// Device-identity comparison: true when `actual` equals the database
/// `chip_id` after masking off silicon-revision bits and normalizing byte
/// alignment.
fn chip_id_device_match(device: &Device, actual: u32) -> bool {
    let rev_mask = chip_id_rev_mask(device);
    normalize_chip_id(device.chip_id & !rev_mask) == normalize_chip_id(actual & !rev_mask)
}

/// Structured result of a chip-ID read, for frontends that display the
/// value rather than just checking it.
#[derive(Debug, Clone)]
pub struct ChipIdInfo {
    /// Raw ID read from the chip.
    pub id: u32,
    /// Expected ID from the database.
    pub expected: u32,
    /// Significant byte count for display (4 for package variants, else
    /// `chip_id_bytes_count` clamped to 1-4).
    pub bytes: u8,
    /// Normalized comparison result — also true when the database has no
    /// expected ID (`expected == 0`). Silicon-revision-only differences
    /// (PIC families) count as a match.
    pub is_match: bool,
    /// Silicon revision encoded in the ID word's low bits (PIC families
    /// only; `None` for all other devices).
    pub revision: Option<u8>,
    /// Device name carries an `@`-package suffix — the stored ID belongs
    /// to the base chip and a real mismatch is informational only.
    pub is_variant: bool,
}

impl ChipIdInfo {
    /// Mask retaining `bytes` significant low bytes.
    pub fn mask(&self) -> u32 {
        match self.bytes {
            1 => 0xFF,
            2 => 0xFFFF,
            3 => 0xFF_FFFF,
            _ => 0xFFFF_FFFF,
        }
    }
}

/// Read the chip ID and package it with the display/comparison metadata
/// frontends need: masking width, normalized match, and variant flag.
///
/// Package variants (`@SOP8` etc.) share a database row with the base chip
/// and are reported with `bytes = 4` — the firmware can return a wider ID
/// than the variant's nominal `chip_id_bytes_count`.
pub fn chip_id_info(handle: &mut MiniproHandle) -> Result<ChipIdInfo> {
    let device = handle.device()?.clone();
    let (_id_type, id) = handle.protocol.get_chip_id(&handle.usb, &device)?;
    let is_variant = device.name.contains('@');
    let bytes = if is_variant {
        4
    } else {
        device.chip_id_bytes_count.clamp(1, 4)
    };
    let expected = device.chip_id;
    // Normalized comparison handles byte-position differences across
    // protocols; expected == 0 means the database can't verify. PIC-family
    // devices carry silicon-revision bits in the ID word — those are
    // masked off for the comparison and reported separately.
    let is_match = expected == 0 || chip_id_device_match(&device, id);
    let revision = (device.chip_id_rev_bits > 0).then(|| (id & chip_id_rev_mask(&device)) as u8);
    Ok(ChipIdInfo {
        id,
        expected,
        bytes,
        is_match,
        revision,
        is_variant,
    })
}

/// Check over-current and return `true` if an OVC event occurred.
pub fn check_ovc(handle: &mut MiniproHandle) -> Result<bool> {
    // OVC status is now supported for all chip types including NAND/eMMC
    // (T76 repacks the chip-parameter header into the 0x39 request).
    let device = handle
        .device
        .as_deref()
        .ok_or_else(|| MiniproError::Protocol("no device selected".into()))?;
    let (status, flag) = handle.protocol.get_ovc_status(&handle.usb, device)?;
    if flag != 0 || status.error != 0 {
        return Err(MiniproError::Overcurrent {
            address: status.address,
        });
    }
    Ok(false)
}

// ── Fuse sub-type constants ──────────────────────────────────────────────────
/// MCU user-data fuses (TL866A cmd 0x10/0x11).
pub const MP_FUSE_USER: u8 = 0x00;
/// MCU configuration fuses (e.g. AVR lfuse/hfuse/efuse, PIC config words).
pub const MP_FUSE_CFG: u8 = 0x01;
/// MCU lock bits.
pub const MP_FUSE_LOCK: u8 = 0x02;

/// Named fuse value.
#[derive(Debug, Clone)]
pub struct FuseValue {
    /// Fuse name (e.g. "lock_bits", or a named field like "WDT").
    pub name: String,
    /// Current/programmed value of the fuse field.
    pub value: u16,
}

/// Determine the fuse element size in bytes for a given config name.
///
/// PIC config words are 12, 14, or 16 bits wide and require 2-byte elements.
/// AVR, AT89, and AT90 fuses are genuinely 1 byte.  Using `device.word_size()`
/// instead would be wrong because AVR code memory can be word-organised
/// (`word_size == 2`) while AVR fuses remain byte-sized — this is upstream
/// issue #382.
pub fn fuse_element_size(config_name: &str) -> usize {
    if config_name.starts_with("pic_") {
        2
    } else {
        1
    }
}

/// Parse a single fuse element from a byte buffer at the given index.
///
/// For 1-byte elements (AVR etc.) reads one byte.  For 2-byte elements (PIC)
/// reads two bytes little-endian.  Returns `0xff` (or `0xffff`) when the index
/// is out of range, matching the upstream "default to erased" behaviour.
pub fn parse_fuse_element(buf: &[u8], index: usize, element_size: usize) -> u16 {
    let offset = index * element_size;
    match element_size {
        2 => {
            if offset + 1 < buf.len() {
                u16::from_le_bytes([buf[offset], buf[offset + 1]])
            } else if offset < buf.len() {
                u16::from(buf[offset])
            } else {
                0xffff
            }
        }
        _ => buf.get(offset).map(|&b| u16::from(b)).unwrap_or(0xff),
    }
}

/// Pack a single fuse value into a byte buffer (little-endian).
pub fn pack_fuse_element(value: u16, element_size: usize) -> Vec<u8> {
    match element_size {
        2 => value.to_le_bytes().to_vec(),
        _ => vec![value as u8],
    }
}

/// Normalise a fuse value for display: fill unused bits (outside the mask)
/// with 1s, then constrain to the element width.
///
/// Matches upstream C minipro:
/// ```c
/// value |= ~(fuse.mask);
/// if (word_size == 1) value &= 0xff;
/// ```
pub fn normalize_fuse_value(value: u16, mask: u16, element_size: usize) -> u16 {
    let mut v = value | !mask;
    if element_size == 1 {
        v &= 0xff;
    }
    v
}

/// Element width for user-id entries: upstream uses `data_org ? 2 : 1` —
/// word- or bit-organized devices carry 16-bit user-id words,
/// byte-organized devices carry bytes.
pub fn uid_element_size(device: &Device) -> usize {
    match device.flags.data_org {
        DataOrg::Bytes => 1,
        _ => 2,
    }
}

/// Canonical name of user-id slot `i` — upstream prints `user_id0`, …
/// (`user_id[]` in `main.c`) in fuses files.
fn uid_name(i: usize) -> String {
    format!("user_id{i}")
}

/// Look a value up by field name — the same routing upstream's
/// `get_fuse_value` applies to each expected name in a fuses file.
fn fuse_lookup(values: &[FuseValue], name: &str) -> Result<u16> {
    values
        .iter()
        .find(|v| v.name == name)
        .map(|v| v.value)
        .ok_or_else(|| MiniproError::Protocol(format!("missing value for '{name}'")))
}

/// Pack the user-id section for a fuse write. The section is optional —
/// absent `user_idN` names mean the caller carries fuses+locks only (GUI);
/// present-but-incomplete fails, matching upstream's per-name lookup error.
fn pack_uid_values(
    device: &Device,
    num_uids: usize,
    values: &[FuseValue],
) -> Result<Option<Vec<u8>>> {
    if num_uids == 0 || !values.iter().any(|v| v.name.starts_with("user_id")) {
        return Ok(None);
    }
    let item = uid_element_size(device);
    let mut out = Vec::with_capacity(num_uids * item);
    for i in 0..num_uids {
        let v = fuse_lookup(values, &uid_name(i))? & device.compare_mask;
        out.extend(pack_fuse_element(v, item));
    }
    Ok(Some(out))
}

/// Build the ordered config-row list — fuse fields, `user_idN` entries,
/// then lock fields. This is upstream's fuses-file order; `write_fuses`
/// consumes the same order (plus name routing for the uid section).
fn config_rows(
    config: &crate::device::FuseConfig,
    device: &Device,
    cfg_bytes: &[u8],
    uid_rows: usize,
    uid_bytes: &[u8],
    lock_bytes: &[u8],
) -> Vec<FuseValue> {
    let element_size = fuse_element_size(&config.name);
    let uid_item = uid_element_size(device);
    let mut out = Vec::with_capacity(config.fuses.len() + uid_rows + config.locks.len());
    for (i, field) in config.fuses.iter().enumerate() {
        let raw = parse_fuse_element(cfg_bytes, i, element_size);
        out.push(FuseValue {
            name: field.name.clone(),
            value: normalize_fuse_value(raw, field.mask, element_size),
        });
    }
    for i in 0..uid_rows {
        // Upstream masks user ids by compare_mask only — no mask-fill.
        out.push(FuseValue {
            name: uid_name(i),
            value: parse_fuse_element(uid_bytes, i, uid_item) & device.compare_mask,
        });
    }
    for (i, field) in config.locks.iter().enumerate() {
        let raw = parse_fuse_element(lock_bytes, i, element_size);
        out.push(FuseValue {
            name: field.name.clone(),
            value: normalize_fuse_value(raw, field.mask, element_size),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fv(name: &str, value: u16) -> FuseValue {
        FuseValue {
            name: name.to_string(),
            value,
        }
    }

    // ── cost model ──────────────────────────────────────────────────────

    #[test]
    fn test_estimate_transfer_seconds_rounds_up() {
        assert_eq!(estimate_transfer_seconds(0), 0);
        assert_eq!(estimate_transfer_seconds(1), 1);
        assert_eq!(
            estimate_transfer_seconds(ESTIMATED_TRANSFER_BYTES_PER_SEC),
            1
        );
        assert_eq!(
            estimate_transfer_seconds(ESTIMATED_TRANSFER_BYTES_PER_SEC + 1),
            2
        );
    }

    #[test]
    fn test_estimate_transfer_seconds_large_device_scale() {
        // The anchoring measurement: 4 MiB in 5.8 s on a T48 reading
        // W25Q64BV — 0.7 MB/s. A 32 GB eMMC must project to hours, which
        // is the entire point of the guardrail.
        let gib32 = 32u64 * 1024 * 1024 * 1024;
        let secs = estimate_transfer_seconds(gib32);
        assert!(secs > 12 * 3600, "32 GB should exceed 12 h, got {secs}");
        // 8 MB SPI flash: seconds, not minutes — no warning territory.
        assert!(estimate_transfer_seconds(8 * 1024 * 1024) < 30);
    }

    #[test]
    fn test_format_size_iec() {
        assert_eq!(format_size_iec(512 * 1024), "512 KB");
        assert_eq!(format_size_iec(256 * 1024 * 1024), "256 MB");
        assert_eq!(format_size_iec(1536 * 1024 * 1024), "1.5 GB");
        assert_eq!(format_size_iec(8 * 1024 * 1024), "8 MB");
    }

    #[test]
    fn test_format_duration_estimate() {
        assert_eq!(format_duration_estimate(45), "about 45 seconds");
        assert_eq!(format_duration_estimate(300), "about 5 minutes");
        assert_eq!(format_duration_estimate(301), "about 6 minutes");
        assert_eq!(format_duration_estimate(7200), "about 2.0 hours");
    }

    // ── merge_fuse_write_value ───────────────────────────────────────────

    #[test]
    fn test_merge_fallback_fills_outside_bits_with_ones() {
        // avr_6 efuse: mask 0x01. User writes bit0 = 0 (programmed).
        // Without RMW the out-of-mask bits fill with 1s — upstream behavior.
        let v = merge_fuse_write_value(0x00, 0x3c, 0x01, 1, 0xff, false);
        assert_eq!(v, 0xfe);
    }

    #[test]
    fn test_merge_rmw_sources_outside_bits_from_pre_read() {
        // Same element with RMW: out-of-mask bits come from the pre-read
        // raw state — here the chip physically reads 0x3c (bits 2-5 low,
        // e.g. BLB bits the database mask doesn't know about). Those bits
        // must be preserved, not forced to 1.
        let v = merge_fuse_write_value(0x00, 0x3c, 0x01, 1, 0xff, true);
        assert_eq!(v, 0x3c & !0x01u16); // bit0 from intent (0), rest from chip
        assert_eq!(v & 0x01, 0x00); // implemented bit is user intent
    }

    #[test]
    fn test_merge_implemented_bits_always_user_intent() {
        // Even with RMW on, implemented bits come from the user value
        // wholesale — no bit-merging of intent, per the spec's rejection
        // of RMW write composition for schema bits.
        let v = merge_fuse_write_value(0x01, 0x00, 0x01, 1, 0xff, true);
        assert_eq!(v & 0x01, 0x01);
    }

    #[test]
    fn test_merge_width_constrained_for_byte_elements() {
        // !mask in u16 is 0xffxx — byte elements must constrain to 0xff.
        let v = merge_fuse_write_value(0x62, 0xff, 0xff, 1, 0xff, false);
        assert_eq!(v, 0x62);
        assert!(v <= 0xff);
    }

    #[test]
    fn test_merge_compare_mask_constrains_wide_elements() {
        // PIC 14-bit: compare_mask 0x3fff constrains a 2-byte element.
        let v = merge_fuse_write_value(0xffff, 0xffff, 0x3fff, 2, 0x3fff, false);
        assert!(v <= 0x3fff);
    }

    // ── rmw_sourcing_enabled ─────────────────────────────────────────────

    #[test]
    fn test_rmw_enabled_for_validated_families() {
        // AVR validated on hardware (T48 + ATtiny85V / avr_6, ATMEGA328P /
        // avr_11): deterministic out-of-mask reads, same-transaction
        // readback reflects writes, one-way lock-bit mismatch confirmed.
        assert!(rmw_sourcing_enabled("avr_6"));
        assert!(rmw_sourcing_enabled("avr_11"));
        // PIC validated on hardware (T48 + PIC12F508 / pic_6):
        // deterministic reads, bidirectional rewrites, surgical config
        // writes that leave program memory untouched.
        assert!(rmw_sourcing_enabled("pic_6"));
        assert!(rmw_sourcing_enabled("pic_13"));
    }

    #[test]
    fn test_rmw_disabled_for_unvalidated_families() {
        // at89 and anything unknown keep fill-1s until validation.
        assert!(!rmw_sourcing_enabled("at89_1"));
        assert!(!rmw_sourcing_enabled(""));
    }

    // ── fuse_baseline_match ──────────────────────────────────────────────

    #[test]
    fn test_baseline_match_exact() {
        let baseline = [fv("lfuse", 0x62), fv("hfuse", 0x9f)];
        let actual = [fv("lfuse", 0x62), fv("hfuse", 0x9f), fv("user_id0", 0xaa)];
        assert!(fuse_baseline_match(&baseline, &actual));
    }

    #[test]
    fn test_baseline_match_order_independent() {
        let baseline = [fv("lfuse", 0x62), fv("hfuse", 0x9f)];
        let actual = [fv("hfuse", 0x9f), fv("lfuse", 0x62)];
        assert!(fuse_baseline_match(&baseline, &actual));
    }

    #[test]
    fn test_baseline_match_detects_drift() {
        let baseline = [fv("lfuse", 0x62)];
        let actual = [fv("lfuse", 0xe2)];
        assert!(!fuse_baseline_match(&baseline, &actual));
    }

    #[test]
    fn test_baseline_match_missing_name_is_drift() {
        // Safe direction: a baseline name absent from the read is drift,
        // never a silent pass.
        let baseline = [fv("lfuse", 0x62), fv("hfuse", 0x9f)];
        let actual = [fv("lfuse", 0x62)];
        assert!(!fuse_baseline_match(&baseline, &actual));
    }

    // ── fuse_verify_diff ─────────────────────────────────────────────────

    #[test]
    fn test_verify_diff_ignores_outside_mask_bits() {
        // Reserved bits that don't round-trip must not fail verification —
        // written 1 read back 0 outside the implemented mask is invisible.
        assert_eq!(fuse_verify_diff(0xff, 0x01, 0x01), 0);
    }

    #[test]
    fn test_verify_diff_catches_implemented_bits() {
        assert_eq!(fuse_verify_diff(0xff, 0xfe, 0x01), 0x01);
        // One-way lock bit: written 1 (erase intent) read back 0 — a real
        // failure the user must see.
        assert_eq!(fuse_verify_diff(0x03, 0x02, 0x03), 0x01);
    }

    #[test]
    fn test_verify_diff_clean_write() {
        assert_eq!(fuse_verify_diff(0x62, 0x62, 0xff), 0);
    }

    fn uid_test_device(data_org: DataOrg) -> Device {
        let mut device = Device::default();
        device.flags.data_org = data_org;
        device.compare_mask = 0xff;
        device
    }

    /// PIC12F629-class device: 14-bit devid word = DEV[13:5] + REV[4:0],
    /// database stores the ID with REV=0 (chip_info 0x83 → 5 rev bits).
    fn pic_id_test_device(chip_id: u32) -> Device {
        Device {
            chip_id,
            chip_id_rev_bits: 5,
            ..Default::default()
        }
    }

    /// Word-organised device with a sub-16-bit code word (PIC_14 class):
    /// cells read back 0x3FFF where files pad to 0xFFFF.
    fn pic_word_test_device() -> Device {
        let mut device = Device::default();
        device.flags.data_org = DataOrg::Words;
        device.word_compare_mask = 0x3fff;
        device
    }

    #[test]
    fn test_verify_mask_ignores_pic_word_padding() {
        // The reported case: sparse HEX gap words buffered as 0xFFFF,
        // chip stores/reads 14-bit 0x3FFF — must verify equal.
        let device = pic_word_test_device();
        let got = [0xff, 0x3f, 0x34, 0x12];
        let want = [0xff, 0xff, 0x34, 0x12];
        assert_eq!(first_verify_mismatch(&device, true, &got, &want, 0), None);
    }

    #[test]
    fn test_verify_mask_catches_real_word_diffs() {
        let device = pic_word_test_device();
        // Significant-bit diffs still fail, in either byte of the word.
        assert_eq!(
            first_verify_mismatch(&device, true, &[0xfe, 0x3f], &[0xff, 0x3f], 0),
            Some(0)
        );
        assert_eq!(
            first_verify_mismatch(&device, true, &[0xff, 0x3e], &[0xff, 0x3f], 0),
            Some(1)
        );
    }

    #[test]
    fn test_verify_mask_honours_base_parity() {
        let device = pic_word_test_device();
        // Byte parity follows the absolute offset (base+i), so a block at
        // an odd base interprets its bytes shifted — defensive check.
        let got = [0x3f, 0x00]; // abs: odd byte 0x3f (masked to 0x3f), even 0x00
        let want = [0x3f, 0x00];
        assert_eq!(first_verify_mismatch(&device, true, &got, &want, 1), None);
    }

    #[test]
    fn test_verify_full_width_and_byte_org_unaffected() {
        // Word-org device with a full-width mask: identical to before.
        let device = Device {
            word_compare_mask: 0xffff,
            ..Default::default()
        };
        assert_eq!(
            first_verify_mismatch(&device, true, &[0x3f], &[0xff], 0),
            Some(0)
        );
        // Byte-organised compare ignores the word mask entirely.
        let device = pic_word_test_device();
        assert_eq!(
            first_verify_mismatch(&device, false, &[0x3f], &[0xff], 1),
            Some(0)
        );
    }

    #[test]
    fn test_code_byte_mask_layout() {
        let device = pic_word_test_device();
        assert_eq!(code_byte_mask(&device, 0, true), 0xff); // word low byte
        assert_eq!(code_byte_mask(&device, 1, true), 0x3f); // word high byte
        assert_eq!(code_byte_mask(&device, 4, true), 0xff);
        assert_eq!(code_byte_mask(&device, 1, false), 0xff); // byte-org: no mask
    }

    #[test]
    fn test_code_byte_mask_prom_nibble() {
        // 4-bit PROM (compare_mask patched to 0x0f at begin_transaction):
        // the un-driven upper nibble can't false-fail verify, and a file
        // with garbage there still matches the chip's real low nibble.
        let device = Device {
            compare_mask: 0x0f,
            ..Default::default()
        };
        assert_eq!(code_byte_mask(&device, 0, false), 0x0f);
        assert_eq!(
            first_verify_mismatch(&device, false, &[0x0b], &[0xfb], 0),
            None
        );
        assert_eq!(
            first_verify_mismatch(&device, false, &[0x0b], &[0x0c], 0),
            Some(0)
        );
        // Zero mask = full width (Device::default / unparsed fixtures).
        assert_eq!(code_byte_mask(&Device::default(), 0, false), 0xff);
    }

    #[test]
    fn test_chip_id_pic_revision_bits_ignored() {
        let device = pic_id_test_device(0x0f80);
        // Same device field (0x7c), different silicon stepping.
        assert!(chip_id_device_match(&device, 0x0f80));
        assert!(chip_id_device_match(&device, 0x0f8b));
        assert!(chip_id_device_match(&device, 0x0f9f));
        assert_eq!(chip_id_rev_mask(&device), 0x1f);
        assert_eq!(0x0f8b & chip_id_rev_mask(&device), 0x0b);
    }

    #[test]
    fn test_chip_id_pic_wrong_device_still_mismatch() {
        let device = pic_id_test_device(0x0f80);
        // Device field differs (e.g. PIC12F675 = 0x0fa0 masked compare).
        assert!(!chip_id_device_match(&device, 0x0fa0));
        assert!(!chip_id_device_match(&device, 0x0f00));
        assert!(!chip_id_device_match(&device, 0x0000));
    }

    #[test]
    fn test_chip_id_non_pic_stays_strict() {
        // rev_bits == 0 → every bit of the ID word is identity.
        let device = Device {
            chip_id: 0x1e950f,
            chip_id_rev_bits: 0,
            ..Default::default()
        };
        assert!(chip_id_device_match(&device, 0x1e950f));
        assert!(!chip_id_device_match(&device, 0x1e950b));
    }

    #[test]
    fn test_chip_id_pic18_rev_mask() {
        // chip_info 0x82 (PIC18F) → 4 rev bits.
        let device = Device {
            chip_id: 0x12e0,
            chip_id_rev_bits: 4,
            ..Default::default()
        };
        assert!(chip_id_device_match(&device, 0x12e0));
        assert!(chip_id_device_match(&device, 0x12e7));
        assert!(!chip_id_device_match(&device, 0x12f0));
    }

    fn uid_test_config() -> crate::device::FuseConfig {
        crate::device::FuseConfig {
            name: "avr_11".into(),
            num_uids: 4,
            fuses: vec![
                crate::device::FuseField {
                    name: "fuses_lo".into(),
                    mask: 0xff,
                    default: 0,
                },
                crate::device::FuseField {
                    name: "fuses_hi".into(),
                    mask: 0xff,
                    default: 0,
                },
            ],
            locks: vec![crate::device::FuseField {
                name: "lock_byte".into(),
                mask: 0x3f,
                default: 0,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn test_uid_element_size() {
        assert_eq!(uid_element_size(&uid_test_device(DataOrg::Bytes)), 1);
        assert_eq!(uid_element_size(&uid_test_device(DataOrg::Words)), 2);
    }

    #[test]
    fn test_config_rows_ordering_with_uids() {
        let device = uid_test_device(DataOrg::Bytes);
        let config = uid_test_config();
        // fuses=[0x21,0x62], uids=[0x10,0x11,0x12,0x13], lock=[0x3f]
        let rows = config_rows(
            &config,
            &device,
            &[0x21, 0x62],
            4,
            &[0x10, 0x11, 0x12, 0x13],
            &[0x3f],
        );
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "fuses_lo",
                "fuses_hi",
                "user_id0",
                "user_id1",
                "user_id2",
                "user_id3",
                "lock_byte"
            ]
        );
        let values: Vec<u16> = rows.iter().map(|r| r.value).collect();
        // lock_byte mask 0x3f: unused bits fill with 1s → 0xff (upstream).
        assert_eq!(values, [0x21, 0x62, 0x10, 0x11, 0x12, 0x13, 0xff]);
    }

    #[test]
    fn test_config_rows_no_uids() {
        // uid_rows = 0 (TL866A/CS gate or num_uids == 0): plain
        // fuses-then-locks ordering, unchanged from before.
        let device = uid_test_device(DataOrg::Bytes);
        let config = uid_test_config();
        let rows = config_rows(&config, &device, &[0x21, 0x62], 0, &[], &[0x3f]);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["fuses_lo", "fuses_hi", "lock_byte"]);
    }

    #[test]
    fn test_config_rows_uid_word_width() {
        // data_org = Words → 2-byte little-endian user ids (PIC etc.).
        let device = uid_test_device(DataOrg::Words);
        let config = uid_test_config();
        let rows = config_rows(&config, &device, &[], 2, &[0x78, 0x56, 0xbc, 0x9a], &[]);
        assert_eq!(rows.len(), config.fuses.len() + 2 + config.locks.len());
        assert_eq!(rows[2].name, "user_id0");
        assert_eq!(rows[2].value, 0x5678 & device.compare_mask);
        assert_eq!(rows[3].name, "user_id1");
        assert_eq!(rows[3].value, 0x9abc & device.compare_mask);
    }

    #[test]
    fn test_config_rows_uid_compare_mask_only() {
        // User ids are masked by compare_mask only — no unused-bit fill.
        let mut device = uid_test_device(DataOrg::Bytes);
        device.compare_mask = 0x0f;
        let config = uid_test_config();
        let rows = config_rows(&config, &device, &[], 1, &[0xab], &[]);
        let uid = &rows[config.fuses.len()];
        assert_eq!(uid.name, "user_id0");
        assert_eq!(uid.value, 0x0b);
    }

    #[test]
    fn test_config_rows_uid_truncated() {
        // Short uid buffer → erased-state fallback, same as fuses/locks.
        let device = uid_test_device(DataOrg::Bytes);
        let config = uid_test_config();
        let rows = config_rows(&config, &device, &[], 3, &[0x10], &[]);
        assert_eq!(rows[2].value, 0x10);
        assert_eq!(rows[3].value, 0xff); // fallback
        assert_eq!(rows[4].value, 0xff);
    }

    #[test]
    fn test_pack_uid_values() {
        let device = uid_test_device(DataOrg::Bytes);
        let values = vec![
            FuseValue {
                name: "user_id0".into(),
                value: 0x10,
            },
            FuseValue {
                name: "user_id1".into(),
                value: 0x11,
            },
        ];
        // num_uids = 0 → section absent.
        assert_eq!(pack_uid_values(&device, 0, &values).unwrap(), None);
        // No user_id names at all → section skipped (GUI sends fuses+locks).
        assert_eq!(
            pack_uid_values(
                &device,
                4,
                &[FuseValue {
                    name: "fuses_lo".into(),
                    value: 0x21
                }]
            )
            .unwrap(),
            None
        );
        // Present names pack in user_id order (name-routed, not positional).
        assert_eq!(
            pack_uid_values(&device, 2, &values).unwrap(),
            Some(vec![0x10, 0x11])
        );
        // A partial section errors (upstream get_fuse_value semantic).
        assert!(pack_uid_values(&device, 4, &values).is_err());
    }

    #[test]
    fn test_pack_uid_values_word_width_and_mask() {
        let mut device = uid_test_device(DataOrg::Words);
        device.compare_mask = 0x3fff;
        let values = vec![FuseValue {
            name: "user_id0".into(),
            value: 0xbeef,
        }];
        // 2-byte LE packing; compare_mask applies before the wire.
        assert_eq!(
            pack_uid_values(&device, 1, &values).unwrap(),
            Some(vec![0xef, 0x3e])
        );
    }

    #[test]
    fn test_fuse_element_size() {
        assert_eq!(fuse_element_size("pic_21"), 2);
        assert_eq!(fuse_element_size("pic_6"), 2);
        assert_eq!(fuse_element_size("pic_13"), 2);
        assert_eq!(fuse_element_size("avr_11"), 1);
        assert_eq!(fuse_element_size("at89_51"), 1);
        assert_eq!(fuse_element_size("at90_11"), 1);
        assert_eq!(fuse_element_size("unknown"), 1);
    }

    #[test]
    fn test_parse_fuse_element_one_byte() {
        let buf = [0x3f, 0xff, 0x00];
        assert_eq!(parse_fuse_element(&buf, 0, 1), 0x003f);
        assert_eq!(parse_fuse_element(&buf, 1, 1), 0x00ff);
        assert_eq!(parse_fuse_element(&buf, 2, 1), 0x0000);
        // Out of range defaults to 0xff
        assert_eq!(parse_fuse_element(&buf, 3, 1), 0x00ff);
    }

    #[test]
    fn test_parse_fuse_element_two_bytes() {
        // Two PIC config words: 0x21ff, 0x3fff
        let buf = [0xff, 0x21, 0xff, 0x3f];
        assert_eq!(parse_fuse_element(&buf, 0, 2), 0x21ff);
        assert_eq!(parse_fuse_element(&buf, 1, 2), 0x3fff);
        // Out of range defaults to 0xffff
        assert_eq!(parse_fuse_element(&buf, 2, 2), 0xffff);
    }

    #[test]
    fn test_parse_fuse_element_truncated_buffer() {
        // 3-byte buffer: first 2-byte element is complete, second has only 1 byte.
        let buf = [0xff, 0x21, 0x3f];
        assert_eq!(parse_fuse_element(&buf, 0, 2), 0x21ff);
        // Only 1 byte available for index 1 — reads as u8 extended
        assert_eq!(parse_fuse_element(&buf, 1, 2), 0x003f);
        // No bytes available for index 2 — defaults to 0xffff
        assert_eq!(parse_fuse_element(&buf, 2, 2), 0xffff);
    }

    #[test]
    fn test_pack_fuse_element() {
        assert_eq!(pack_fuse_element(0x3f, 1), vec![0x3f]);
        assert_eq!(pack_fuse_element(0x21ff, 2), vec![0xff, 0x21]);
        assert_eq!(pack_fuse_element(0xffff, 2), vec![0xff, 0xff]);
    }

    #[test]
    fn test_normalize_fuse_value_one_byte() {
        // Full mask: no-op after truncation
        assert_eq!(normalize_fuse_value(0x3f, 0xff, 1), 0x3f);
        // Partial mask: unused bits filled with 1
        assert_eq!(normalize_fuse_value(0x03, 0x07, 1), 0xfb);
        // Upper byte cleared by truncation
        assert_eq!(normalize_fuse_value(0x10ff, 0xff, 1), 0x00ff);
    }

    #[test]
    fn test_normalize_fuse_value_two_bytes() {
        // PIC 14-bit config, mask 0x21ff.  !mask = 0xde00.
        // 0x0180 | 0xde00 = 0xdf80 (unused bits filled with 1).
        assert_eq!(normalize_fuse_value(0x0180, 0x21ff, 2), 0xdf80);
        // Full 16-bit mask
        assert_eq!(normalize_fuse_value(0x1234, 0xffff, 2), 0x1234);
        // Narrow mask: unused upper bits filled with 1
        assert_eq!(normalize_fuse_value(0x0001, 0x001f, 2), 0xffe1);
    }

    #[test]
    fn test_pic_config_round_trip() {
        // Simulate a 4-byte buffer containing 2 PIC config words
        let element_size = 2;
        let values = [0x21ff_u16, 0x3fff];
        let mut buf = Vec::new();
        for &v in &values {
            buf.extend(pack_fuse_element(v, element_size));
        }
        assert_eq!(buf, vec![0xff, 0x21, 0xff, 0x3f]);
        for (i, &expected) in values.iter().enumerate() {
            assert_eq!(parse_fuse_element(&buf, i, element_size), expected);
        }
    }

    #[test]
    fn test_avr_config_round_trip() {
        // Simulate a 3-byte buffer containing 3 AVR fuse values
        let element_size = 1;
        let values = [0x3f_u16, 0xff, 0x00];
        let mut buf = Vec::new();
        for &v in &values {
            buf.extend(pack_fuse_element(v, element_size));
        }
        assert_eq!(buf, vec![0x3f, 0xff, 0x00]);
        for (i, &expected) in values.iter().enumerate() {
            assert_eq!(parse_fuse_element(&buf, i, element_size), expected);
        }
    }

    #[test]
    fn test_effective_format_extension_case_insensitive() {
        // Uppercase extensions must still detect text formats — a `.HEX`
        // file previously fell through to "bin", loading the raw ASCII
        // hex text into the write buffer (verify then reported
        // "expected 0x3a" — ASCII ':' — at offset 0).
        for (name, want) in [
            ("f.hex", "ihex"),
            ("f.HEX", "ihex"),
            ("f.Hex", "ihex"),
            ("f.srec", "srec"),
            ("f.SREC", "srec"),
            ("f.mot", "srec"),
            ("f.MOT", "srec"),
            ("f.jed", "jedec"),
            ("f.JED", "jedec"),
            ("f.bin", "bin"),
            ("f.BIN", "bin"),
            ("f", "bin"),
        ] {
            assert_eq!(effective_format("auto", Path::new(name)), want, "{name}");
        }
    }

    #[test]
    fn test_effective_format_explicit_format_wins() {
        // An explicit format never consults the extension.
        assert_eq!(effective_format("ihex", Path::new("f.bin")), "ihex");
        assert_eq!(effective_format("bin", Path::new("f.HEX")), "bin");
    }

    #[test]
    fn test_read_file_parses_uppercase_hex() {
        // End-to-end: *.HEX must decode as Intel HEX — records land as
        // bytes, not the file's ASCII text.
        let path =
            std::env::temp_dir().join(format!("minipro-fmt-test-{}.HEX", std::process::id()));
        std::fs::write(&path, ":020000000C28CA\n:00000001FF\n").unwrap();
        let buf = read_file(&path, "auto", 4, 0xff).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(buf, vec![0x0c, 0x28, 0xff, 0xff]);
    }

    fn fake_update(version: u32, len: usize) -> Vec<u8> {
        let mut dat = vec![0u8; len.max(4)];
        dat[..4].copy_from_slice(&version.to_le_bytes());
        dat
    }

    #[test]
    fn detect_update_family_version_tags() {
        assert_eq!(
            detect_update_family(&fake_update(0xf8cc_0001, 100_000)),
            Some(UpdateFamily::Tl866iiPlus)
        );
        assert_eq!(
            detect_update_family(&fake_update(0xf048_1234, 100_000)),
            Some(UpdateFamily::T48)
        );
        assert_eq!(
            detect_update_family(&fake_update(0x5600_0009, 100_000)),
            Some(UpdateFamily::T56)
        );
        assert_eq!(
            detect_update_family(&fake_update(0xf076_0042, 100_000)),
            Some(UpdateFamily::T76)
        );
    }

    #[test]
    fn detect_update_family_update_dat_size() {
        // The A/CS update.dat has no magic — only its fixed size.
        assert_eq!(
            detect_update_family(&vec![0u8; tl866a::UPDATE_DAT_SIZE]),
            Some(UpdateFamily::Tl866a)
        );
        assert_eq!(
            detect_update_family(&vec![0u8; tl866a::UPDATE_DAT_SIZE - 1]),
            None
        );
    }

    #[test]
    fn detect_update_family_unrecognized() {
        assert_eq!(detect_update_family(&[]), None);
        assert_eq!(detect_update_family(&fake_update(0xdead_beef, 512)), None);
    }

    #[test]
    fn detect_update_family_version_beats_size() {
        // A version-tagged file that happens to be UPDATE_DAT_SIZE bytes
        // is still classified by its tag, not as an A/CS image.
        let dat = fake_update(0xf048_0001, tl866a::UPDATE_DAT_SIZE);
        assert_eq!(detect_update_family(&dat), Some(UpdateFamily::T48));
    }
}

/// Read all fuse, user-id, and lock values from the chip.
///
/// Returns a `Vec<FuseValue>` in upstream's fuses-file order — config fuse
/// fields, `user_idN` entries (when the device's `num_uids` is nonzero),
/// then lock fields. Fields that don't have a corresponding read result
/// byte default to `0xff`. TL866A/CS models omit the user-id rows — their
/// firmware hangs on `MP_FUSE_USER` (see `docs/KNOWN-BUGS.md`).
pub fn read_fuses(handle: &mut MiniproHandle) -> Result<Vec<FuseValue>> {
    use crate::device::ChipConfig;

    let device = handle.device()?.clone();
    let config = match device.config.as_ref() {
        Some(ChipConfig::Mcu(fc)) => fc.clone(),
        _ => return Err(MiniproError::UnsupportedOperation),
    };

    // User-ID section — TL866A/CS firmware hangs on the MP_FUSE_USER
    // request, so those models omit the section entirely (KNOWN-BUGS).
    let uid_rows = if matches!(
        handle.info.model,
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs
    ) {
        0
    } else {
        config.num_uids as usize
    };

    let (cfg_bytes, uid_bytes, lock_bytes) = read_fuse_raw_sections(handle, &device, &config)?;

    Ok(config_rows(
        &config,
        &device,
        &cfg_bytes,
        uid_rows,
        &uid_bytes,
        &lock_bytes,
    ))
}

/// Capture the raw fuse-section bytes for a device inside an open
/// transaction: `(cfg_bytes, uid_bytes, lock_bytes)` exactly as the firmware
/// returned them — no normalization. Read errors degrade to empty vectors
/// (the historical lenient read behavior); callers on verification-critical
/// paths must length-check the result themselves.
fn read_fuse_raw_sections(
    handle: &mut MiniproHandle,
    device: &Device,
    config: &crate::device::FuseConfig,
) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let element_size = fuse_element_size(&config.name);
    let fuse_count = config.fuses.len();
    let lock_count = config.locks.len();
    let uid_rows = if matches!(
        handle.info.model,
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs
    ) {
        0
    } else {
        config.num_uids as usize
    };
    let uid_item = uid_element_size(device);

    // Read CFG fuses — request fuse_count * element_size bytes so the
    // firmware returns the full 12/14/16-bit PIC config words.
    let cfg_bytes = handle
        .protocol
        .read_fuses(
            &handle.usb,
            device,
            MP_FUSE_CFG,
            fuse_count * element_size,
            fuse_count as u8,
        )
        .unwrap_or_default();

    // Read USER ids — upstream passes items_count = 0 for this fuse type.
    let uid_bytes = if uid_rows > 0 {
        handle
            .protocol
            .read_fuses(&handle.usb, device, MP_FUSE_USER, uid_rows * uid_item, 0)
            .unwrap_or_default()
    } else {
        vec![]
    };

    // Read LOCK bits (optional — not all devices have them).
    // Upstream uses items_count = word_size for locks; we use element_size
    // which is 2 for PIC (matching upstream) and 1 for AVR (avoiding #382).
    let lock_bytes = if lock_count > 0 {
        handle
            .protocol
            .read_fuses(
                &handle.usb,
                device,
                MP_FUSE_LOCK,
                lock_count * element_size,
                element_size as u8,
            )
            .unwrap_or_default()
    } else {
        vec![]
    };

    Ok((cfg_bytes, uid_bytes, lock_bytes))
}

/// Write fuse values to the chip.
///
/// `values` should contain the same entries `read_fuses` returned — values
/// resolve **by name** (upstream's `get_fuse_value` semantic), so files may
/// list fields in any order and unknown names are ignored. Expected fuse
/// and lock names are required; the `user_idN` section is optional — when
/// no `user_idN` name appears at all the section is skipped (the GUI writes
/// fuses+locks only), but a partial user-id section is an error.
pub fn write_fuses(handle: &mut MiniproHandle, values: &[FuseValue]) -> Result<()> {
    use crate::device::ChipConfig;

    let device = handle.device()?.clone();
    let config = match device.config.as_ref() {
        Some(ChipConfig::Mcu(fc)) => fc.clone(),
        _ => return Err(MiniproError::UnsupportedOperation),
    };

    let element_size = fuse_element_size(&config.name);

    // Normalize fuse values before packing, matching upstream C minipro:
    //   value |= ~mask;           // fill unused bits with 1s
    //   if compare_mask > 0xff: value &= compare_mask;  // mask to chip width
    //   if word_size == 1: value &= 0xff;
    let normalize_write = |field: &crate::device::FuseField, value: u16| -> u16 {
        let mut v = value | !field.mask;
        if device.compare_mask > 0xff {
            v &= device.compare_mask;
        }
        if element_size == 1 {
            v &= 0xff;
        }
        v
    };

    let cfg_final: Vec<u16> = config
        .fuses
        .iter()
        .map(|f| fuse_lookup(values, &f.name).map(|v| normalize_write(f, v)))
        .collect::<Result<Vec<u16>>>()?;
    let lock_final: Vec<u16> = config
        .locks
        .iter()
        .map(|f| fuse_lookup(values, &f.name).map(|v| normalize_write(f, v)))
        .collect::<Result<Vec<u16>>>()?;

    write_fuse_sections(handle, &device, &config, &cfg_final, &lock_final, values)
}

/// Write the cfg/lock fuse sections from FINAL element values — no
/// normalization happens here; callers own value construction. The
/// optional user-id section is packed from `values` with the historical
/// semantics (absent user_idN names skip the section entirely).
fn write_fuse_sections(
    handle: &mut MiniproHandle,
    device: &Device,
    config: &crate::device::FuseConfig,
    cfg_final: &[u16],
    lock_final: &[u16],
    values: &[FuseValue],
) -> Result<()> {
    let element_size = fuse_element_size(&config.name);
    let fuse_count = config.fuses.len();

    // Pack each fuse value as 1 or 2 little-endian bytes.
    let cfg_data: Vec<u8> = cfg_final
        .iter()
        .flat_map(|&v| pack_fuse_element(v, element_size))
        .collect();

    // Optional user-id section — skipped when the caller supplies no
    // user_idN entries. TL866A/CS firmware hangs on MP_FUSE_USER, so
    // those models never write it (KNOWN-BUGS).
    let tl866a_family = matches!(
        handle.info.model,
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs
    );
    let uid_data = if tl866a_family {
        if values.iter().any(|v| v.name.starts_with("user_id")) {
            log::warn!("user-id section skipped — TL866A/CS firmware cannot write it");
        }
        None
    } else {
        pack_uid_values(device, config.num_uids as usize, values)?
    };
    let uid_item = uid_element_size(device);

    let lock_data: Vec<u8> = lock_final
        .iter()
        .flat_map(|&v| pack_fuse_element(v, element_size))
        .collect();

    if !cfg_data.is_empty() {
        handle.protocol.write_fuses(
            &handle.usb,
            device,
            MP_FUSE_CFG,
            cfg_data.len(),
            fuse_count as u8,
            &cfg_data,
        )?;
    }
    if let Some(uid) = &uid_data {
        // Upstream passes items_count = item_size for USER writes.
        handle.protocol.write_fuses(
            &handle.usb,
            device,
            MP_FUSE_USER,
            uid.len(),
            uid_item as u8,
            uid,
        )?;
    }
    if !lock_data.is_empty() {
        // Upstream uses items_count = word_size for locks; we use element_size
        // which is 2 for PIC (matching upstream) and 1 for AVR (avoiding #382).
        handle.protocol.write_fuses(
            &handle.usb,
            device,
            MP_FUSE_LOCK,
            lock_data.len(),
            element_size as u8,
            &lock_data,
        )?;
    }
    Ok(())
}

// ── Verified config write (compound operation) ─────────────────────────────
//
// The provenance spec's Phase 2: a config write is a compound operation —
// fresh pre-write read, drift comparison against the panel baseline, write,
// post-write read, verification over implemented bits. All byte mechanics
// live here as pure functions so cargo tests pin them; the transaction
// orchestration is thin.

/// Whether out-of-mask write bits are sourced from the pre-write read for
/// this config family (read-modify-write sourcing) instead of the historical
/// fill-1s normalization. Gated per family on empirical readback validation:
/// database masks are sometimes narrower than hardware reality (e.g. avr_6's
/// lock mask 0x0003 excludes the BLB bits the silicon implements), and for
/// validated families preserving the chip's current out-of-mask state is the
/// conservative write — the user never expressed intent about bits the
/// schema doesn't expose. Unvalidated families keep fill-1s, matching
/// upstream avrdude-era practice.
pub fn rmw_sourcing_enabled(config_name: &str) -> bool {
    // AVR family: validated on real hardware (T48 + ATtiny85V / avr_6 and
    // ATMEGA328P / avr_11). Raw out-of-mask bits read deterministically
    // across repeated reads, same-transaction readback reflects newly
    // written fuse state, and lock bits confirmed one-way as documented
    // (BLB bits on the 328P organically refused an unprogramming write,
    // producing the expected multi-bit mismatch report). The fuse
    // read/write protocol path is byte-identical across all avr_* configs.
    //
    // PIC family: validated on real hardware (T48 + PIC12F508 / pic_6).
    // Raw out-of-mask bits read deterministically, same-transaction
    // readback reflects writes, config bits freely rewritable in both
    // directions (no one-way semantics within reach of the implemented
    // mask), config writes confirmed surgical — program memory content
    // undisturbed across config writes in either direction — and CP-bit
    // activation does not disturb config readback. The config read/write
    // protocol path is shared across pic_* configs; element width is
    // uniform (2-byte words, compare-mask constrained).
    //
    // Other families (at89 etc.) remain on fill-1s pending validation.
    config_name.starts_with("avr_") || config_name.starts_with("pic_")
}

/// Construct the final write value for one fuse element.
///
/// Implemented-mask bits always come from `value` (user intent — the
/// working image is written wholesale; bit-merging of *implemented* bits
/// is explicitly rejected by the spec). Out-of-mask bits come from the
/// pre-write read when `rmw` is on (the chip's current actual state), or
/// are filled with 1s otherwise (upstream normalization). Width is
/// constrained to the element size and the device compare mask exactly as
/// the legacy path did.
pub fn merge_fuse_write_value(
    value: u16,
    pre_read_raw: u16,
    mask: u16,
    element_size: usize,
    compare_mask: u16,
    rmw: bool,
) -> u16 {
    let implemented = value & mask;
    let outside = if rmw { pre_read_raw & !mask } else { !mask };
    let mut v = implemented | outside;
    if compare_mask > 0xff {
        v &= compare_mask;
    }
    if element_size == 1 {
        v &= 0xff;
    }
    v
}

/// Name-keyed exact comparison for drift detection: every baseline entry
/// must exist in `actual` with an equal value. Asymmetric over baseline
/// names — the baseline carries exactly the writable image (cfg + lock);
/// extra rows in `actual` (user-id observations) do not participate.
/// Missing names or value mismatches mean drift: false-drift is the safe
/// direction (the write aborts), false-match would write over a changed
/// chip.
pub fn fuse_baseline_match(baseline: &[FuseValue], actual: &[FuseValue]) -> bool {
    baseline
        .iter()
        .all(|b| actual.iter().find(|a| a.name == b.name).map(|a| a.value) == Some(b.value))
}

/// Implemented-bit diff between a written value and its readback — the
/// verify comparison. Out-of-mask bits are excluded by construction: they
/// are not user intent, and reserved bits legitimately don't round-trip.
pub fn fuse_verify_diff(written: u16, readback: u16, mask: u16) -> u16 {
    (written ^ readback) & mask
}

/// One fuse element whose implemented bits did not read back as written.
#[derive(Debug, Clone)]
pub struct FuseMismatch {
    /// Element name (e.g. "lfuse", "lock").
    pub name: String,
    /// Final value sent to the chip.
    pub written: u16,
    /// Raw value read back after the write.
    pub readback: u16,
    /// Implemented bits that differ (`fuse_verify_diff` output).
    pub bits: u16,
}

/// Outcome of the compound verified write. Byte sets are normalized rows in
/// the exact shape `read_fuses` returns, so the frontend can adopt them as
/// baseline through the same path a plain read uses.
#[derive(Debug)]
pub enum VerifiedWrite {
    /// The pre-write read diverges from the baseline — the chip was swapped,
    /// erased, or written outside the panel. NOTHING was written. Carries
    /// the fresh pre-write read.
    Drift(Vec<FuseValue>),
    /// Written; every implemented bit reads back as written. Carries the
    /// post-write readback — verified chip truth, the new baseline.
    Written(Vec<FuseValue>),
    /// The write completed mechanically but implemented bits did not read
    /// back as written (one-way lock bits, protected bits, worn cells).
    /// The readback is still exact verified chip truth — the failure is
    /// unrealized intent, not unknown state.
    Mismatch {
        readback: Vec<FuseValue>,
        mismatches: Vec<FuseMismatch>,
    },
}

/// Compound verified config write: pre-read, drift compare, write,
/// post-read, verify — all inside the caller's transaction.
///
/// `baseline` is the panel's chip-read baseline (cfg + lock rows); `None`
/// means a no-baseline write (the strong-confirm path) — drift detection
/// is impossible and skipped by construction. Verification always runs:
/// even an unconditional overwrite must confirm the chip accepted it.
///
/// Unlike the lenient display read, the verification-critical reads are
/// length-checked: an empty cfg section where the schema declares fuses is
/// an error, not a silent all-1s fiction.
pub fn write_fuses_verified(
    handle: &mut MiniproHandle,
    values: &[FuseValue],
    baseline: Option<&[FuseValue]>,
) -> Result<VerifiedWrite> {
    use crate::device::ChipConfig;

    let device = handle.device()?.clone();
    let config = match device.config.as_ref() {
        Some(ChipConfig::Mcu(fc)) => fc.clone(),
        _ => return Err(MiniproError::UnsupportedOperation),
    };
    let element_size = fuse_element_size(&config.name);
    let rmw = rmw_sourcing_enabled(&config.name);
    let uid_rows = if matches!(
        handle.info.model,
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs
    ) {
        0
    } else {
        config.num_uids as usize
    };

    // ── 1. Fresh pre-write read ─────────────────────────────────────────
    let (pre_cfg, pre_uid, pre_lock) = read_fuse_raw_sections(handle, &device, &config)?;
    if config.fuses.is_empty() || pre_cfg.len() < config.fuses.len() * element_size {
        // The "pre-write:" prefix is load-bearing for the GUI: errors
        // raised before the write reaches the chip must not invalidate the
        // panel baseline (nothing was written, chip state is still whatever
        // it was). Post-write failures carry no prefix and do invalidate.
        return Err(MiniproError::Protocol(
            "pre-write: config read returned no data — cannot verify a write without reading"
                .into(),
        ));
    }
    let pre_rows = config_rows(&config, &device, &pre_cfg, uid_rows, &pre_uid, &pre_lock);

    // ── 2. Drift comparison — abort before anything is written ──────────
    if let Some(base) = baseline {
        if !fuse_baseline_match(base, &pre_rows) {
            return Ok(VerifiedWrite::Drift(pre_rows));
        }
    }

    // ── 3. Write — merged final values ──────────────────────────────────
    let merge =
        |field: &crate::device::FuseField, raw_sections: &[u8], index: usize| -> Result<u16> {
            let v = fuse_lookup(values, &field.name)?;
            let pre_raw = parse_fuse_element(raw_sections, index, element_size);
            Ok(merge_fuse_write_value(
                v,
                pre_raw,
                field.mask,
                element_size,
                device.compare_mask,
                rmw,
            ))
        };
    let cfg_final: Vec<u16> = config
        .fuses
        .iter()
        .enumerate()
        .map(|(i, f)| merge(f, &pre_cfg, i))
        .collect::<Result<Vec<u16>>>()?;
    let lock_final: Vec<u16> = config
        .locks
        .iter()
        .enumerate()
        .map(|(i, f)| merge(f, &pre_lock, i))
        .collect::<Result<Vec<u16>>>()?;

    write_fuse_sections(handle, &device, &config, &cfg_final, &lock_final, values)?;

    // ── 4. Post-write read + verification over implemented bits ─────────
    let (post_cfg, post_uid, post_lock) = read_fuse_raw_sections(handle, &device, &config)?;
    if post_cfg.len() < config.fuses.len() * element_size {
        return Err(MiniproError::Protocol(
            "post-write config read returned no data — chip state unknown".into(),
        ));
    }
    let post_rows = config_rows(&config, &device, &post_cfg, uid_rows, &post_uid, &post_lock);

    let mut mismatches = Vec::new();
    for (i, f) in config.fuses.iter().enumerate() {
        let written = cfg_final[i];
        let readback = parse_fuse_element(&post_cfg, i, element_size);
        let bits = fuse_verify_diff(written, readback, f.mask);
        if bits != 0 {
            mismatches.push(FuseMismatch {
                name: f.name.clone(),
                written,
                readback,
                bits,
            });
        }
    }
    for (i, f) in config.locks.iter().enumerate() {
        let written = lock_final[i];
        let readback = parse_fuse_element(&post_lock, i, element_size);
        let bits = fuse_verify_diff(written, readback, f.mask);
        if bits != 0 {
            mismatches.push(FuseMismatch {
                name: f.name.clone(),
                written,
                readback,
                bits,
            });
        }
    }

    if mismatches.is_empty() {
        Ok(VerifiedWrite::Written(post_rows))
    } else {
        Ok(VerifiedWrite::Mismatch {
            readback: post_rows,
            mismatches,
        })
    }
}

// ── SPI status register ─────────────────────────────────────────────────────

/// SPI NOR (25-series flash) protocol id in the device database.
pub const SPI_NOR_PROTOCOL_ID: u8 = 0x03;

/// Bit names for the common 25-series status-register-1 layout, LSB first.
///
/// The BP field is bits 2–4 (BP0–BP2) on Winbond-style parts; Macronix
/// parts like the MX25L8006E extend it through bit 5 (BP0–BP3) and call
/// bit 7 SRWD, and other vendors put TB/SEC/CMP in bits 3–6. Consult the
/// chip's datasheet — these names are a best-effort common denominator.
pub const SPI_SR1_BIT_NAMES: [&str; 8] = ["WIP", "WEL", "BP0", "BP1", "BP2", "-", "-", "SRP"];

/// Read-only status-register bits (WIP + WEL) — driven by the chip, not
/// writable through WRSR.
pub const SPI_SR1_READ_ONLY: u8 = 0b0000_0011;

/// Read the SPI status register of a 25-series NOR chip.
///
/// The firmware surfaces the status register under the CFG fuse type —
/// verified on T76 + W25X20CL: arbitrary byte writes via `spi_status_write`
/// persist across reads, and the PROTECT_OFF (`0x18`) command clears the
/// same register's BP bits, proving it is the real on-chip SR rather than
/// a firmware shadow. Returns whatever bytes the firmware reports (one
/// byte on T76), or an empty vec when the model reports nothing for this
/// fuse type.
///
/// SPI NOR only — MCU config fuses also live under `MP_FUSE_CFG`, so
/// non-`0x03` protocol devices return `UnsupportedOperation`.
pub fn spi_status_read(handle: &mut MiniproHandle) -> Result<Vec<u8>> {
    let device = handle.device()?.clone();
    if device.protocol_id != SPI_NOR_PROTOCOL_ID {
        return Err(MiniproError::UnsupportedOperation);
    }
    handle
        .protocol
        .read_fuses(&handle.usb, &device, MP_FUSE_CFG, 8, 1)
}

/// Status-register bits owned by the chip, excluded from write-verify:
/// WIP (bit 0) and WEL (bit 1).
const SR_CHIP_OWNED_BITS: u8 = 0x03;

/// Write one byte to the SPI status register (WRSR via WRITE_CFG), then
/// read it back so the caller can see what actually stuck — the chip owns
/// the WIP/WEL bits and may refuse writes while a cycle is in progress.
/// Read back is verified against written value.
///
/// The verify ignores the chip-owned volatile bits — WIP (bit 0) and WEL
/// (bit 1) — which can never be written: WEL is set by WREN and auto-clears
/// after each write cycle, so a target value carrying them (e.g. `0x03`,
/// or an SR dump captured while WEL was set) would otherwise always fail
/// verify despite every writable bit landing.
///
/// WARNING: the BP/SRP bits are non-volatile on most parts — they survive
/// power cycles and can leave the chip write-protected. `protect_off`
/// clears the BP bits (verified T76/TL866A/T48 on W25X20CL).
pub fn spi_status_write(handle: &mut MiniproHandle, value: u8) -> Result<Vec<u8>> {
    let device = handle.device()?.clone();
    if device.protocol_id != SPI_NOR_PROTOCOL_ID {
        return Err(MiniproError::UnsupportedOperation);
    }
    handle
        .protocol
        .write_fuses(&handle.usb, &device, MP_FUSE_CFG, 1, 1, &[value])?;

    let readback = spi_status_read(handle)?;

    let actual = *readback.first().unwrap_or(&0);

    if actual & !SR_CHIP_OWNED_BITS != value & !SR_CHIP_OWNED_BITS {
        return Err(MiniproError::VerifyFailed {
            address: 0,
            expected: value,
            actual,
        });
    }

    Ok(readback)
}

/// Read the chip's calibration bytes (OSCCAL word for PIC devices).
///
/// Config schema families sharing the validated baseline-PIC config-space
/// topology: the backup OSCCAL copy sits immediately below the config word,
/// and the firmware fuse-read walk reaches it at position 1. Validated on
/// pic_6 (T48 + PIC12F508); the others share Microchip's documented baseline
/// config layout but are not individually hardware-validated. pic_11
/// (midrange 12F629/675 — 14-bit core, different config architecture) is
/// deliberately excluded pending validation. See docs/KNOWN-BUGS.md.
const BASELINE_OSCCAL_SCHEMAS: &[&str] = &[
    "pic_1", "pic_2", "pic_3", "pic_4", "pic_5", "pic_6", "pic_7", "pic_8", "pic_15", "pic_18",
    "pic_27",
];

/// Read the backup copy of the factory oscillator calibration constant from
/// configuration memory (baseline osccal_save PICs only).
///
/// These devices keep a backup of the factory OSCCAL word in configuration
/// memory immediately below the config word; unlike the main OSCCAL word in
/// user flash, the backup survives bulk erase. The firmware fuse-read command
/// walks backward through config space when `items_count` exceeds 1 — word 0
/// is the config word, word 1 the backup — so reading two config words
/// recovers it (validated end-to-end on T48 + PIC12F508, including write
/// tracking, no-chip collapse, and reinsertion controls; see
/// docs/KNOWN-BUGS.md).
///
/// Returns the backup word bytes (little-endian, device word size — e.g.
/// `66 0c` = `MOVLW 0x66` on the PIC12F508), or an empty vector when the
/// device carries no recoverable backup (non-osccal_save devices and the
/// midrange pic_11 family). This is informational recovery only: writing the
/// main OSCCAL word back is not possible through the memory-transfer path.
///
/// POSITION-DEPENDENT ERASE HAZARD — read before modifying: the erase
/// command on these devices acts on configuration memory at the ICSP walk
/// position. An `items_count=2` config read leaves the walk at 0x3FE — the
/// backup position itself — and a following erase then destroys the backup
/// (validated experimentally on T48 + PIC12F508: items=2 read then erase
/// kills the backup; bare erase and items=1 read then erase spare it).
/// This function therefore ends with an `items_count=1` re-read that walks
/// back to the config word, empirically defusing the hazard (validated:
/// items=2 read, items=1 re-read, erase — backup survives). Never remove
/// the chaser, and never perform an `items_count>=2` config read anywhere
/// else without one.
pub fn read_chip_calibration(handle: &mut MiniproHandle) -> Result<Vec<u8>> {
    use crate::device::ChipConfig;

    let device = handle.device()?.clone();
    let config = match device.config.as_ref() {
        Some(ChipConfig::Mcu(fc)) => fc,
        _ => return Ok(vec![]),
    };
    if config.osccal_save == 0 || !BASELINE_OSCCAL_SCHEMAS.contains(&config.name.as_str()) {
        return Ok(vec![]);
    }

    // Two config-space words: word[0] is the config word itself, word[1] the
    // backup OSCCAL. Exactly 2 — deeper positions leak firmware RAM.
    let data = handle
        .protocol
        .read_fuses(&handle.usb, &device, MP_FUSE_CFG, 4, 2)?;

    // Chaser — see the position-dependent-erase hazard in the doc comment.
    // Re-read the config word alone so the ICSP walk ends at 0x3FF instead
    // of the backup position. Best-effort: a failure here means USB comms
    // are broken anyway and no sensible operation can follow.
    let _ = handle
        .protocol
        .read_fuses(&handle.usb, &device, MP_FUSE_CFG, 2, 1);

    if data.len() < 4 {
        return Ok(vec![]);
    }
    Ok(data[2..4].to_vec())
}

// ── Phase 4 operations ───────────────────────────────────────────────────────

/// Test a logic IC against its built-in test vectors.
///
/// Run the programmer's built-in hardware self-test.
///
/// No chip needs to be inserted or a device selected.  Returns an error on
/// test failure or if the programmer does not support the test (TL866A/CS).
pub fn hardware_check(handle: &mut MiniproHandle) -> Result<()> {
    handle.protocol.hardware_check(&handle.usb)
}

/// Whether the pre-operation pin-contact gate should run for this
/// model/mode/device.
///
/// ZIF mode and `pin_map` contact data are required for every model.
/// TL866II+/T48 accept any such device; T76's `0x3E` contact test is
/// additionally restricted to plain DIP packages in the socket (see
/// [`crate::protocol::t76_pin_test_supported`]).
/// Frontends call [`pin_contact_check`] when this returns true and abort
/// the operation if `bad_pins` is non-empty.
pub fn pin_check_gate_applies(model: ProgrammerModel, icsp_active: bool, device: &Device) -> bool {
    if icsp_active || device.pin_map & 0xFF == 0 {
        return false;
    }
    match model {
        ProgrammerModel::Tl866iiPlus | ProgrammerModel::T48 => true,
        ProgrammerModel::T76 => crate::protocol::t76_pin_test_supported(device),
        _ => false,
    }
}

/// Perform a pin-contact test on the device currently loaded in the ZIF socket.
///
/// `infoic_src` resolves to `infoic.xml` content so that the programmer-independent
/// pin-map table (`<maps>`) can be located.  If the device has `pin_map == 0`
/// (no contact-test data in the database) this returns `Ok(PinTestResult { bad_pins: vec![] })`
/// immediately.
pub fn pin_contact_check(
    handle: &mut MiniproHandle,
    infoic_src: &crate::database::DbSource,
) -> Result<crate::protocol::PinTestResult> {
    let device = handle.device()?.clone();
    let index = device.pin_map & 0xFF;
    // get_pin_map returns None for index == 0 (the database's "no contact
    // data" marker) and for missing maps; an empty mask is just as
    // meaningless. In every case there is nothing to measure — callers
    // must not grade the empty default result as a pass.
    let pin_map = match crate::database::get_pin_map(infoic_src, index)? {
        Some(pm) if !pm.mask.is_empty() => pm,
        _ => {
            crate::outln!("Pin contact check not available for this device.");
            return Ok(crate::protocol::PinTestResult::default());
        }
    };
    if handle.info.model == ProgrammerModel::T76 && handle.info.firmware_str != "00.1.18" {
        crate::outln!("Note: T76 pin test reply format verified on firmware 00.1.18 only.");
    }
    handle.protocol.pin_test(&handle.usb, &device, &pin_map)
}

/// The device must have been opened with `begin_transaction` against a logic IC
/// entry from `logicic.xml`.  Returns a structured result with vectors, measured
/// states, and error count.  Returns an error if the IC fails any vector.
pub fn logic_ic_test(handle: &mut MiniproHandle) -> Result<crate::protocol::LogicTestResult> {
    let device = handle.device()?.clone();
    if handle.info.model == ProgrammerModel::T76 {
        return logic_ic_test_t76(handle, &device);
    }
    handle.protocol.logic_ic_test(&handle.usb, &device)
}

/// T76 logic IC test. Unlike the TL866-family (and the T56, which uses a
/// single TTL1/TTL2 bitstream with a runtime pull flag), the T76 bakes the
/// pull direction into the FPGA config — upstream `t76_logic_ic_test`
/// uploads `TestLgcPull` before the pull-up pass and `TestLgcDown` before
/// the pull-down pass (`protocol_id = IC2_ALG_NONE`, utility-algorithm
/// variants 0x0300/0x0200 in `algorithm.xml`).
fn logic_ic_test_t76(
    handle: &mut MiniproHandle,
    device: &Device,
) -> Result<crate::protocol::LogicTestResult> {
    crate::protocol::tl866iiplus::logic_test_params(device)?;
    let algo_path = handle
        .db_paths
        .as_ref()
        .and_then(|p| p.algorithms.as_ref())
        .ok_or_else(|| {
            MiniproError::Protocol(
                "algorithm.xml not found — required to upload the logic-test \
                 bitstreams on T76"
                    .into(),
            )
        })?
        .clone();

    let result: Result<(Vec<u8>, Vec<u8>)> = (|| {
        let step1 = t76_ic_test_pass_with_bitstream(handle, device, &algo_path, false)?;
        let step2 = t76_ic_test_pass_with_bitstream(handle, device, &algo_path, true)?;
        Ok((step1, step2))
    })();
    // The last upload was TestLgcDown, not the selected device's algorithm —
    // force the next begin_transaction to re-upload.
    handle.protocol.invalidate_bitstream();
    let (step1, step2) = result?;

    Ok(crate::protocol::tl866iiplus::build_logic_test_result(
        device, step1, step2,
    ))
}

/// Upload the pull-specific T76 utility bitstream, then run one vector pass.
fn t76_ic_test_pass_with_bitstream(
    handle: &mut MiniproHandle,
    device: &Device,
    algo_path: &Path,
    pull: bool,
) -> Result<Vec<u8>> {
    // IC2_ALG_NONE → T76_UTIL_TABLE[variant >> 8]: 0x03 = TestLgcPull,
    // 0x02 = TestLgcDown (matches upstream do_ic_test in t76.c).
    let probe = Device {
        protocol_id: 0x00,
        variant: if pull { 0x0200 } else { 0x0300 },
        ..Default::default()
    };
    let algo = crate::algorithm::get_algorithm(
        &probe,
        handle.info.model,
        handle.icsp,
        crate::algorithm::V_3V3,
        algo_path,
    )?;
    handle
        .protocol
        .upload_bitstream(&handle.usb, &algo.bitstream)?;
    crate::protocol::tl866iiplus::do_ic_test_pass(&handle.usb, device, pull)
}

/// A single result from the logic IC auto-identify (auto-find) scan.
#[derive(Debug, Clone)]
pub struct AutoFindEntry {
    /// Candidate part name (e.g. "7404").
    pub name: String,
    /// Candidate manufacturer, when the database provides one.
    pub manufacturer: String,
    /// Whether all test vectors passed for this candidate.
    pub pass: bool,
    /// Number of pin mismatches for this candidate.
    pub errors: u32,
}

/// Test an unknown logic IC against all database entries with a matching pin
/// count, returning a sorted list of results (passing entries first).
///
/// `vcc` is an optional VCC override (e.g. "3.3").  When `None`, each
/// candidate's database-specified voltage is used.
///
/// `progress` is called as `(done, total)` after each candidate is tested,
/// so the caller can report progress to the UI.
///
/// USB errors (chip removed, programmer disconnected) abort immediately.
/// Per-candidate test errors (e.g. a candidate's vectors don't match) are
/// recorded as failures and the scan continues.
pub fn logic_auto_find(
    handle: &mut MiniproHandle,
    paths: &crate::database::DatabasePaths,
    pin_count: u8,
    vcc: Option<&str>,
    model: ProgrammerModel,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<Vec<AutoFindEntry>> {
    let candidates = crate::database::list_logic_ics_by_pin_count(paths, pin_count)?;
    let total = candidates.len();
    let mut results = Vec::with_capacity(total);

    // Resolve VCC override once (applies to all candidates).
    let vcc_code = if let Some(v) = vcc {
        let table = crate::device::LOGIC_VCC_VOLTAGES;
        crate::device::lookup_voltage(table, v).ok_or_else(|| {
            MiniproError::Protocol(format!(
                "VCC '{}' is not valid for logic ICs (valid: 1.8, 2.5, 3.3, 5)",
                v
            ))
        })?
    } else {
        0xFF // sentinel: use device default
    };

    for (i, candidate) in candidates.iter().enumerate() {
        if let Some(ref mut cb) = progress {
            cb(i, total);
        }

        // Load the full device (with vectors) from the database.
        let mut device = match crate::database::find_device(paths, &candidate.name, model) {
            Ok(d) => d,
            Err(_) => {
                // Shouldn't happen (name came from the database), but skip
                // gracefully if the lookup fails.
                results.push(AutoFindEntry {
                    name: candidate.name.clone(),
                    manufacturer: candidate.manufacturer.clone(),
                    pass: false,
                    errors: u32::MAX,
                });
                continue;
            }
        };

        // Apply VCC override if specified.
        if vcc_code != 0xFF {
            device.voltages.vcc = vcc_code;
        }

        let device_arc = std::sync::Arc::new(device);

        // begin_transaction + logic_ic_test + end_transaction for each candidate.
        let test_result = (|| {
            handle.begin_transaction(device_arc)?;
            let r = logic_ic_test(handle);
            let _ = handle.end_transaction();
            r
        })();

        match test_result {
            Ok(tr) => results.push(AutoFindEntry {
                name: candidate.name.clone(),
                manufacturer: candidate.manufacturer.clone(),
                pass: tr.pass,
                errors: tr.errors,
            }),
            Err(e) => {
                if e.is_usb_communication_error() {
                    // USB communication failure (device suspended,
                    // disconnected, timed out) — abort the entire scan
                    // with a clear error instead of silently recording
                    // every candidate as "no match."
                    return Err(e);
                }
                // Non-USB protocol error (e.g. database bug, unexpected
                // response format) — record as failed and continue.
                results.push(AutoFindEntry {
                    name: candidate.name.clone(),
                    manufacturer: candidate.manufacturer.clone(),
                    pass: false,
                    errors: u32::MAX,
                });
            }
        }
    }

    // Final progress callback.
    if let Some(ref mut cb) = progress {
        cb(total, total);
    }

    // Sort: PASS first, then by fewest errors, then alphabetically.
    results.sort_by(|a, b| {
        b.pass
            .cmp(&a.pass)
            .then_with(|| a.errors.cmp(&b.errors))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(results)
}

/// Programmer family a firmware-update file targets.
///
/// Detected by [`detect_update_family`] and compared against the connected
/// model in [`firmware_update`] so a wrong-family file errors out cleanly
/// before the bootloader switch instead of failing deep in a format
/// parser — or worse, flashing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateFamily {
    /// `update.dat` — one file covers TL866A and TL866CS; the flasher
    /// picks the internal image by reported model.
    Tl866a,
    /// `UpdateII.dat`.
    Tl866iiPlus,
    /// `updateT48.dat`.
    T48,
    /// `updateT56.dat`.
    T56,
    /// `updateT76.dat`.
    T76,
}

impl UpdateFamily {
    /// Family a connected model expects its update file to belong to.
    fn of_model(model: ProgrammerModel) -> Self {
        match model {
            ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => Self::Tl866a,
            ProgrammerModel::Tl866iiPlus => Self::Tl866iiPlus,
            ProgrammerModel::T48 => Self::T48,
            ProgrammerModel::T56 => Self::T56,
            ProgrammerModel::T76 => Self::T76,
        }
    }

    /// Canonical update-file name for this family (shown in errors).
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Tl866a => "update.dat",
            Self::Tl866iiPlus => "UpdateII.dat",
            Self::T48 => "updateT48.dat",
            Self::T56 => "updateT56.dat",
            Self::T76 => "updateT76.dat",
        }
    }

    /// Display name of the programmer family (shown in errors).
    fn family_name(self) -> &'static str {
        match self {
            Self::Tl866a => "TL866A/CS",
            Self::Tl866iiPlus => "TL866II+",
            Self::T48 => "T48",
            Self::T56 => "T56",
            Self::T76 => "T76",
        }
    }
}

/// Sniff which programmer family a firmware-update file belongs to.
///
/// All XGecu-family formats share a 4-byte little-endian version word at
/// offset 0 whose high 16 bits are a family tag; these are checked first.
/// The TL866A/CS `update.dat` predates that scheme — encrypted, no magic —
/// so it is identified last by its fixed size. `None` means unrecognized;
/// callers should let the normal per-model validators report the problem.
pub fn detect_update_family(data: &[u8]) -> Option<UpdateFamily> {
    if data.len() >= 4 {
        match u32::from_le_bytes(data[..4].try_into().unwrap()) & 0xffff_0000 {
            tl866iiplus::UPDATE_FILE_VERSION => return Some(UpdateFamily::Tl866iiPlus),
            t48::T48_UPDATE_FILE_VERSION => return Some(UpdateFamily::T48),
            t56::T56_UPDATE_FILE_VERSION => return Some(UpdateFamily::T56),
            t76::T76_UPDATE_FILE_VERSION => return Some(UpdateFamily::T76),
            _ => {}
        }
    }
    (data.len() == tl866a::UPDATE_DAT_SIZE).then_some(UpdateFamily::Tl866a)
}

/// Flash new firmware from a binary image file.
///
/// Supported formats:
///  - TL866A/CS: `update.dat`
///  - TL866II+: `UpdateII.dat`
///  - T48: `updateT48.dat`
///  - T56: `updateT56.dat`
///  - T76: `updateT76.dat`
pub fn firmware_update(
    handle: &mut MiniproHandle,
    firmware_data: &[u8],
    out: &mut dyn std::io::Write,
    progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<()> {
    if let Some(family) = detect_update_family(firmware_data) {
        let expected = UpdateFamily::of_model(handle.info.model);
        if family != expected {
            return Err(MiniproError::Protocol(format!(
                "this file is {} firmware ({}), but the connected programmer \
                 is a {} — use {} instead",
                family.family_name(),
                family.file_name(),
                handle.info.model,
                expected.file_name(),
            )));
        }
    }
    match handle.info.model {
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => {
            tl866a::firmware_update_tl866a(handle, firmware_data, out, progress)
        }
        ProgrammerModel::T48 => t48::firmware_update_t48(handle, firmware_data, out, progress),
        ProgrammerModel::T56 => t56::firmware_update_t56(handle, firmware_data, out, progress),
        _ => handle.protocol.firmware_update(&handle.usb, firmware_data),
    }
}

/// Auto-detect an SPI flash chip by reading its JEDEC ID.
///
/// `id_type` selects the package: 0 = 8-pin SOP/DIP, 1 = 16-pin.
/// Returns the 3-byte JEDEC manufacturer+device ID packed into a u32.
///
/// On T56/T76 the SPI FPGA bitstream must be uploaded first — mirrors
/// upstream `t56_spi_autodetect`/`t76_spi_autodetect`: a synthetic device
/// with `protocol_id=0x03` and variant `0x1100` (8-pin) or `0x2100` (16-pin)
/// resolves `SPI25F11`/`SPI25F21` via the normal algorithm lookup, then the
/// protocol impl sends 0x37.
pub fn spi_autodetect(handle: &mut MiniproHandle, id_type: u8) -> Result<u32> {
    if matches!(
        handle.info.model,
        ProgrammerModel::T56 | ProgrammerModel::T76
    ) {
        let algo_path = handle
            .db_paths
            .as_ref()
            .and_then(|p| p.algorithms.as_ref())
            .ok_or_else(|| {
                MiniproError::Protocol(
                    "algorithm.xml not found — required to upload the SPI \
                     autodetect bitstream on T56/T76"
                        .into(),
                )
            })?;
        let device = Device {
            protocol_id: 0x03,
            variant: if id_type == 0 { 0x1100 } else { 0x2100 },
            ..Default::default()
        };
        let algo = crate::algorithm::get_algorithm(
            &device,
            handle.info.model,
            handle.icsp,
            crate::algorithm::V_3V3,
            algo_path,
        )?;
        handle
            .protocol
            .upload_bitstream(&handle.usb, &algo.bitstream)?;
    }
    handle.protocol.spi_autodetect(&handle.usb, id_type)
}

/// Result of an SPI autodetect with database lookup.
#[derive(Debug)]
pub struct SpiAutodetectResult {
    /// Raw JEDEC ID (3 bytes big-endian, packed into u32).
    pub jedec_id: u32,
    /// Devices in the database whose chip_id matches, filtered by pin count.
    pub matches: Vec<crate::database::DeviceListItem>,
}

/// Auto-detect an SPI flash chip and look up matching devices in the database.
///
/// Combines [`spi_autodetect`] with [`crate::database::find_devices_by_chip_id`].
/// `id_type` selects the package: 0 = 8-pin, 1 = 16-pin.  The pin count is
/// derived from `id_type` (8 or 16) and used to filter database matches.
///
/// Matches upstream C `spi_autodetect_and_exit()` behavior: reads the JEDEC ID
/// via firmware command 0x37, then searches `infoic.xml` for devices with the
/// same `chip_id` and matching pin count.
pub fn spi_autodetect_and_lookup(
    handle: &mut MiniproHandle,
    paths: &crate::database::DatabasePaths,
    id_type: u8,
) -> Result<SpiAutodetectResult> {
    let jedec_id = spi_autodetect(handle, id_type)?;
    let pin_count = match id_type {
        0 => 8,
        1 => 16,
        _ => 0, // wildcard — shouldn't happen with valid CLI input
    };
    let matches =
        crate::database::find_devices_by_chip_id(paths, jedec_id, pin_count, handle.info.model)?;
    Ok(SpiAutodetectResult { jedec_id, matches })
}

/// Chip read-stability health check.
///
/// Reads the chip `read_passes` times plus `id_runs` chip-ID reads, then
/// characterizes how the results disagree. Read-only — never modifies chip
/// contents. The device must already be open (`begin_transaction`).
///
/// `reference` is an optional known-good image (e.g. the file that was
/// written to the chip). When supplied, the effective read image is
/// compared against it — catching deterministic corruption that pure
/// stability analysis can't (all passes agreeing on the wrong data).
///
/// `progress` reports `(done, total)` in operation units (ID reads + full
/// reads). Mid-read failures are recorded and the remaining passes still
/// run — an intermittent chip may answer some passes and not others.
pub fn health_check(
    handle: &mut MiniproHandle,
    read_passes: usize,
    id_runs: usize,
    reference: Option<&[u8]>,
    mut progress: Option<&mut dyn FnMut(usize, usize)>,
) -> Result<crate::health::HealthReport> {
    let device = handle.device()?.clone();
    let size = handle.protocol.effective_code_size(&device) as usize;
    let total = id_runs + read_passes;
    let mut done = 0usize;

    // ── Chip-ID runs (cheap; a drifting ID is itself diagnostic) ────────
    let mut chip_ids = Vec::new();
    let mut chip_id_errors = Vec::new();
    if device.flags.has_chip_id {
        for _ in 0..id_runs {
            match handle.protocol.get_chip_id(&handle.usb, &device) {
                Ok((_id_type, id)) => chip_ids.push(id),
                Err(e) => chip_id_errors.push(e.to_string()),
            }
            done += 1;
            if let Some(ref mut f) = progress {
                f(done, total);
            }
        }
    }

    // ── Full-read passes ────────────────────────────────────────────────
    // Same memory-flat machinery as read_chip_stable: first completed
    // pass streams into a scratch image, later passes byte-compare and
    // retain only divergent blocks. The scratch is transient analysis
    // state — one capacity where the old design held one per pass.
    let blank = device.blank_value as u8;
    let mut scratch = vec![blank; size];
    let mut completed = 0usize;
    let mut pass_crcs = Vec::new();
    let mut pass_uniforms = Vec::new();
    let mut pass_errors = Vec::new();
    let mut divergent: std::collections::HashMap<(usize, usize), Vec<u8>> =
        std::collections::HashMap::new();
    let mut read_size = size.max(1);
    // Same divergence-retention cap as read_chip_stable — a hopeless chip
    // must not grow memory back toward passes×capacity.
    let mut budget = crate::health::DivergenceBudget::from_env();
    let mut divergence_capped = false;
    for i in 0..read_passes {
        let first = completed == 0;
        let compacted = completed;
        let result = if first {
            read_pass_streaming(
                handle,
                0x00,
                None,
                Some(&mut |offset, data: &[u8]| {
                    scratch[offset..offset + data.len()].copy_from_slice(data);
                    Ok(())
                }),
                None,
            )
        } else {
            let mut pass_retained: std::collections::HashMap<(usize, usize), Vec<u8>> =
                std::collections::HashMap::new();
            let mut cap_hit = false;
            // Per-pass accounting, as in read_chip_stable: incomplete-pass
            // retention is dropped memory and must not consume budget.
            let mut pass_reserved = 0usize;
            let r = read_pass_streaming(
                handle,
                0x00,
                None,
                Some(&mut |offset, data: &[u8]| {
                    if scratch[offset..offset + data.len()] != data[..] {
                        if budget.fits(pass_reserved + data.len()) {
                            pass_reserved += data.len();
                            pass_retained.insert((compacted, offset / read_size), data.to_vec());
                        } else {
                            cap_hit = true;
                            return Err(MiniproError::Protocol(
                                "divergence retention cap exceeded".to_string(),
                            ));
                        }
                    }
                    Ok(())
                }),
                None,
            );
            if r.is_ok() {
                budget.commit(pass_reserved);
                divergent.extend(pass_retained);
            }
            if cap_hit {
                divergence_capped = true;
            }
            r
        };
        match result {
            Ok(outcome) => {
                if first {
                    read_size = outcome.read_size;
                }
                pass_crcs.push(outcome.crc32);
                pass_uniforms.push(outcome.uniform);
                completed += 1;
            }
            Err(e) => {
                if !divergence_capped {
                    pass_errors.push(format!("read pass {}: {}", i + 1, e));
                }
            }
        }
        done += 1;
        if let Some(ref mut f) = progress {
            f(done, total);
        }
        if divergence_capped {
            break;
        }
    }

    let expected = if device.chip_id != 0 {
        Some(device.chip_id)
    } else {
        None
    };
    Ok(crate::health::build_report_sparse(
        device.name.clone(),
        size,
        read_passes,
        chip_ids,
        expected,
        chip_id_errors,
        &crate::health::SparsePasses {
            size,
            block_size: read_size,
            pass1: scratch,
            divergent,
            pass_count: completed,
            pass_crcs,
            pass_uniforms,
        },
        pass_errors,
        reference.map(|r| r.to_vec()),
        if divergence_capped {
            vec![format!(
                "divergence retention cap ({:.0} MB) exceeded — this chip is too unstable for exact analysis, so the remaining passes were skipped; treat it as unreadably unstable and reseat or replace it rather than trusting any read.",
                budget.cap() as f64 / 1048576.0
            )]
        } else {
            Vec::new()
        },
    ))
}
