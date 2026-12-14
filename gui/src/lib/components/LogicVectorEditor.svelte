<script lang="ts">
  import { tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { Segment } from "@skeletonlabs/skeleton-svelte";
  import { isConnected } from "../stores/device";
  import { isRunning } from "../stores/operations";
  import {
    inferLogicPinTypes,
    testLogicVectors,
    validLogicSymbolForRole,
    vectorRowsToWire,
    type LogicVectorTestResult,
  } from "../customChips";
  import {
    cloneVectorDocument,
    commitVectorTransaction,
    deleteVectorRows,
    duplicateVectorRows,
    emptyVectorHistory,
    fitPasteMatrixToSelection,
    insertVectorRows,
    neutralVectorCell,
    newVectorRow,
    normalizeVectorSelection,
    parseVectorPasteMatrix,
    produceVectorDocument,
    redoVectorTransaction,
    resizePinTypes,
    resizeVectorRows,
    undoVectorTransaction,
    vectorDocumentsEqual,
    vectorFillPattern,
    vectorFillTarget,
    vectorRowsEqual,
    vectorSelectionContains,
    vectorSelectionEdges,
    vectorSelectionIsFullColumns,
    vectorSelectionIsFullRows,
    vectorSelectionIsSingleCell,
    type VectorCellCoord,
    type VectorDocument,
    type VectorFillTarget,
    type VectorHistory,
    type VectorSelectionRange,
  } from "../logicVectorEditing";

  type PinType = "input" | "output" | "clock" | "ground" | "vcc" | "mixed" | "unused";

  let {
    rows = $bindable(),
    pinTypes = $bindable(),
    pins,
    voltage,
    disabled = false,
    historyKey = "",
    expanded = $bindable(false),
  }: {
    rows: string[][];
    pinTypes: string[];
    pins: number;
    voltage: string;
    disabled?: boolean;
    historyKey?: string;
    expanded?: boolean;
  } = $props();

  const VALID_SYMBOLS = new Set(["0", "1", "L", "H", "C", "Z", "X", "G", "V"]);
  const TYPE_LABELS: Record<string, string> = {
    input: "Input",
    output: "Output",
    clock: "Clock",
    ground: "GND",
    vcc: "VCC",
    mixed: "Mixed",
    unused: "Ignore",
  };
  const RESULT_SYMBOLS = "01LHCZXGV";
  const MEASURED_READ_ONLY_MESSAGE = "Measured view is read-only. Switch to Expected to edit vector symbols.";

  type TestCellEvaluation = {
    expected: string;
    measured: string | null;
    output: boolean;
    error: boolean;
    step1: number;
    step2: number;
    twoPass: boolean;
  };

  type VectorContextMenuState = {
    x: number;
    y: number;
    row: number;
    col: number;
    target: "cell" | "row" | "column";
  };

  let activeRow = $state(0);
  let activeCol = $state(0);
  let selectionAnchorCoord = $state<VectorCellCoord | null>(null);
  let selectionFocusCoord = $state<VectorCellCoord | null>(null);
  let selectionKind = $state<"cell" | "rows" | "columns" | "all">("cell");
  let dragSelecting = $state(false);
  let rowDragSelecting = $state(false);
  let columnDragSelecting = $state(false);
  let fillDragging = $state(false);
  let fillPreviewTarget = $state<VectorFillTarget | null>(null);
  let vectorContextMenu = $state<VectorContextMenuState | null>(null);
  let cellSize = $state(26);
  let gridEl: HTMLDivElement | null = null;
  let vectorContextMenuEl = $state<HTMLDivElement | null>(null);
  let editorEl: HTMLDivElement | null = null;
  let columnPin = $state(1);
  let columnSymbol = $state("0");
  let editorMessage = $state("");
  let rowsCopied = $state(false);
  let resultsCopied = $state(false);
  let rowsCopyTimer: ReturnType<typeof setTimeout> | undefined;
  let resultsCopyTimer: ReturnType<typeof setTimeout> | undefined;
  let testBusy = $state(false);
  let testError = $state("");
  let testResult = $state<LogicVectorTestResult | null>(null);
  let resultView = $state<"expected" | "measured">("expected");
  let testFingerprint = $state("");
  let vectorHistory = $state.raw<VectorHistory>(emptyVectorHistory());
  let measuredView = $derived(testResult !== null && resultView === "measured");
  let vectorMutationLocked = $derived(disabled || testBusy || measuredView);
  let canUndo = $derived(!vectorMutationLocked && vectorHistory.undoStack.length > 0);
  let canRedo = $derived(!vectorMutationLocked && vectorHistory.redoStack.length > 0);
  let selectionRange = $derived.by(() => {
    const active = { row: activeRow, col: activeCol };
    return normalizeVectorSelection(
      selectionAnchorCoord ?? active,
      selectionFocusCoord ?? active,
      rows.length,
      pins,
    );
  });
  let rowOperationSpan = $derived.by(() => {
    if (!selectionRange) return { top: activeRow, bottom: activeRow, count: 1 };
    return {
      top: selectionRange.top,
      bottom: selectionRange.bottom,
      count: selectionRange.bottom - selectionRange.top + 1,
    };
  });
  let lastHistoryKey: string | undefined;

  function rowSymbols(col: number): string[] {
    return rows.map((row) => (row[col] ?? "X").toUpperCase());
  }

  $effect(() => {
    if (historyKey !== lastHistoryKey) {
      lastHistoryKey = historyKey;
      clearVectorHistory();
    }
  });

  $effect(() => {
    if (pins <= 0) return;
    if (pinTypes.length !== pins) {
      const inferred = inferLogicPinTypes(rows, pins);
      pinTypes = resizePinTypes(pinTypes, pins, (i) => inferred[i]);
      clearVectorHistory();
    }
  });

  $effect(() => {
    if (pins <= 0) return;
    if (rows.length === 0) {
      rows = [newVectorRow(pins, pinTypes)];
      clearVectorHistory();
      return;
    }
    if (rows.some((row) => row.length !== pins)) {
      rows = resizeVectorRows(rows, pins);
      clearVectorHistory();
    }
  });

  $effect(() => {
    if (activeRow >= rows.length) activeRow = Math.max(0, rows.length - 1);
    if (activeCol >= pins) activeCol = Math.max(0, pins - 1);
    if (columnPin > pins) columnPin = Math.max(1, pins);
  });

  function cellIsValid(row: number, col: number): boolean {
    return validLogicSymbolForRole(pinTypes[col], rows[row]?.[col] ?? "X");
  }

  let mismatchCount = $derived.by(() => {
    let count = 0;
    for (let r = 0; r < rows.length; r++) {
      for (let c = 0; c < pins; c++) {
        const sym = (rows[r]?.[c] ?? "").toUpperCase();
        if (!VALID_SYMBOLS.has(sym) || !cellIsValid(r, c)) count++;
      }
    }
    return count;
  });

  function vectorFingerprint(): string {
    return `${voltage}|${pins}|${vectorRowsToWire(rows).join("\n")}`;
  }

  $effect(() => {
    if (testResult && vectorFingerprint() !== testFingerprint) clearTestResult();
  });

  function clearTestResult() {
    testResult = null;
    testError = "";
    resultView = "expected";
    testFingerprint = "";
  }

  function notifyMeasuredReadOnly() {
    editorMessage = MEASURED_READ_ONLY_MESSAGE;
  }

  function vectorMutationBlocked(): boolean {
    if (measuredView) {
      notifyMeasuredReadOnly();
      return true;
    }
    if (testBusy) {
      editorMessage = "Wait for the hardware test to finish before editing vectors.";
      return true;
    }
    return false;
  }

  function clearVectorHistory() {
    vectorHistory = emptyVectorHistory();
    selectionAnchorCoord = null;
    selectionFocusCoord = null;
    selectionKind = "cell";
  }

  function currentVectorDocument(): VectorDocument {
    return cloneVectorDocument({ rows, pinTypes });
  }

  function assignVectorDocument(document: VectorDocument) {
    const cloned = cloneVectorDocument(document);
    rows = cloned.rows;
    pinTypes = cloned.pinTypes;
  }

  function commitDocumentEdit(
    label: string,
    recipe: (draft: VectorDocument) => VectorDocument | void,
    options: { vectorEdit?: boolean } = {},
  ): boolean {
    if (disabled) return false;
    if ((options.vectorEdit ?? true) && vectorMutationBlocked()) return false;
    const before = currentVectorDocument();
    const after = produceVectorDocument(before, recipe);
    if (vectorDocumentsEqual(before, after)) return false;
    const invalidatesTest = !vectorRowsEqual(before.rows, after.rows);
    assignVectorDocument(after);
    vectorHistory = commitVectorTransaction(vectorHistory, { label, before, after, invalidatesTest });
    if (invalidatesTest) clearTestResult();
    return true;
  }

  function commitVectorEdit(label: string, recipe: (draft: VectorDocument) => VectorDocument | void): boolean {
    return commitDocumentEdit(label, recipe, { vectorEdit: true });
  }

  function commitPinTypeEdit(label: string, recipe: (draft: VectorDocument) => VectorDocument | void): boolean {
    return commitDocumentEdit(label, recipe, { vectorEdit: false });
  }

  function undoEdit() {
    if (disabled || vectorMutationBlocked()) return;
    const undone = undoVectorTransaction(vectorHistory);
    if (!undone) return;
    vectorHistory = undone.history;
    assignVectorDocument(undone.document);
    collapseSelectionToActive();
    if (undone.entry.invalidatesTest) clearTestResult();
  }

  function redoEdit() {
    if (disabled || vectorMutationBlocked()) return;
    const redone = redoVectorTransaction(vectorHistory);
    if (!redone) return;
    vectorHistory = redone.history;
    assignVectorDocument(redone.document);
    collapseSelectionToActive();
    if (redone.entry.invalidatesTest) clearTestResult();
  }

  function replaceCell(row: number, col: number, symbol: string) {
    if (vectorMutationBlocked()) return false;
    const sym = symbol.toUpperCase();
    if (!validLogicSymbolForRole(pinTypes[col], sym)) {
      editorMessage = `Pin ${col + 1} is ${TYPE_LABELS[pinTypes[col]] ?? "mixed"}; '${sym}' is not valid there. Change the pin role first if this column is intentionally mixed.`;
      return false;
    }
    if ((rows[row]?.[col] ?? "X").toUpperCase() === sym) {
      editorMessage = "";
      return true;
    }
    if (!commitVectorEdit(`set vector ${row + 1}, pin ${col + 1} to ${sym}`, (draft) => {
      draft.rows[row][col] = sym;
    })) return false;
    editorMessage = "";
    return true;
  }

  function setCellSelection(row: number, col: number, extend = false) {
    const target = {
      row: Math.max(0, Math.min(rows.length - 1, row)),
      col: Math.max(0, Math.min(pins - 1, col)),
    };
    if (extend) {
      selectionAnchorCoord ??= { row: activeRow, col: activeCol };
      selectionFocusCoord = target;
    } else {
      selectionAnchorCoord = target;
      selectionFocusCoord = target;
    }
    activeRow = target.row;
    activeCol = target.col;
    selectionKind = "cell";
  }

  function collapseSelectionToActive() {
    const active = { row: activeRow, col: activeCol };
    selectionAnchorCoord = active;
    selectionFocusCoord = active;
    selectionKind = "cell";
  }

  function selectPastedRectangle(top: number, left: number, bottom: number, right: number) {
    selectionAnchorCoord = { row: top, col: left };
    selectionFocusCoord = { row: bottom, col: right };
    activeRow = bottom;
    activeCol = right;
    selectionKind = "cell";
  }

  function selectRowAt(row: number, extend = false) {
    const targetRow = Math.max(0, Math.min(rows.length - 1, row));
    const anchorRow = extend ? (selectionAnchorCoord?.row ?? activeRow) : targetRow;
    selectionAnchorCoord = { row: anchorRow, col: 0 };
    selectionFocusCoord = { row: targetRow, col: pins - 1 };
    activeRow = targetRow;
    activeCol = 0;
    selectionKind = "rows";
  }

  function selectColumnAt(col: number, extend = false) {
    const targetCol = Math.max(0, Math.min(pins - 1, col));
    const anchorCol = extend ? (selectionAnchorCoord?.col ?? activeCol) : targetCol;
    selectionAnchorCoord = { row: 0, col: anchorCol };
    selectionFocusCoord = { row: rows.length - 1, col: targetCol };
    activeRow = 0;
    activeCol = targetCol;
    selectionKind = "columns";
  }

  function selectAllVectors() {
    selectionAnchorCoord = { row: 0, col: 0 };
    selectionFocusCoord = { row: rows.length - 1, col: pins - 1 };
    selectionKind = "all";
  }

  function advanceCell() {
    if (activeCol + 1 < pins) {
      setCellSelection(activeRow, activeCol + 1);
    } else if (activeRow + 1 < rows.length) {
      setCellSelection(activeRow + 1, 0);
    }
  }

  function moveActive(dr: number, dc: number, extend = false) {
    if (extend && selectionKind === "all") return;
    if (extend && selectionKind === "rows") {
      if (dr !== 0) selectRowAt(activeRow + dr, true);
      return;
    }
    if (extend && selectionKind === "columns") {
      if (dc !== 0) selectColumnAt(activeCol + dc, true);
      return;
    }
    setCellSelection(activeRow + dr, activeCol + dc, extend);
  }

  function handleUndoRedoKeydown(e: KeyboardEvent): boolean {
    if (disabled || !(e.ctrlKey || e.metaKey)) return false;
    const lowerKey = e.key.toLowerCase();
    if (lowerKey === "z") {
      e.preventDefault();
      if (e.shiftKey) redoEdit();
      else undoEdit();
      return true;
    }
    if (lowerKey === "y") {
      e.preventDefault();
      redoEdit();
      return true;
    }
    return false;
  }

  function onEditorKeydown(e: KeyboardEvent) {
    const target = e.target as HTMLElement | null;
    if (!target || !editorEl?.contains(target)) return;
    if (gridEl?.contains(target) || target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement || target.isContentEditable) return;
    handleUndoRedoKeydown(e);
  }

  function onGridKeydown(e: KeyboardEvent) {
    if (disabled) return;
    const key = e.key;
    const commandKey = e.ctrlKey || e.metaKey;
    const lowerKey = key.toLowerCase();
    if (key === "ContextMenu" || (e.shiftKey && key === "F10")) {
      e.preventDefault();
      openVectorContextMenuFromKeyboard();
      return;
    }
    if (handleUndoRedoKeydown(e)) return;
    if (commandKey && lowerKey === "x") {
      e.preventDefault();
      void cutSelection();
      return;
    }
    if (commandKey && lowerKey === "c") {
      e.preventDefault();
      void copySelection();
      return;
    }
    if (commandKey && lowerKey === "a") {
      e.preventDefault();
      selectAllVectors();
      return;
    }
    if (key === " " && (commandKey || e.shiftKey)) {
      e.preventDefault();
      if (commandKey && e.shiftKey) selectAllVectors();
      else if (commandKey) selectColumnAt(activeCol);
      else selectRowAt(activeRow);
      return;
    }
    if (key === "ArrowUp") { e.preventDefault(); moveActive(-1, 0, e.shiftKey); return; }
    if (key === "ArrowDown") { e.preventDefault(); moveActive(1, 0, e.shiftKey); return; }
    if (key === "ArrowLeft") { e.preventDefault(); moveActive(0, -1, e.shiftKey); return; }
    if (key === "ArrowRight") { e.preventDefault(); moveActive(0, 1, e.shiftKey); return; }
    if (key === "Enter") { e.preventDefault(); moveActive(1, 0); return; }
    if (key === "Tab") { e.preventDefault(); moveActive(0, e.shiftKey ? -1 : 1); return; }
    if (key === "Delete" || key === "Backspace") {
      e.preventDefault();
      if (selectionRange) clearSelectionRange(selectionRange);
      return;
    }
    if (key.length === 1 && (commandKey || e.altKey)) return;
    if (key.length === 1 && /^[01lhzxcgv]$/i.test(key)) {
      e.preventDefault();
      if (replaceCell(activeRow, activeCol, key)) advanceCell();
    }
  }

  function selectCell(row: number, col: number, extend = false) {
    setCellSelection(row, col, extend);
    gridEl?.focus();
  }

  function onCellMouseDown(e: MouseEvent, row: number, col: number) {
    if (e.button !== 0) return;
    e.preventDefault();
    selectCell(row, col, e.shiftKey);
    dragSelecting = true;
  }

  function onRowHeaderMouseDown(e: MouseEvent, row: number) {
    if (e.button !== 0) return;
    e.preventDefault();
    selectRowAt(row, e.shiftKey);
    gridEl?.focus();
    rowDragSelecting = true;
  }

  function onRowHeaderMouseEnter(row: number) {
    if (rowDragSelecting) selectRowAt(row, true);
  }

  function onColumnHeaderMouseDown(e: MouseEvent, col: number) {
    if (e.button !== 0) return;
    e.preventDefault();
    columnPin = col + 1;
    selectColumnAt(col, e.shiftKey);
    gridEl?.focus();
    columnDragSelecting = true;
  }

  function onColumnHeaderMouseEnter(col: number) {
    if (columnDragSelecting) selectColumnAt(col, true);
  }

  function startFillDrag(e: MouseEvent) {
    if (e.button !== 0 || vectorMutationLocked) return;
    e.preventDefault();
    e.stopPropagation();
    fillDragging = true;
    fillPreviewTarget = null;
    gridEl?.focus();
  }

  function updateFillPreview(row: number, col: number) {
    fillPreviewTarget = selectionRange ? vectorFillTarget(selectionRange, row, col) : null;
  }

  function onCellMouseEnter(row: number, col: number) {
    if (fillDragging) {
      updateFillPreview(row, col);
    } else if (dragSelecting) {
      setCellSelection(row, col, true);
    }
  }

  function commitFillPreview() {
    const target = fillPreviewTarget;
    const source = selectionRange;
    fillPreviewTarget = null;
    if (!target || !source || vectorMutationBlocked()) return;
    const pattern = vectorFillPattern(rows, source, target);
    commitVectorEdit("fill vector pattern", (draft) => {
      for (let r = 0; r < pattern.length; r++) {
        for (let c = 0; c < pattern[r].length; c++) {
          const row = target.top + r;
          const col = target.left + c;
          if (vectorSelectionContains(source, row, col)) continue;
          draft.rows[row][col] = pattern[r][c];
        }
      }
    });
    selectPastedRectangle(target.top, target.left, target.bottom, target.right);
  }

  function endDragSelection() {
    dragSelecting = false;
    rowDragSelecting = false;
    columnDragSelecting = false;
    if (fillDragging) {
      fillDragging = false;
      commitFillPreview();
    }
  }

  function closeVectorContextMenu(restoreGridFocus = false) {
    vectorContextMenu = null;
    if (restoreGridFocus) gridEl?.focus();
  }

  function vectorContextMenuItems(): HTMLButtonElement[] {
    return Array.from(vectorContextMenuEl?.querySelectorAll<HTMLButtonElement>(".vector-context-item:not(:disabled)") ?? []);
  }

  async function focusVectorContextMenu() {
    await tick();
    vectorContextMenuEl?.focus();
  }

  function moveVectorContextMenuFocus(key: "ArrowDown" | "ArrowUp" | "Home" | "End") {
    const items = vectorContextMenuItems();
    if (items.length === 0) return;
    const current = items.indexOf(document.activeElement as HTMLButtonElement);
    let next = current;
    if (key === "Home") next = 0;
    else if (key === "End") next = items.length - 1;
    else if (key === "ArrowDown") next = current < 0 ? 0 : (current + 1) % items.length;
    else next = current < 0 ? items.length - 1 : (current - 1 + items.length) % items.length;
    items[next]?.focus();
  }

  function onVectorContextMenuKeydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Tab") {
      e.preventDefault();
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      closeVectorContextMenu(true);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End") {
      e.preventDefault();
      moveVectorContextMenuFocus(e.key);
    }
  }

  function openVectorContextMenuAt(x: number, y: number, row: number, col: number, target: "cell" | "row" | "column") {
    if (disabled) return;
    if (target === "cell") {
      if (selectionRange && vectorSelectionContains(selectionRange, row, col)) {
        activeRow = row;
        activeCol = col;
      } else {
        setCellSelection(row, col);
      }
    } else if (target === "row") {
      if (selectionRange && vectorSelectionIsFullRows(selectionRange, pins) && row >= selectionRange.top && row <= selectionRange.bottom) {
        activeRow = row;
        activeCol = 0;
      } else {
        selectRowAt(row);
      }
    } else if (selectionRange && vectorSelectionIsFullColumns(selectionRange, rows.length) && col >= selectionRange.left && col <= selectionRange.right) {
      activeRow = 0;
      activeCol = col;
    } else {
      selectColumnAt(col);
    }
    const width = 230;
    const height = 296;
    vectorContextMenu = {
      x: Math.max(4, Math.min(x, window.innerWidth - width - 8)),
      y: Math.max(4, Math.min(y, window.innerHeight - height - 8)),
      row,
      col,
      target,
    };
    void focusVectorContextMenu();
  }

  function openVectorContextMenu(e: MouseEvent, row: number, col: number, target: "cell" | "row" | "column") {
    e.preventDefault();
    e.stopPropagation();
    openVectorContextMenuAt(e.clientX, e.clientY, row, col, target);
  }

  function openVectorContextMenuFromKeyboard() {
    const cell = gridEl?.querySelector<HTMLButtonElement>(`button[data-vector-row="${activeRow}"][data-vector-col="${activeCol}"]`);
    const rect = cell?.getBoundingClientRect();
    openVectorContextMenuAt(
      rect ? rect.left + 4 : window.innerWidth / 2,
      rect ? rect.bottom + 2 : window.innerHeight / 2,
      activeRow,
      activeCol,
      "cell",
    );
  }

  function runVectorContextAction(action: (menu: VectorContextMenuState) => void | Promise<void>) {
    const menu = vectorContextMenu;
    closeVectorContextMenu(true);
    if (menu) void action(menu);
  }

  function onDocumentMouseDown(e: MouseEvent) {
    if (!vectorContextMenu) return;
    const target = e.target as Node | null;
    if (target && vectorContextMenuEl?.contains(target)) return;
    closeVectorContextMenu();
  }

  function cellIsSelected(row: number, col: number): boolean {
    return selectionRange !== null && vectorSelectionContains(selectionRange, row, col);
  }

  function cellSelectionEdgeClasses(row: number, col: number): string {
    if (fillPreviewTarget) return "";
    const edges = selectionRange ? vectorSelectionEdges(selectionRange, row, col) : null;
    if (!edges) return "";
    return [
      edges.top ? "selection-top" : "",
      edges.right ? "selection-right" : "",
      edges.bottom ? "selection-bottom" : "",
      edges.left ? "selection-left" : "",
    ].filter(Boolean).join(" ");
  }

  function fillPreviewClasses(row: number, col: number): string {
    if (!fillPreviewTarget || !vectorSelectionContains(fillPreviewTarget, row, col)) return "";
    const edges = vectorSelectionEdges(fillPreviewTarget, row, col);
    if (!edges) return "";
    const inSource = selectionRange !== null && vectorSelectionContains(selectionRange, row, col);
    return [
      "fill-edge",
      inSource ? "" : "fill-preview",
      edges.top ? "fill-top" : "",
      edges.right ? "fill-right" : "",
      edges.bottom ? "fill-bottom" : "",
      edges.left ? "fill-left" : "",
    ].filter(Boolean).join(" ");
  }

  function rowHeaderIsSelected(row: number): boolean {
    return selectionRange !== null && vectorSelectionIsFullRows(selectionRange, pins) && row >= selectionRange.top && row <= selectionRange.bottom;
  }

  function columnHeaderIsSelected(col: number): boolean {
    return selectionRange !== null && vectorSelectionIsFullColumns(selectionRange, rows.length) && col >= selectionRange.left && col <= selectionRange.right;
  }

  function mutateRows(label: string, mutate: (next: string[][]) => string[][]): boolean {
    return commitVectorEdit(label, (draft) => {
      draft.rows = mutate(draft.rows);
    });
  }

  function addRow() {
    if (mutateRows("add row", (next) => [...next, newVectorRow(pins, pinTypes)])) {
      activeRow = rows.length - 1;
      collapseSelectionToActive();
    }
  }

  function insertRowsAt(index: number, count: number, position: "above" | "below") {
    const target = Math.max(0, Math.min(rows.length, index));
    const label = count === 1 ? `insert row ${position}` : `insert ${count} rows ${position}`;
    if (mutateRows(label, (next) => insertVectorRows(next, pinTypes, pins, target, count))) {
      activeRow = target;
      collapseSelectionToActive();
    }
  }

  function insertRow() {
    insertRowsAt(rowOperationSpan.bottom + 1, rowOperationSpan.count, "below");
  }

  function duplicateRow() {
    const span = rowOperationSpan;
    const label = span.count === 1 ? "duplicate row" : `duplicate ${span.count} selected rows`;
    if (mutateRows(label, (next) => duplicateVectorRows(next, span.top, span.bottom))) {
      activeRow = span.bottom + 1;
      collapseSelectionToActive();
    }
  }

  function deleteRow() {
    const span = rowOperationSpan;
    if (span.count >= rows.length) return;
    const label = span.count === 1 ? "delete row" : `delete ${span.count} selected rows`;
    const remainingRows = rows.length - span.count;
    if (mutateRows(label, (next) => deleteVectorRows(next, span.top, span.bottom))) {
      activeRow = Math.min(span.top, remainingRows - 1);
      collapseSelectionToActive();
    }
  }

  function moveRow(delta: number) {
    const target = activeRow + delta;
    if (target < 0 || target >= rows.length) return;
    if (mutateRows(delta < 0 ? "move row up" : "move row down", (next) => {
      const [row] = next.splice(activeRow, 1);
      next.splice(target, 0, row);
      return next;
    })) {
      activeRow = target;
      collapseSelectionToActive();
    }
  }

  function setPinType(pin: number, type: string) {
    if (pinTypes[pin] === type) return;
    if (commitPinTypeEdit(`mark pin ${pin + 1} as ${TYPE_LABELS[type] ?? type}`, (draft) => {
      draft.pinTypes[pin] = type;
    })) {
      editorMessage = `Pin ${pin + 1} marked as ${TYPE_LABELS[type] ?? type}. Existing vector cells were left unchanged; use the column operation if the whole column should be filled.`;
    }
  }

  function inferAllPinTypes() {
    const inferred = inferLogicPinTypes(rows, pins);
    commitPinTypeEdit("infer pin roles", (draft) => {
      draft.pinTypes = [...inferred];
    });
    editorMessage = "Pin roles inferred from the current vector symbols. Review mixed and power pins before saving.";
  }

  function applyColumn() {
    if (vectorMutationBlocked()) return;
    const col = columnPin - 1;
    const sym = columnSymbol.toUpperCase();
    if (!validLogicSymbolForRole(pinTypes[col], sym)) {
      editorMessage = `Pin ${columnPin} is ${TYPE_LABELS[pinTypes[col]] ?? "mixed"}; '${sym}' is not valid there.`;
      return;
    }
    if (rows.every((row) => (row[col] ?? "X").toUpperCase() === sym)) {
      editorMessage = `Pin ${columnPin} is already ${sym} in all rows.`;
      return;
    }
    if (commitVectorEdit(`set pin ${columnPin} to ${sym} in all rows`, (draft) => {
      for (const row of draft.rows) row[col] = sym;
    })) {
      editorMessage = "";
    }
  }

  function pasteText(text: string) {
    if (vectorMutationBlocked()) return;
    if (disabled || !text.trim()) return;
    let matrix = parseVectorPasteMatrix(text, pins);
    if (matrix.length === 0) return;

    const targetSelection = selectionRange && !vectorSelectionIsSingleCell(selectionRange) ? selectionRange : null;
    const targetCellCount = targetSelection
      ? (targetSelection.bottom - targetSelection.top + 1) * (targetSelection.right - targetSelection.left + 1)
      : 0;
    let startRow = activeRow;
    let startCol = activeCol;
    if (targetSelection) {
      matrix = fitPasteMatrixToSelection(
        matrix,
        targetSelection.bottom - targetSelection.top + 1,
        targetSelection.right - targetSelection.left + 1,
      );
      startRow = targetSelection.top;
      startCol = targetSelection.left;
    } else if (matrix.every((row) => row.length >= pins)) {
      startCol = 0;
    }
    const widestRow = Math.max(...matrix.map((row) => row.length));

    let written = 0;
    let unknown = 0;
    let typeMismatch = 0;
    let clipped = false;
    commitVectorEdit("paste vector data", (draft) => {
      while (draft.rows.length < startRow + matrix.length) {
        draft.rows.push(newVectorRow(pins, draft.pinTypes));
      }
      for (let r = 0; r < matrix.length; r++) {
        for (let c = 0; c < matrix[r].length; c++) {
          const targetCol = startCol + c;
          if (targetCol >= pins) { clipped = true; continue; }
          const token = matrix[r][c];
          if (!token) continue;
          let sym = (token[0] ?? "X").toUpperCase();
          if (!VALID_SYMBOLS.has(sym)) {
            unknown++;
            sym = "X";
          }
          if (!validLogicSymbolForRole(pinTypes[targetCol], sym)) typeMismatch++;
          draft.rows[startRow + r][targetCol] = sym;
          written++;
        }
      }
    });
    const bottomRow = Math.min(rows.length - 1, startRow + matrix.length - 1);
    const rightCol = Math.min(pins - 1, startCol + widestRow - 1);
    selectPastedRectangle(startRow, startCol, bottomRow, rightCol);
    const pasteWarnings: string[] = [];
    if (unknown) pasteWarnings.push(`${unknown} unknown symbol${unknown === 1 ? "" : "s"} became X`);
    if (typeMismatch) pasteWarnings.push(`${typeMismatch} conflict${typeMismatch === 1 ? "" : "s"} with pin roles`);
    if (clipped) pasteWarnings.push("extra columns were clipped");
    if (targetSelection && written < targetCellCount) {
      const unchanged = targetCellCount - written;
      pasteWarnings.push(`${unchanged} selected cell${unchanged === 1 ? "" : "s"} left unchanged`);
    }
    editorMessage = pasteWarnings.length > 0
      ? `Pasted ${written} cell${written === 1 ? "" : "s"}; ${pasteWarnings.join("; ")}.`
      : "";
  }

  function pasteTextAsNewRows(text: string) {
    if (vectorMutationBlocked()) return;
    if (disabled || !text.trim()) return;
    const matrix = parseVectorPasteMatrix(text, pins);
    if (matrix.length === 0) return;

    const insertAt = (selectionRange?.bottom ?? activeRow) + 1;
    let written = 0;
    let unknown = 0;
    let typeMismatch = 0;
    let clipped = false;
    commitVectorEdit("paste vector data as new rows", (draft) => {
      const inserted = matrix.map(() => newVectorRow(pins, draft.pinTypes));
      draft.rows.splice(insertAt, 0, ...inserted);
      for (let r = 0; r < matrix.length; r++) {
        for (let c = 0; c < matrix[r].length; c++) {
          if (c >= pins) { clipped = true; continue; }
          const token = matrix[r][c];
          if (!token) continue;
          let sym = (token[0] ?? "X").toUpperCase();
          if (!VALID_SYMBOLS.has(sym)) {
            unknown++;
            sym = "X";
          }
          if (!validLogicSymbolForRole(pinTypes[c], sym)) typeMismatch++;
          draft.rows[insertAt + r][c] = sym;
          written++;
        }
      }
    });
    selectPastedRectangle(insertAt, 0, insertAt + matrix.length - 1, pins - 1);
    const pasteWarnings: string[] = [];
    if (unknown) pasteWarnings.push(`${unknown} unknown symbol${unknown === 1 ? "" : "s"} became X`);
    if (typeMismatch) pasteWarnings.push(`${typeMismatch} conflict${typeMismatch === 1 ? "" : "s"} with pin roles`);
    if (clipped) pasteWarnings.push("extra columns were clipped");
    editorMessage = pasteWarnings.length > 0
      ? `Inserted ${matrix.length} vector row${matrix.length === 1 ? "" : "s"}; ${pasteWarnings.join("; ")}.`
      : "";
  }

  function onPaste(e: ClipboardEvent) {
    e.preventDefault();
    pasteText(e.clipboardData?.getData("text") ?? "");
  }

  async function pasteClipboard() {
    try {
      pasteText(await invoke<string>("plugin:clipboard-manager|read_text"));
    } catch (e) {
      editorMessage = `Could not read the clipboard: ${e}`;
    }
  }

  async function pasteClipboardAsNewRows() {
    try {
      pasteTextAsNewRows(await invoke<string>("plugin:clipboard-manager|read_text"));
    } catch (e) {
      editorMessage = `Could not read the clipboard: ${e}`;
    }
  }

  function flashRowsCopied() {
    rowsCopied = true;
    clearTimeout(rowsCopyTimer);
    rowsCopyTimer = setTimeout(() => (rowsCopied = false), 1500);
  }

  function flashResultsCopied() {
    resultsCopied = true;
    clearTimeout(resultsCopyTimer);
    resultsCopyTimer = setTimeout(() => (resultsCopied = false), 1500);
  }

  function selectionAsTsv(selection: VectorSelectionRange): string {
    return rows.slice(selection.top, selection.bottom + 1)
      .map((row) => row.slice(selection.left, selection.right + 1).join("\t"))
      .join("\n");
  }

  async function writeSelectionClipboard(text: string): Promise<boolean> {
    try {
      await invoke("plugin:clipboard-manager|write_text", { text });
      return true;
    } catch (e) {
      editorMessage = `Could not copy the selection: ${e}`;
      return false;
    }
  }

  async function copySelection() {
    if (!selectionRange) return;
    await writeSelectionClipboard(selectionAsTsv(selectionRange));
  }

  function fillSelectionWithX() {
    const selection = selectionRange;
    if (!selection || vectorMutationBlocked()) return;
    const single = vectorSelectionIsSingleCell(selection);
    commitVectorEdit(
      single ? `set vector ${selection.top + 1}, pin ${selection.left + 1} to X` : "fill selected vector cells with X",
      (draft) => {
        for (let row = selection.top; row <= selection.bottom; row++) {
          for (let col = selection.left; col <= selection.right; col++) {
            draft.rows[row][col] = "X";
          }
        }
      },
    );
  }

  function clearSelectionRange(selection: VectorSelectionRange): boolean {
    const single = vectorSelectionIsSingleCell(selection);
    return commitVectorEdit(
      single ? `clear vector ${selection.top + 1}, pin ${selection.left + 1}` : "clear selected vector cells",
      (draft) => {
        for (let row = selection.top; row <= selection.bottom; row++) {
          for (let col = selection.left; col <= selection.right; col++) {
            draft.rows[row][col] = neutralVectorCell(draft.pinTypes[col]);
          }
        }
      },
    );
  }

  async function cutSelection() {
    const selection = selectionRange;
    if (!selection || vectorMutationBlocked()) return;
    if (await writeSelectionClipboard(selectionAsTsv(selection))) {
      clearSelectionRange(selection);
    }
  }

  async function copyRows() {
    const header = ["Vec", ...Array.from({ length: pins }, (_, i) => `Pin${i + 1}`)];
    const body = rows.map((row, i) => [String(i + 1), ...row].join("\t"));
    try {
      await invoke("plugin:clipboard-manager|write_text", { text: [header.join("\t"), ...body].join("\n") });
      flashRowsCopied();
    } catch (e) {
      editorMessage = `Could not copy the table: ${e}`;
    }
  }

  function evaluateTestCell(row: number, col: number): TestCellEvaluation | null {
    const result = testResult;
    if (!result || row < 0 || col < 0 || row >= result.vectorCount || col >= result.pinCount) return null;
    const idx = row * result.pinCount + col;
    if (idx >= result.vectors.length || idx >= result.step1.length) return null;
    const state = result.vectors[idx];
    const step1 = result.step1[idx];
    const twoPass = result.step2.length > 0;
    const step2 = twoPass ? (result.step2[idx] ?? 0) : 0;
    const output = state === 2 || state === 3 || state === 5;

    let error = false;
    if (twoPass) {
      if (state === 2) error = step1 !== 0 || step2 !== 0;
      else if (state === 3) error = step1 === 0 || step2 === 0;
      else if (state === 5) error = step1 === 0 || step2 !== 0;
    } else {
      if (state === 2) error = step1 !== 0;
      else if (state === 3 || state === 5) error = step1 === 0;
    }

    let measured: string | null = null;
    if (output) {
      if (twoPass) {
        if (step1 === 0 && step2 === 0) measured = "0";
        else if (step1 !== 0 && step2 !== 0) measured = "1";
        else if (step1 !== 0 && step2 === 0) measured = "Z";
        else measured = "!";
      } else {
        measured = step1 === 0 ? "0" : "1";
      }
    }

    return {
      expected: RESULT_SYMBOLS[state] ?? "?",
      measured,
      output,
      error,
      step1,
      step2,
      twoPass,
    };
  }

  function displayCell(row: number, col: number): string {
    const evaluation = evaluateTestCell(row, col);
    if (measuredView && evaluation?.measured) return evaluation.measured;
    return (rows[row]?.[col] || "X").toUpperCase();
  }

  function testCellTitle(row: number, col: number): string {
    const base = `Pin ${col + 1}, vector ${row + 1}`;
    const evaluation = evaluateTestCell(row, col);
    if (!evaluation?.output) return base;
    const readings = evaluation.twoPass
      ? `pull-up=${evaluation.step1}, pull-down=${evaluation.step2}`
      : `single-pass reading=${evaluation.step1}; high and high-Z are indistinguishable`;
    const inconsistent = evaluation.measured === "!" ? "\n! means contradictory pull-up/pull-down readings" : "";
    return `${base}\nexpected ${evaluation.expected}; measured ${evaluation.measured}\n${readings}${inconsistent}${evaluation.error ? "\nMISMATCH" : ""}`;
  }

  async function copyTestResults() {
    const result = testResult;
    if (!result) return;
    const lines: string[] = [];
    const header = ["Vec"];
    for (let p = 0; p < result.pinCount; p++) header.push(`Pin${p + 1}`);
    lines.push(header.join("\t"));
    for (let v = 0; v < result.vectorCount; v++) {
      const row = [v.toString().padStart(4, "0")];
      for (let p = 0; p < result.pinCount; p++) {
        const evaluation = evaluateTestCell(v, p);
        const value = measuredView && evaluation?.measured ? evaluation.measured : (evaluation?.expected ?? "X");
        row.push(evaluation?.error ? `${value}-` : value);
      }
      lines.push(row.join("\t"));
    }
    try {
      await invoke("plugin:clipboard-manager|write_text", { text: lines.join("\n") });
      flashResultsCopied();
    } catch (e) {
      editorMessage = `Could not copy the test results: ${e}`;
    }
  }

  function onResultViewChange(details: { value: string | null }) {
    if (details.value !== "expected" && details.value !== "measured") return;
    resultView = details.value;
    if (resultView === "expected" && editorMessage === MEASURED_READ_ONLY_MESSAGE) editorMessage = "";
  }

  async function runVectorTest() {
    testBusy = true;
    testError = "";
    testResult = null;
    resultView = "expected";
    const fingerprint = vectorFingerprint();
    try {
      const result = await testLogicVectors({ voltage, pins, vectors: vectorRowsToWire(rows) });
      if (fingerprint === vectorFingerprint()) {
        testFingerprint = fingerprint;
        testResult = result;
      } else {
        editorMessage = "The vectors changed while the hardware test was running, so its result was discarded.";
      }
    } catch (e) {
      testError = String(e);
    } finally {
      testBusy = false;
    }
  }

  function handleWheel(e: WheelEvent) {
    if (!e.ctrlKey) return;
    e.preventDefault();
    cellSize = Math.max(18, Math.min(42, cellSize + (e.deltaY < 0 ? 2 : -2)));
  }

  $effect(() => {
    const el = gridEl;
    if (!el) return;
    el.addEventListener("wheel", handleWheel, { passive: false });
    return () => el.removeEventListener("wheel", handleWheel);
  });

  let failureSummary = $derived.by(() => {
    if (!testResult) return [];
    const out: string[] = [];
    for (let v = 0; v < testResult.vectorCount && out.length < 12; v++) {
      for (let p = 0; p < testResult.pinCount && out.length < 12; p++) {
        const evaluation = evaluateTestCell(v, p);
        if (evaluation?.error) {
          const readings = evaluation.twoPass
            ? `(pull-up=${evaluation.step1}, pull-down=${evaluation.step2})`
            : `(single-pass reading=${evaluation.step1}; high and high-Z are indistinguishable)`;
          out.push(`Vector ${v + 1}, pin ${p + 1}: expected ${evaluation.expected}, measured ${evaluation.measured} ${readings}`);
        }
      }
    }
    return out;
  });

  function symbolClass(row: number, col: number): string {
    const sym = (rows[row]?.[col] ?? "X").toUpperCase();
    const classes: string[] = [];
    if (!cellIsValid(row, col)) classes.push("cell-invalid");
    else if (sym === "0" || sym === "1" || sym === "C") classes.push("cell-input");
    else if (sym === "L" || sym === "H" || sym === "Z") classes.push("cell-output");
    else if (sym === "G" || sym === "V") classes.push("cell-power");
    else classes.push("cell-ignore");
    const evaluation = evaluateTestCell(row, col);
    if (evaluation?.error) classes.push("cell-test-fail");
    if (measuredView && evaluation?.measured) classes.push("cell-measured");
    return classes.join(" ");
  }

  let leftPins = $derived(Array.from({ length: Math.ceil(pins / 2) }, (_, i) => i));
  let rightPins = $derived.by(() => {
    const start = Math.ceil(pins / 2);
    return Array.from({ length: pins - start }, (_, i) => pins - 1 - i);
  });
  const DIP_ROW_PITCH = 26;
  let dipRowCount = $derived(Math.max(1, leftPins.length, rightPins.length));
  let dipSvgHeight = $derived(dipRowCount * DIP_ROW_PITCH);
</script>

<svelte:document onkeydown={onEditorKeydown} onmouseup={endDragSelection} onmousedown={onDocumentMouseDown} />

<div class="logic-vector-editor" class:vector-expanded={expanded} role="group" aria-label="Logic vector editor" bind:this={editorEl}>
  <details class="semantics-note">
    <summary>How logic vectors execute</summary>
    <div class="space-y-1">
      <p>Each row applies its input symbols, pulses any C pins, then measures output symbols. There is no reset between rows: sequential logic state persists into the next row.</p>
      <p>The programmer runs the complete sequence twice — once with output pull-ups and once with pull-downs to detect Z — so stateful tests must also pass when the second pass starts from the first pass's end state.</p>
      <p>Keyboard entry: click a cell, then press 0, 1, L, H, X, Z, C, G, or V to set it and advance. Drag or Shift+click to select a rectangle; Shift+Arrow extends, Shift+Space selects a row, Ctrl+Space selects a column, and Ctrl+A selects all. Ctrl+C copies the selected rectangle; Ctrl+X cuts it; Copy table copies everything. Delete clears the selection, preserving power-pin constants. Paste TSV/CSV spreadsheet rows with Ctrl+V; a single copied cell fills the selected rectangle, and exact-size multiples tile. Right-click the grid, or press Shift+F10 or the Menu key, for clipboard, paste, row, fill, and selection actions. Row insert/duplicate/delete operations act on every vector row intersected by the selection and disclose the count when multiple rows are affected. Paste as new rows below inserts complete rows below the selection aligned to pin 1; missing trailing cells use neutral power-safe symbols. Fill selection with X is literal, unlike Delete. Drag the lower-right fill handle to repeat the selected pattern across the previewed bounding rectangle, including diagonally in both dimensions; the original selection remains unchanged. Ctrl+Z undoes edits and Ctrl+Y or Ctrl+Shift+Z redoes them. Pin roles guide validation but are not stored in the XML — the vector symbols themselves are the saved data.</p>
    </div>
  </details>

  <div class="logic-editor-columns">
    <section class="pin-definition-panel" aria-label="Pin definitions">
      <div class="panel-title">Pin definitions</div>
      <button type="button" class="btn preset-tonal text-xs px-2 py-1 mb-2" disabled={disabled} onclick={inferAllPinTypes}>Infer from vectors</button>
      <div class="dip-diagram">
        <div class="dip-column">
          {#each leftPins as pin}
            <div class="pin-def-row">
              <span class="pin-no">{pin + 1}</span>
              <select class="pin-type-select" value={pinTypes[pin] ?? "mixed"} disabled={disabled} onchange={(e) => setPinType(pin, e.currentTarget.value)}>
                {#each Object.entries(TYPE_LABELS) as [value, label]}
                  <option value={value}>{label}</option>
                {/each}
              </select>
            </div>
          {/each}
        </div>
        <div class="dip-body" aria-hidden="true">
          <svg viewBox="0 0 76 {dipSvgHeight}" style="height: {dipSvgHeight}px;" class="dip-svg">
            {#each Array(dipRowCount) as _, i}
              {@const y = i * DIP_ROW_PITCH + 4.5}
              <rect x="4" y={y} width="6" height="15" rx="1.8" fill="rgb(99, 102, 241)" opacity="0.78" />
              <rect x="66" y={y} width="6" height="15" rx="1.8" fill="rgb(99, 102, 241)" opacity="0.78" />
            {/each}
            <rect
              x="10"
              y="3"
              width="56"
              height={dipSvgHeight - 6}
              rx="2"
              fill="rgb(99, 102, 241)"
              stroke="rgb(99, 102, 241)"
              stroke-width="2"
            />
            <path
              d="M 31.5 3 A 6.5 6.5 0 0 0 44.5 3"
              fill="var(--bg-color, #fff)"
              stroke="rgb(99, 102, 241)"
              stroke-width="1.1"
            />
            <circle
              cx="17"
              cy="14"
              r="3.8"
              fill="var(--bg-color, #fff)"
              stroke="rgb(99, 102, 241)"
              stroke-width="1.2"
            />
          </svg>
        </div>
        <div class="dip-column">
          {#each rightPins as pin}
            <div class="pin-def-row pin-def-right">
              <select class="pin-type-select" value={pinTypes[pin] ?? "mixed"} disabled={disabled} onchange={(e) => setPinType(pin, e.currentTarget.value)}>
                {#each Object.entries(TYPE_LABELS) as [value, label]}
                  <option value={value}>{label}</option>
                {/each}
              </select>
              <span class="pin-no">{pin + 1}</span>
            </div>
          {/each}
        </div>
      </div>
      <p class="pin-help">Power pins must use G or V in every row. Use Mixed for pins legitimately driven in some rows and measured in others.</p>
    </section>

    <section class="vector-table-panel" aria-label="Vector table">
      <div class="vector-toolbar">
        <button
          type="button"
          class="btn preset-tonal text-xs py-1 history-button"
          disabled={!canUndo}
          aria-label={canUndo ? `Undo ${vectorHistory.undoStack.at(-1)?.label}` : "Nothing to undo"}
          title={canUndo ? `Undo ${vectorHistory.undoStack.at(-1)?.label} (Ctrl+Z)` : "Nothing to undo"}
          onclick={undoEdit}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" aria-hidden="true" focusable="false">
            <path stroke-linecap="round" stroke-linejoin="round" d="M9 14 4 9l5-5" />
            <path stroke-linecap="round" stroke-linejoin="round" d="M4 9h10a6 6 0 0 1 0 12h-3" />
          </svg>
        </button>
        <button
          type="button"
          class="btn preset-tonal text-xs py-1 history-button"
          disabled={!canRedo}
          aria-label={canRedo ? `Redo ${vectorHistory.redoStack.at(-1)?.label}` : "Nothing to redo"}
          title={canRedo ? `Redo ${vectorHistory.redoStack.at(-1)?.label} (Ctrl+Y or Ctrl+Shift+Z)` : "Nothing to redo"}
          onclick={redoEdit}
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" aria-hidden="true" focusable="false">
            <path stroke-linecap="round" stroke-linejoin="round" d="m15 14 5-5-5-5" />
            <path stroke-linecap="round" stroke-linejoin="round" d="M20 9H10a6 6 0 0 0 0 12h3" />
          </svg>
        </button>
        <span class="toolbar-separator"></span>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" disabled={vectorMutationLocked} onclick={addRow}>Add row</button>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" title={rowOperationSpan.count === 1 ? "Insert blank row below active row" : `Insert ${rowOperationSpan.count} blank rows below selected rows`} disabled={vectorMutationLocked} onclick={insertRow}>Ins</button>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" title={rowOperationSpan.count === 1 ? "Duplicate active row below" : `Duplicate ${rowOperationSpan.count} selected rows below`} disabled={vectorMutationLocked} onclick={duplicateRow}>Dup</button>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" title={rowOperationSpan.count >= rows.length ? "At least one vector row must remain" : rowOperationSpan.count === 1 ? "Delete active row" : `Delete ${rowOperationSpan.count} selected rows`} disabled={vectorMutationLocked || rowOperationSpan.count >= rows.length} onclick={deleteRow}>Del</button>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" title="Move active vector row up" disabled={vectorMutationLocked || activeRow === 0} onclick={() => moveRow(-1)}>Row ↑</button>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" title="Move active vector row down" disabled={vectorMutationLocked || activeRow >= rows.length - 1} onclick={() => moveRow(1)}>Row ↓</button>
        <span class="toolbar-separator"></span>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" title="Paste vector data from the clipboard" disabled={vectorMutationLocked} onclick={pasteClipboard}>Paste</button>
        <div class="toolbar-end-group">
          <button type="button" class="btn preset-tonal text-xs px-2 py-1 flex items-center justify-center gap-1 copy-tsv-button" title="Copy the entire vector table in spreadsheet-compatible format" disabled={disabled} onclick={copyRows}>
            {#if rowsCopied}
              <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2"><path stroke-linecap="round" stroke-linejoin="round" d="M5 13l4 4L19 7" /></svg>
              Copied
            {:else}
              Copy table
            {/if}
          </button>
          <span class="toolbar-separator"></span>
          <button
            type="button"
            class="btn preset-tonal text-xs py-1 history-button"
            aria-pressed={expanded}
            aria-label={expanded ? "Restore normal vector table layout" : "Expand vector table workspace"}
            title={expanded ? "Restore normal vector table layout" : "Expand vector table workspace"}
            onclick={() => expanded = !expanded}
          >
            <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" aria-hidden="true" focusable="false">
              {#if expanded}
                <path stroke-linecap="round" stroke-linejoin="round" d="M4 14h6v6" />
                <path stroke-linecap="round" stroke-linejoin="round" d="M20 10h-6V4" />
                <path stroke-linecap="round" stroke-linejoin="round" d="m14 10 7-7" />
                <path stroke-linecap="round" stroke-linejoin="round" d="m10 14-7 7" />
              {:else}
                <path stroke-linecap="round" stroke-linejoin="round" d="M15 3h6v6" />
                <path stroke-linecap="round" stroke-linejoin="round" d="M9 21H3v-6" />
                <path stroke-linecap="round" stroke-linejoin="round" d="m21 3-7 7" />
                <path stroke-linecap="round" stroke-linejoin="round" d="m3 21 7-7" />
              {/if}
            </svg>
          </button>
        </div>
      </div>

      <div class="column-operation">
        <span>Set pin</span>
        <select class="select text-xs" bind:value={columnPin} disabled={vectorMutationLocked}>
          {#each Array(pins) as _, i}
            <option value={i + 1}>{i + 1}</option>
          {/each}
        </select>
        <span>to</span>
        <select class="select text-xs" bind:value={columnSymbol} disabled={vectorMutationLocked}>
          {#each [...VALID_SYMBOLS] as sym}
            <option value={sym}>{sym}</option>
          {/each}
        </select>
        <span>in all rows</span>
        <button type="button" class="btn preset-tonal text-xs px-2 py-1" disabled={vectorMutationLocked} onclick={applyColumn}>Apply</button>
      </div>

      {#if editorMessage}
        <div class="editor-message">{editorMessage}</div>
      {/if}
      {#if mismatchCount > 0}
        <div class="editor-warning">{mismatchCount} cell{mismatchCount === 1 ? "" : "s"} conflict with the selected pin roles or use unknown symbols.</div>
      {/if}

      <div
        bind:this={gridEl}
        class="vector-grid-scroll"
        tabindex="0"
        role="grid"
        aria-label={measuredView ? "Measured logic test results, read-only" : "Editable logic test vectors"}
        onkeydown={onGridKeydown}
        onpaste={onPaste}
        oncontextmenu={(e) => e.preventDefault()}
        onscroll={() => closeVectorContextMenu()}
      >
        <table class="vector-editor-table" style="--cell-size: {cellSize}px;">
          <thead>
            <tr>
              <th class="vector-row-header">Vec</th>
              {#each Array(pins) as _, col}
                <th
                  class="vector-pin-header"
                  class:header-selected={columnHeaderIsSelected(col)}
                  title={`Pin ${col + 1}: ${TYPE_LABELS[pinTypes[col]] ?? "mixed"}; click to select column`}
                  onmousedown={(e) => onColumnHeaderMouseDown(e, col)}
                  onmouseenter={() => onColumnHeaderMouseEnter(col)}
                  oncontextmenu={(e) => openVectorContextMenu(e, 0, col, "column")}
                >{col + 1}</th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each rows as row, rowIndex}
              <tr>
                <th
                  class="vector-row-header"
                  class:row-active={rowIndex === activeRow}
                  class:header-selected={rowHeaderIsSelected(rowIndex)}
                  title={`Select vector row ${rowIndex + 1}`}
                  onmousedown={(e) => onRowHeaderMouseDown(e, rowIndex)}
                  onmouseenter={() => onRowHeaderMouseEnter(rowIndex)}
                  oncontextmenu={(e) => openVectorContextMenu(e, rowIndex, 0, "row")}
                >{rowIndex + 1}</th>
                {#each row as cell, colIndex}
                  <td>
                    <button
                      type="button"
                      tabindex="-1"
                      data-vector-row={rowIndex}
                      data-vector-col={colIndex}
                      class="vector-cell {symbolClass(rowIndex, colIndex)} {cellSelectionEdgeClasses(rowIndex, colIndex)} {fillPreviewClasses(rowIndex, colIndex)}"
                      class:cell-selected={cellIsSelected(rowIndex, colIndex)}
                      class:cell-active={rowIndex === activeRow && colIndex === activeCol}
                      class:fill-handle-cell={selectionRange !== null && rowIndex === selectionRange.bottom && colIndex === selectionRange.right && !vectorMutationLocked}
                      disabled={disabled}
                      title={testCellTitle(rowIndex, colIndex)}
                      onmousedown={(e) => onCellMouseDown(e, rowIndex, colIndex)}
                      onmouseenter={() => onCellMouseEnter(rowIndex, colIndex)}
                      oncontextmenu={(e) => openVectorContextMenu(e, rowIndex, colIndex, "cell")}
                    >
                      {displayCell(rowIndex, colIndex)}
                      {#if selectionRange && rowIndex === selectionRange.bottom && colIndex === selectionRange.right && !vectorMutationLocked}
                        <span
                          class="vector-fill-handle"
                          role="presentation"
                          title="Drag to repeat the selected pattern"
                          onmousedown={startFillDrag}
                        ></span>
                      {/if}
                    </button>
                  </td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>

      {#if vectorContextMenu}
        <div
          bind:this={vectorContextMenuEl}
          class="vector-context-menu"
          style="left: {vectorContextMenu.x}px; top: {vectorContextMenu.y}px;"
          role="menu"
          tabindex="-1"
          aria-label="Vector editing actions"
          onkeydown={onVectorContextMenuKeydown}
          oncontextmenu={(e) => e.preventDefault()}
        >
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked} onclick={() => runVectorContextAction(() => cutSelection())}>
            <span>Cut</span><span class="vector-context-shortcut">Ctrl+X</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={disabled} onclick={() => runVectorContextAction(() => copySelection())}>
            <span>Copy</span><span class="vector-context-shortcut">Ctrl+C</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked} onclick={() => runVectorContextAction(() => pasteClipboard())}>
            <span>Paste overwrite</span><span class="vector-context-shortcut">Ctrl+V</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked || vectorContextMenu.target === "column"} onclick={() => runVectorContextAction(() => pasteClipboardAsNewRows())}>
            <span>Paste as new rows below</span>
          </button>
          <div class="vector-context-separator" role="separator"></div>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked || vectorContextMenu.target === "column"} onclick={() => runVectorContextAction(() => insertRowsAt(rowOperationSpan.top, rowOperationSpan.count, "above"))}>
            <span>{rowOperationSpan.count === 1 ? "Insert row above" : `Insert ${rowOperationSpan.count} rows above`}</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked || vectorContextMenu.target === "column"} onclick={() => runVectorContextAction(() => insertRowsAt(rowOperationSpan.bottom + 1, rowOperationSpan.count, "below"))}>
            <span>{rowOperationSpan.count === 1 ? "Insert row below" : `Insert ${rowOperationSpan.count} rows below`}</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked || vectorContextMenu.target === "column"} onclick={() => runVectorContextAction(() => duplicateRow())}>
            <span>{rowOperationSpan.count === 1 ? "Duplicate active row" : `Duplicate ${rowOperationSpan.count} selected rows`}</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" title={rowOperationSpan.count >= rows.length ? "At least one vector row must remain" : undefined} disabled={vectorMutationLocked || vectorContextMenu.target === "column" || rowOperationSpan.count >= rows.length} onclick={() => runVectorContextAction(() => deleteRow())}>
            <span>{rowOperationSpan.count === 1 ? "Delete active row" : `Delete ${rowOperationSpan.count} selected rows`}</span>
          </button>
          <div class="vector-context-separator" role="separator"></div>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorMutationLocked} onclick={() => runVectorContextAction(() => fillSelectionWithX())}>
            <span>Fill selection with X</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorContextMenu.target === "column"} onclick={() => runVectorContextAction((menu) => selectRowAt(menu.row))}>
            <span>Select row</span><span class="vector-context-shortcut">Shift+Space</span>
          </button>
          <button type="button" role="menuitem" class="vector-context-item" disabled={vectorContextMenu.target === "row"} onclick={() => runVectorContextAction((menu) => selectColumnAt(menu.col))}>
            <span>Select column</span><span class="vector-context-shortcut">Ctrl+Space</span>
          </button>
        </div>
      {/if}

      <div class="test-row">
        <button
          type="button"
          class="btn preset-tonal text-xs px-3 py-1.5"
          disabled={disabled || testBusy || !$isConnected || $isRunning || rows.length === 0 || mismatchCount > 0}
          title={!$isConnected ? "Connect a programmer to test these vectors" : mismatchCount > 0 ? "Resolve pin-role conflicts before testing" : "Run these unsaved vectors against the inserted chip"}
          onclick={runVectorTest}
        >
          {testBusy ? "Testing…" : "Test vectors on inserted chip"}
        </button>
        {#if !$isConnected}
          <span class="test-hint">No programmer connected.</span>
        {:else}
          <span class="test-hint">The entry is not saved before testing.</span>
        {/if}
      </div>

      {#if testError}
        <div class="test-error">{testError}</div>
      {/if}
      {#if testResult}
        <div class="test-result-strip">
          <div class="result-status">
            <span class="result-badge {testResult.pass ? "result-pass" : "result-fail"}">{testResult.pass ? "PASS" : "FAIL"}</span>
            <span class="result-count">{testResult.vectorCount} vector{testResult.vectorCount === 1 ? "" : "s"} × {testResult.pinCount} pins</span>
            {#if testResult.errors > 0}
              <span class="result-errors">{testResult.errors} error{testResult.errors === 1 ? "" : "s"}</span>
            {/if}
            {#if measuredView}
              <span class="read-only-note">read-only</span>
            {/if}
          </div>
          <div class="result-controls">
            <span id="logic-result-view-label" class="sr-only">View</span>
            <span class="result-view-control" title="Measured view is read-only; switch to Expected to edit vector symbols">
              <Segment
                value={resultView}
                onValueChange={onResultViewChange}
                name="logic-result-view"
                labelledby="logic-result-view-label"
                padding="p-0.5"
                gap="gap-0.5"
                rounded="rounded"
                indicatorRounded="rounded"
              >
                <Segment.Item value="expected" classes="result-view-segment-item">Expected</Segment.Item>
                <Segment.Item value="measured" classes="result-view-segment-item">Measured</Segment.Item>
              </Segment>
            </span>
            <button type="button" class="btn preset-tonal text-xs px-2 py-1 flex items-center justify-center gap-1 copy-results-button" onclick={copyTestResults}>
              {#if resultsCopied}
                <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2"><path stroke-linecap="round" stroke-linejoin="round" d="M5 13l4 4L19 7" /></svg>
                Copied
              {:else}
                Copy results
              {/if}
            </button>
          </div>
        </div>
        {#if failureSummary.length > 0}
          <div class="failure-list">
            {#each failureSummary as failure}
              <div>{failure}</div>
            {/each}
            {#if testResult.errors > failureSummary.length}
              <div>…and {testResult.errors - failureSummary.length} more mismatch{testResult.errors - failureSummary.length === 1 ? "" : "es"}; inspect the red cells in the vector table.</div>
            {/if}
          </div>
        {/if}
      {/if}
    </section>
  </div>
</div>

<style>
  .logic-vector-editor {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .logic-vector-editor.vector-expanded {
    flex: 1;
    min-height: 0;
  }
  .semantics-note {
    border: 1px solid var(--caution-border);
    background: var(--caution-bg);
    color: var(--caution-text);
    border-radius: 5px;
    padding: 6px 9px;
    font-size: 11px;
    line-height: 1.4;
  }
  .semantics-note summary {
    cursor: pointer;
    font-weight: 700;
  }
  .semantics-note p { margin: 4px 0 0; }
  .logic-editor-columns {
    display: grid;
    grid-template-columns: 305px minmax(0, 1fr);
    gap: 10px;
    min-width: 0;
  }
  .vector-expanded .logic-editor-columns {
    flex: 1;
    min-height: 0;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  .vector-expanded .pin-definition-panel {
    display: none;
  }
  .vector-expanded .vector-table-panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow: hidden;
  }
  .pin-definition-panel, .vector-table-panel {
    min-width: 0;
    border: 1px solid var(--modal-border-color);
    border-radius: 6px;
    padding: 8px;
  }
  .panel-title {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    opacity: 0.65;
    margin-bottom: 7px;
  }
  .dip-diagram {
    display: grid;
    grid-template-columns: 1fr 76px 1fr;
    gap: 4px;
    max-height: 360px;
    overflow-y: auto;
    padding-right: 2px;
  }
  .dip-column {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .dip-body {
    align-self: start;
    display: flex;
    justify-content: center;
    opacity: 0.95;
  }
  .dip-svg {
    display: block;
    width: 76px;
  }
  .pin-def-row {
    display: flex;
    align-items: center;
    gap: 3px;
    height: 24px;
  }
  .pin-def-right { justify-content: flex-end; }
  .pin-no {
    width: 18px;
    font-family: "Hack", "Consolas", monospace;
    font-size: 10px;
    text-align: center;
    opacity: 0.65;
  }
  .pin-type-select {
    width: 72px;
    height: 22px;
    border: 1px solid var(--modal-border-color);
    border-radius: 4px;
    background: transparent;
    color: inherit;
    font-size: 10px;
    padding: 2px 3px;
  }
  .pin-help {
    margin-top: 7px;
    font-size: 10px;
    line-height: 1.35;
    opacity: 0.6;
  }
  .vector-toolbar, .column-operation, .test-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 5px;
    margin-bottom: 6px;
  }
  .vector-toolbar {
    gap: 4px;
  }
  .vector-toolbar .btn:not(.history-button) {
    padding-left: 6px;
    padding-right: 6px;
  }
  .toolbar-end-group {
    display: flex;
    align-items: center;
    flex-wrap: nowrap;
    gap: 4px;
  }
  .toolbar-separator {
    width: 1px;
    height: 18px;
    background: var(--modal-border-color);
    margin: 0 2px;
  }
  .history-button {
    width: 29px;
    min-width: 29px;
    padding-left: 0;
    padding-right: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .column-operation {
    font-size: 11px;
  }
  .column-operation > span:not(.toolbar-separator) {
    opacity: 0.85;
  }
  .column-operation select {
    width: 62px;
    flex: none;
    padding: 2px 4px;
  }
  .editor-message, .editor-warning, .test-error {
    border-radius: 4px;
    font-size: 11px;
    line-height: 1.35;
    margin-bottom: 6px;
    padding: 5px 7px;
  }
  .editor-message {
    background: rgba(59, 130, 246, 0.1);
    border: 1px solid rgba(59, 130, 246, 0.22);
  }
  .editor-warning, .test-error {
    background: var(--caution-bg);
    border: 1px solid var(--caution-border);
    color: var(--caution-text);
  }
  .test-error {
    background: rgba(220, 38, 38, 0.1);
    border-color: rgba(220, 38, 38, 0.25);
    color: #dc2626;
  }
  .vector-grid-scroll {
    max-height: 360px;
    overflow: auto;
    border: 1px solid var(--modal-border-color);
    border-radius: 5px;
    outline: none;
  }
  .vector-expanded .vector-grid-scroll {
    flex: 1;
    min-height: 0;
    max-height: none;
  }
  .vector-grid-scroll:focus {
    border-color: var(--color-primary-500, #3b82f6);
  }
  .vector-editor-table {
    width: max-content;
    border-collapse: separate;
    border-spacing: 0;
    font-family: "Hack", "Consolas", monospace;
    font-size: calc(var(--cell-size) * 0.42);
    user-select: none;
  }
  .vector-pin-header, .vector-row-header {
    position: sticky;
    z-index: 2;
    background: var(--bg-color);
    color: inherit;
    font-weight: 600;
    border-bottom: 1px solid var(--modal-border-color);
    padding: 3px;
    text-align: center;
  }
  .vector-pin-header {
    top: 0;
    min-width: var(--cell-size);
    cursor: pointer;
  }
  .vector-row-header {
    left: 0;
    min-width: 38px;
    z-index: 3;
    border-right: 1px solid var(--modal-border-color);
  }
  thead .vector-row-header {
    top: 0;
    z-index: 4;
  }
  tbody .vector-row-header {
    border-bottom: 1px solid rgba(128, 128, 128, 0.15);
    cursor: pointer;
  }
  .row-active {
    color: var(--color-primary-500, #3b82f6);
  }
  .header-selected {
    background: rgba(59, 130, 246, 0.18);
    color: var(--color-primary-500, #3b82f6);
  }
  .vector-editor-table td {
    padding: 0;
    line-height: 0;
  }
  .vector-cell {
    display: block;
    box-sizing: border-box;
    position: relative;
    width: calc(var(--cell-size) + 4px);
    height: var(--cell-size);
    padding: 0;
    border: 1px solid rgba(128, 128, 128, 0.14);
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: center;
    cursor: cell;
  }
  .vector-cell:hover {
    border-color: var(--color-primary-500, #3b82f6);
  }
  .vector-cell.cell-selected {
    background-image: linear-gradient(rgba(59, 130, 246, 0.22), rgba(59, 130, 246, 0.22));
  }
  .vector-cell.cell-selected::after {
    content: "";
    position: absolute;
    inset: -1px;
    box-sizing: border-box;
    border: 0 solid var(--color-primary-500, #3b82f6);
    pointer-events: none;
  }
  .vector-cell.selection-top::after { border-top-width: 2px; }
  .vector-cell.selection-right::after { border-right-width: 2px; }
  .vector-cell.selection-bottom::after { border-bottom-width: 2px; }
  .vector-cell.selection-left::after { border-left-width: 2px; }
  .vector-cell.fill-preview {
    background-image: linear-gradient(rgba(59, 130, 246, 0.12), rgba(59, 130, 246, 0.12));
  }
  .vector-cell.fill-edge::before {
    content: "";
    position: absolute;
    inset: -1px;
    box-sizing: border-box;
    border: 0 dashed var(--color-primary-500, #3b82f6);
    pointer-events: none;
    z-index: 2;
  }
  .vector-cell.fill-top::before { border-top-width: 2px; }
  .vector-cell.fill-right::before { border-right-width: 2px; }
  .vector-cell.fill-bottom::before { border-bottom-width: 2px; }
  .vector-cell.fill-left::before { border-left-width: 2px; }
  .fill-handle-cell {
    z-index: 2;
  }
  .vector-fill-handle {
    position: absolute;
    right: -3px;
    bottom: -3px;
    width: 7px;
    height: 7px;
    box-sizing: border-box;
    background: var(--color-primary-500, #3b82f6);
    border: 1px solid var(--bg-color, #fff);
    cursor: crosshair;
    z-index: 3;
  }
  .vector-context-menu {
    position: fixed;
    z-index: 100;
    width: 230px;
    box-sizing: border-box;
    padding: 4px;
    border: 1px solid var(--modal-border-color);
    border-radius: 6px;
    background: var(--bg-color);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
    outline: none;
  }
  .vector-context-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    width: 100%;
    box-sizing: border-box;
    padding: 5px 7px;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: 11px;
    line-height: 1.3;
    text-align: left;
    cursor: pointer;
  }
  .vector-context-item:hover:not(:disabled),
  .vector-context-item:focus-visible:not(:disabled) {
    background: rgba(59, 130, 246, 0.16);
  }
  .vector-context-item:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .vector-context-shortcut {
    flex: none;
    margin-left: auto;
    opacity: 0.55;
    font-size: 10px;
  }
  .vector-context-separator {
    height: 1px;
    margin: 4px 5px;
    background: var(--modal-border-color);
  }
  .cell-active {
    outline: 2px solid var(--color-primary-500, #3b82f6);
    outline-offset: -2px;
    z-index: 1;
    position: relative;
  }
  .cell-input { background: rgba(59, 130, 246, 0.12); }
  .cell-output { background: rgba(34, 197, 94, 0.13); }
  .cell-power { background: rgba(234, 179, 8, 0.13); }
  .cell-ignore { opacity: 0.58; }
  .cell-invalid {
    background: rgba(220, 38, 38, 0.18);
    box-shadow: inset 0 0 0 2px rgba(220, 38, 38, 0.72);
    color: #dc2626;
    font-weight: 700;
  }
  .cell-test-fail {
    background: rgba(220, 38, 38, 0.2);
    border-color: rgba(220, 38, 38, 0.55);
    color: #dc2626;
    font-weight: 700;
  }
  .cell-measured {
    font-weight: 700;
  }
  .test-row {
    margin-top: 7px;
    margin-bottom: 0;
  }
  .test-hint {
    font-size: 11px;
    opacity: 0.55;
  }
  .failure-list {
    margin-top: 7px;
    max-height: 98px;
    overflow-y: auto;
    overscroll-behavior: contain;
    border: 1px solid rgba(220, 38, 38, 0.25);
    background: rgba(220, 38, 38, 0.08);
    color: #dc2626;
    border-radius: 4px;
    padding: 5px 7px;
    font-family: "Hack", "Consolas", monospace;
    font-size: 10px;
    line-height: 1.45;
  }
  .test-result-strip {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 5px 7px;
    margin-top: 7px;
    border: 1px solid var(--modal-border-color);
    border-radius: 5px;
    padding: 5px 7px;
    font-size: 11px;
  }
  .result-badge {
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.04em;
  }
  .result-pass {
    background: rgba(34, 197, 94, 0.12);
    border: 1px solid rgba(34, 197, 94, 0.3);
    color: #16a34a;
  }
  .result-fail, .result-errors {
    background: rgba(220, 38, 38, 0.1);
    border: 1px solid rgba(220, 38, 38, 0.25);
    color: #dc2626;
  }
  .result-errors {
    padding: 1px 6px;
    border-radius: 999px;
    font-weight: 600;
  }
  .result-count { opacity: 0.7; white-space: nowrap; }
  .read-only-note {
    color: var(--caution-text);
    font-weight: 600;
    white-space: nowrap;
  }
  .result-status {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 5px 7px;
  }
  .result-controls {
    flex: none;
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .result-view-control {
    display: inline-flex;
    min-width: 0;
  }
  :global(.result-view-segment-item) {
    padding: 2px 7px;
    font-size: 10px;
    line-height: 1rem;
  }
  .copy-tsv-button { min-width: 82px; }
  .copy-results-button { min-width: 92px; }
  @media (max-width: 980px) {
    .logic-editor-columns { grid-template-columns: 1fr; }
    .dip-diagram { max-height: 220px; }
  }
</style>
