import { describe, it, expect } from "vitest";
import {
  fuseValuesEqual,
  configImagesEqual,
  writeGate,
  resolveReadArrival,
  seedWorkingFromDefaults,
  mergeReadIntoSchemaOrder,
  diffConfigImages,
  buildWriteReview,
  buildMismatchReport,
  resolveDriftChoice,
  isDangerousBit,
  dangerRecoveryText,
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

// ── Phase 1b: dirty tracking ───────────────────────────────────────────────

describe("diffConfigImages", () => {
  function img(fuseValues: number[], lockValues: number[] = []): ConfigData {
    return {
      cfg_fuses: fuseValues.map((v, i) => ({ name: `fuse${i}`, value: v })),
      lock_bits: lockValues.map((v, i) => ({ name: `lock${i}`, value: v })),
      user_fuses: [],
      calibration: [],
      element_size: 8,
    };
  }

  it("identical images produce an empty diff", () => {
    const a = img([0x62, 0x9f], [0xff]);
    const d = diffConfigImages(a, img([0x62, 0x9f], [0xff]));
    expect(d.count).toBe(0);
    expect(d.changes).toEqual([]);
    expect(d.xorFuse).toEqual([0, 0]);
    expect(d.xorLock).toEqual([0]);
  });

  it("a single bit flip yields exactly one correctly-described change", () => {
    const base = img([0x62]);
    const work = img([0x72]); // bit 4 flipped 0 -> 1
    const d = diffConfigImages(base, work);
    expect(d.count).toBe(1);
    expect(d.changes).toEqual([
      { section: "fuse", byteIndex: 0, byteName: "fuse0", bit: 4, from: 0, to: 1 },
    ]);
    expect(d.xorFuse[0]).toBe(0x10);
  });

  it("bit ordering is MSB-first within a byte", () => {
    const base = img([0x00]);
    const work = img([0x11]); // bits 4 and 0 set
    const d = diffConfigImages(base, work);
    expect(d.changes.map((c) => c.bit)).toEqual([4, 0]);
  });

  it("changes span fuse and lock sections in schema order", () => {
    const base = img([0xff, 0xff], [0xff]);
    const work = img([0xfe, 0xff], [0xfd]); // fuse0 bit0, lock0 bit1 cleared
    const d = diffConfigImages(base, work);
    expect(d.count).toBe(2);
    expect(d.changes[0]).toMatchObject({ section: "fuse", byteIndex: 0, bit: 0, from: 1, to: 0 });
    expect(d.changes[1]).toMatchObject({ section: "lock", byteIndex: 0, bit: 1, from: 1, to: 0 });
    expect(d.xorLock[0]).toBe(0x02);
  });

  it("reverting edits empties the diff — dirty is data-derived, not event-derived", () => {
    const base = img([0x62, 0x9f]);
    const work = img([0x72, 0x8f]);
    expect(diffConfigImages(base, work).count).toBe(2);
    // Revert: copy baseline values back into the working image
    work.cfg_fuses[0].value = 0x62;
    work.cfg_fuses[1].value = 0x9f;
    expect(diffConfigImages(base, work).count).toBe(0);
  });

  it("toggling a bit twice returns to clean without any history", () => {
    const base = img([0x62]);
    const work = img([0x62]);
    work.cfg_fuses[0].value ^= 0x10;
    expect(diffConfigImages(base, work).count).toBe(1);
    work.cfg_fuses[0].value ^= 0x10;
    expect(diffConfigImages(base, work).count).toBe(0);
  });

  it("wide config words diff upper bits (PIC 12/14/16-bit words)", () => {
    const base = img([0xffff]);
    const work = img([0x7fff]); // bit 15 cleared
    const d = diffConfigImages(base, work);
    expect(d.count).toBe(1);
    expect(d.changes[0]).toMatchObject({ bit: 15, from: 1, to: 0 });
  });

  it("missing baseline byte diffs as zero-mask rather than hallucinating", () => {
    const base = img([]);
    const work = img([0xff]);
    const d = diffConfigImages(base, work);
    expect(d.count).toBe(0);
    expect(d.xorFuse).toEqual([0]);
  });

  it("user_fuses and calibration do not participate in the diff", () => {
    const base = img([0x62]);
    const work = img([0x62]);
    base.user_fuses = [1, 2];
    work.user_fuses = [3, 4];
    expect(diffConfigImages(base, work).count).toBe(0);
  });
});

describe("dangerous-bit classification", () => {
  it("classifies the AVR bricking-vector bits", () => {
    for (const n of ["RSTDISBL", "DWEN", "SPIEN", "OCDEN", "JTAGEN"]) {
      expect(isDangerousBit(n)).toBe(true);
    }
  });

  it("classifies the PIC protection bits", () => {
    for (const n of ["LVP", "WRTC", "CP", "CPD", "DEBUG"]) {
      expect(isDangerousBit(n)).toBe(true);
    }
  });

  it("is case-insensitive and negative for ordinary bits", () => {
    expect(isDangerousBit("spien")).toBe(true);
    expect(isDangerousBit("CKSEL0")).toBe(false);
    expect(isDangerousBit("SUT0")).toBe(false);
    expect(isDangerousBit("LB0")).toBe(false);
  });

  it("recovery text exists for every classified bit and is null otherwise", () => {
    for (const n of ["RSTDISBL", "DWEN", "SPIEN", "OCDEN", "JTAGEN", "LVP", "WRTC", "CP", "CPD", "DEBUG"]) {
      expect(dangerRecoveryText(n)).toBeTruthy();
    }
    expect(dangerRecoveryText("CKSEL0")).toBeNull();
  });
});

// ── Phase 1b: write-review construction ────────────────────────────────────

describe("buildWriteReview", () => {
  const defs: import("./stores/device").FuseConfigDef = {
    fuse_bytes: [
      {
        name: "low",
        width: 8,
        fields: [
          { name: "SUT0", description: "Start-up time bit 0", bit: 4 },
          { name: "CKSEL0", description: "Clock select bit 0", bit: 0 },
        ],
      },
      {
        name: "high",
        width: 8,
        fields: [
          { name: "RSTDISBL", description: "External reset disable", bit: 7 },
          { name: "SPIEN", description: "Enable serial programming", bit: 5 },
        ],
      },
    ],
    lock_bytes: [
      {
        name: "lock",
        width: 8,
        fields: [{ name: "LB0", description: "Lock bit 0", bit: 0 }],
      },
    ],
  };

  function img(fuseValues: number[], lockValues: number[] = []): ConfigData {
    return {
      cfg_fuses: fuseValues.map((v, i) => ({ name: `fuse${i}`, value: v })),
      lock_bits: lockValues.map((v, i) => ({ name: `lock${i}`, value: v })),
      user_fuses: [],
      calibration: [],
      element_size: 8,
    };
  }

  it("names changed bits from the decoder definitions, MSB-first", () => {
    // fuse0 bit4 (SUT0) flips, fuse1 bit7 (RSTDISBL) flips
    const diff = diffConfigImages(img([0x00, 0x80]), img([0x10, 0x00]));
    const review = buildWriteReview(diff, defs, true);
    expect(review.totalBits).toBe(2);
    // dangerous group first: RSTDISBL
    expect(review.dangerous).toHaveLength(1);
    expect(review.dangerous[0]).toMatchObject({
      fieldName: "RSTDISBL",
      description: "External reset disable",
      byteIndex: 1,
      bit: 7,
    });
    expect(review.normal).toHaveLength(1);
    expect(review.normal[0]).toMatchObject({ fieldName: "SUT0", bit: 4 });
  });

  it("AVR labels are semantic — Programmed/Unprogrammed in the right direction", () => {
    // RSTDISBL bit7: baseline 1 (unprogrammed), working 0 (programmed)
    const diff = diffConfigImages(img([0x00, 0x80]), img([0x00, 0x00]));
    const review = buildWriteReview(diff, defs, true);
    expect(review.dangerous[0].fromLabel).toBe("Unprogrammed");
    expect(review.dangerous[0].toLabel).toBe("Programmed");
  });

  it("non-inverted labels are plain 1/0", () => {
    const diff = diffConfigImages(img([0x00]), img([0x10]));
    const review = buildWriteReview(diff, defs, false);
    expect(review.normal[0].fromLabel).toBe("0");
    expect(review.normal[0].toLabel).toBe("1");
  });

  it("dangerous lines carry recovery implications, normal lines do not", () => {
    const diff = diffConfigImages(img([0x00, 0x80]), img([0x10, 0x00]));
    const review = buildWriteReview(diff, defs, true);
    expect(review.dangerous[0].recovery).toContain("high-voltage programming");
    expect(review.normal[0].recovery).toBeNull();
  });

  it("precision: an unchanged dangerous bit produces no warning at all", () => {
    // RSTDISBL present in the device but unchanged — only SUT0 flips.
    // This is the cry-wolf regression test: presence must not warn.
    const diff = diffConfigImages(img([0x00, 0x80]), img([0x10, 0x80]));
    const review = buildWriteReview(diff, defs, true);
    expect(review.dangerous).toHaveLength(0);
    expect(review.normal).toHaveLength(1);
  });

  it("missing bit definitions degrade to null field names, not errors", () => {
    const diff = diffConfigImages(img([0x00]), img([0x01]));
    const review = buildWriteReview(diff, null, true);
    expect(review.normal[0].fieldName).toBeNull();
    expect(review.normal[0].description).toBeNull();
    expect(review.normal[0].dangerous).toBe(false);
  });

  it("lock-bit changes join against lock definitions", () => {
    const diff = diffConfigImages(img([0x00], [0xff]), img([0x00], [0xfe]));
    const review = buildWriteReview(diff, defs, true);
    expect(review.normal[0]).toMatchObject({
      section: "lock",
      fieldName: "LB0",
      byteIndex: 0,
    });
  });
});

// ── buildMismatchReport (Phase 2) ─────────────────────────────────────────

describe("buildMismatchReport", () => {
  const schema = {
    fuses: [
      { name: "lfuse", default_value: 0x62 },
      { name: "hfuse", default_value: 0xdf },
    ],
    locks: [{ name: "lock", default_value: 0xff }],
  };
  const defs: import("./stores/device").FuseConfigDef = {
    fuse_bytes: [
      {
        name: "low",
        width: 8,
        fields: [{ name: "SUT0", description: "Start-up time bit 0", bit: 4 }],
      },
      {
        name: "high",
        width: 8,
        fields: [{ name: "RSTDISBL", description: "External reset disable", bit: 7 }],
      },
    ],
    lock_bytes: [
      {
        name: "lock",
        width: 8,
        fields: [{ name: "LB0", description: "Lock bit 0", bit: 0 }],
      },
    ],
  };

  it("expands the bit diff mask into per-bit lines with field names", () => {
    // lfuse bit 4 failed: written 1 read back 0. written byte has bit4 set,
    // readback doesn't.
    const report = buildMismatchReport(
      [{ name: "lfuse", written: 0xff, readback: 0xef, bits: 0x10 }],
      schema,
      defs,
      true,
    );
    expect(report.totalBits).toBe(1);
    expect(report.lines[0]).toMatchObject({
      section: "fuse",
      byteIndex: 0,
      bit: 4,
      fieldName: "SUT0",
    });
    // inverted (AVR): bit written 1 = Unprogrammed intent, reads 0 = Programmed
    expect(report.lines[0].intendedLabel).toBe("Unprogrammed");
    expect(report.lines[0].actualLabel).toBe("Programmed");
  });

  it("lock-section failures set involvesLockBits — the erase hint trigger", () => {
    const report = buildMismatchReport(
      [{ name: "lock", written: 0xff, readback: 0xfe, bits: 0x01 }],
      schema,
      defs,
      true,
    );
    expect(report.involvesLockBits).toBe(true);
    expect(report.lines[0]).toMatchObject({ section: "lock", fieldName: "LB0" });
  });

  it("fuse-only failures do not set involvesLockBits", () => {
    const report = buildMismatchReport(
      [{ name: "hfuse", written: 0xff, readback: 0x7f, bits: 0x80 }],
      schema,
      defs,
      true,
    );
    expect(report.involvesLockBits).toBe(false);
    expect(report.lines[0]).toMatchObject({ bit: 7, fieldName: "RSTDISBL" });
  });

  // PIC-shaped fixtures: config words as fuse elements, no bit inversion,
  // protection fields named per the database (CP/CPD midrange, CP0 PIC18).
  const picSchema = {
    fuses: [{ name: "word1", default_value: 0x3fff }],
    locks: [],
  };
  const picDefs: import("./stores/device").FuseConfigDef = {
    fuse_bytes: [
      {
        name: "word1",
        width: 16,
        fields: [
          { name: "FOSC0", description: "Oscillator selection bit 0", bit: 0 },
          { name: "CPD", description: "Data code protection", bit: 8 },
          { name: "CP", description: "Code protection", bit: 13 },
        ],
      },
    ],
    lock_bytes: [],
  };

  it("a PIC protection bit refusing unprogramming sets involvesProtectionBits", () => {
    // CP bit 13: tried to write 1 (unprotect), silicon reads 0 — the exact
    // validated pic_21/pic_13 one-way failure.
    const report = buildMismatchReport(
      [{ name: "word1", written: 0x3fff, readback: 0x1fff, bits: 0x2000 }],
      picSchema,
      picDefs,
      false,
    );
    expect(report.involvesProtectionBits).toBe(true);
    expect(report.involvesLockBits).toBe(false);
    expect(report.lines[0]).toMatchObject({ bit: 13, fieldName: "CP" });
  });

  it("PIC18 numbered protection blocks (CP0) match the same keying", () => {
    const pic18Defs: import("./stores/device").FuseConfigDef = {
      fuse_bytes: [
        {
          name: "word1",
          width: 16,
          fields: [{ name: "CP0", description: "Code protection block 0", bit: 0 }],
        },
      ],
      lock_bytes: [],
    };
    const report = buildMismatchReport(
      [{ name: "word1", written: 0xffff, readback: 0xfffe, bits: 0x0001 }],
      picSchema,
      pic18Defs,
      false,
    );
    expect(report.involvesProtectionBits).toBe(true);
  });

  it("a protection bit failing the programming direction does not trigger the erase hint", () => {
    // written 0 (protect), reads 1 — erase is not the remedy for a bit
    // that never programmed; the generic worn-cell/contact copy applies.
    const report = buildMismatchReport(
      [{ name: "word1", written: 0x1fff, readback: 0x3fff, bits: 0x2000 }],
      picSchema,
      picDefs,
      false,
    );
    expect(report.involvesProtectionBits).toBe(false);
  });

  it("a regular PIC config bit refusing unprogramming does not trigger the erase hint", () => {
    // Same direction as the protection case, but FOSC0 is freely
    // bidirectional silicon — a failure here is worn-cell/contact, not
    // protection semantics.
    const report = buildMismatchReport(
      [{ name: "word1", written: 0x3fff, readback: 0x3ffe, bits: 0x0001 }],
      picSchema,
      picDefs,
      false,
    );
    expect(report.involvesProtectionBits).toBe(false);
  });

  it("multiple failing bits in one byte expand to multiple lines", () => {
    const report = buildMismatchReport(
      [{ name: "lfuse", written: 0xff, readback: 0x00, bits: 0x11 }],
      schema,
      defs,
      true,
    );
    expect(report.totalBits).toBe(2);
    expect(report.lines.map((l) => l.bit)).toEqual([0, 4]);
  });

  it("bits outside the diff mask are never reported", () => {
    // written and readback differ at bit 1 as well, but the backend's
    // implemented-bit mask says only bit 4 — bit 1 is out-of-mask noise.
    const report = buildMismatchReport(
      [{ name: "lfuse", written: 0xff, readback: 0xed, bits: 0x10 }],
      schema,
      defs,
      true,
    );
    expect(report.totalBits).toBe(1);
    expect(report.lines[0].bit).toBe(4);
  });

  it("unresolvable byte names skip defensively rather than throwing", () => {
    const report = buildMismatchReport(
      [{ name: "nonexistent", written: 0xff, readback: 0x00, bits: 0xff }],
      schema,
      defs,
      true,
    );
    expect(report.totalBits).toBe(0);
  });

  it("non-inverted labels are plain 1/0", () => {
    const report = buildMismatchReport(
      [{ name: "lfuse", written: 0xff, readback: 0xef, bits: 0x10 }],
      schema,
      defs,
      false,
    );
    expect(report.lines[0].intendedLabel).toBe("1");
    expect(report.lines[0].actualLabel).toBe("0");
  });
});

// ── resolveDriftChoice (Phase 2) ──────────────────────────────────────────

describe("resolveDriftChoice", () => {
  const fresh = image([0xaa, 0xbb, 0xcc], [0xdd]);

  it("replace adopts the fresh read as baseline and replaces working", () => {
    const effect = resolveDriftChoice("replace", fresh);
    expect(effect.baseline).toEqual({ provenance: "chip", data: fresh });
    expect(effect.replaceWorking).toBe(true);
  });

  it("keep adopts the fresh read as baseline but preserves working", () => {
    const effect = resolveDriftChoice("keep", fresh);
    expect(effect.baseline).toEqual({ provenance: "chip", data: fresh });
    expect(effect.replaceWorking).toBe(false);
  });

  it("discard invalidates the baseline — proven-stale bytes must not survive", () => {
    // The old baseline is known-false by the drift proof itself; discarding
    // the fresh read cannot resurrect it. Invalidated, never the stale data.
    const effect = resolveDriftChoice("discard", fresh);
    expect(effect.baseline).toEqual({ provenance: "invalidated" });
    expect(effect.replaceWorking).toBe(false);
  });
});
