//! Smart firmware diff — byte-aligned comparison with three-way tail classification.
//!
//! Compares two binary buffers (e.g., a chip dump and a reference file) and
//! classifies differences into:
//! - **Differing bytes** — both buffers have data at this offset, but values differ
//! - **Padding-tail** — offsets beyond the shorter buffer where the longer buffer
//!   is all erase-value (benign, not a real diff)
//! - **Anomalous-tail** — offsets beyond the shorter buffer where the longer buffer
//!   has non-erase-value data (real problem: truncated read, wrong chip, or
//!   leftover data from previous programming)
//!
//! The erase value is configurable per device (NOR flash erases to `0xFF`,
//! some EEPROM/NAND erase to `0x00`).

use serde::Serialize;

/// A single byte that differs between the two buffers.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct DiffEntry {
    /// Offset where the difference was found.
    pub offset: usize,
    /// Value in buffer A (the "left" / chip-dump side).
    pub value_a: u8,
    /// Value in buffer B (the "right" / reference-file side).
    pub value_b: u8,
}

/// Classification of a tail region — bytes that exist in one buffer but not the other.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum TailKind {
    /// The longer buffer is all erase-value in this range — benign padding.
    Padding,
    /// The longer buffer has non-erase-value data in this range — real problem.
    Anomalous,
}

/// A contiguous tail region beyond the shorter buffer's length.
#[derive(Debug, Clone, Serialize)]
pub struct TailRegion {
    /// Start offset (inclusive) — equals the length of the shorter buffer.
    pub start: usize,
    /// End offset (exclusive) — equals the length of the longer buffer.
    pub end: usize,
    /// Whether this region is benign padding or anomalous data.
    pub kind: TailKind,
    /// Which buffer is longer ("a" or "b").
    pub longer_side: char,
}

/// Summary counts for a diff result.
#[derive(Debug, Clone, Serialize)]
pub struct DiffSummary {
    /// Total number of differing bytes.
    pub diff_count: usize,
    /// Number of contiguous regions where bytes differ.
    pub diff_regions: usize,
    /// Size of buffer A.
    pub size_a: usize,
    /// Size of buffer B.
    pub size_b: usize,
    /// Tail regions classified as padding (benign).
    pub padding_tail: usize,
    /// Tail regions classified as anomalous (real problem).
    pub anomalous_tail: usize,
    /// True if no real differences (ignoring benign padding).
    pub is_equal: bool,
}

/// Complete result of a smart diff comparison.
#[derive(Debug, Clone, Serialize)]
pub struct DiffResult {
    /// List of differing bytes (only in the compared region where both have data).
    pub diffs: Vec<DiffEntry>,
    /// Classified tail regions beyond the shorter buffer.
    pub tails: Vec<TailRegion>,
    /// Summary counts.
    pub summary: DiffSummary,
    /// Interpretive diagnostics over the mismatch pattern — see
    /// [`analyze_diff`]. Empty when no pattern meets the (deliberately
    /// conservative) evidence bar.
    pub hints: Vec<DiffHint>,
}

/// Compare two buffers with intelligent trailing-padding handling.
///
/// - `a` is typically the chip dump (left side).
/// - `b` is typically the reference file (right side).
/// - `erase_value` is the blank/erase value for the memory type
///   (`0xFF` for NOR flash, `0x00` for some EEPROM/NAND).
///
/// The comparison is byte-aligned at matching offsets. Trailing bytes in the
/// longer buffer are classified as either padding (all erase-value) or anomalous
/// (contains real data). See the [module docs](self) for details.
pub fn smart_diff(a: &[u8], b: &[u8], erase_value: u8) -> DiffResult {
    let min_len = a.len().min(b.len());
    let max_len = a.len().max(b.len());

    // ── Compared region: byte-by-byte diff ──────────────────────────────────
    let mut diffs = Vec::new();
    for i in 0..min_len {
        if a[i] != b[i] {
            diffs.push(DiffEntry {
                offset: i,
                value_a: a[i],
                value_b: b[i],
            });
        }
    }

    // ── Tail region classification ──────────────────────────────────────────
    let mut tails = Vec::new();
    let longer_side = if a.len() >= b.len() { 'a' } else { 'b' };
    let longer = if a.len() >= b.len() { a } else { b };

    if max_len > min_len {
        let tail = &longer[min_len..max_len];
        let is_all_padding = tail.iter().all(|&v| v == erase_value);

        let kind = if is_all_padding {
            TailKind::Padding
        } else {
            TailKind::Anomalous
        };

        tails.push(TailRegion {
            start: min_len,
            end: max_len,
            kind,
            longer_side,
        });
    }

    // ── Summary ─────────────────────────────────────────────────────────────
    let diff_count = diffs.len();
    let diff_regions = count_contiguous_regions(&diffs);
    let padding_tail = tails.iter().filter(|t| t.kind == TailKind::Padding).count();
    let anomalous_tail = tails
        .iter()
        .filter(|t| t.kind == TailKind::Anomalous)
        .count();
    let is_equal = diffs.is_empty() && anomalous_tail == 0;

    let mut result = DiffResult {
        diffs,
        tails,
        summary: DiffSummary {
            diff_count,
            diff_regions,
            size_a: a.len(),
            size_b: b.len(),
            padding_tail,
            anomalous_tail,
            is_equal,
        },
        hints: Vec::new(),
    };
    result.hints = analyze_diff(a, b, erase_value, &result);
    result
}

/// Count the number of contiguous regions in a sorted list of diff entries.
fn count_contiguous_regions(diffs: &[DiffEntry]) -> usize {
    if diffs.is_empty() {
        return 0;
    }
    let mut regions = 1;
    for w in diffs.windows(2) {
        if w[1].offset != w[0].offset + 1 {
            regions += 1;
        }
    }
    regions
}

// ── Interpretive diff diagnostics ───────────────────────────────────────────
//
// Post-diff analysis that interprets the *pattern* of a mismatch rather than
// just its positions. Three recurrent flashing-workflow failure modes have
// crisp mechanical signatures:
//
// - **Shift** — the reference file's content appears in the buffer displaced
//   by a constant offset: the classic wrong-base-address build, or comparing
//   a region image (e.g. application-at-0x8000) against a full-chip read.
// - **Lane** — mismatches confined to even or odd addresses: byte-lane mix-up
//   in an interleaved ROM pair (HI/LO swap) or a single faulty data line.
// - **Blank** — the buffer reads uniformly as the erase value while the
//   reference has real content: blank/unprogrammed chip or a failed read.
//
// Every detector is deliberately conservative: absence of a verdict is the
// safe failure mode, and the negative controls (random corruption, sparse
// corruption of an otherwise-correct image, repetitive data) must all stay
// silent. A hint that cries wolf trains users to ignore the honest ones.

/// The kind of pattern a [`DiffHint`] reports.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum DiffHintKind {
    /// Reference content found in the buffer at a constant displacement.
    Shift,
    /// Mismatches confined to one byte lane (even or odd addresses).
    Lane,
    /// Buffer uniformly erase-value while the reference carries content.
    Blank,
}

/// A single interpretive diagnostic over a completed diff.
#[derive(Debug, Clone, Serialize)]
pub struct DiffHint {
    /// Which pattern was detected.
    pub kind: DiffHintKind,
    /// One-line human-readable diagnosis, ready for display.
    pub message: String,
    /// Signed displacement for `Shift` hints: reference content at file
    /// offset `j` was located in the buffer at `j + shift`. `None` for
    /// other kinds.
    pub shift: Option<i64>,
}

/// Analyze a completed diff for interpretable mismatch patterns.
///
/// `a` is the buffer (left side), `b` the reference (right side), matching
/// [`smart_diff`]. Returns at most one hint per kind. Designed to fail
/// silent: ambiguous or weak evidence produces no hint at all.
pub fn analyze_diff(a: &[u8], b: &[u8], erase_value: u8, diff: &DiffResult) -> Vec<DiffHint> {
    let mut hints = Vec::new();
    if let Some(h) = blank_hint(a, b, erase_value, diff) {
        hints.push(h);
    }
    if let Some(h) = lane_hint(diff) {
        hints.push(h);
    }
    if let Some(h) = shift_hint(a, b, erase_value, diff) {
        hints.push(h);
    }
    hints
}

/// Blank detection: the entire buffer is uniform erase-value while the
/// reference carries real content in the compared region. This is a fact
/// rather than a heuristic — the diagnostic value is in stating it, since a
/// wall of red bytes does not obviously say "your chip is blank".
fn blank_hint(a: &[u8], b: &[u8], erase_value: u8, diff: &DiffResult) -> Option<DiffHint> {
    if a.len() < 16 || diff.summary.is_equal {
        return None;
    }
    if !a.iter().all(|&v| v == erase_value) {
        return None;
    }
    let min_len = a.len().min(b.len());
    if !b[..min_len].iter().any(|&v| v != erase_value) {
        return None;
    }
    Some(DiffHint {
        kind: DiffHintKind::Blank,
        message: format!(
            "Buffer is uniformly 0x{erase_value:02X} (erase value) — the chip may be blank or unprogrammed, or the read returned nothing"
        ),
        shift: None,
    })
}

/// Lane detection: mismatches overwhelmingly confined to one byte lane.
/// Real interleave mix-ups are near-total (~100%), so a 95% bar with a
/// minimum count keeps random corruption (50/50 lane distribution) silent.
fn lane_hint(diff: &DiffResult) -> Option<DiffHint> {
    let total = diff.diffs.len();
    if total < 8 {
        return None;
    }
    let even = diff.diffs.iter().filter(|d| d.offset % 2 == 0).count();
    let odd = total - even;
    let (count, parity) = if even >= odd {
        (even, "even")
    } else {
        (odd, "odd")
    };
    // Require ≥ 95% confinement: count / total >= 0.95
    if count * 20 < total * 19 {
        return None;
    }
    Some(DiffHint {
        kind: DiffHintKind::Lane,
        message: format!(
            "{count} of {total} mismatches are on {parity} addresses — typical of a byte-lane mix-up in an interleaved ROM pair (HI/LO swap) or a faulty data line"
        ),
        shift: None,
    })
}

/// Shift detection: the reference's content appears in the buffer at a
/// constant displacement. Works by sampling needles from the reference and
/// voting on where they land in the buffer:
///
/// - Up to 12 needles of 8 bytes, evenly spaced across the compared region.
///   Uniform and all-erase needles carry no positional information and are
///   skipped.
/// - A needle votes only when it occurs **exactly once** in the buffer.
///   Absent needles (corruption) abstain; repetitive needles (duplicated
///   image regions) self-disqualify rather than poisoning the vote.
/// - Verdict requires ≥ 3 votes for one nonzero displacement, a strict
///   majority of voting needles, and strictly more votes than displacement
///   zero — so a correctly-placed image with sparse corruption, whose
///   needles vote zero, can never produce a shift verdict.
///
/// Negative-control properties: random corruption almost never recreates an
/// 8-byte sequence, so votes scatter or vanish rather than concentrate;
/// accidental single matches cannot reach the 3-vote floor.
fn shift_hint(a: &[u8], b: &[u8], erase_value: u8, diff: &DiffResult) -> Option<DiffHint> {
    const NEEDLE_LEN: usize = 8;
    const MAX_NEEDLES: usize = 12;
    const MIN_DIFFS: usize = 16;

    // Relevance gate: a wrong-base image mismatches nearly everywhere, so a
    // small diff count is never this story — and skipping the search keeps
    // the common small-diff compare cheap.
    if diff.diffs.len() < MIN_DIFFS {
        return None;
    }
    let min_len = a.len().min(b.len());
    if min_len < NEEDLE_LEN * 2 {
        return None;
    }

    use std::collections::HashMap;
    let span = min_len - NEEDLE_LEN;
    let mut votes: HashMap<i64, usize> = HashMap::new();
    let mut needles_used = 0usize;

    for i in 0..MAX_NEEDLES {
        let pos = i * span / (MAX_NEEDLES - 1);
        let needle = &b[pos..pos + NEEDLE_LEN];
        if needle.iter().all(|&v| v == needle[0]) || needle.iter().all(|&v| v == erase_value) {
            continue;
        }
        // Cap the search at 2 occurrences: 0 abstains, 1 votes, 2+ is
        // repetitive data with no positional information.
        let occurrences = find_occurrences(a, needle, 2);
        if occurrences.len() != 1 {
            continue;
        }
        let shift = occurrences[0] as i64 - pos as i64;
        *votes.entry(shift).or_insert(0) += 1;
        needles_used += 1;
    }

    if needles_used < 3 {
        return None;
    }
    let zero_votes = votes.get(&0).copied().unwrap_or(0);
    let (&best_shift, &best_votes) = votes
        .iter()
        .filter(|(&s, _)| s != 0)
        .max_by_key(|(_, &v)| v)?;

    if best_votes < 3 || best_votes <= zero_votes || best_votes * 2 <= needles_used {
        return None;
    }

    let sign = if best_shift > 0 { "+" } else { "-" };
    Some(DiffHint {
        kind: DiffHintKind::Shift,
        message: format!(
            "Reference content appears in the buffer shifted by {sign}0x{:X} — consistent with an image built for a different base/load address than the buffer layout",
            best_shift.unsigned_abs()
        ),
        shift: Some(best_shift),
    })
}

/// Find up to `cap` occurrences of `needle` in `haystack`, with first-byte
/// skipping. Early-exits at `cap`, so callers that only care about
/// 0-vs-1-vs-many should pass 2.
fn find_occurrences(haystack: &[u8], needle: &[u8], cap: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if haystack.len() < needle.len() || needle.is_empty() {
        return out;
    }
    let first = needle[0];
    let limit = haystack.len() - needle.len();
    let mut i = 0usize;
    while i <= limit {
        match haystack[i..=limit].iter().position(|&v| v == first) {
            None => break,
            Some(rel) => {
                let pos = i + rel;
                if haystack[pos..pos + needle.len()] == *needle {
                    out.push(pos);
                    if out.len() >= cap {
                        break;
                    }
                }
                i = pos + 1;
            }
        }
    }
    out
}

/// Format a [`DiffResult`] as a human-readable table for CLI output.
pub fn format_diff_report(result: &DiffResult, erase_value: u8) -> String {
    let s = &result.summary;
    let mut out = String::new();

    // ── Size summary ────────────────────────────────────────────────────────
    out.push_str(&format!(
        "Buffer A: {} bytes  |  Buffer B: {} bytes  |  Erase value: 0x{:02X}\n",
        s.size_a, s.size_b, erase_value
    ));

    if s.size_a != s.size_b {
        let delta = s.size_b as i64 - s.size_a as i64;
        out.push_str(&format!("Size delta: {delta:+} bytes (B vs A)\n"));
    }

    // ── Tail classification ─────────────────────────────────────────────────
    for tail in &result.tails {
        match tail.kind {
            TailKind::Padding => {
                out.push_str(&format!(
                    "Tail [0x{:X}..0x{:X}] in buffer {}: all erase-value (0x{:02X}) — benign padding, ignored\n",
                    tail.start, tail.end, tail.longer_side, erase_value
                ));
            }
            TailKind::Anomalous => {
                out.push_str(&format!(
                    "WARNING: Tail [0x{:X}..0x{:X}] in buffer {} contains non-erase-value data — possible truncated read, wrong chip, or leftover data from previous programming\n",
                    tail.start, tail.end, tail.longer_side
                ));
            }
        }
    }

    // ── Interpretive hints ──────────────────────────────────────────────────
    for hint in &result.hints {
        out.push_str(&format!("Hint: {}\n", hint.message));
    }
    if !result.hints.is_empty() {
        out.push('\n');
    }

    // ── Diff summary ────────────────────────────────────────────────────────
    if s.is_equal {
        out.push_str("\nFiles match (ignoring trailing padding).\n");
    } else if s.diff_count == 0 {
        out.push_str(&format!(
            "\nNo byte diffs in compared region, but {} anomalous tail region(s) detected.\n",
            s.anomalous_tail
        ));
    } else {
        out.push_str(&format!(
            "\n{} byte diff(s) across {} region(s)\n",
            s.diff_count, s.diff_regions
        ));
        out.push('\n');
        out.push_str("  Offset    Expected (B)   Actual (A)\n");
        out.push_str("  --------   -----------   ----------\n");
        for d in &result.diffs {
            out.push_str(&format!(
                "  0x{:08X}   0x{:02X}           0x{:02X}\n",
                d.offset, d.value_b, d.value_a
            ));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_identical_buffers() {
        let a = [0x01, 0x02, 0x03, 0xFF, 0xFF];
        let b = [0x01, 0x02, 0x03, 0xFF, 0xFF];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(result.summary.is_equal);
        assert!(result.diffs.is_empty());
        assert!(result.tails.is_empty());
    }

    #[test]
    fn test_diff_with_trailing_padding_in_b() {
        // A is 3 bytes of code, B is 5 bytes (3 code + 2 padding)
        let a = [0x01, 0x02, 0x03];
        let b = [0x01, 0x02, 0x03, 0xFF, 0xFF];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(result.summary.is_equal);
        assert!(result.diffs.is_empty());
        assert_eq!(result.tails.len(), 1);
        assert_eq!(result.tails[0].kind, TailKind::Padding);
        assert_eq!(result.tails[0].longer_side, 'b');
    }

    #[test]
    fn test_diff_with_anomalous_tail_in_b() {
        // A is 3 bytes, B has real data beyond A's length
        let a = [0x01, 0x02, 0x03];
        let b = [0x01, 0x02, 0x03, 0xAA, 0xBB];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(!result.summary.is_equal);
        assert!(result.diffs.is_empty());
        assert_eq!(result.tails.len(), 1);
        assert_eq!(result.tails[0].kind, TailKind::Anomalous);
        assert_eq!(result.summary.anomalous_tail, 1);
    }

    #[test]
    fn test_byte_differences() {
        let a = [0x01, 0x02, 0x03, 0x04, 0xFF];
        let b = [0x01, 0x09, 0x03, 0x08, 0xFF];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(!result.summary.is_equal);
        assert_eq!(result.diffs.len(), 2);
        assert_eq!(result.diffs[0].offset, 1);
        assert_eq!(result.diffs[0].value_a, 0x02);
        assert_eq!(result.diffs[0].value_b, 0x09);
        assert_eq!(result.diffs[1].offset, 3);
        assert_eq!(result.diffs[1].value_a, 0x04);
        assert_eq!(result.diffs[1].value_b, 0x08);
        assert_eq!(result.summary.diff_regions, 2);
    }

    #[test]
    fn test_contiguous_diff_region() {
        let a = [0x01, 0x02, 0x03, 0x04, 0x05];
        let b = [0x01, 0x09, 0x08, 0x04, 0x05];
        let result = smart_diff(&a, &b, 0xFF);
        assert_eq!(result.diffs.len(), 2);
        assert_eq!(result.summary.diff_regions, 1); // contiguous
    }

    #[test]
    fn test_trailing_padding_with_diff() {
        // Real diff at offset 1, plus trailing padding in B
        let a = [0x01, 0x02, 0x03];
        let b = [0x01, 0x09, 0x03, 0xFF, 0xFF];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(!result.summary.is_equal);
        assert_eq!(result.diffs.len(), 1);
        assert_eq!(result.diffs[0].offset, 1);
        assert_eq!(result.tails.len(), 1);
        assert_eq!(result.tails[0].kind, TailKind::Padding);
    }

    #[test]
    fn test_a_longer_than_b_with_padding() {
        let a = [0x01, 0x02, 0x03, 0xFF, 0xFF];
        let b = [0x01, 0x02, 0x03];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(result.summary.is_equal);
        assert_eq!(result.tails.len(), 1);
        assert_eq!(result.tails[0].kind, TailKind::Padding);
        assert_eq!(result.tails[0].longer_side, 'a');
    }

    #[test]
    fn test_a_longer_than_b_with_anomalous() {
        let a = [0x01, 0x02, 0x03, 0xAA, 0xBB];
        let b = [0x01, 0x02, 0x03];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(!result.summary.is_equal);
        assert_eq!(result.tails[0].kind, TailKind::Anomalous);
        assert_eq!(result.tails[0].longer_side, 'a');
    }

    #[test]
    fn test_erase_value_zero() {
        // EEPROM that erases to 0x00
        let a = [0x01, 0x02, 0x03];
        let b = [0x01, 0x02, 0x03, 0x00, 0x00];
        let result = smart_diff(&a, &b, 0x00);
        assert!(result.summary.is_equal);
        assert_eq!(result.tails[0].kind, TailKind::Padding);
    }

    #[test]
    fn test_erase_value_zero_anomalous() {
        let a = [0x01, 0x02, 0x03];
        let b = [0x01, 0x02, 0x03, 0x00, 0xFF];
        let result = smart_diff(&a, &b, 0x00);
        assert!(!result.summary.is_equal);
        assert_eq!(result.tails[0].kind, TailKind::Anomalous);
    }

    #[test]
    fn test_empty_buffers() {
        let a: [u8; 0] = [];
        let b: [u8; 0] = [];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(result.summary.is_equal);
        assert!(result.diffs.is_empty());
        assert!(result.tails.is_empty());
    }

    #[test]
    fn test_one_empty_one_nonempty_padding() {
        let a: [u8; 0] = [];
        let b = [0xFF, 0xFF, 0xFF];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(result.summary.is_equal);
        assert_eq!(result.tails[0].kind, TailKind::Padding);
    }

    #[test]
    fn test_one_empty_one_nonempty_anomalous() {
        let a: [u8; 0] = [];
        let b = [0x01, 0x02, 0x03];
        let result = smart_diff(&a, &b, 0xFF);
        assert!(!result.summary.is_equal);
        assert_eq!(result.tails[0].kind, TailKind::Anomalous);
    }

    // ── Interpretive diagnostics ────────────────────────────────────────────

    /// Deterministic pseudo-random byte stream (xorshift32) for fixtures —
    /// non-uniform, non-repetitive content without a rand dependency.
    fn xorshift_bytes(seed: u32, len: usize) -> Vec<u8> {
        let mut state = seed.max(1);
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state & 0xFF) as u8
            })
            .collect()
    }

    /// Build a buffer of `len` erase-value bytes with `content` spliced at `at`.
    fn image_with_content(len: usize, content: &[u8], at: usize, erase: u8) -> Vec<u8> {
        let mut buf = vec![erase; len];
        buf[at..at + content.len()].copy_from_slice(content);
        buf
    }

    fn hints_of(a: &[u8], b: &[u8], erase: u8) -> Vec<DiffHint> {
        smart_diff(a, b, erase).hints
    }

    #[test]
    fn test_hint_shift_positive() {
        // Firmware content at 0 in the file, displaced to +0x100 in the buffer.
        let content = xorshift_bytes(42, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let a = image_with_content(1024, &content, 0x100, 0xFF);
        let hints = hints_of(&a, &b, 0xFF);
        let shift = hints.iter().find(|h| h.kind == DiffHintKind::Shift);
        assert!(shift.is_some(), "expected a Shift hint, got {hints:?}");
        assert_eq!(shift.unwrap().shift, Some(0x100));
    }

    #[test]
    fn test_hint_shift_negative_direction() {
        // Content at 0 in the buffer, at 0x80 in the file — displacement -0x80.
        let content = xorshift_bytes(43, 512);
        let a = image_with_content(1024, &content, 0, 0xFF);
        let b = image_with_content(1024, &content, 0x80, 0xFF);
        let hints = hints_of(&a, &b, 0xFF);
        let shift = hints.iter().find(|h| h.kind == DiffHintKind::Shift);
        assert!(shift.is_some(), "expected a Shift hint, got {hints:?}");
        assert_eq!(shift.unwrap().shift, Some(-0x80));
    }

    #[test]
    fn test_hint_shift_region_image_against_full_chip() {
        // The multi-region workflow: a 256-byte application image compared
        // against a full-chip read that carries the application at 0x800.
        let content = xorshift_bytes(44, 256);
        let b = image_with_content(256, &content, 0, 0xFF);
        let a = image_with_content(4096, &content, 0x800, 0xFF);
        let hints = hints_of(&a, &b, 0xFF);
        let shift = hints.iter().find(|h| h.kind == DiffHintKind::Shift);
        assert!(shift.is_some(), "expected a Shift hint, got {hints:?}");
        assert_eq!(shift.unwrap().shift, Some(0x800));
    }

    #[test]
    fn test_hint_shift_suppressed_by_in_place_content() {
        // Negative control: content correctly placed but sparsely corrupted.
        // Uncorrupted needles vote displacement zero, which must suppress any
        // shift verdict.
        let content = xorshift_bytes(45, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = b.clone();
        // Corrupt ~5% of content bytes in place.
        for i in (0..512).step_by(19) {
            a[i] ^= 0x5A;
        }
        let hints = hints_of(&a, &b, 0xFF);
        assert!(
            !hints.iter().any(|h| h.kind == DiffHintKind::Shift),
            "in-place corruption must not produce a Shift verdict: {hints:?}"
        );
    }

    #[test]
    fn test_hint_shift_random_corruption_silent() {
        // Negative control: independently random buffers — corruption with no
        // systematic displacement must not produce a shift verdict (nor any
        // other hint).
        let a = xorshift_bytes(46, 1024);
        let b = xorshift_bytes(47, 1024);
        let hints = hints_of(&a, &b, 0xFF);
        assert!(
            hints.is_empty(),
            "random buffers must yield no hints: {hints:?}"
        );
    }

    #[test]
    fn test_hint_shift_repetitive_data_silent() {
        // Negative control: content duplicated in the buffer — needles occur
        // twice and must self-disqualify rather than poison the vote.
        let content = xorshift_bytes(48, 256);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = image_with_content(1024, &content, 0, 0xFF);
        // Second copy at 0x200 — every needle now occurs twice in a.
        a[0x200..0x200 + 256].copy_from_slice(&content);
        let hints = hints_of(&a, &b, 0xFF);
        assert!(
            !hints.iter().any(|h| h.kind == DiffHintKind::Shift),
            "repetitive data must not produce a Shift verdict: {hints:?}"
        );
    }

    #[test]
    fn test_hint_shift_small_diff_count_skipped() {
        // Below the relevance gate, no search runs even if a genuine shift
        // exists. Six content bytes displaced by 8 yield ~12 diffs — under
        // the 16-diff floor.
        let content = xorshift_bytes(49, 6);
        let b = image_with_content(64, &content, 0, 0xFF);
        let a = image_with_content(64, &content, 8, 0xFF);
        let result = smart_diff(&a, &b, 0xFF);
        // Fixture sanity: too few diffs to reach the shift-search gate.
        assert!(result.diffs.len() < 16);
        assert!(!result.hints.iter().any(|h| h.kind == DiffHintKind::Shift));
    }

    #[test]
    fn test_hint_lane_odd() {
        let content = xorshift_bytes(50, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = b.clone();
        for i in (1..512).step_by(2) {
            a[i] ^= 0xFF;
        }
        let hints = hints_of(&a, &b, 0xFF);
        let lane = hints.iter().find(|h| h.kind == DiffHintKind::Lane);
        assert!(lane.is_some(), "expected a Lane hint, got {hints:?}");
        assert!(lane.unwrap().message.contains("odd"));
        // Lane corruption must not also hallucinate a shift.
        assert!(!hints.iter().any(|h| h.kind == DiffHintKind::Shift));
    }

    #[test]
    fn test_hint_lane_even() {
        let content = xorshift_bytes(51, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = b.clone();
        for i in (0..512).step_by(2) {
            a[i] ^= 0xFF;
        }
        let hints = hints_of(&a, &b, 0xFF);
        let lane = hints.iter().find(|h| h.kind == DiffHintKind::Lane);
        assert!(lane.is_some(), "expected a Lane hint, got {hints:?}");
        assert!(lane.unwrap().message.contains("even"));
    }

    #[test]
    fn test_hint_lane_mixed_lanes_silent() {
        // Negative control: corruption spread across both lanes.
        let content = xorshift_bytes(52, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = b.clone();
        for i in (0..512).step_by(23) {
            a[i] ^= 0xFF;
        }
        let result = smart_diff(&a, &b, 0xFF);
        // Fixture sanity: enough diffs to pass the count gate.
        assert!(result.diffs.len() >= 8);
        assert!(!result.hints.iter().any(|h| h.kind == DiffHintKind::Lane));
    }

    #[test]
    fn test_hint_lane_below_minimum_count_silent() {
        // Only 6 diffs, all on even addresses — below the count floor.
        let content = xorshift_bytes(53, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = b.clone();
        for i in 0..3 {
            a[i * 2] ^= 0xFF;
            a[i * 2 + 100] ^= 0xFF;
        }
        let hints = hints_of(&a, &b, 0xFF);
        assert!(!hints.iter().any(|h| h.kind == DiffHintKind::Lane));
    }

    #[test]
    fn test_hint_blank_positive() {
        let content = xorshift_bytes(54, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let a = vec![0xFF; 1024];
        let hints = hints_of(&a, &b, 0xFF);
        let blank = hints.iter().find(|h| h.kind == DiffHintKind::Blank);
        assert!(blank.is_some(), "expected a Blank hint, got {hints:?}");
        // A blank buffer yields no positional evidence for the other detectors.
        assert!(!hints.iter().any(|h| h.kind == DiffHintKind::Shift));
        assert!(!hints.iter().any(|h| h.kind == DiffHintKind::Lane));
    }

    #[test]
    fn test_hint_blank_bit_rot_silent() {
        // Negative control: a programmed chip with a few bytes rotted back
        // toward erase value is not blank — most content survives.
        let content = xorshift_bytes(55, 512);
        let b = image_with_content(1024, &content, 0, 0xFF);
        let mut a = b.clone();
        for i in (0..512).step_by(61) {
            a[i] = 0xFF;
        }
        let hints = hints_of(&a, &b, 0xFF);
        assert!(
            !hints.iter().any(|h| h.kind == DiffHintKind::Blank),
            "bit rot must not report as blank: {hints:?}"
        );
    }

    #[test]
    fn test_hint_blank_both_blank_silent() {
        // Negative control: two blank images are simply equal, no puzzle.
        let a = vec![0xFF; 1024];
        let b = vec![0xFF; 1024];
        let hints = hints_of(&a, &b, 0xFF);
        assert!(hints.is_empty());
    }

    #[test]
    fn test_hint_blank_erase_value_zero() {
        // EEPROM that erases to 0x00 — blank detection must honor the
        // configured erase value.
        let content = xorshift_bytes(56, 512);
        let b = image_with_content(1024, &content, 0, 0x00);
        let a = vec![0x00; 1024];
        let hints = hints_of(&a, &b, 0x00);
        assert!(hints.iter().any(|h| h.kind == DiffHintKind::Blank));
    }

    #[test]
    fn test_find_occurrences_basic() {
        let hay = [1u8, 2, 3, 4, 1, 2, 3, 4, 1, 2];
        assert_eq!(find_occurrences(&hay, &[1, 2], 2), vec![0, 4]);
        assert_eq!(find_occurrences(&hay, &[3, 4, 1], 2), vec![2, 6]);
        assert_eq!(find_occurrences(&hay, &[9], 2), Vec::<usize>::new());
        // Cap respected: first occurrence only.
        assert_eq!(find_occurrences(&hay, &[1, 2], 1), vec![0]);
        // Needle longer than haystack.
        assert_eq!(
            find_occurrences(&[1, 2], &[1, 2, 3], 2),
            Vec::<usize>::new()
        );
        // Overlapping occurrences are found (positions, not consumed spans).
        let rep = [7u8, 7, 7, 7];
        assert_eq!(find_occurrences(&rep, &[7, 7], 4), vec![0, 1, 2]);
    }
}
