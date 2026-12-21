// ── Insert-file-at-offset splice planning ──────────────────────────────────
//
// Pure arithmetic for the hex viewer's "Insert file at offset…" action.
// The dialog collects raw inputs; `planSplice` normalizes and validates them
// into a concrete byte range — or refuses with a user-facing reason. Kept
// free of stores and Tauri so the range math is unit-testable in vitest.
//
// Design rules (from the ROADMAP spec):
// - Binary files only: Intel HEX / SREC / JEDEC carry embedded addresses, so
//   explicit-offset semantics would be ambiguous — refuse them by extension.
// - A placement that would extend past the buffer end is an error, never a
//   silent truncation or extension: the buffer is chip-shaped, and an
//   oversized placement is almost certainly an addressing mistake.

/** Extensions carrying embedded addresses — refused for explicit placement. */
const TEXT_FORMAT_EXTENSIONS = ["hex", "srec", "mot", "jed"];

/** True when the file's extension marks it as a text firmware format that
 *  carries its own addresses and therefore cannot be spliced at an explicit
 *  offset. */
export function isTextFirmwareFormat(path: string): boolean {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  return TEXT_FORMAT_EXTENSIONS.includes(ext);
}

/** Parse an address/count input field: `0x`-prefixed hex or plain decimal,
 *  matching the hex viewer's go-to-offset convention. Returns null for
 *  empty, malformed, negative, or non-finite input. */
export function parseOffsetInput(input: string): number | null {
  const trimmed = input.trim();
  if (trimmed.length === 0) return null;
  let value: number;
  if (trimmed.startsWith("0x") || trimmed.startsWith("0X")) {
    if (trimmed.length === 2) return null;
    value = parseInt(trimmed.slice(2), 16);
  } else {
    // Plain digits parse as decimal per the go-to-offset convention.
    if (!/^\d+$/.test(trimmed)) return null;
    value = parseInt(trimmed, 10);
  }
  if (!Number.isFinite(value) || value < 0) return null;
  return value;
}

export interface SplicePlan {
  /** Normalized start offset within the file. */
  fileStart: number;
  /** Number of bytes spliced into the buffer. */
  count: number;
  /** First buffer (chip) address written. */
  chipAddr: number;
  /** Last buffer address written, inclusive — for display. */
  endAddr: number;
}

export type SpliceResult =
  | { ok: true; plan: SplicePlan }
  | { ok: false; error: string };

/** Normalize and validate splice parameters.
 *
 * `fileStart` defaults to 0 and `length` to the remainder of the file when
 * omitted (the dialog passes undefined for blank fields). Explicit values
 * must be non-negative integers; an explicit length must be positive. */
export function planSplice(opts: {
  fileSize: number;
  bufferSize: number;
  chipAddr: number;
  fileStart?: number;
  length?: number;
}): SpliceResult {
  const { fileSize, bufferSize, chipAddr } = opts;

  if (!Number.isInteger(fileSize) || fileSize <= 0) {
    return { ok: false, error: "The file is empty." };
  }
  if (!Number.isInteger(bufferSize) || bufferSize <= 0) {
    return { ok: false, error: "No buffer is loaded." };
  }
  if (!Number.isInteger(chipAddr) || chipAddr < 0) {
    return { ok: false, error: "Buffer address must be a non-negative integer." };
  }

  const fileStart = opts.fileStart ?? 0;
  if (!Number.isInteger(fileStart) || fileStart < 0) {
    return { ok: false, error: "Start-in-file must be a non-negative integer." };
  }
  if (fileStart >= fileSize) {
    return {
      ok: false,
      error: `Start-in-file 0x${fileStart.toString(16).toUpperCase()} is at or beyond the end of the file (0x${fileSize.toString(16).toUpperCase()} bytes).`,
    };
  }

  const length = opts.length ?? fileSize - fileStart;
  if (!Number.isInteger(length) || length < 0) {
    return { ok: false, error: "Length must be a non-negative integer." };
  }
  if (length === 0) {
    return { ok: false, error: "Length is zero — nothing to insert." };
  }
  if (fileStart + length > fileSize) {
    return {
      ok: false,
      error: `Range extends past the end of the file: 0x${fileStart.toString(16).toUpperCase()}+0x${length.toString(16).toUpperCase()} exceeds the file size 0x${fileSize.toString(16).toUpperCase()}.`,
    };
  }

  if (chipAddr >= bufferSize) {
    return {
      ok: false,
      error: `Buffer address 0x${chipAddr.toString(16).toUpperCase()} is at or beyond the buffer end (0x${bufferSize.toString(16).toUpperCase()} bytes).`,
    };
  }
  if (chipAddr + length > bufferSize) {
    return {
      ok: false,
      error: `Placement exceeds the buffer: 0x${length.toString(16).toUpperCase()} bytes at 0x${chipAddr.toString(16).toUpperCase()} ends past the buffer end 0x${bufferSize.toString(16).toUpperCase()} — check the address, or trim the length explicitly if a partial tail is really intended.`,
    };
  }

  return {
    ok: true,
    plan: { fileStart, count: length, chipAddr, endAddr: chipAddr + length - 1 },
  };
}
