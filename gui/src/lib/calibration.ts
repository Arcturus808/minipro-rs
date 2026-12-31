/**
 * Factory calibration (backup OSCCAL) decode helpers — pure functions.
 *
 * Baseline osccal_save PICs keep a backup copy of the factory oscillator
 * calibration in configuration memory immediately below the config word.
 * Unlike the main OSCCAL word in user flash, the backup survives bulk
 * erase. The backup is a single instruction word: on baseline 12-bit
 * PICs a MOVLW whose literal is the calibration constant.
 *
 * Recovery is informational only — the main OSCCAL word cannot be
 * written back through the memory-transfer path (see docs/KNOWN-BUGS.md).
 */

export interface CalibrationInfo {
  /** Raw backup word bytes as returned by the firmware (little-endian). */
  raw: number[];
  /** The instruction word reassembled from the bytes, masked to 12 bits. */
  word: number;
  /** Decode outcome for the baseline MOVLW form. */
  kind: "movlw" | "erased" | "unrecognized";
  /** The calibration constant (low byte of the MOVLW), when kind = movlw. */
  constant?: number;
}

/**
 * Decode backup-calibration bytes. Baseline PIC backup OSCCAL is a
 * MOVLW instruction (12-bit opcode 0xC00 | constant). An all-ones word
 * is erased silicon — the backup was destroyed (user-ID erase) or never
 * present. Anything else does not match the documented form.
 */
export function decodeBackupCalibration(bytes: number[]): CalibrationInfo {
  const lo = bytes[0] ?? 0xff;
  const hi = bytes[1] ?? 0xff;
  const word = ((hi << 8) | lo) & 0xfff;
  const info: CalibrationInfo = { raw: bytes, word, kind: "unrecognized" };
  if (word === 0xfff) {
    info.kind = "erased";
  } else if ((word & 0xf00) === 0xc00) {
    info.kind = "movlw";
    info.constant = word & 0xff;
  }
  return info;
}

function hex(n: number, width: number): string {
  return n.toString(16).padStart(width, "0").toUpperCase();
}

/** One-line human description of the decoded backup calibration. */
export function describeBackupCalibration(info: CalibrationInfo): string {
  switch (info.kind) {
    case "movlw":
      return `MOVLW 0x${hex(info.constant!, 2)} — factory constant 0x${hex(info.constant!, 2)}`;
    case "erased":
      return "erased — the backup copy is gone (user-ID memory was erased)";
    default:
      return `unrecognized form (word 0x${hex(info.word, 3)}) — expected a baseline MOVLW`;
  }
}
