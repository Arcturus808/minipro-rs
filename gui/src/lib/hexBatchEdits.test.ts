import { beforeEach, describe, expect, it } from "vitest";
import { get } from "svelte/store";
import {
  hexEdits,
  setHexData,
  clearHexEdits,
  setHexEdit,
  setHexEditsBatch,
  undoHexEdit,
  redoHexEdit,
  getHexByte,
} from "./stores/hex";

// Batch splice edits and transaction undo — the insert-file feature's core
// store mechanics. The range arithmetic itself is covered in
// hexSplice.test.ts; these tests pin the collision, skip, and undo semantics.

function freshBuffer(len = 256) {
  setHexData(new Uint8Array(len).fill(0xFF));
  clearHexEdits();
}

describe("setHexEditsBatch", () => {
  // NB: the wrapper arrow is load-bearing — vitest passes a context object
  // to beforeEach callbacks, and freshBuffer's parameter must stay the
  // byte length.
  beforeEach(() => freshBuffer());

  it("applies all entries as pending edits without touching the buffer", () => {
    const changed = setHexEditsBatch([[0x10, 0xAA], [0x11, 0xBB], [0x12, 0xCC]], getHexByte);
    expect(changed).toBe(3);
    expect(get(hexEdits).get(0x10)).toBe(0xAA);
    expect(get(hexEdits).get(0x12)).toBe(0xCC);
    expect(get(hexEdits).size).toBe(3);
  });

  it("skips bytes already matching the effective value", () => {
    // Buffer is uniform 0xFF — splicing 0xFF bytes is a no-op.
    const changed = setHexEditsBatch([[0x10, 0xFF], [0x11, 0xAA], [0x12, 0xFF]], getHexByte);
    expect(changed).toBe(1);
    expect(get(hexEdits).size).toBe(1);
    expect(get(hexEdits).has(0x10)).toBe(false);
  });

  it("skips bytes already covered by an identical pending edit", () => {
    setHexEdit(0x10, 0xAA);
    const changed = setHexEditsBatch([[0x10, 0xAA], [0x11, 0xBB]], getHexByte);
    expect(changed).toBe(1);
    expect(get(hexEdits).size).toBe(2);
  });

  it("overwrites colliding pending edits (latest intent wins)", () => {
    setHexEdit(0x10, 0x11); // prior manual edit
    setHexEditsBatch([[0x10, 0xAA]], getHexByte);
    expect(get(hexEdits).get(0x10)).toBe(0xAA);
  });

  it("undoes a whole splice in one transaction", () => {
    setHexEditsBatch([[0x10, 0xAA], [0x11, 0xBB], [0x12, 0xCC]], getHexByte);
    expect(get(hexEdits).size).toBe(3);
    expect(undoHexEdit()).toBe(true);
    expect(get(hexEdits).size).toBe(0);
  });

  it("restores overwritten prior edits on undo", () => {
    setHexEdit(0x10, 0x11); // manual edit first — its own transaction
    setHexEditsBatch([[0x10, 0xAA], [0x11, 0xBB]], getHexByte);
    expect(undoHexEdit()).toBe(true); // undo the splice
    expect(get(hexEdits).get(0x10)).toBe(0x11); // prior edit restored
    expect(get(hexEdits).has(0x11)).toBe(false); // splice-only byte gone
    expect(undoHexEdit()).toBe(true); // undo the manual edit
    expect(get(hexEdits).size).toBe(0);
  });

  it("redoes a whole splice in one transaction", () => {
    setHexEditsBatch([[0x10, 0xAA], [0x11, 0xBB]], getHexByte);
    undoHexEdit();
    expect(redoHexEdit()).toBe(true);
    expect(get(hexEdits).get(0x10)).toBe(0xAA);
    expect(get(hexEdits).get(0x11)).toBe(0xBB);
  });

  it("does not disturb single-byte undo ordering around the splice", () => {
    setHexEdit(0x01, 0x01); // before
    setHexEditsBatch([[0x10, 0xAA]], getHexByte); // splice
    setHexEdit(0x02, 0x02); // after
    undoHexEdit(); // removes 0x02 edit
    expect(get(hexEdits).has(0x02)).toBe(false);
    expect(get(hexEdits).has(0x10)).toBe(true); // splice intact
    undoHexEdit(); // removes splice
    expect(get(hexEdits).has(0x10)).toBe(false);
    expect(get(hexEdits).has(0x01)).toBe(true);
    undoHexEdit(); // removes first edit
    expect(get(hexEdits).size).toBe(0);
    expect(undoHexEdit()).toBe(false); // stack empty
  });

  it("reports zero changed and pushes no undo entry when everything matches", () => {
    const changed = setHexEditsBatch([[0x10, 0xFF]], getHexByte);
    expect(changed).toBe(0);
    expect(undoHexEdit()).toBe(false);
  });

  it("masks values to a byte", () => {
    setHexEditsBatch([[0x10, 0x1AA]], getHexByte);
    expect(get(hexEdits).get(0x10)).toBe(0xAA);
  });
});
