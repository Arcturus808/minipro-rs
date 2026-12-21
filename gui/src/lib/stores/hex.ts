import { writable, derived, get } from "svelte/store";
import { invoke } from "@tauri-apps/api/core";
import { logs } from "./logs";

interface HexMeta {
  size: number;
  path: string | null;
  data: Uint8Array | null;
  crc32: number | null;
}

export const hexMeta = writable<HexMeta | null>(null);
export const hexLoading = writable(false);

// ── Buffer dirty flag (applied-but-unsaved changes) ─────────────────────────
// True when the buffer has been modified by Apply but not yet saved to disk.
// Cleared by loadFile, setHexData (new data), and saveBufferToFile.
export const bufferDirty = writable(false);

// ── Pending-edits overwrite confirmation ────────────────────────────────────
// When a read/load operation is about to replace the buffer while pending
// edits exist, this store drives a confirm modal in HexViewer. The operation
// awaits the user's response via the returned Promise.
let _pendingEditsResolver: ((confirmed: boolean) => void) | null = null;
export const pendingEditsPrompt = writable<{ editCount: number; operation: string; message: string } | null>(null);

/** If there are pending edits or an unsaved buffer, show a confirm modal
 *  and await the user's response. Returns true if the user confirmed (or
 *  if there's nothing to lose). Returns false if the user cancelled. */
export function confirmOverwriteEdits(operation: string): Promise<boolean> {
  const edits = get(hexEdits);
  const dirty = get(bufferDirty);
  if (edits.size === 0 && !dirty) return Promise.resolve(true);
  return new Promise<boolean>((resolve) => {
    _pendingEditsResolver = resolve;
    const editCount = edits.size;
    let message: string;
    if (editCount > 0 && dirty) {
      message = `You have ${editCount} pending edit${editCount === 1 ? '' : 's'} and unsaved buffer changes that will be lost if you ${operation}.`;
    } else if (editCount > 0) {
      message = `You have ${editCount} pending edit${editCount === 1 ? '' : 's'} that will be lost if you ${operation}.`;
    } else {
      message = `You have unsaved buffer changes that will be lost if you ${operation}.`;
    }
    pendingEditsPrompt.set({ editCount, operation, message });
  });
}

/** Called by the HexViewer modal when the user confirms or cancels. */
export function resolvePendingEditsPrompt(confirmed: boolean) {
  if (_pendingEditsResolver) {
    _pendingEditsResolver(confirmed);
    _pendingEditsResolver = null;
  }
  pendingEditsPrompt.set(null);
}

export const hexSize = derived(hexMeta, ($m) => $m?.size ?? 0);
export const hexFilePath = derived(hexMeta, ($m) => $m?.path ?? null);

/** Get the raw hex data (not reactive — call this imperatively when needed). */
export function getHexData(): Uint8Array | null {
  return get(hexMeta)?.data ?? null;
}

/** Check if any hex data is loaded. */
export function hasHexData(): boolean {
  return get(hexMeta)?.data !== null;
}

/** Compute CRC-32 (IEEE 802.3) for a byte array. */
function computeCrc32(data: Uint8Array): number {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) ? (0xEDB88320 ^ (c >>> 1)) : (c >>> 1);
    }
    table[i] = c >>> 0;
  }
  let crc = 0xFFFFFFFF;
  for (let i = 0; i < data.length; i++) {
    crc = (crc >>> 8) ^ table[(crc ^ data[i]) & 0xFF];
  }
  return (crc ^ 0xFFFFFFFF) >>> 0;
}

/** Directly set hex data (for testing or chip reads). */
export function setHexData(data: Uint8Array | null, path: string | null = null) {
  hexMeta.set(data ? { size: data.length, path, data, crc32: computeCrc32(data) } : null);
  bufferDirty.set(false);
}

export function base64ToUint8Array(base64: string): Uint8Array {
  const binary = atob(base64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export async function loadFile(path: string, deviceSize?: number) {
  try {
    const args: Record<string, any> = { path };
    if (path.toLowerCase().endsWith(".hex") && deviceSize && deviceSize > 0) {
      args.target_size = deviceSize;
      args.blank_value = 0xFF;
    }
    const base64 = await invoke<string>("read_file_bytes", args);
    const bytes = base64ToUint8Array(base64);
    setHexData(bytes, path);
    clearHexEdits();
  } catch (e) {
    logs.error(`Failed to load file: ${e}`);
    setHexData(null);
  }
}

export function clearHexBuffer() {
  setHexData(null);
}

// ── Hex editing ─────────────────────────────────────────────────────────────

/** Sparse map of edited bytes: offset → new value.  Does not modify the
 *  underlying buffer until the user explicitly applies changes. */
export const hexEdits = writable<Map<number, number>>(new Map());

// ── Undo / Redo ─────────────────────────────────────────────────────────────

interface EditEntry {
  offset: number;
  prevValue: number | null; // null = no prior edit
  newValue: number | null;  // null = edit cleared
}

// The undo/redo stacks hold *transactions* — a single byte edit is a
// one-element transaction, a file splice is one transaction covering every
// byte it touched, so one Ctrl+Z reverts the whole splice rather than
// corrupting it byte-by-byte.
let undoStack: EditEntry[][] = [];
let redoStack: EditEntry[][] = [];

/** Record a single-byte edit.  Pass `null` to clear an edit. */
export function setHexEdit(offset: number, value: number | null) {
  hexEdits.update((map) => {
    const next = new Map(map);
    const prevValue = next.has(offset) ? next.get(offset)! : null;
    if (value === null || (value & 0xFF) === value) {
      if (value === null) {
        next.delete(offset);
      } else {
        next.set(offset, value & 0xFF);
      }
      // Push to undo stack (only if the value actually changed)
      if (prevValue !== value) {
        undoStack.push([{ offset, prevValue, newValue: value }]);
        redoStack = []; // clear redo on new edit
      }
    }
    return next;
  });
}

/** Record a multi-byte edit as a single undo transaction — used by the
 *  insert-file splice. Entries overwrite any existing pending edits in
 *  their range (latest intent wins, exactly as re-editing a byte by hand
 *  does); the transaction captures each byte's prior edit state so undo
 *  restores the pre-splice map faithfully. Bytes whose effective value
 *  already equals the spliced value are skipped — they carry no
 *  information and would only inflate the edit map. `effectiveValue`
 *  resolves a byte's pre-splice effective value (buffer byte plus any
 *  existing edit); passing getHexByte is the natural choice.
 *  Returns the number of bytes actually changed. */
export function setHexEditsBatch(
  entries: Iterable<[number, number]>,
  effectiveValue: (offset: number) => number | null,
): number {
  // Materialize first — the iterator may be lazy and we must capture all
  // prior state before mutating anything.
  const list = Array.from(entries, ([offset, value]) => [offset, value & 0xFF] as [number, number]);
  if (list.length === 0) return 0;
  let changed = 0;
  hexEdits.update((map) => {
    const next = new Map(map);
    const transaction: EditEntry[] = [];
    for (const [offset, value] of list) {
      if (effectiveValue(offset) === value) continue;
      const prevValue = next.has(offset) ? next.get(offset)! : null;
      if (prevValue === value) continue;
      next.set(offset, value);
      transaction.push({ offset, prevValue, newValue: value });
      changed++;
    }
    if (transaction.length > 0) {
      undoStack.push(transaction);
      redoStack = []; // clear redo on new edit
    }
    return next;
  });
  return changed;
}

/** Undo the last edit transaction. */
export function undoHexEdit(): boolean {
  const transaction = undoStack.pop();
  if (!transaction) return false;
  hexEdits.update((map) => {
    const next = new Map(map);
    for (const entry of transaction) {
      if (entry.prevValue === null) {
        next.delete(entry.offset);
      } else {
        next.set(entry.offset, entry.prevValue);
      }
    }
    return next;
  });
  redoStack.push(transaction);
  return true;
}

/** Redo the last undone edit transaction. */
export function redoHexEdit(): boolean {
  const transaction = redoStack.pop();
  if (!transaction) return false;
  hexEdits.update((map) => {
    const next = new Map(map);
    for (const entry of transaction) {
      if (entry.newValue === null) {
        next.delete(entry.offset);
      } else {
        next.set(entry.offset, entry.newValue);
      }
    }
    return next;
  });
  undoStack.push(transaction);
  return true;
}

/** Clear all pending edits and reset undo/redo history. */
export function clearHexEdits() {
  hexEdits.set(new Map());
  undoStack = [];
  redoStack = [];
}

/** Apply pending edits to the underlying hex buffer and clear the edit map.
 *  Returns the modified Uint8Array (or null if no data is loaded). */
export function applyHexEdits(): Uint8Array | null {
  const meta = get(hexMeta);
  const edits = get(hexEdits);
  if (!meta || !meta.data || edits.size === 0) return null;

  const newData = new Uint8Array(meta.data);
  for (const [offset, value] of edits) {
    if (offset >= 0 && offset < newData.length) {
      newData[offset] = value;
    }
  }
  setHexData(newData, meta.path);
  clearHexEdits();
  bufferDirty.set(true);
  return newData;
}

/** Get the effective value at an offset (edited or original). */
export function getHexByte(offset: number): number | null {
  const meta = get(hexMeta);
  if (!meta || !meta.data) return null;
  const edits = get(hexEdits);
  if (edits.has(offset)) return edits.get(offset)!;
  return meta.data[offset] ?? null;
}

// ── Trim / Pad ───────────────────────────────────────────────────────────────

/** Trim trailing erase-value bytes from the buffer.
 *  Removes consecutive trailing bytes equal to `eraseValue` (default 0xFF).
 *  Keeps at least 1 byte. Returns the new size, or null if nothing to trim. */
export function trimTrailing(eraseValue: number = 0xFF): number | null {
  const meta = get(hexMeta);
  if (!meta || !meta.data || meta.data.length === 0) return null;

  const data = meta.data;
  let end = data.length;
  while (end > 1 && data[end - 1] === eraseValue) {
    end--;
  }

  if (end === data.length) return null; // nothing to trim

  const trimmed = data.slice(0, end);
  setHexData(trimmed, meta.path);
  bufferDirty.set(true); // trim modifies the buffer without saving
  return end;
}

/** Pad the buffer to `targetSize` with `eraseValue` (default 0xFF).
 *  If the buffer is already larger, does nothing and returns null.
 *  Returns the new size, or null if no change was needed. */
export function padToSize(targetSize: number, eraseValue: number = 0xFF): number | null {
  const meta = get(hexMeta);
  if (!meta || !meta.data) return null;

  if (targetSize <= meta.data.length) return null;

  const padded = new Uint8Array(targetSize);
  padded.set(meta.data, 0);
  padded.fill(eraseValue, meta.data.length);

  setHexData(padded, meta.path);
  bufferDirty.set(true); // pad modifies the buffer without saving
  return targetSize;
}
