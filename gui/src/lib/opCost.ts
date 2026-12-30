/** Large-operation cost estimation — pure decision logic, no Tauri or
 *  store dependencies so it stays trivially unit-testable. Mirrors the
 *  core's `estimate_transfer_seconds` family: the conservative universal
 *  throughput constant (0.7 MB/s measured on a T48 reading SPI flash —
 *  protocol transaction overhead dominates, so this is
 *  order-of-magnitude, not per-device) is shared with the CLI warnings. */
export const ESTIMATED_BYTES_PER_SEC = 700_000;

/** Reads at or above this size confirm first — the hex-viewer memory cost
 *  becomes machine-threatening territory above it (the pipeline multiplies
 *  capacity roughly 3-5x system-wide: the image buffer, base64 IPC
 *  copies, webview allocations). Matches the scale direction 3
 *  (file-backed viewing) is scoped around. */
export const READ_CONFIRM_BYTES = 128 * 1024 * 1024;

/** Any operation projected beyond this duration confirms first. */
export const TIME_CONFIRM_SECS = 300;

export function formatSizeIEC(bytes: number): string {
  if (bytes >= 1 << 30) return `${(bytes / 2 ** 30).toFixed(1)} GB`;
  if (bytes >= 1 << 20) return `${Math.round(bytes / 2 ** 20)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

export function formatDurationEstimate(seconds: number): string {
  if (seconds >= 5400) return `about ${(seconds / 3600).toFixed(1)} hours`;
  if (seconds >= 90) return `about ${Math.ceil(seconds / 60)} minutes`;
  return `about ${Math.round(seconds)} seconds`;
}

export function estimateTransferSeconds(bytes: number): number {
  return Math.ceil(bytes / ESTIMATED_BYTES_PER_SEC);
}

/** eMMC protocol id — these devices carry a placeholder size in the
 *  database (512 bytes); the true capacity is detected from the chip's
 *  EXT_CSD when the operation's transaction begins, which is too late for
 *  a pre-launch estimate. Real eMMC parts are hundreds of MB to tens of
 *  GB, so every one of them is deep inside confirm territory. */
export const EMMC_PROTOCOL_ID = 0x31;

/** True when the device's database size is a placeholder and the real
 *  capacity is only known at runtime — currently the eMMC case. */
export function hasRuntimeDetectedCapacity(protocolId: number, codeMemorySize: number): boolean {
  return protocolId === EMMC_PROTOCOL_ID && codeMemorySize < 1024 * 1024;
}

/** Message for runtime-detected-capacity devices, where no numeric
 *  estimate is possible before launch. */
export function emmcCostMessage(operation: string): string {
  return (
    `This ${operation} targets an eMMC device whose capacity is only detected once the operation starts — ` +
    `real parts run from hundreds of megabytes to tens of gigabytes, so the transfer may take minutes to hours ` +
    `and a read will load the whole image into the hex viewer. For devices this size, the CLI with ` +
    `--offset/--length partial ranges is the practical tool until file-backed viewing lands. Proceed anyway?`
  );
}

export interface CostAssessment {
  /** True when the operation should confirm before starting. */
  needsConfirm: boolean;
  /** Human-readable explanation when needsConfirm, else null. */
  message: string | null;
}

/**
 * Assess an operation's projected cost. `sizeBytes` is the per-pass
 * transfer size (device size for full operations), `passes` the read
 * multiplicity (stability reads re-read the device), `memoryCritical`
 * whether the result lands in the hex viewer (reads) versus passes
 * through transiently (writes/verify).
 */
export function assessOperationCost(
  operation: string,
  sizeBytes: number,
  passes: number,
  memoryCritical: boolean,
): CostAssessment {
  if (sizeBytes <= 0) return { needsConfirm: false, message: null };
  const totalBytes = sizeBytes * Math.max(1, passes);
  const estSeconds = estimateTransferSeconds(totalBytes);
  const memoryHit = memoryCritical && sizeBytes >= READ_CONFIRM_BYTES;
  const timeHit = estSeconds >= TIME_CONFIRM_SECS;
  if (!memoryHit && !timeHit) return { needsConfirm: false, message: null };
  const parts: string[] = [];
  if (memoryHit) {
    parts.push(
      `loading ${formatSizeIEC(sizeBytes)} into the hex viewer will use roughly ${formatSizeIEC(sizeBytes * 3)}–${formatSizeIEC(sizeBytes * 5)} of memory system-wide`,
    );
  }
  if (timeHit) {
    parts.push(
      `the transfer will take ${formatDurationEstimate(estSeconds)} at typical throughput`,
    );
  }
  const message =
    `This ${operation} is large: ${parts.join(", and ")}. ` +
    `For devices this size, the CLI with --offset/--length partial ranges is the practical tool until file-backed viewing lands. Proceed anyway?`;
  return { needsConfirm: true, message };
}
