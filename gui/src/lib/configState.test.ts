import { describe, it, expect } from "vitest";
import {
  fuseValuesEqual,
  configImagesEqual,
  writeGate,
  resolveReadArrival,
  seedWorkingFromDefaults,
  mergeReadIntoSchemaOrder,
  NO_BASELINE,
  type BaselineState,
} from "./configState";
import type { ConfigData } from "./stores/operations";

// ── Fixtures ───────────────────────────────────────────────────────────────

const SCHEMA = {
  fuses: [
    { name: "LOW", default_value: 0x62 },
    { name: "HIGH", default_value: 0xdf },
    { name: "EXT", default_value: 0xff },
  ],
  locks: [{ name: "LOCK", default_value: 0xff }],
};

function image(cfg: number[], lock: number[]): ConfigData {
  return {
    cfg_fuses: cfg.map((v, i) => ({ name: SCHEMA.fuses[i].name, value: v })),
    lock_bits: lock.map((v, i) => ({ name: SCHEMA.locks[i].name, value: v })),
    user_fuses: [],
    calibration: [],
    element_size: 1,
  };
}

const DEFAULTS = image([0x62, 0xdf, 0xff], [0xff]);
const CHIP = image([0x62, 0x97, 0xff], [0xff]); // real ATtiny85-style read

function chipBaseline(data: ConfigData): BaselineState {
  return { provenance: "chip", data };
}

// ── fuseValuesEqual ────────────────────────────────────────────────────────

describe("fuseValuesEqual", () => {
  it("is order-independent", () => {
    const a = [
      { name: "A", value: 1 },
      { name: "B", value: 2 },
    ];
    const b = [
      { name: "B", value: 2 },
      { name: "A", value: 1 },
    ];
    expect(fuseValuesEqual(a, b)).toBe(true);
  });

  it("detects value mismatch", () => {
    expect(
      fuseValuesEqual([{ name: "A", value: 1 }], [{ name: "A", value: 2 }]),
    ).toBe(false);
  });

  it("detects missing names as unequal (safe direction)", () => {
    expect(fuseValuesEqual([{ name: "A", value: 1 }], [])).toBe(false);
    expect(
      fuseValuesEqual(
        [{ name: "A", value: 1 }],
        [{ name: "B", value: 1 }],
      ),
    ).toBe(false);
  });
});

// ── configImagesEqual ──────────────────────────────────────────────────────

describe("configImagesEqual", () => {
  it("ignores read-only observations (user/calibration bytes)", () => {
    const a = { ...CHIP, user_fuses: [1, 2], calibration: [3] };
    const b = { ...CHIP, user_fuses: [], calibration: [] };
    expect(configImagesEqual(a, b)).toBe(true);
  });

  it("detects lock-bit differences", () => {
    const locked = image([0x62, 0x97, 0xff], [0x00]);
    expect(configImagesEqual(CHIP, locked)).toBe(false);
  });
});

// ── writeGate ──────────────────────────────────────────────────────────────

describe("writeGate", () => {
  it("is absent in reference mode (no working image)", () => {
    expect(writeGate(NO_BASELINE, null)).toBe("absent");
    expect(writeGate(chipBaseline(CHIP), null)).toBe("absent");
  });

  it("is strong-confirm with no baseline even for unedited defaults", () => {
    // Writing the template is a legitimate factory reset — never "clean".
    expect(writeGate(NO_BASELINE, DEFAULTS)).toBe("strong-confirm");
  });

  it("is strong-confirm when the baseline is invalidated", () => {
    expect(
      writeGate({ provenance: "invalidated" }, CHIP),
    ).toBe("strong-confirm");
  });

  it("is disabled-clean when working matches the chip baseline", () => {
    expect(writeGate(chipBaseline(CHIP), CHIP)).toBe("disabled-clean");
  });

  it("is normal-confirm when working diverges from the chip baseline", () => {
    const edited = image([0x62, 0x97, 0xff], [0xfe]);
    expect(writeGate(chipBaseline(CHIP), edited)).toBe("normal-confirm");
  });

  it("is normal-confirm for defaults loaded over a chip baseline (factory-reset flow)", () => {
    expect(writeGate(chipBaseline(CHIP), DEFAULTS)).toBe("normal-confirm");
  });

  it("reverts to disabled-clean when edits are reverted (data-derived, not event-derived)", () => {
    const reverted = image([0x62, 0x97, 0xff], [0xff]);
    expect(writeGate(chipBaseline(CHIP), reverted)).toBe("disabled-clean");
  });
});

// ── resolveReadArrival ─────────────────────────────────────────────────────

describe("resolveReadArrival", () => {
  it("adopts silently in reference mode", () => {
    expect(resolveReadArrival(null, CHIP)).toBe("adopt");
  });

  it("adopts silently when the read matches the working image exactly", () => {
    // No work is lost regardless of how the working image arose.
    expect(resolveReadArrival(CHIP, CHIP)).toBe("adopt");
    expect(resolveReadArrival(DEFAULTS, DEFAULTS)).toBe("adopt");
  });

  it("prompts when the read would replace divergent user work", () => {
    expect(resolveReadArrival(DEFAULTS, CHIP)).toBe("prompt");
    const edited = image([0xe2, 0x97, 0xff], [0xff]);
    expect(resolveReadArrival(edited, CHIP)).toBe("prompt");
  });
});

// ── construction helpers ───────────────────────────────────────────────────

describe("seedWorkingFromDefaults", () => {
  it("seeds every value from schema defaults", () => {
    const w = seedWorkingFromDefaults(SCHEMA, 1);
    expect(w).toEqual(DEFAULTS);
  });
});

describe("mergeReadIntoSchemaOrder", () => {
  it("orders read values by schema and preserves read-only observations", () => {
    const read: ConfigData = {
      cfg_fuses: [
        { name: "EXT", value: 0xaa },
        { name: "LOW", value: 0x11 },
        { name: "HIGH", value: 0x22 },
      ],
      lock_bits: [{ name: "LOCK", value: 0x33 }],
      user_fuses: [0x99],
      calibration: [0x88],
      element_size: 1,
    };
    const merged = mergeReadIntoSchemaOrder(SCHEMA, read, SCHEMA.fuses.map((f) => ({ name: f.name, value: f.default_value })));
    expect(merged.cfg_fuses.map((f) => f.value)).toEqual([0x11, 0x22, 0xaa]);
    expect(merged.lock_bits[0].value).toBe(0x33);
    expect(merged.user_fuses).toEqual([0x99]);
    expect(merged.calibration).toEqual([0x88]);
  });

  it("keeps fallback values for names absent from the read", () => {
    const read: ConfigData = {
      cfg_fuses: [{ name: "LOW", value: 0x11 }],
      lock_bits: [],
      user_fuses: [],
      calibration: [],
      element_size: 1,
    };
    const merged = mergeReadIntoSchemaOrder(SCHEMA, read, SCHEMA.fuses.map((f) => ({ name: f.name, value: f.default_value })));
    expect(merged.cfg_fuses.map((f) => f.value)).toEqual([0x11, 0xdf, 0xff]);
    // LOCK missing from read: falls back (schema default 0xff)
    expect(merged.lock_bits[0].value).toBe(0xff);
  });
});
