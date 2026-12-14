import { describe, expect, it } from "vitest";
import {
  commitVectorTransaction,
  deleteVectorRows,
  duplicateVectorRows,
  emptyVectorHistory,
  fitPasteMatrixToSelection,
  insertVectorRows,
  neutralVectorCell,
  newVectorRow,
  normalizePasteMatrix,
  normalizeVectorSelection,
  parseVectorPasteMatrix,
  produceVectorDocument,
  redoVectorTransaction,
  resizeVectorDocument,
  undoVectorTransaction,
  vectorDocumentsEqual,
  vectorFillPattern,
  vectorFillTarget,
  vectorSelectionContains,
  vectorSelectionEdges,
  vectorSelectionIsFullColumns,
  vectorSelectionIsFullRows,
  vectorSelectionIsSingleCell,
  type VectorDocument,
  type VectorHistoryEntry,
} from "./logicVectorEditing";

function doc(rows: string[][], pinTypes = ["mixed", "mixed"]): VectorDocument {
  return { rows, pinTypes };
}

function entry(label: string, before: VectorDocument, after: VectorDocument, invalidatesTest = true): VectorHistoryEntry {
  return { label, before, after, invalidatesTest };
}

describe("produceVectorDocument", () => {
  it("applies matrix mutations without mutating the source document", () => {
    const before = doc([["0", "X"], ["1", "L"]]);
    const after = produceVectorDocument(before, (draft) => {
      draft.rows[1][1] = "H";
      draft.pinTypes[1] = "output";
    });

    expect(before).toEqual(doc([["0", "X"], ["1", "L"]]));
    expect(after.rows[1][1]).toBe("H");
    expect(after.pinTypes[1]).toBe("output");
    expect(after.rows).not.toBe(before.rows);
    expect(after.rows[0]).not.toBe(before.rows[0]);
  });
});

describe("vector history transactions", () => {
  it("undoes a multi-cell paste as one transaction", () => {
    const before = doc([["0", "X"], ["1", "L"]]);
    const after = produceVectorDocument(before, (draft) => {
      draft.rows[0][1] = "H";
      draft.rows[1][0] = "C";
      draft.rows.push(["X", "Z"]);
    });
    let history = emptyVectorHistory();
    history = commitVectorTransaction(history, entry("paste vector data", before, after));
    expect(history.undoStack).toHaveLength(1);

    const undone = undoVectorTransaction(history);
    expect(undone?.document).toEqual(before);
    expect(undone?.entry.label).toBe("paste vector data");
    expect(undone?.history.undoStack).toHaveLength(0);
    expect(undone?.history.redoStack).toHaveLength(1);
  });

  it("redoes transactions in the correct order after multiple undos", () => {
    const initial = doc([["0", "X"]]);
    const first = produceVectorDocument(initial, (draft) => { draft.rows[0][0] = "1"; });
    const second = produceVectorDocument(first, (draft) => { draft.rows[0][1] = "H"; });
    let history = emptyVectorHistory();
    history = commitVectorTransaction(history, entry("first cell", initial, first));
    history = commitVectorTransaction(history, entry("second cell", first, second));

    const undoSecond = undoVectorTransaction(history);
    const undoFirst = undoVectorTransaction(undoSecond!.history);
    expect(undoFirst?.document).toEqual(initial);

    const redoFirst = redoVectorTransaction(undoFirst!.history);
    expect(redoFirst?.entry.label).toBe("first cell");
    expect(redoFirst?.document).toEqual(first);
    const redoSecond = redoVectorTransaction(redoFirst!.history);
    expect(redoSecond?.entry.label).toBe("second cell");
    expect(redoSecond?.document).toEqual(second);
  });

  it("preserves pin types in history without requiring vector test invalidation", () => {
    const before = doc([["0", "L"]], ["input", "mixed"]);
    const after = produceVectorDocument(before, (draft) => {
      draft.pinTypes[1] = "output";
    });
    let history = emptyVectorHistory();
    history = commitVectorTransaction(history, entry("mark pin 2 as output", before, after, false));

    expect(history.undoStack[0].invalidatesTest).toBe(false);
    const undone = undoVectorTransaction(history);
    expect(undone?.document.pinTypes).toEqual(["input", "mixed"]);
    expect(undone?.document.rows).toEqual(before.rows);
  });

  it("clears the redo stack when a new transaction is committed", () => {
    const before = doc([["0", "X"]]);
    const after = produceVectorDocument(before, (draft) => { draft.rows[0][0] = "1"; });
    let history = commitVectorTransaction(emptyVectorHistory(), entry("edit", before, after));
    const undone = undoVectorTransaction(history)!;
    expect(undone.history.redoStack).toHaveLength(1);

    const divergent = produceVectorDocument(before, (draft) => { draft.rows[0][1] = "L"; });
    history = commitVectorTransaction(undone.history, entry("divergent edit", before, divergent));
    expect(history.redoStack).toHaveLength(0);
  });

  it("does not record no-op transactions", () => {
    const before = doc([["0", "X"]]);
    const history = commitVectorTransaction(emptyVectorHistory(), entry("noop", before, before));
    expect(history.undoStack).toHaveLength(0);
    expect(vectorDocumentsEqual(before, before)).toBe(true);
  });

  it("caps undo history while preserving the newest transactions", () => {
    let history = emptyVectorHistory();
    for (let i = 0; i < 105; i++) {
      const before = doc([[String(i), "X"]]);
      const after = doc([[String(i + 1), "X"]]);
      history = commitVectorTransaction(history, entry(`edit ${i}`, before, after), 100);
    }

    expect(history.undoStack).toHaveLength(100);
    expect(history.undoStack[0].label).toBe("edit 5");
    expect(history.undoStack.at(-1)?.label).toBe("edit 104");
  });
});

describe("vector selection helpers", () => {
  it("normalizes reversed rectangular anchors and focuses", () => {
    const selection = normalizeVectorSelection({ row: 3, col: 4 }, { row: 1, col: 2 }, 5, 6);
    expect(selection).toEqual({ top: 1, bottom: 3, left: 2, right: 4 });
    expect(vectorSelectionContains(selection!, 2, 3)).toBe(true);
    expect(vectorSelectionContains(selection!, 4, 3)).toBe(false);
    expect(vectorSelectionIsSingleCell(selection!)).toBe(false);
  });

  it("clamps endpoints to the matrix bounds", () => {
    expect(normalizeVectorSelection({ row: -2, col: 99 }, { row: 99, col: -2 }, 4, 3)).toEqual({
      top: 0,
      bottom: 3,
      left: 0,
      right: 2,
    });
    expect(normalizeVectorSelection({ row: 0, col: 0 }, { row: 0, col: 0 }, 0, 3)).toBeNull();
  });

  it("reports perimeter edges only for cells inside the selection", () => {
    const selection = normalizeVectorSelection({ row: 1, col: 2 }, { row: 3, col: 4 }, 5, 6)!;
    expect(vectorSelectionEdges(selection, 1, 2)).toEqual({ top: true, right: false, bottom: false, left: true });
    expect(vectorSelectionEdges(selection, 1, 4)).toEqual({ top: true, right: true, bottom: false, left: false });
    expect(vectorSelectionEdges(selection, 3, 2)).toEqual({ top: false, right: false, bottom: true, left: true });
    expect(vectorSelectionEdges(selection, 2, 3)).toEqual({ top: false, right: false, bottom: false, left: false });
    expect(vectorSelectionEdges(selection, 4, 3)).toBeNull();
  });

  it("marks every edge of a single-cell selection", () => {
    const selection = normalizeVectorSelection({ row: 1, col: 1 }, { row: 1, col: 1 }, 4, 3)!;
    expect(vectorSelectionEdges(selection, 1, 1)).toEqual({ top: true, right: true, bottom: true, left: true });
  });

  it("detects single-cell, full-row, and full-column selections", () => {
    const single = normalizeVectorSelection({ row: 1, col: 1 }, { row: 1, col: 1 }, 4, 3)!;
    const rows = normalizeVectorSelection({ row: 1, col: 0 }, { row: 2, col: 2 }, 4, 3)!;
    const cols = normalizeVectorSelection({ row: 0, col: 1 }, { row: 3, col: 2 }, 4, 3)!;
    expect(vectorSelectionIsSingleCell(single)).toBe(true);
    expect(vectorSelectionIsFullRows(rows, 3)).toBe(true);
    expect(vectorSelectionIsFullRows(cols, 3)).toBe(false);
    expect(vectorSelectionIsFullColumns(cols, 4)).toBe(true);
    expect(vectorSelectionIsFullColumns(rows, 4)).toBe(false);
  });
});

describe("parseVectorPasteMatrix", () => {
  it("strips spreadsheet headers and sequential vector numbers", () => {
    expect(parseVectorPasteMatrix("Vec\tPin1\tPin2\tPin3\n1\t0\t1\tL\n2\tH\tZ\tX", 3)).toEqual([
      ["0", "1", "L"],
      ["H", "Z", "X"],
    ]);
  });

  it("expands contiguous symbol runs in whitespace-separated rows", () => {
    expect(parseVectorPasteMatrix("01 LH\nXZ", 4)).toEqual([
      ["0", "1", "L", "H"],
      ["X", "Z"],
    ]);
  });

  it("preserves empty delimited cells as ignore symbols", () => {
    expect(parseVectorPasteMatrix("0,,1", 3)).toEqual([["0", "X", "1"]]);
  });

  it("does not strip leading cells from rows too narrow to be numbered vectors", () => {
    expect(parseVectorPasteMatrix("1\t0\n2\t1", 4)).toEqual([
      ["1", "0"],
      ["2", "1"],
    ]);
  });
});

describe("paste matrix fitting", () => {
  it("normalizes ragged rows using empty cells as paste holes", () => {
    expect(normalizePasteMatrix([["0", "1"], ["H"]])).toEqual([
      ["0", "1"],
      ["H", ""],
    ]);
  });

  it("repeats a single copied cell across the target selection", () => {
    expect(fitPasteMatrixToSelection([["0"]], 2, 3)).toEqual([
      ["0", "0", "0"],
      ["0", "0", "0"],
    ]);
  });

  it("tiles a copied matrix when the target is an exact multiple", () => {
    expect(fitPasteMatrixToSelection([["0", "1"], ["H", "L"]], 4, 4)).toEqual([
      ["0", "1", "0", "1"],
      ["H", "L", "H", "L"],
      ["0", "1", "0", "1"],
      ["H", "L", "H", "L"],
    ]);
  });

  it("pastes only once without partial repetition for non-multiple targets", () => {
    expect(fitPasteMatrixToSelection([["0", "1"], ["H", "L"]], 3, 3)).toEqual([
      ["0", "1", ""],
      ["H", "L", ""],
      ["", "", ""],
    ]);
  });

  it("clips a source larger than the target selection", () => {
    expect(fitPasteMatrixToSelection([["0", "1"], ["H", "L"]], 1, 1)).toEqual([["0"]]);
  });
});

describe("vector fill helpers", () => {
  const selection = { top: 1, bottom: 2, left: 2, right: 3 };

  it("creates bounding fill targets outside the selection", () => {
    expect(vectorFillTarget(selection, 4, 3)).toEqual({ top: 1, bottom: 4, left: 2, right: 3 });
    expect(vectorFillTarget(selection, 0, 3)).toEqual({ top: 0, bottom: 2, left: 2, right: 3 });
    expect(vectorFillTarget(selection, 2, 5)).toEqual({ top: 1, bottom: 2, left: 2, right: 5 });
    expect(vectorFillTarget(selection, 2, 0)).toEqual({ top: 1, bottom: 2, left: 0, right: 3 });
    expect(vectorFillTarget(selection, 4, 5)).toEqual({ top: 1, bottom: 4, left: 2, right: 5 });
    expect(vectorFillTarget(selection, 1, 2)).toBeNull();
  });

  it("repeats rectangular patterns in both dimensions including partial repetitions", () => {
    const rows = [
      ["X", "X", "X", "X", "X"],
      ["X", "X", "0", "1", "X"],
      ["X", "X", "L", "H", "X"],
      ["X", "X", "X", "X", "X"],
    ];
    const target = vectorFillTarget(selection, 3, 4)!;
    expect(vectorFillPattern(rows, selection, target)).toEqual([
      ["0", "1", "0"],
      ["L", "H", "L"],
      ["0", "1", "0"],
    ]);
  });

  it("repeats rectangular patterns upward and leftward without reversing them", () => {
    const rows = [
      ["X", "X", "X", "X"],
      ["X", "X", "0", "1"],
      ["X", "X", "L", "H"],
    ];
    const target = vectorFillTarget(selection, 0, 1)!;
    expect(vectorFillPattern(rows, selection, target)).toEqual([
      ["H", "L", "H"],
      ["1", "0", "1"],
      ["H", "L", "H"],
    ]);
  });

  it("repeats a single cell across a diagonal target rectangle", () => {
    const single = { top: 0, bottom: 0, left: 0, right: 0 };
    const target = vectorFillTarget(single, 1, 1)!;
    expect(vectorFillPattern([["0"]], single, target)).toEqual([
      ["0", "0"],
      ["0", "0"],
    ]);
  });
});

describe("vector row block operations", () => {
  it("inserts multiple neutral rows at the requested position", () => {
    const rows = [["0", "G"], ["1", "G"]];
    expect(insertVectorRows(rows, ["input", "ground"], 2, 1, 2)).toEqual([
      ["0", "G"],
      ["X", "G"],
      ["X", "G"],
      ["1", "G"],
    ]);
    expect(rows).toEqual([["0", "G"], ["1", "G"]]);
  });

  it("duplicates a multi-row block below itself without aliasing row arrays", () => {
    const rows = [["0"], ["1"], ["L"], ["X"]];
    const duplicated = duplicateVectorRows(rows, 1, 2);
    expect(duplicated).toEqual([["0"], ["1"], ["L"], ["1"], ["L"], ["X"]]);
    expect(duplicated[3]).not.toBe(rows[1]);
    expect(duplicated[4]).not.toBe(rows[2]);
  });

  it("deletes a contiguous multi-row block", () => {
    expect(deleteVectorRows([["0"], ["1"], ["L"], ["X"]], 1, 2)).toEqual([["0"], ["X"]]);
  });
});

describe("newVectorRow", () => {
  it("uses ignore cells except for strict power-pin constants", () => {
    expect(newVectorRow(5, ["input", "ground", "vcc", "mixed", "unused"])).toEqual(["X", "G", "V", "X", "X"]);
  });

  it("uses strict power constants as role-safe neutral cells", () => {
    expect(neutralVectorCell("ground")).toBe("G");
    expect(neutralVectorCell("vcc")).toBe("V");
    expect(neutralVectorCell("input")).toBe("X");
    expect(neutralVectorCell("output")).toBe("X");
  });
});

describe("resizeVectorDocument", () => {
  it("clips and pads rows to the pin count and fills missing pin roles", () => {
    const resized = resizeVectorDocument(
      doc([["0", "1", "L"], ["H", "Z", "X"]], ["input"]),
      4,
      () => "unused",
    );

    expect(resized.rows).toEqual([
      ["0", "1", "L", "X"],
      ["H", "Z", "X", "X"],
    ]);
    expect(resized.pinTypes).toEqual(["input", "unused", "unused", "unused"]);
  });

  it("clips excess columns and excess pin roles", () => {
    const resized = resizeVectorDocument(
      doc([["0", "1", "L"]], ["input", "input", "output"]),
      2,
      () => "unused",
    );

    expect(resized.rows).toEqual([["0", "1"]]);
    expect(resized.pinTypes).toEqual(["input", "input"]);
  });
});
