// Pure state-machine logic for the config panel provenance rework (Phase 1a).
// Everything here is side-effect-free and vitest-covered; App.svelte wires
// these helpers into reactive state. Design source: ROADMAP.md "Config panel
// provenance rework" — baseline provenance and working seed are orthogonal
// dimensions, never a linear state list.

import type { ConfigData, FuseValue } from "./stores/operations";
import type { FuseConfigDef } from "./stores/device";

// ── Baseline provenance ────────────────────────────────────────────────────
//
// The baseline is the app's last verified knowledge of chip truth. It is
// orthogonal to the working image (user intent): the factory-reset flow
// (load defaults, then read) leaves baseline=chip while the working image
// stays defaults-seeded, so neither can represent the other.
//
//   none        — never read; no knowledge of chip state
//   chip        — a successful read — or a write confirmed by read-back
//                 verification — established these bytes as chip truth
//   invalidated — a failed or interrupted config write destroyed confidence;
//                 chip state is unknown. Data is discarded — distrusted bytes
//                 must never influence anything — but the distinction from
//                 "none" matters: never-read and lost-after-failure are
//                 semantically different states for the user.
//
// Phase 2: write success sets provenance "chip" from *verified read-back*
// bytes — the compound write operation re-reads the chip after writing and
// only read-back bytes may become the baseline. Optimistic baseline update
// from intended bytes is the one thing this design must never do, because
// it reintroduces disguised fiction at the exact moment the user most
// trusts the panel.
export type BaselineState =
  | { provenance: "none" }
  | { provenance: "invalidated" }
  | { provenance: "chip"; data: ConfigData };

export const NO_BASELINE: BaselineState = { provenance: "none" };

// ── Image comparison ───────────────────────────────────────────────────────
//
// Comparison is strict and name-keyed: order-independent, but any name
// missing on either side or any value mismatch means unequal. False-unequal
// is the safe direction everywhere comparison is used (it prompts or keeps
// writes enabled rather than hiding user work); false-equal would silently
// discard edits or suppress a needed write.

export function fuseValuesEqual(a: FuseValue[], b: FuseValue[]): boolean {
  if (a.length !== b.length) return false;
  const byName = new Map(b.map((f) => [f.name, f.value]));
  return a.every((f) => byName.get(f.name) === f.value);
}

/** Compare the writable sections (cfg fuses + lock bits) of two config
 *  images. user_fuses/calibration are read-only observations, not part of
 *  the writable image, and do not participate. */
export function configImagesEqual(a: ConfigData, b: ConfigData): boolean {
  return (
    fuseValuesEqual(a.cfg_fuses, b.cfg_fuses) &&
    fuseValuesEqual(a.lock_bits, b.lock_bits)
  );
}

// ── Write gating — the friction gradient ───────────────────────────────────
//
//   absent          — reference mode: no working image exists, so Write
//                     does not exist. Disabled by construction, not warning.
//   disabled-clean  — working image identical to baseline: nothing to write.
//   normal-confirm  — baseline exists and working diverges: the write is an
//                     edit against known chip truth.
//   strong-confirm  — no valid baseline (never read, or invalidated): the
//                     write is an unconditional overwrite of unknown state.
//
// Note: a defaults-seeded working image is never "clean" — writing the
// template is a legitimate factory reset even when unedited, and there is
// no baseline to be clean against.
export type WriteGate =
  | "absent"
  | "disabled-clean"
  | "normal-confirm"
  | "strong-confirm";

export function writeGate(
  baseline: BaselineState,
  working: ConfigData | null,
): WriteGate {
  if (working === null) return "absent";
  if (baseline.provenance !== "chip") return "strong-confirm";
  return configImagesEqual(baseline.data, working)
    ? "disabled-clean"
    : "normal-confirm";
}

// ── Read-arrival resolution ────────────────────────────────────────────────
//
// A read completing while a divergent working image exists must not silently
// replace user work. The rule is data-derived, not event-derived: prompt
// exactly when the incoming read differs from the current working image —
// if they are identical nothing is lost by adopting, regardless of how the
// working image got there (unedited template, reverted edits, coincidence).
export type ReadArrival = "adopt" | "prompt";

export function resolveReadArrival(
  working: ConfigData | null,
  incoming: ConfigData,
): ReadArrival {
  if (working === null) return "adopt";
  return configImagesEqual(working, incoming) ? "adopt" : "prompt";
}

// ── Image construction helpers ─────────────────────────────────────────────

export interface ConfigSchemaLike {
  fuses: { name: string; default_value: number }[];
  locks: { name: string; default_value: number }[];
}

/** Build a fresh defaults-seeded working image from the device schema. */
export function seedWorkingFromDefaults(
  schema: ConfigSchemaLike,
  elementSize: number,
): ConfigData {
  return {
    cfg_fuses: schema.fuses.map((f) => ({ name: f.name, value: f.default_value })),
    lock_bits: schema.locks.map((l) => ({ name: l.name, value: l.default_value })),
    user_fuses: [],
    calibration: [],
    element_size: elementSize,
  };
}

/** Merge read values into schema order by name. The working image's
 *  structure is schema-defined; the read returns name/value pairs whose
 *  order is not guaranteed. Names absent from the read keep the fallback
 *  value supplied by the caller (typically the schema default or the prior
 *  working value — the caller chooses; this function is neutral). */
export function mergeReadIntoSchemaOrder(
  schema: ConfigSchemaLike,
  read: ConfigData,
  fallback: FuseValue[],
): ConfigData {
  const fallbackByName = new Map(fallback.map((f) => [f.name, f.value]));
  const pick = (name: string, readList: FuseValue[]): number => {
    const rv = readList.find((r) => r.name === name);
    if (rv) return rv.value;
    return fallbackByName.get(name) ?? 0xff;
  };
  return {
    cfg_fuses: schema.fuses.map((f) => ({
      name: f.name,
      value: pick(f.name, read.cfg_fuses),
    })),
    lock_bits: schema.locks.map((l) => ({
      name: l.name,
      value: pick(l.name, read.lock_bits),
    })),
    user_fuses: read.user_fuses,
    calibration: read.calibration,
    element_size: read.element_size,
  };
}

// ── Dirty tracking (Phase 1b) ──────────────────────────────────────────────
//
// The dirty mask is working XOR baseline, derived from data — never event
// history — so reverting a bit un-dirties it. It exists only against a
// chip-read baseline: with no baseline there is nothing to diverge from,
// and the write gate's strong form already carries that meaning. The mask
// serves display (highlighting, dirty count), the diff-view write
// confirmation, and precision danger warnings — never byte composition:
// fuse writes are byte-atomic and the complete working image is always
// written wholesale regardless of how few bits are dirty.

export interface BitChange {
  section: "fuse" | "lock";
  /** Positional index within the section's schema order — the same join
   *  the decoder uses for fuseBitDefs byte lookup. */
  byteIndex: number;
  /** Schema name of the byte (e.g. "low", "high", "lock"). */
  byteName: string;
  bit: number;
  /** Baseline bit value (0/1). */
  from: number;
  /** Working bit value (0/1). */
  to: number;
}

export interface ConfigDiff {
  /** Per-bit changes in schema order: fuse bytes then lock bytes, bits
   *  MSB-first within each byte. */
  changes: BitChange[];
  /** Per-byte XOR masks keyed positionally — the highlight lookup for
   *  decoder cells (bit dirty iff mask & (1 << bit)) and hex inputs
   *  (byte dirty iff mask !== 0). Index matches the schema order of the
   *  working image's section arrays. */
  xorFuse: number[];
  xorLock: number[];
  /** Total changed bits across both sections. */
  count: number;
}

function diffSection(
  base: FuseValue[],
  work: FuseValue[],
  section: "fuse" | "lock",
): { changes: BitChange[]; xor: number[] } {
  const changes: BitChange[] = [];
  const xor: number[] = [];
  for (let i = 0; i < work.length; i++) {
    const b = base[i];
    const w = work[i];
    // Structural mismatches are degenerate — images of one schema never
    // differ in length in practice. A missing baseline byte diffs as zero
    // rather than hallucinating changes; the equality helper already treats
    // the images as unequal overall in that case.
    const mask = b ? (b.value ^ w.value) : 0;
    xor.push(mask);
    if (!b) continue;
    for (let bit = 15; bit >= 0; bit--) {
      if (mask & (1 << bit)) {
        changes.push({
          section,
          byteIndex: i,
          byteName: w.name,
          bit,
          from: (b.value >> bit) & 1,
          to: (w.value >> bit) & 1,
        });
      }
    }
  }
  return { changes, xor };
}

/** Compute the dirty mask and per-bit change list of a working image
 *  against a baseline. Caller gates on baseline provenance — this function
 *  is neutral and compares whatever two images it is given. */
export function diffConfigImages(baseline: ConfigData, working: ConfigData): ConfigDiff {
  const f = diffSection(baseline.cfg_fuses, working.cfg_fuses, "fuse");
  const l = diffSection(baseline.lock_bits, working.lock_bits, "lock");
  return {
    changes: [...f.changes, ...l.changes],
    xorFuse: f.xor,
    xorLock: l.xor,
    count: f.changes.length + l.changes.length,
  };
}

// ── Dangerous-bit classification ───────────────────────────────────────────
//
// Name-keyed, shared by the decoder's cell coloring, the diff-view danger
// grouping, and the popover's risk section. "Dangerous" means a wrong value
// can disable programming access or block readback — the bricking vector
// family. The dangerous *direction* varies by bit (programming RSTDISBL
// kills ISP; unprogramming SPIEN does), so classification warns on the bit
// itself and the recovery text describes the risky transition.

const DANGEROUS_BIT_NAMES = new Set([
  // AVR
  "RSTDISBL",
  "DWEN",
  "SPIEN",
  "OCDEN",
  "JTAGEN",
  // PIC
  "LVP",
  "WRTC",
  "CP",
  "CPD",
  "DEBUG",
]);

export function isDangerousBit(fieldName: string): boolean {
  return DANGEROUS_BIT_NAMES.has(fieldName.toUpperCase());
}

/** Recovery implication for a dangerous bit — the plain-language cost of
 *  getting it wrong, phrased for the risky transition. Conservative and
 *  family-generic where the exact mechanism varies across parts. */
export function dangerRecoveryText(fieldName: string): string | null {
  switch (fieldName.toUpperCase()) {
    case "RSTDISBL":
      return "Programming RSTDISBL disables the external reset pin — serial programming becomes impossible and recovery requires high-voltage programming.";
    case "DWEN":
      return "Programming DWEN routes the reset pin to debugWIRE and disables ISP — recovery requires a debugWIRE-capable tool or high-voltage programming.";
    case "SPIEN":
      return "Unprogramming SPIEN disables serial ISP programming entirely — the chip becomes unreachable except by high-voltage parallel programming.";
    case "OCDEN":
      return "OCDEN enables on-chip debug circuitry that can conflict with programming access — recovery may require high-voltage programming.";
    case "JTAGEN":
      return "JTAGEN enables the JTAG interface on pins shared with programming — a wrong combination can interfere with ISP access.";
    case "LVP":
      return "Clearing LVP disables low-voltage serial programming — recovery requires high-voltage parallel programming.";
    case "WRTC":
      return "WRTC write-protects the configuration words themselves — once cleared, config can no longer be rewritten without a full erase.";
    case "CP":
    case "CPD":
      return "Code protection blocks readback and reprogramming of the protected region — recovery requires a full chip erase.";
    case "DEBUG":
      return "DEBUG enables the in-circuit debugger mode and can disable normal programming access — recovery may require a full erase or high-voltage programming.";
    default:
      return null;
  }
}

// ── Write-review construction (Phase 1b) ───────────────────────────────────
//
// The baseline-backed write confirmation is a diff review: only changed
// bits, as named field: old → new lines, dangerous changes grouped at the
// top. This is the precision replacement for the legacy presence-based
// dangerous-fuse warning — a dangerous bit appears here only when its value
// actually differs from baseline, so AVR users stop seeing the cry-wolf
// warning on every write. Composition is unaffected: the complete working
// image is written wholesale; this structure is review-only.

export interface WriteReviewLine {
  section: "fuse" | "lock";
  byteIndex: number;
  /** Schema byte name (e.g. "low") — the byte-level locator. */
  byteName: string;
  bit: number;
  /** Bit-field name from the decoder definitions, or null when the byte
   *  has no bit definitions — the UI falls back to "bit N" labeling. */
  fieldName: string | null;
  /** Plain-language hardware effect from the decoder definitions. */
  description: string | null;
  dangerous: boolean;
  /** Recovery implication for dangerous bits, null otherwise. */
  recovery: string | null;
  /** Semantic value labels — Programmed/Unprogrammed for inverted (AVR)
   *  bits, 1/0 otherwise. */
  fromLabel: string;
  toLabel: string;
}

export interface WriteReview {
  /** Dangerous changes first — the bits that can cost programming access. */
  dangerous: WriteReviewLine[];
  normal: WriteReviewLine[];
  totalBits: number;
}

function bitLabel(raw: number, invert: boolean): string {
  if (invert) return raw === 0 ? "Programmed" : "Unprogrammed";
  return String(raw);
}

/** Build the write-review structure from a computed diff. Pure — the
 *  modal renders this verbatim. Bit-field names and descriptions join
 *  positionally with the decoder definitions, the same join the decoder
 *  cards use. */
export function buildWriteReview(
  diff: ConfigDiff,
  defs: FuseConfigDef | null,
  invertFuseBits: boolean,
): WriteReview {
  const dangerous: WriteReviewLine[] = [];
  const normal: WriteReviewLine[] = [];
  for (const c of diff.changes) {
    const byteDef = defs
      ? (c.section === "fuse" ? defs.fuse_bytes : defs.lock_bytes)[c.byteIndex]
      : undefined;
    const field = byteDef?.fields.find((f) => f.bit === c.bit) ?? null;
    const line: WriteReviewLine = {
      section: c.section,
      byteIndex: c.byteIndex,
      byteName: c.byteName,
      bit: c.bit,
      fieldName: field?.name ?? null,
      description: field?.description ?? null,
      dangerous: field ? isDangerousBit(field.name) : false,
      recovery: field ? dangerRecoveryText(field.name) : null,
      fromLabel: bitLabel(c.from, invertFuseBits),
      toLabel: bitLabel(c.to, invertFuseBits),
    };
    (line.dangerous ? dangerous : normal).push(line);
  }
  return { dangerous, normal, totalBits: diff.count };
}

// ── Verified write outcome (Phase 2) ─────────────────────────────────────
//
// The compound write operation reports one of three outcomes. The baseline
// transitions are data-derived from verified bytes only — never intended
// bytes:
//
//   written   — every implemented bit reads back as written. The readback
//               is verified chip truth; it becomes the baseline.
//   mismatch  — the write completed mechanically but some implemented bits
//               didn't take. The readback is STILL exact verified chip
//               truth (the failure is unrealized intent, not unknown
//               state), so it becomes the baseline and the surviving
//               working image's diff shows precisely what didn't take.
//               Baseline invalidation is reserved for mechanical failure,
//               where no trustworthy bytes exist.
//   drift     — the pre-write read diverged from the baseline; nothing was
//               written. The fresh read is chip truth and must be absorbed
//               — but the proven-stale baseline it replaces cannot survive
//               a discard: canceling the absorption invalidates the
//               baseline rather than resurrecting known-false bytes.

export interface VerifiedWriteShape {
  outcome: "written" | "drift" | "mismatch";
  pre_read: ConfigData | null;
  readback: ConfigData | null;
  mismatches: { name: string; written: number; readback: number; bits: number }[];
}

export interface MismatchBitLine {
  section: "fuse" | "lock";
  byteIndex: number;
  /** Schema byte name (e.g. "lfuse") — the byte-level locator. */
  byteName: string;
  bit: number;
  fieldName: string | null;
  description: string | null;
  dangerous: boolean;
  /** Semantic labels — Programmed/Unprogrammed for inverted (AVR) bits. */
  intendedLabel: string;
  actualLabel: string;
}

export interface MismatchReport {
  lines: MismatchBitLine[];
  totalBits: number;
  /** True when any failing bit lives in the lock section — the modal then
   *  carries the chip-erase hint, since lock bits clear only by erase. */
  involvesLockBits: boolean;
  /** True when any failing bit is a PIC code-protection bit that refused
   *  the unprogramming direction (written 1, reads 0) — the modal then
   *  carries the same chip-erase hint, since PIC protection bits share
   *  the lock-bit semantics: programmable 1→0 freely, restorable only
   *  by full chip erase (validated on pic_21 CP/CPD, pic_13 CP, pic_32
   *  CP0 — extended PIC validation 2026-12). Direction-gated because
   *  only the unprogramming failure is erase-recoverable — a protection
   *  bit failing the programming direction is worn-cell/contact
   *  territory, which the generic copy covers. */
  involvesProtectionBits: boolean;
}

/** PIC code-protection field names sharing the one-way-until-erase
 *  semantics: CP/CPD on midrange, CP0–CPn block protection on PIC18.
 *  Name-keyed like the dangerous-bit classification; deliberately
 *  narrower than that set — erase recovery is validated only for the
 *  code-protection family, not for WRT/EBTR/DEBUG-class bits. */
const ERASE_RECOVERY_PROTECTION_NAMES = /^(CP|CPD|CP[0-9]+)$/;

/** Build the per-bit report of a verify mismatch. Bit positions come from
 *  the backend's implemented-bit diff mask; names join positionally with
 *  the decoder definitions exactly as the write review does. Bytes whose
 *  names don't resolve against the schema are impossible by construction
 *  (the backend only writes schema elements) but skip defensively. */
export function buildMismatchReport(
  mismatches: { name: string; written: number; readback: number; bits: number }[],
  schema: ConfigSchemaLike,
  defs: FuseConfigDef | null,
  invertFuseBits: boolean,
): MismatchReport {
  const lines: MismatchBitLine[] = [];
  let involvesLockBits = false;
  let involvesProtectionBits = false;
  for (const m of mismatches) {
    const fuseIndex = schema.fuses.findIndex((f) => f.name === m.name);
    const lockIndex = schema.locks.findIndex((l) => l.name === m.name);
    const section: "fuse" | "lock" | null = fuseIndex >= 0 ? "fuse" : lockIndex >= 0 ? "lock" : null;
    if (section === null) continue;
    const byteIndex = section === "fuse" ? fuseIndex : lockIndex;
    if (section === "lock") involvesLockBits = true;
    const byteDef = defs
      ? (section === "fuse" ? defs.fuse_bytes : defs.lock_bytes)[byteIndex]
      : undefined;
    const width = 16; // mismatch bits arrive as element-width masks
    for (let bit = 0; bit < width; bit++) {
      if (!((m.bits >> bit) & 1)) continue;
      const intended = (m.written >> bit) & 1;
      const actual = (m.readback >> bit) & 1;
      const field = byteDef?.fields.find((f) => f.bit === bit) ?? null;
      if (
        field &&
        intended === 1 &&
        actual === 0 &&
        ERASE_RECOVERY_PROTECTION_NAMES.test(field.name.toUpperCase())
      ) {
        involvesProtectionBits = true;
      }
      lines.push({
        section,
        byteIndex,
        byteName: m.name,
        bit,
        fieldName: field?.name ?? null,
        description: field?.description ?? null,
        dangerous: field ? isDangerousBit(field.name) : false,
        intendedLabel: bitLabel(intended as 0 | 1, invertFuseBits),
        actualLabel: bitLabel(actual as 0 | 1, invertFuseBits),
      });
    }
  }
  return { lines, totalBits: lines.length, involvesLockBits, involvesProtectionBits };
}

/** What the drift-absorption resolution does to baseline and working image.
 *  "replace" and "keep" both adopt the fresh read as baseline — they differ
 *  only in what happens to the working image. "discard" cannot keep the old
 *  baseline: drift is proof those bytes are no longer chip truth. */
export type DriftResolution = "replace" | "keep" | "discard";

export interface DriftEffect {
  /** Baseline after resolution: the fresh read, or invalidated on discard. */
  baseline: BaselineState;
  /** Whether the working image is replaced by the fresh read. */
  replaceWorking: boolean;
}

export function resolveDriftChoice(
  choice: DriftResolution,
  freshRead: ConfigData,
): DriftEffect {
  if (choice === "discard") {
    return { baseline: { provenance: "invalidated" }, replaceWorking: false };
  }
  return {
    baseline: { provenance: "chip", data: freshRead },
    replaceWorking: choice === "replace",
  };
}
