// Pure state-machine logic for the config panel provenance rework (Phase 1a).
// Everything here is side-effect-free and vitest-covered; App.svelte wires
// these helpers into reactive state. Design source: ROADMAP.md "Config panel
// provenance rework" — baseline provenance and working seed are orthogonal
// dimensions, never a linear state list.

import type { ConfigData, FuseValue } from "./stores/operations";

// ── Baseline provenance ────────────────────────────────────────────────────
//
// The baseline is the app's last verified knowledge of chip truth. It is
// orthogonal to the working image (user intent): the factory-reset flow
// (load defaults, then read) leaves baseline=chip while the working image
// stays defaults-seeded, so neither can represent the other.
//
//   none        — never read; no knowledge of chip state
//   chip        — a successful read (or, transitionally, write — see below)
//                 established these bytes as chip truth
//   invalidated — a failed or interrupted config write destroyed confidence;
//                 chip state is unknown. Data is discarded — distrusted bytes
//                 must never influence anything — but the distinction from
//                 "none" matters: never-read and lost-after-failure are
//                 semantically different states for the user.
//
// INTERIM (Phase 1a): write success sets provenance "chip" from *written*
// bytes without read-back verification — the pre-rework behavior, kept
// because strict verification false-fails on reserved bits that don't read
// back cleanly until per-family readback semantics are validated. Phase 2
// replaces this with the write+verify compound operation; until then the
// baseline's post-write confidence is inherited optimism, not verification.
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
