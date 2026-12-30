import { describe, it, expect } from "vitest";
import {
  assessOperationCost,
  estimateTransferSeconds,
  formatDurationEstimate,
  formatSizeIEC,
  hasRuntimeDetectedCapacity,
  emmcCostMessage,
  EMMC_PROTOCOL_ID,
  READ_CONFIRM_BYTES,
  TIME_CONFIRM_SECS,
  ESTIMATED_BYTES_PER_SEC,
} from "./opCost";

describe("formatSizeIEC", () => {
  it("formats KB below a megabyte", () => {
    expect(formatSizeIEC(512 * 1024)).toBe("512 KB");
  });
  it("formats whole MB", () => {
    expect(formatSizeIEC(256 * 1024 * 1024)).toBe("256 MB");
  });
  it("formats GB with one decimal", () => {
    expect(formatSizeIEC(1536 * 1024 * 1024)).toBe("1.5 GB");
  });
});

describe("formatDurationEstimate", () => {
  it("formats short durations in seconds", () => {
    expect(formatDurationEstimate(45)).toBe("about 45 seconds");
  });
  it("formats minutes rounded up", () => {
    expect(formatDurationEstimate(300)).toBe("about 5 minutes");
    expect(formatDurationEstimate(301)).toBe("about 6 minutes");
  });
  it("formats long durations in hours", () => {
    expect(formatDurationEstimate(7200)).toBe("about 2.0 hours");
  });
});

describe("estimateTransferSeconds", () => {
  it("rounds up", () => {
    expect(estimateTransferSeconds(ESTIMATED_BYTES_PER_SEC + 1)).toBe(2);
    expect(estimateTransferSeconds(ESTIMATED_BYTES_PER_SEC)).toBe(1);
  });
});

describe("assessOperationCost", () => {
  const MB = 1024 * 1024;

  it("does not confirm small operations", () => {
    const r = assessOperationCost("read", 8 * MB, 1, true);
    expect(r.needsConfirm).toBe(false);
    expect(r.message).toBeNull();
  });

  it("confirms reads at the memory threshold and mentions memory", () => {
    const r = assessOperationCost("read", READ_CONFIRM_BYTES, 1, true);
    expect(r.needsConfirm).toBe(true);
    expect(r.message).toContain("memory");
    expect(r.message).toContain("hex viewer");
  });

  it("does not raise the memory concern for writes of the same size", () => {
    // Writes don't load the image into the hex viewer — only the time
    // concern applies, so at exactly READ_CONFIRM_BYTES with sub-threshold
    // time the write passes.
    const size = READ_CONFIRM_BYTES;
    const secs = estimateTransferSeconds(size * 2);
    if (secs < TIME_CONFIRM_SECS) {
      const r = assessOperationCost("write", size, 2, false);
      expect(r.needsConfirm).toBe(false);
    }
  });

  it("confirms any operation type when projected time is large", () => {
    // ~2 hours at 0.7 MB/s, even as a write — memory concern absent but
    // the time concern must fire.
    const big = 5 * 1024 * MB;
    const r = assessOperationCost("write", big, 2, false);
    expect(r.needsConfirm).toBe(true);
    expect(r.message).toContain("take");
    expect(r.message).not.toContain("hex viewer");
  });

  it("multiplies transfer time by stability passes", () => {
    // 5 passes of a ~43 MB device ≈ 300 s at 0.7 MB/s — just at the time
    // threshold — while a single pass of the same device is fine.
    const size = 43 * MB;
    expect(assessOperationCost("read", size, 1, false).needsConfirm).toBe(false);
    const multi = assessOperationCost("read", size, 5, false);
    expect(multi.needsConfirm).toBe(true);
    expect(multi.message).toContain("minutes");
  });

  it("never confirms empty devices", () => {
    expect(assessOperationCost("read", 0, 5, true).needsConfirm).toBe(false);
  });

  it("points at the CLI partial-range workflow in the message", () => {
    const r = assessOperationCost("read", READ_CONFIRM_BYTES, 1, true);
    expect(r.message).toContain("--offset/--length");
  });
});

describe("runtime-detected capacity (eMMC)", () => {
  it("recognizes the eMMC placeholder-size case", () => {
    // Database placeholder is 512 bytes (0x200) for protocol 0x31.
    expect(hasRuntimeDetectedCapacity(EMMC_PROTOCOL_ID, 0x200)).toBe(true);
  });

  it("does not flag ordinary database-sized devices", () => {
    // SPI NOR with a real database size, same small size but different
    // protocol — the small size is genuine there, not a placeholder.
    expect(hasRuntimeDetectedCapacity(0x03, 512)).toBe(false);
    expect(hasRuntimeDetectedCapacity(0x03, 8 * 1024 * 1024)).toBe(false);
  });

  it("does not flag eMMC-sized entries once real capacity is known", () => {
    // If a future flow learns the capacity (multi-MB), the placeholder
    // detection must stand down — the numeric estimate takes over.
    expect(hasRuntimeDetectedCapacity(EMMC_PROTOCOL_ID, 8 * 1024 * 1024 * 1024)).toBe(false);
  });

  it("explains the estimate is impossible pre-launch and points at partial ranges", () => {
    const msg = emmcCostMessage("read");
    expect(msg).toContain("only detected once the operation starts");
    expect(msg).toContain("--offset/--length");
  });
});
