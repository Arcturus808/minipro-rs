import { describe, expect, it } from "vitest";
import {
  boundaryIndex,
  buildNavSequence,
  moveIndex,
  navIndexOf,
  navIndexOfName,
} from "./deviceNav";

describe("buildNavSequence", () => {
  it("orders sections visually: autodetect, favorites, results", () => {
    const seq = buildNavSequence(["A25"], ["FAV1"], ["R1", "R2"]);
    expect(seq.map((e) => e.section)).toEqual(["auto", "fav", "res", "res"]);
    expect(seq.map((e) => e.name)).toEqual(["A25", "FAV1", "R1", "R2"]);
  });

  it("tags result entries with their unpaged index for page computation", () => {
    const seq = buildNavSequence([], [], ["R1", "R2", "R3"]);
    expect(seq[1].resIndex).toBe(1);
    expect(seq[2].resIndex).toBe(2);
  });

  it("handles empty sections", () => {
    expect(buildNavSequence([], [], [])).toEqual([]);
    expect(buildNavSequence([], ["F"], []).map((e) => e.section)).toEqual(["fav"]);
  });
});

describe("navIndexOf", () => {
  it("disambiguates duplicate names across sections", () => {
    // A favorited device appearing in search results exists twice —
    // section must be part of the identity or focus targets the wrong copy.
    const seq = buildNavSequence([], ["PIC16F84A"], ["PIC16F84A", "PIC16F877A"]);
    expect(navIndexOf(seq, "fav", "PIC16F84A")).toBe(0);
    expect(navIndexOf(seq, "res", "PIC16F84A")).toBe(1);
    expect(navIndexOf(seq, "res", "PIC16F877A")).toBe(2);
    expect(navIndexOf(seq, "auto", "PIC16F84A")).toBe(-1);
  });
});

describe("navIndexOfName", () => {
  it("finds the first visible copy regardless of section", () => {
    const seq = buildNavSequence([], ["X"], ["X", "Y"]);
    expect(navIndexOfName(seq, "X")).toBe(0);
    expect(navIndexOfName(seq, "Y")).toBe(2);
    expect(navIndexOfName(seq, "Z")).toBe(-1);
  });
});

describe("moveIndex", () => {
  it("moves by delta within bounds", () => {
    expect(moveIndex(5, 0, 1)).toBe(1);
    expect(moveIndex(5, 3, -1)).toBe(2);
  });

  it("clamps at both ends instead of wrapping", () => {
    // Wrapping would teleport the selection across a long list when the
    // user holds an arrow key a moment too long — clamping is the native
    // list behavior and the safe one.
    expect(moveIndex(5, 4, 1)).toBe(4);
    expect(moveIndex(5, 0, -1)).toBe(0);
  });

  it("enters at first/last when there is no current position", () => {
    expect(moveIndex(5, -1, 1)).toBe(0);
    expect(moveIndex(5, -1, -1)).toBe(4);
  });

  it("returns -1 for an empty sequence", () => {
    expect(moveIndex(0, -1, 1)).toBe(-1);
    expect(moveIndex(0, 0, 1)).toBe(-1);
  });
});

describe("boundaryIndex", () => {
  it("resolves Home/End targets", () => {
    expect(boundaryIndex(5, false)).toBe(0);
    expect(boundaryIndex(5, true)).toBe(4);
    expect(boundaryIndex(0, false)).toBe(-1);
    expect(boundaryIndex(0, true)).toBe(-1);
  });
});
