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

export function newVectorRow(pins: number, pinTypes: string[]): string[] {
  return Array.from({ length: pins }, (_, col) => {
    if (pinTypes[col] === "ground") return "G";
    if (pinTypes[col] === "vcc") return "V";
    return "X";
  });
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
