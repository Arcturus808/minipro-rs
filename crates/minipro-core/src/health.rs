//! Chip read-stability health check.
//!
//! Diagnoses marginal/degrading chips by repeating chip-ID reads and full
//! memory reads, then characterizing how the results disagree. Motivating
//! case (2026-11): a PM25LV010 read cleanly months earlier but produced
//! non-deterministic corruption on both a TL866A and a T76 — the stored
//! bits were fine; the output driver was dying. Repeated reads surface
//! that in seconds.
//!
//! What this detects: *read-path* instability — weak/floating data-output
//! drivers, marginal contacts, intermittent HOLD#/WP# faults. Signature:
//! bytes that differ between repeated reads. What it does NOT detect:
//! stored-cell charge loss (a uniformly-rotten cell reads consistently)
//! or deterministic decode bugs (also consistent) — use a known-good
//! reference dump for those.

/// Per-region instability count for the disagreement map.
#[derive(Debug, Clone)]
pub struct RegionStat {
    /// Byte offset of the region start.
    pub start: usize,
    /// Region length in bytes (last region may be short).
    pub len: usize,
    /// Bytes within the region that disagreed across passes.
    pub unstable: usize,
}

/// Budget cap for sparse divergence retention in multi-pass reads.
///
/// Sparse retention is memory-flat only while divergence is sparse: a chip
/// so flaky that most blocks diverge on most passes accumulates retention
/// back toward passes×capacity — never worse than the pre-refactor dense
/// design, but unbounded. The budget caps that growth: when retaining one
/// more divergent block would exceed the cap, the pass in progress is
/// aborted and no further passes are started. The operation still produces
/// its report and image from the completed passes — the chip is unreadably
/// unstable at that point by definition, so exact majority voting has no
/// signal left to extract anyway, and stopping early saves the remaining
/// pass time on a hopeless chip.
pub struct DivergenceBudget {
    cap: usize,
    retained: usize,
}

impl DivergenceBudget {
    /// Budget with an explicit byte cap.
    pub fn new(cap: usize) -> Self {
        Self { cap, retained: 0 }
    }

    /// Budget from the `MINIPRO_DIVERGENCE_CAP_MB` environment override,
    /// defaulting to 256 MiB. A zero or negative value disables the cap
    /// (unbounded retention — the pre-guardrail behavior).
    pub fn from_env() -> Self {
        let mb = std::env::var("MINIPRO_DIVERGENCE_CAP_MB")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(256);
        if mb <= 0 {
            Self::new(usize::MAX)
        } else {
            Self::new(mb as usize * 1024 * 1024)
        }
    }

    /// Total bytes retained so far.
    pub fn retained(&self) -> usize {
        self.retained
    }

    /// The configured cap in bytes.
    pub fn cap(&self) -> usize {
        self.cap
    }

    /// Reserve `bytes` for another divergent block. Returns false — without
    /// reserving — once the cap would be exceeded.
    pub fn try_reserve(&mut self, bytes: usize) -> bool {
        if self.retained.saturating_add(bytes) > self.cap {
            return false;
        }
        self.retained += bytes;
        true
    }

    /// Would `additional` more retained bytes fit under the cap? Pure check
    /// — used with `commit` for per-pass accounting: a pass accumulates its
    /// retention privately and commits only on completion, so a pass that
    /// fails partway never consumes budget for memory it drops.
    pub fn fits(&self, additional: usize) -> bool {
        self.retained.saturating_add(additional) <= self.cap
    }

    /// Commit `bytes` of completed-pass retention. Pre-validated by `fits`
    /// block-by-block during the pass, so this cannot exceed the cap.
    pub fn commit(&mut self, bytes: usize) {
        self.retained += bytes;
    }
}

/// Overall health verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthVerdict {
    /// All read passes were byte-identical and the chip ID was stable.
    Stable,
    /// The JEDEC/chip ID returned different values across reads but the
    /// memory data was consistent.
    MarginalId,
    /// Memory contents differed between read passes.
    MarginalData,
    /// Reads were mutually consistent but diverge from the supplied
    /// reference image — either the chip holds different data or the
    /// read path corrupts deterministically.
    ReferenceMismatch,
    /// Every read pass failed — transport or chip never answered.
    TransportError,
    /// Some passes failed; results are from the completed subset only.
    Incomplete,
}

impl HealthVerdict {
    /// Short human-readable label for the verdict (e.g. `"STABLE"`).
    pub fn label(&self) -> &'static str {
        match self {
            Self::Stable => "STABLE",
            Self::MarginalId => "MARGINAL-ID",
            Self::MarginalData => "MARGINAL-DATA",
            Self::ReferenceMismatch => "REFERENCE-MISMATCH",
            Self::TransportError => "TRANSPORT-ERROR",
            Self::Incomplete => "INCOMPLETE",
        }
    }
}

/// Full report from [`crate::operations::health_check`].
#[derive(Debug)]
pub struct HealthReport {
    /// Selected device name.
    pub device_name: String,
    /// Code-memory size in bytes.
    pub size: usize,
    /// Requested full-read passes.
    pub read_passes_requested: usize,
    /// Full-read passes that completed.
    pub read_passes_completed: usize,
    /// Raw chip IDs observed (one per ID run; empty if unsupported).
    pub chip_ids: Vec<u32>,
    /// Expected chip ID from the database, if the device has one.
    pub chip_id_expected: Option<u32>,
    /// Per-pass errors for reads that failed mid-operation.
    pub pass_errors: Vec<String>,
    /// Per-pass error strings for chip-ID reads that failed.
    pub chip_id_errors: Vec<String>,
    /// CRC-32 of each completed read pass.
    pub pass_crcs: Vec<u32>,
    /// Number of byte positions that were not identical across passes.
    pub unstable_bytes: usize,
    /// Disagreement map over 4 KiB regions.
    pub regions: Vec<RegionStat>,
    /// Total bit positions where a minority read had 1 vs majority 0
    /// (flip direction consistent with weak/floating-high MISO).
    pub flips_up: u64,
    /// Total bit positions where a minority read had 0 vs majority 1.
    pub flips_down: u64,
    /// Dominant spacing between consecutive unstable bytes, when a clear
    /// periodicity exists (e.g. the every-512-byte boundary artifact).
    pub periodicity: Option<u32>,
    /// Human-readable characterization lines.
    pub notes: Vec<String>,
    /// Per-byte majority-vote reconstruction (present only when
    /// `unstable_bytes > 0` — a best-effort recovery dump).
    pub consensus: Option<Vec<u8>>,
    /// Byte positions where the effective read image (consensus when
    /// unstable, otherwise the single consistent image) differs from a
    /// caller-supplied reference. `None` when no reference was given —
    /// distinguishes "not compared" from "compared, zero mismatches".
    pub reference_mismatches: Option<usize>,
    /// Final verdict.
    pub verdict: HealthVerdict,
}

/// Region size for the disagreement map (4 KiB).
const REGION_SIZE: usize = 4096;

/// Minimum unstable bytes before periodicity analysis is attempted.
const MIN_PERIODIC_SAMPLE: usize = 8;

/// Detect dominant spacing between consecutive unstable offsets.
fn detect_periodicity(positions: &[usize]) -> Option<u32> {
    if positions.len() < MIN_PERIODIC_SAMPLE {
        return None;
    }
    // Histogram of consecutive deltas.
    let mut deltas: Vec<u32> = Vec::with_capacity(positions.len() - 1);
    for w in positions.windows(2) {
        let d = (w[1] - w[0]) as u32;
        if d > 0 {
            deltas.push(d);
        }
    }
    if deltas.is_empty() {
        return None;
    }
    // Mode delta wins when it covers most gaps.
    let mut counts: Vec<(u32, usize)> = Vec::new();
    for &d in &deltas {
        match counts.iter_mut().find(|(k, _)| *k == d) {
            Some((_, c)) => *c += 1,
            None => counts.push((d, 1)),
        }
    }
    counts.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
    let (delta, count) = counts[0];
    if count * 2 >= deltas.len() && delta >= 4 {
        Some(delta)
    } else {
        None
    }
}

/// Uniform-content check: `Some(0xFF)`/`Some(0x00)` if every byte is that value.
#[cfg(test)]
fn uniform_value(buf: &[u8]) -> Option<u8> {
    let first = *buf.first()?;
    if buf.iter().all(|&b| b == first) {
        Some(first)
    } else {
        None
    }
}

/// Sparse multi-pass observation — the memory-flat equivalent of
/// `Vec<Vec<u8>>` pass buffers.
///
/// The first completed pass is resident in full (it is either the output
/// image itself or the analysis scratch). Every later pass byte-compared
/// each block against it as the data streamed past; only blocks that
/// *diverged* were retained. A position in a non-divergent block is
/// therefore provably byte-identical across all passes — it cannot
/// contribute to instability statistics and needs no storage — while
/// positions inside divergent blocks keep exact per-pass bytes, so the
/// majority-vote and flip-direction analysis is bit-for-bit the same
/// computation the dense design ran.
///
/// Memory: O(C + divergent_volume) instead of O(passes x C). In the
/// common stable case the divergent map is empty and cost is exactly one
/// image — the consumer's inherent floor.
pub(crate) struct SparsePasses {
    /// Image size in bytes (all passes are exactly this by construction).
    pub size: usize,
    /// Read-block granularity divergence was tracked at.
    pub block_size: usize,
    /// First completed pass, full size.
    pub pass1: Vec<u8>,
    /// `(pass_index, block_index)` -> block bytes as read in that pass,
    /// retained only for blocks diverging from pass 1. `pass_index` is
    /// the compacted completed-pass index (0 = pass 1 itself, so keys
    /// only exist for indices >= 1).
    pub divergent: std::collections::HashMap<(usize, usize), Vec<u8>>,
    /// Number of completed passes.
    pub pass_count: usize,
    /// CRC-32 of each completed pass in order.
    pub pass_crcs: Vec<u32>,
    /// Uniform-value signature of each completed pass in order.
    pub pass_uniforms: Vec<Option<u8>>,
}

impl SparsePasses {
    /// Byte value at `pos` in completed pass `pass` — pass-1 bytes stand
    /// in for every pass that did not diverge there, which is exact:
    /// non-divergent blocks are byte-identical by construction.
    fn value_at(&self, pass: usize, pos: usize) -> u8 {
        if pass > 0 {
            if let Some(b) = self.divergent.get(&(pass, pos / self.block_size)) {
                return b[pos % self.block_size];
            }
        }
        self.pass1[pos]
    }
}

/// Sparse counterpart of `analyze`: the same majority-vote,
/// unstable-position, and flip-direction computation, iterating only
/// positions where divergence is possible. Returns the consensus image
/// (present only when instability exists — pass-1 image with unstable
/// positions patched to majority values), sorted unstable positions, and
/// the flip counters.
fn analyze_sparse(sp: &SparsePasses) -> (Option<Vec<u8>>, Vec<usize>, u64, u64) {
    let mut blocks: Vec<usize> = sp.divergent.keys().map(|&(_, b)| b).collect();
    blocks.sort_unstable();
    blocks.dedup();

    let mut unstable_positions = Vec::new();
    let mut patches: Vec<(usize, u8)> = Vec::new();
    let mut flips_up = 0u64;
    let mut flips_down = 0u64;

    for &blk in &blocks {
        let start = blk * sp.block_size;
        let end = (start + sp.block_size).min(sp.size);
        for pos in start..end {
            // Identical vote logic to the dense analyzer: pass-1 seed,
            // challenger counting across all passes.
            let mut best_val = sp.value_at(0, pos);
            let mut best_count = 1usize;
            let mut any_diff = false;
            for pass in 1..sp.pass_count {
                let v = sp.value_at(pass, pos);
                if v == best_val {
                    best_count += 1;
                } else {
                    any_diff = true;
                    let count = (0..sp.pass_count)
                        .filter(|&pp| sp.value_at(pp, pos) == v)
                        .count();
                    if count > best_count {
                        best_count = count;
                        best_val = v;
                    }
                }
            }
            if any_diff {
                unstable_positions.push(pos);
                patches.push((pos, best_val));
                for pass in 0..sp.pass_count {
                    let v = sp.value_at(pass, pos);
                    if v == best_val {
                        continue;
                    }
                    flips_up += (v & !best_val).count_ones() as u64;
                    flips_down += (!v & best_val).count_ones() as u64;
                }
            }
        }
    }

    let consensus = if unstable_positions.is_empty() {
        None
    } else {
        let mut img = sp.pass1.clone();
        for (pos, v) in patches {
            img[pos] = v;
        }
        Some(img)
    };
    (consensus, unstable_positions, flips_up, flips_down)
}

/// Build the report from sparse pass observations — identical report
/// semantics to the dense era, memory-flat cost. `prelude_notes` are
/// inserted at the read-pass-analysis boundary (the dense compatibility
/// shim uses them for the length-mismatch note, a case the streaming
/// engine cannot produce).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_report_sparse(
    device_name: String,
    size: usize,
    read_passes_requested: usize,
    chip_ids: Vec<u32>,
    chip_id_expected: Option<u32>,
    chip_id_errors: Vec<String>,
    sparse: &SparsePasses,
    pass_errors: Vec<String>,
    reference: Option<Vec<u8>>,
    prelude_notes: Vec<String>,
) -> HealthReport {
    let pass_crcs = sparse.pass_crcs.clone();
    let pass_count = sparse.pass_count;

    let mut notes = Vec::new();
    let mut reference_mismatches = None;

    // -- Chip ID analysis --
    let mut unique_ids: Vec<u32> = chip_ids.clone();
    unique_ids.sort_unstable();
    unique_ids.dedup();
    if !chip_ids.is_empty() {
        // Stuck-bus detection: 0x0 and any-width all-ones (0xFF, 0xFFFF, ...)
        // are the MISO-held-low / floating-high signatures, not real IDs.
        // `(id + 1).is_power_of_two()` matches both cases at any width.
        let all_stuck = unique_ids
            .iter()
            .all(|&id| id.wrapping_add(1).is_power_of_two());
        if all_stuck {
            let seen: Vec<String> = unique_ids
                .iter()
                .map(|id| format!("0x{:06x}", id))
                .collect();
            notes.push(format!(
                "chip-ID reads returned only stuck-bus values ({}) — chip is not \
                 answering the ID command (contact, HOLD#/WP#, or dead output stage)",
                seen.join(", ")
            ));
        } else if unique_ids.len() > 1 {
            let seen: Vec<String> = unique_ids
                .iter()
                .map(|id| format!("0x{:06x}", id))
                .collect();
            notes.push(format!(
                "chip ID unstable across {} reads — saw {}",
                chip_ids.len(),
                seen.join(", ")
            ));
        }
        if let Some(expected) = chip_id_expected {
            let exp = crate::operations::normalize_chip_id(expected);
            if unique_ids
                .iter()
                .all(|id| crate::operations::normalize_chip_id(*id) != exp)
            {
                notes.push(format!(
                    "no read matched expected chip ID 0x{:06x} — wrong chip or missing device",
                    expected
                ));
            }
        }
    }

    // -- Read-pass analysis --
    notes.extend(prelude_notes);
    let mut consensus = None;
    let mut unstable_bytes = 0usize;
    let mut regions: Vec<RegionStat> = Vec::new();
    let mut flips_up = 0u64;
    let mut flips_down = 0u64;
    let mut periodicity = None;

    if pass_count >= 2 {
        let (cons, unstable, fu, fd) = analyze_sparse(sparse);
        let n_unstable = unstable.len();
        flips_up = fu;
        flips_down = fd;
        unstable_bytes = n_unstable;
        let min_len = sparse.size;

        if n_unstable == 0 {
            notes.push(format!(
                "{}/{} read passes byte-identical",
                pass_count, read_passes_requested
            ));
            if let Some(Some(v)) = sparse.pass_uniforms.first() {
                notes.push(format!(
                    "all reads uniform 0x{:02x} — blank chip or chip not responding",
                    v
                ));
            }
        } else {
            consensus = cons;
            let mut buckets: Vec<usize> = vec![0; min_len.div_ceil(REGION_SIZE)];
            for &pos in &unstable {
                buckets[pos / REGION_SIZE] += 1;
            }
            for (i, &u) in buckets.iter().enumerate() {
                if u > 0 {
                    let start = i * REGION_SIZE;
                    regions.push(RegionStat {
                        start,
                        len: REGION_SIZE.min(min_len - start),
                        unstable: u,
                    });
                }
            }

            periodicity = detect_periodicity(&unstable);
            let pct = n_unstable as f64 * 100.0 / min_len as f64;
            notes.push(format!(
                "{} byte position{} ({:.2}% of chip) disagreed across {} passes",
                n_unstable,
                if n_unstable == 1 { "" } else { "s" },
                pct,
                pass_count
            ));
            if let Some(d) = periodicity {
                notes.push(format!(
                    "unstable bytes cluster at every-{}-byte boundaries — deterministic-looking artifact (data structure or decode quirk), not random noise",
                    d
                ));
            }
            let total_flips = flips_up + flips_down;
            if total_flips > 0 {
                let up_pct = flips_up * 100 / total_flips;
                if up_pct >= 75 {
                    notes.push(
                        "bit flips biased strongly 0→1 — consistent with weak/floating data-output drive (MISO)"
                            .to_string(),
                    );
                } else if up_pct <= 25 {
                    notes.push(
                        "bit flips biased strongly 1→0 — consistent with output held low / CS or addressing fault"
                            .to_string(),
                    );
                }
            }
            // Uniform passes among the set.
            for (idx, u) in sparse.pass_uniforms.iter().enumerate() {
                if let Some(v) = u {
                    notes.push(format!(
                        "pass {} returned all-0x{:02x} — chip stopped responding mid-test",
                        idx + 1,
                        v
                    ));
                    break;
                }
            }
        }
    }

    // -- Reference comparison --
    // Compare the *effective* image — the consensus reconstruction when
    // reads disagreed, otherwise the single consistent image — against a
    // caller-supplied reference. This catches deterministic corruption
    // that stability analysis can't (all N passes agreeing on the wrong
    // data), and answers "did I read what I meant to write?".
    if let Some(reference) = reference {
        let image: Option<&[u8]> = match (&consensus, pass_count) {
            (Some(c), _) => Some(c.as_slice()),
            (None, n) if n >= 1 => Some(sparse.pass1.as_slice()),
            _ => None,
        };
        if let Some(image) = image {
            let cmp_len = image.len().min(reference.len());
            if reference.len() != image.len() {
                notes.push(format!(
                    "reference is {} bytes vs image {} — compared first {} bytes",
                    reference.len(),
                    image.len(),
                    cmp_len
                ));
            }
            let mut mismatches = 0usize;
            let mut first_mismatch = None;
            for i in 0..cmp_len {
                if image[i] != reference[i] {
                    mismatches += 1;
                    if first_mismatch.is_none() {
                        first_mismatch = Some(i);
                    }
                }
            }
            reference_mismatches = Some(mismatches);
            if mismatches == 0 {
                notes.push("read image matches reference exactly".to_string());
            } else {
                notes.push(format!(
                    "{} byte position{} differ{} from reference (first at 0x{:06x}) — \
                     consistent divergence: chip contents differ, or the read path \
                     corrupts deterministically",
                    mismatches,
                    if mismatches == 1 { "" } else { "s" },
                    if mismatches == 1 { "s" } else { "" },
                    first_mismatch.unwrap_or(0)
                ));
            }
        }
    }

    let verdict = if pass_count == 0 && !pass_errors.is_empty() {
        HealthVerdict::TransportError
    } else if unstable_bytes > 0 {
        HealthVerdict::MarginalData
    } else if unique_ids.len() > 1 {
        HealthVerdict::MarginalId
    } else if reference_mismatches.unwrap_or(0) > 0 {
        HealthVerdict::ReferenceMismatch
    } else if !pass_errors.is_empty() || pass_count < read_passes_requested.min(2) {
        HealthVerdict::Incomplete
    } else {
        HealthVerdict::Stable
    };

    HealthReport {
        device_name,
        size,
        read_passes_requested,
        read_passes_completed: pass_count,
        chip_ids,
        chip_id_expected,
        chip_id_errors,
        pass_errors,
        pass_crcs,
        unstable_bytes,
        regions,
        flips_up,
        flips_down,
        periodicity,
        notes,
        consensus,
        reference_mismatches,
        verdict,
    }
}

/// Build the report from raw pass data — dense compatibility shim over
/// [`build_report_sparse`]. Retained for the test suite: production paths
/// stream into sparse observations directly, but the dense fixture style
/// keeps the analysis semantics pinned end-to-end (the conversion itself
/// exercises the same divergence logic the streaming engine uses).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_report(
    device_name: String,
    size: usize,
    read_passes_requested: usize,
    chip_ids: Vec<u32>,
    chip_id_expected: Option<u32>,
    chip_id_errors: Vec<String>,
    reads: Vec<Vec<u8>>,
    pass_errors: Vec<String>,
    reference: Option<Vec<u8>>,
) -> HealthReport {
    let pass_crcs: Vec<u32> = reads
        .iter()
        .map(|r| crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC).checksum(r))
        .collect();
    let pass_uniforms: Vec<Option<u8>> = reads.iter().map(|r| uniform_value(r)).collect();

    // Length-mismatch defense (test-only in practice — the streaming
    // engine always produces exactly `size` per pass): clamp the analysis
    // to the shortest buffer and carry the note in as a prelude.
    let min_len = reads.iter().map(|r| r.len()).min().unwrap_or(0);
    let mut prelude_notes = Vec::new();
    if min_len < size {
        prelude_notes.push(format!(
            "read passes returned differing lengths — comparing first {} bytes",
            min_len
        ));
    }

    let block_size = REGION_SIZE;
    let pass1: Vec<u8> = reads
        .first()
        .map(|r| r[..min_len].to_vec())
        .unwrap_or_default();
    let mut divergent = std::collections::HashMap::new();
    for (pass, r) in reads.iter().enumerate().skip(1) {
        let trimmed = &r[..min_len];
        for (blk, chunk) in trimmed.chunks(block_size).enumerate() {
            if pass1.get(blk * block_size..blk * block_size + chunk.len()) != Some(chunk) {
                divergent.insert((pass, blk), chunk.to_vec());
            }
        }
    }

    build_report_sparse(
        device_name,
        size,
        read_passes_requested,
        chip_ids,
        chip_id_expected,
        chip_id_errors,
        &SparsePasses {
            size: min_len,
            block_size,
            pass1,
            divergent,
            pass_count: reads.len(),
            pass_crcs,
            pass_uniforms,
        },
        pass_errors,
        reference,
        prelude_notes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads_eq(a: &[Vec<u8>]) -> HealthReport {
        build_report(
            "test".into(),
            a[0].len(),
            a.len(),
            Vec::new(),
            None,
            Vec::new(),
            a.to_vec(),
            Vec::new(),
            None,
        )
    }

    fn reads_ref(a: &[Vec<u8>], reference: &[u8]) -> HealthReport {
        build_report(
            "test".into(),
            a[0].len(),
            a.len(),
            Vec::new(),
            None,
            Vec::new(),
            a.to_vec(),
            Vec::new(),
            Some(reference.to_vec()),
        )
    }

    #[test]
    fn identical_reads_are_stable() {
        let r = reads_eq(&[vec![0xAA; 64], vec![0xAA; 64], vec![0xAA; 64]]);
        assert_eq!(r.verdict, HealthVerdict::Stable);
        assert_eq!(r.unstable_bytes, 0);
        assert!(r.consensus.is_none());
    }

    #[test]
    fn single_unstable_byte_is_marginal() {
        let mut a = vec![0u8; 64];
        let mut b = vec![0u8; 64];
        b[10] = 1;
        a[20] = 0; // same in both — stable
        let r = reads_eq(&[a, b]);
        assert_eq!(r.verdict, HealthVerdict::MarginalData);
        assert_eq!(r.unstable_bytes, 1);
        assert_eq!(r.consensus.as_ref().unwrap()[10], 0); // majority wins
        assert_eq!(r.flips_up, 1);
        assert_eq!(r.flips_down, 0);
    }

    #[test]
    fn periodic_strays_detected() {
        // Unstable bytes at exact 512-byte spacing like the LE25FS406M case.
        let size = 8 * 512 + 1;
        let a = vec![0xFF; size];
        let mut b = vec![0xFF; size];
        for i in 0..8 {
            b[i * 512] = 0x7F; // 0→1..0 direction: majority FF, minority 7F
        }
        let r = reads_eq(&[a, b]);
        assert_eq!(r.periodicity, Some(512));
        assert_eq!(r.unstable_bytes, 8);
        assert_eq!(r.flips_down, 8); // 7F differs from FF by one cleared bit
        assert!(r
            .notes
            .iter()
            .any(|n| n.contains("every-512-byte boundaries")));
    }

    #[test]
    fn drifting_id_is_marginal_id() {
        let r = build_report(
            "pm25".into(),
            4,
            2,
            vec![0x9d7c, 0xdf7e, 0x9d7c],
            Some(0x9d7c),
            Vec::new(),
            vec![vec![0xAA; 4], vec![0xAA; 4]],
            Vec::new(),
            None,
        );
        assert_eq!(r.verdict, HealthVerdict::MarginalId);
        assert!(r.notes.iter().any(|n| n.contains("chip ID unstable")));
    }

    #[test]
    fn stuck_bus_ids_reported_as_no_response() {
        // Real case: PM25LV010 on T48 returned only 0x000000/0x00ffff across
        // 20 ID reads while data stayed stable — MISO stuck, not drifting.
        let r = build_report(
            "pm25".into(),
            4,
            2,
            vec![0, 0xffff, 0, 0xffff],
            Some(0x9d7c),
            Vec::new(),
            vec![vec![0xAA; 4], vec![0xAA; 4]],
            Vec::new(),
            None,
        );
        assert_eq!(r.verdict, HealthVerdict::MarginalId);
        assert!(r.notes.iter().any(|n| n.contains("stuck-bus")));
    }

    #[test]
    fn all_passes_failed_is_transport_error() {
        let r = build_report(
            "x".into(),
            4,
            3,
            Vec::new(),
            None,
            Vec::new(),
            Vec::new(),
            vec!["usb error".into()],
            None,
        );
        assert_eq!(r.verdict, HealthVerdict::TransportError);
    }

    #[test]
    fn consensus_majority_vote() {
        // 3 passes: position 5 reads [0x10, 0xFF, 0x10] → consensus 0x10.
        let mut a = vec![0x10; 8];
        let mut b = vec![0x10; 8];
        let c = vec![0x10; 8];
        b[5] = 0xFF;
        a[5] = 0x10;
        let r = reads_eq(&[a, b, c]);
        assert_eq!(r.unstable_bytes, 1);
        assert_eq!(r.consensus.unwrap()[5], 0x10);
    }

    #[test]
    fn uniform_blank_reads_are_stable_not_no_response() {
        // An all-0xFF chip and a dead chip are indistinguishable from reads
        // alone — verdict stays Stable with a note, never a chip-failure call.
        let r = reads_eq(&[vec![0xFF; 32], vec![0xFF; 32]]);
        assert_eq!(r.verdict, HealthVerdict::Stable);
        assert!(r.notes.iter().any(|n| n.contains("blank chip")));
    }

    #[test]
    fn mid_pass_failure_is_incomplete() {
        // 2 of 5 passes completed, rest erred — data was consistent, but the
        // failed passes keep this from being a clean Stable.
        let r = build_report(
            "x".into(),
            4,
            5,
            Vec::new(),
            None,
            Vec::new(),
            vec![vec![0xAA; 4], vec![0xAA; 4]],
            vec!["pass 3: usb timeout".into()],
            None,
        );
        assert_eq!(r.verdict, HealthVerdict::Incomplete);
        assert_eq!(r.read_passes_completed, 2);
    }

    #[test]
    fn single_pass_alone_is_incomplete() {
        // One pass succeeded but nothing to compare against.
        let r = build_report(
            "x".into(),
            4,
            3,
            Vec::new(),
            None,
            Vec::new(),
            vec![vec![0xAA; 4]],
            vec!["pass 2: usb timeout".into(), "pass 3: usb timeout".into()],
            None,
        );
        assert_eq!(r.verdict, HealthVerdict::Incomplete);
    }

    #[test]
    fn mismatched_pass_lengths_compare_shorter() {
        // A short pass must not panic the analyzer; comparison clamps to the
        // shortest buffer and notes the truncation.
        let r = reads_eq(&[vec![0x00; 64], vec![0x00; 32]]);
        assert_eq!(r.read_passes_completed, 2);
        assert!(r.notes.iter().any(|n| n.contains("differing lengths")));
    }

    #[test]
    fn flips_down_direction_detected() {
        // Majority 0x00, minority 0xFF → all 8 bits read 1 in minority → 0→1.
        let a = vec![0x00; 16];
        let mut b = vec![0x00; 16];
        b[3] = 0xFF;
        let r = reads_eq(&[a, b]);
        assert_eq!(r.flips_up, 8);
        assert_eq!(r.flips_down, 0);
    }

    #[test]
    fn matching_reference_stays_stable() {
        let img = vec![0x5Au8; 32];
        let r = reads_ref(&[img.clone(), img.clone()], &img);
        assert_eq!(r.verdict, HealthVerdict::Stable);
        assert_eq!(r.reference_mismatches, Some(0));
        assert!(r.notes.iter().any(|n| n.contains("matches reference")));
    }

    #[test]
    fn stable_reads_diverging_from_reference() {
        // Every pass agrees — but on the wrong data. Stability alone would
        // call this Stable; the reference exposes consistent corruption.
        let reads = vec![vec![0xAA; 32], vec![0xAA; 32], vec![0xAA; 32]];
        let mut reference = vec![0xAA; 32];
        reference[10] = 0xAB;
        let r = reads_ref(&reads, &reference);
        assert_eq!(r.verdict, HealthVerdict::ReferenceMismatch);
        assert_eq!(r.reference_mismatches, Some(1));
    }

    #[test]
    fn unstable_reads_compare_consensus_to_reference() {
        // Consensus vote determines the effective image for the reference
        // comparison; instability still wins the verdict (MarginalData).
        let mut a = vec![0x00; 16];
        let b = vec![0x00; 16];
        a[4] = 0xFF;
        let r = reads_ref(&[a, b, vec![0x00; 16]], &[0x00; 16]);
        assert_eq!(r.verdict, HealthVerdict::MarginalData);
        assert_eq!(r.reference_mismatches, Some(0));
    }

    #[test]
    fn shorter_reference_compares_prefix() {
        let reads = vec![vec![0x77; 64], vec![0x77; 64]];
        let r = reads_ref(&reads, &[0x77; 32]);
        assert_eq!(r.reference_mismatches, Some(0));
        assert!(r
            .notes
            .iter()
            .any(|n| n.contains("compared first 32 bytes")));
    }
    // ---- Sparse-machinery tests --------------------------------------
    // These construct SparsePasses directly — exactly the shape the
    // streaming retention feeds in production — and pin the block-keyed
    // indexing, stand-in semantics, and vote behavior that the dense
    // shim (fixed REGION_SIZE blocking) cannot exercise.

    fn sparse_report(sp: &SparsePasses) -> HealthReport {
        build_report_sparse(
            "test".into(),
            sp.size,
            sp.pass_count,
            Vec::new(),
            None,
            Vec::new(),
            sp,
            Vec::new(),
            None,
            Vec::new(),
        )
    }

    fn sparse_passes(
        size: usize,
        block_size: usize,
        pass_count: usize,
        pass1: Vec<u8>,
        divergent: std::collections::HashMap<(usize, usize), Vec<u8>>,
    ) -> SparsePasses {
        SparsePasses {
            size,
            block_size,
            pass1,
            divergent,
            pass_count,
            pass_crcs: vec![0; pass_count],
            pass_uniforms: vec![None; pass_count],
        }
    }

    /// Build a divergent block entry for `pass` at the block containing
    /// `pos`, holding `value` at `pos` and pass-1 bytes elsewhere in the
    /// block — mirroring what the streaming retention stores (full
    /// blocks, not single bytes).
    fn diverging_block(
        pass1: &[u8],
        block_size: usize,
        pass: usize,
        pos: usize,
        value: u8,
    ) -> ((usize, usize), Vec<u8>) {
        let blk = pos / block_size;
        let start = blk * block_size;
        let end = (start + block_size).min(pass1.len());
        let mut bytes = pass1[start..end].to_vec();
        bytes[pos - start] = value;
        ((pass, blk), bytes)
    }

    #[test]
    fn sparse_block_indexing_attributes_positions_exactly() {
        // 32 bytes in 8-byte blocks; pass 2 diverges only at position 20
        // (block 2, within-block index 4). Positions elsewhere in the same
        // retained block must NOT count as unstable — their retained bytes
        // equal pass 1.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 20, 0x01);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.unstable_bytes, 1);
        assert_eq!(r.consensus.as_ref().unwrap()[20], 0x00);
        // Majority 0x00 vs minority 0x01: one bit flipped up.
        assert_eq!(r.flips_up, 1);
        assert_eq!(r.flips_down, 0);
        // The unstable position lands in the first (only) 4 KiB region.
        assert_eq!(r.regions.len(), 1);
        assert_eq!(r.regions[0].unstable, 1);
    }

    #[test]
    fn sparse_nondivergent_pass_stands_in_with_pass1_bytes() {
        // Pass 2 diverges at pos 20; pass 3 read the same block but matched
        // pass 1, so it has NO retention entry. The vote must count pass 3
        // as pass-1's value: 0x00 wins 2:1 over 0xFF.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 20, 0xFF);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.consensus.as_ref().unwrap()[20], 0x00);
        assert_eq!(r.unstable_bytes, 1);
    }

    #[test]
    fn sparse_multiple_distinct_minority_values_keep_pass1_on_tie() {
        // The case block-hashing could not represent: pass1=0x00, pass2=0x01,
        // pass3=0x02 at the same position — three distinct values at 1:1:1.
        // No challenger is strictly greater than the seed, so consensus stays
        // pass-1's value, but the byte is still unstable.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 10, 0x01);
        divergent.insert(k, v);
        let (k, v) = diverging_block(&pass1, 8, 2, 10, 0x02);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.unstable_bytes, 1);
        assert_eq!(r.consensus.as_ref().unwrap()[10], 0x00);
        // Both minority passes flip bits up against the 0x00 consensus.
        assert_eq!(r.flips_up, 2); // one bit in 0x01 + one bit in 0x02
        assert_eq!(r.flips_down, 0);
    }

    #[test]
    fn sparse_divergence_appearing_only_in_later_pass() {
        // Passes 1+2 agree; the first divergence shows up in pass 3. The
        // vote is 2:1 for pass-1's value and the position is unstable.
        let pass1 = vec![0xAA; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 2, 5, 0xAB);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.unstable_bytes, 1);
        assert_eq!(r.consensus.as_ref().unwrap()[5], 0xAA);
    }

    #[test]
    fn sparse_value_diverging_then_returning_to_reference() {
        // Pass 2 reads 0xFF where passes 1 and 3 read 0x00 — the classic
        // transient. Consensus is the reference value; the flip accounting
        // counts only the one divergent pass.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 12, 0xFF);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.consensus.as_ref().unwrap()[12], 0x00);
        assert_eq!(r.flips_up, 8); // 0xFF vs 0x00: eight 0->1 bits
        assert_eq!(r.flips_down, 0);
    }

    #[test]
    fn sparse_flip_direction_down_counted() {
        // Minority has bits CLEARED relative to consensus: pass1=pass3=0xFF,
        // pass2=0x0F at pos 8 — four bits flip down.
        let pass1 = vec![0xFF; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 8, 0x0F);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.consensus.as_ref().unwrap()[8], 0xFF);
        assert_eq!(r.flips_down, 4);
        assert_eq!(r.flips_up, 0);
    }

    #[test]
    fn sparse_strictly_greater_challenger_wins() {
        // 5 passes: pass1=pass2=0x00, passes 3-5=0x01 — challenger leads 3:2
        // and must replace the seed. pass1 image has 0x00; the consensus
        // patches the position to 0x01.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        for pass in 2..5 {
            let (k, v) = diverging_block(&pass1, 8, pass, 3, 0x01);
            divergent.insert(k, v);
        }
        let sp = sparse_passes(32, 8, 5, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.consensus.as_ref().unwrap()[3], 0x01);
        assert_eq!(r.unstable_bytes, 1);
    }

    #[test]
    fn sparse_tie_does_not_unseat_pass1() {
        // 4 passes at 2:2 (passes 1-2 = 0x00, passes 3-4 = 0x01). The
        // challenger needs strictly-greater, so consensus keeps pass-1's
        // value — the order-sensitive tie rule the dense analyzer pinned.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        for pass in [2usize, 3] {
            let (k, v) = diverging_block(&pass1, 8, pass, 3, 0x01);
            divergent.insert(k, v);
        }
        let sp = sparse_passes(32, 8, 4, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.consensus.as_ref().unwrap()[3], 0x00);
        assert_eq!(r.unstable_bytes, 1);
    }

    #[test]
    fn sparse_partial_final_block_indexes_correctly() {
        // size 20 with 8-byte blocks: block 2 is partial (positions 16-19,
        // 4 bytes). Divergence at position 18 must resolve within the
        // shortened retained block, not overflow or misattribute.
        let pass1 = vec![0x55; 20];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 18, 0x56);
        assert_eq!(v.len(), 4); // the fixture itself must be partial-length
        divergent.insert(k, v);
        let sp = sparse_passes(20, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.unstable_bytes, 1);
        assert_eq!(r.consensus.as_ref().unwrap()[18], 0x55);
    }

    #[test]
    fn sparse_two_passes_diverging_in_same_block_kept_separately() {
        // Passes 2 and 3 both diverge in the same block but at different
        // positions — independent keys (pass, blk) must not collide.
        let pass1 = vec![0x00; 32];
        let mut divergent = std::collections::HashMap::new();
        let (k, v) = diverging_block(&pass1, 8, 1, 10, 0x01);
        divergent.insert(k, v);
        let (k, v) = diverging_block(&pass1, 8, 2, 11, 0x02);
        divergent.insert(k, v);
        let sp = sparse_passes(32, 8, 3, pass1, divergent);
        let r = sparse_report(&sp);
        assert_eq!(r.unstable_bytes, 2);
        assert_eq!(r.consensus.as_ref().unwrap()[10], 0x00);
        assert_eq!(r.consensus.as_ref().unwrap()[11], 0x00);
    }

    #[test]
    fn sparse_stable_when_divergent_map_empty() {
        // The common case: every comparison pass matched byte-for-byte,
        // nothing retained — report is stable with no consensus copy.
        let sp = sparse_passes(64, 8, 5, vec![0x77; 64], std::collections::HashMap::new());
        let r = sparse_report(&sp);
        assert_eq!(r.verdict, HealthVerdict::Stable);
        assert_eq!(r.unstable_bytes, 0);
        assert!(r.consensus.is_none());
    }
    #[test]
    fn divergence_budget_reserves_until_cap() {
        let mut b = DivergenceBudget::new(1000);
        assert!(b.try_reserve(400));
        assert!(b.try_reserve(400));
        assert_eq!(b.retained(), 800);
        // 800 + 400 would exceed 1000 — refused, nothing reserved.
        assert!(!b.try_reserve(400));
        assert_eq!(b.retained(), 800);
        // Exactly fitting the remainder is fine.
        assert!(b.try_reserve(200));
        assert_eq!(b.retained(), 1000);
        assert!(!b.try_reserve(1));
    }

    #[test]
    fn divergence_budget_exact_cap_boundary() {
        let mut b = DivergenceBudget::new(64);
        assert!(b.try_reserve(64));
        assert!(!b.try_reserve(1));
    }

    #[test]
    fn divergence_budget_fits_is_pure_and_commit_charges() {
        // The per-pass pattern: fits() validates without reserving,
        // commit() charges completed-pass retention afterwards.
        let mut b = DivergenceBudget::new(1000);
        assert!(b.fits(1000));
        assert!(!b.fits(1001));
        assert_eq!(b.retained(), 0); // fits reserved nothing
        b.commit(600);
        assert_eq!(b.retained(), 600);
        assert!(b.fits(400));
        assert!(!b.fits(401));
        b.commit(400);
        assert_eq!(b.retained(), 1000);
        assert!(!b.fits(1));
    }

    #[test]
    fn divergence_budget_uncommitted_pass_leaves_budget_untouched() {
        // Simulates the dropped-pass case: fits-validated accumulation
        // that never commits (pass failed partway) must not consume budget —
        // the memory was dropped, so charging for it would be a leak.
        let b = DivergenceBudget::new(100);
        let mut pass_reserved = 0usize;
        for _ in 0..3 {
            assert!(b.fits(pass_reserved + 30));
            pass_reserved += 30;
        }
        // Pass "fails" — no commit. Budget must still be empty.
        assert_eq!(b.retained(), 0);
        assert!(b.fits(100));
    }

    #[test]
    fn divergence_budget_saturates_instead_of_overflowing() {
        let mut b = DivergenceBudget::new(10);
        // usize::MAX-sized reservation must not wrap around the cap check.
        assert!(!b.try_reserve(usize::MAX));
        assert_eq!(b.retained(), 0);
    }
}
