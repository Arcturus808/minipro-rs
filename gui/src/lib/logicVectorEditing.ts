export type VectorDocument = {
  rows: string[][];
  pinTypes: string[];
};

export type VectorHistoryEntry = {
  label: string;
  before: VectorDocument;
  after: VectorDocument;
  invalidatesTest: boolean;
};

export type VectorHistory = {
  undoStack: VectorHistoryEntry[];
  redoStack: VectorHistoryEntry[];
};

export const VECTOR_HISTORY_LIMIT = 100;

export type VectorCellCoord = {
  row: number;
  col: number;
};

export type VectorSelectionRange = {
  top: number;
  left: number;
  bottom: number;
  right: number;
};

function clampIndex(value: number, max: number): number {
  return Math.max(0, Math.min(max, value));
}

export function normalizeVectorSelection(
  anchor: VectorCellCoord,
  focus: VectorCellCoord,
  rowCount: number,
  colCount: number,
): VectorSelectionRange | null {
  if (rowCount <= 0 || colCount <= 0) return null;
  const aRow = clampIndex(anchor.row, rowCount - 1);
  const fRow = clampIndex(focus.row, rowCount - 1);
  const aCol = clampIndex(anchor.col, colCount - 1);
  const fCol = clampIndex(focus.col, colCount - 1);
  return {
    top: Math.min(aRow, fRow),
    bottom: Math.max(aRow, fRow),
    left: Math.min(aCol, fCol),
    right: Math.max(aCol, fCol),
  };
}

export function vectorSelectionContains(selection: VectorSelectionRange, row: number, col: number): boolean {
  return row >= selection.top && row <= selection.bottom && col >= selection.left && col <= selection.right;
}

export type VectorSelectionEdges = {
  top: boolean;
  right: boolean;
  bottom: boolean;
  left: boolean;
};

export function vectorSelectionEdges(
  selection: VectorSelectionRange,
  row: number,
  col: number,
): VectorSelectionEdges | null {
  if (!vectorSelectionContains(selection, row, col)) return null;
  return {
    top: row === selection.top,
    right: col === selection.right,
    bottom: row === selection.bottom,
    left: col === selection.left,
  };
}

export function vectorSelectionIsSingleCell(selection: VectorSelectionRange): boolean {
  return selection.top === selection.bottom && selection.left === selection.right;
}

export function vectorSelectionIsFullRows(selection: VectorSelectionRange, colCount: number): boolean {
  return selection.left === 0 && selection.right === colCount - 1;
}

export function vectorSelectionIsFullColumns(selection: VectorSelectionRange, rowCount: number): boolean {
  return selection.top === 0 && selection.bottom === rowCount - 1;
}

export function normalizePasteMatrix(matrix: string[][]): string[][] {
  const width = Math.max(0, ...matrix.map((row) => row.length));
  return matrix.map((row) => Array.from({ length: width }, (_, i) => row[i] ?? ""));
}

export function fitPasteMatrixToSelection(matrix: string[][], rowCount: number, colCount: number): string[][] {
  if (matrix.length === 0 || rowCount <= 0 || colCount <= 0) return [];
  const source = normalizePasteMatrix(matrix);
  const sourceWidth = source[0]?.length ?? 0;
  if (sourceWidth === 0) return [];
  const repeatRows = rowCount % source.length === 0;
  const repeatCols = colCount % sourceWidth === 0;
  return Array.from({ length: rowCount }, (_, row) =>
    Array.from({ length: colCount }, (_, col) => {
      const sourceRow = repeatRows ? row % source.length : row;
      const sourceCol = repeatCols ? col % sourceWidth : col;
      return source[sourceRow]?.[sourceCol] ?? "";
    }),
  );
}

function splitVectorPasteLine(line: string): string[] {
  const delimiter = line.includes("\t") ? "\t" : line.includes(",") ? "," : null;
  return delimiter
    ? line.split(delimiter).map((part) => part.trim())
    : line.trim().split(/\s+/).filter(Boolean);
}

function expandVectorPasteRow(row: string[]): string[] {
  const out: string[] = [];
  for (const part of row) {
    const token = part.trim();
    if (!token) {
      out.push("X");
    } else if (token.length > 1 && /^[01lhczxgv]+$/i.test(token)) {
      out.push(...[...token]);
    } else {
      out.push(token);
    }
  }
  return out;
}

export function parseVectorPasteMatrix(text: string, pins: number): string[][] {
  let matrix = text
    .replace(/\r/g, "")
    .split("\n")
    .filter((line) => line.trim().length > 0)
    .map(splitVectorPasteLine)
    .filter((row) => row.length > 0);
  if (matrix.length === 0) return [];

  const first = matrix[0].map((cell) => cell.toLowerCase());
  const hasHeader = first[0] === "vec" || first.some((cell) => /^pin\s*\d+$/.test(cell));
  if (hasHeader) matrix = matrix.slice(1);
  if (matrix.length === 0) return [];

  const sequentialIndexes = matrix.every((row, i) => {
    const n = parseInt(row[0] ?? "", 10);
    return Number.isFinite(n) && n === i + 1;
  });
  const numberedRows = matrix.every((row) => row.length >= pins + 1) && (hasHeader || sequentialIndexes);
  if (numberedRows) matrix = matrix.map((row) => row.slice(1));
  return matrix.map(expandVectorPasteRow);
}

export type VectorFillTarget = VectorSelectionRange;

export function vectorFillTarget(
  selection: VectorSelectionRange,
  row: number,
  col: number,
): VectorFillTarget | null {
  if (vectorSelectionContains(selection, row, col)) return null;
  return {
    top: Math.min(selection.top, row),
    bottom: Math.max(selection.bottom, row),
    left: Math.min(selection.left, col),
    right: Math.max(selection.right, col),
  };
}

function positiveModulo(value: number, modulus: number): number {
  return ((value % modulus) + modulus) % modulus;
}

export function vectorFillPattern(
  rows: string[][],
  selection: VectorSelectionRange,
  target: VectorFillTarget,
): string[][] {
  const sourceHeight = selection.bottom - selection.top + 1;
  const sourceWidth = selection.right - selection.left + 1;
  return Array.from({ length: target.bottom - target.top + 1 }, (_, rowOffset) => {
    const row = target.top + rowOffset;
    return Array.from({ length: target.right - target.left + 1 }, (_, colOffset) => {
      const col = target.left + colOffset;
      const sourceRow = selection.top + positiveModulo(row - selection.top, sourceHeight);
      const sourceCol = selection.left + positiveModulo(col - selection.left, sourceWidth);
      return rows[sourceRow]?.[sourceCol] ?? "X";
    });
  });
}

export function cloneVectorRows(rows: string[][]): string[][] {
  return rows.map((row) => [...row]);
}

export function cloneVectorDocument(document: VectorDocument): VectorDocument {
  return {
    rows: cloneVectorRows(document.rows),
    pinTypes: [...document.pinTypes],
  };
}

export function vectorRowsEqual(a: string[][], b: string[][]): boolean {
  return a.length === b.length &&
    a.every((row, i) =>
      row.length === b[i]?.length &&
      row.every((cell, j) => cell === b[i][j]),
    );
}

export function vectorDocumentsEqual(a: VectorDocument, b: VectorDocument): boolean {
  return vectorRowsEqual(a.rows, b.rows) &&
    a.pinTypes.length === b.pinTypes.length &&
    a.pinTypes.every((type, i) => type === b.pinTypes[i]);
}

export function emptyVectorHistory(): VectorHistory {
  return { undoStack: [], redoStack: [] };
}

export function produceVectorDocument(
  document: VectorDocument,
  recipe: (draft: VectorDocument) => VectorDocument | void,
): VectorDocument {
  const draft = cloneVectorDocument(document);
  const produced = recipe(draft) ?? draft;
  return cloneVectorDocument(produced);
}

function cloneHistoryEntry(entry: VectorHistoryEntry): VectorHistoryEntry {
  return {
    label: entry.label,
    before: cloneVectorDocument(entry.before),
    after: cloneVectorDocument(entry.after),
    invalidatesTest: entry.invalidatesTest,
  };
}

export function commitVectorTransaction(
  history: VectorHistory,
  entry: VectorHistoryEntry,
  limit = VECTOR_HISTORY_LIMIT,
): VectorHistory {
  if (vectorDocumentsEqual(entry.before, entry.after)) return history;
  return {
    undoStack: [...history.undoStack, cloneHistoryEntry(entry)].slice(-limit),
    redoStack: [],
  };
}

export function undoVectorTransaction(history: VectorHistory): {
  history: VectorHistory;
  document: VectorDocument;
  entry: VectorHistoryEntry;
} | null {
  const entry = history.undoStack.at(-1);
  if (!entry) return null;
  return {
    history: {
      undoStack: history.undoStack.slice(0, -1),
      redoStack: [...history.redoStack, entry],
    },
    document: cloneVectorDocument(entry.before),
    entry,
  };
}

export function redoVectorTransaction(
  history: VectorHistory,
  limit = VECTOR_HISTORY_LIMIT,
): {
  history: VectorHistory;
  document: VectorDocument;
  entry: VectorHistoryEntry;
} | null {
  const entry = history.redoStack.at(-1);
  if (!entry) return null;
  return {
    history: {
      undoStack: [...history.undoStack, entry].slice(-limit),
      redoStack: history.redoStack.slice(0, -1),
    },
    document: cloneVectorDocument(entry.after),
    entry,
  };
}

export function neutralVectorCell(pinType: string): string {
  if (pinType === "ground") return "G";
  if (pinType === "vcc") return "V";
  return "X";
}

export function newVectorRow(pins: number, pinTypes: string[]): string[] {
  return Array.from({ length: pins }, (_, col) => neutralVectorCell(pinTypes[col]));
}

export function insertVectorRows(
  rows: string[][],
  pinTypes: string[],
  pins: number,
  index: number,
  count: number,
): string[][] {
  const target = clampIndex(index, rows.length);
  const inserted = Array.from({ length: Math.max(0, count) }, () => newVectorRow(pins, pinTypes));
  return [...rows.slice(0, target), ...inserted, ...rows.slice(target)];
}

export function duplicateVectorRows(rows: string[][], top: number, bottom: number): string[][] {
  if (rows.length === 0) return [];
  const start = clampIndex(Math.min(top, bottom), rows.length - 1);
  const end = clampIndex(Math.max(top, bottom), rows.length - 1);
  const copies = rows.slice(start, end + 1).map((row) => [...row]);
  return [...rows.slice(0, end + 1), ...copies, ...rows.slice(end + 1)];
}

export function deleteVectorRows(rows: string[][], top: number, bottom: number): string[][] {
  if (rows.length === 0) return [];
  const start = clampIndex(Math.min(top, bottom), rows.length - 1);
  const end = clampIndex(Math.max(top, bottom), rows.length - 1);
  return rows.filter((_, index) => index < start || index > end);
}

export function resizeVectorRows(rows: string[][], pins: number): string[][] {
  return rows.map((row) => {
    const next = row.slice(0, pins);
    while (next.length < pins) next.push("X");
    return next;
  });
}

export function resizePinTypes(
  pinTypes: string[],
  pins: number,
  fallback: (pinIndex: number) => string = () => "mixed",
): string[] {
  return Array.from({ length: pins }, (_, i) => pinTypes[i] ?? fallback(i));
}

export function resizeVectorDocument(
  document: VectorDocument,
  pins: number,
  pinTypeFallback: (pinIndex: number, rows: string[][]) => string,
): VectorDocument {
  const rows = resizeVectorRows(document.rows, pins);
  return {
    rows,
    pinTypes: resizePinTypes(document.pinTypes, pins, (i) => pinTypeFallback(i, rows)),
  };
}
