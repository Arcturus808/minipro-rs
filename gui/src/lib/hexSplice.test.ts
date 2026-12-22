import { describe, expect, it } from "vitest";
import { isTextFirmwareFormat, parseOffsetInput, planSplice } from "./hexSplice";

describe("isTextFirmwareFormat", () => {
  it("refuses address-carrying text formats", () => {
    expect(isTextFirmwareFormat("firmware.hex")).toBe(true);
    expect(isTextFirmwareFormat("firmware.HEX")).toBe(true);
    expect(isTextFirmwareFormat("image.srec")).toBe(true);
    expect(isTextFirmwareFormat("image.mot")).toBe(true);
    expect(isTextFirmwareFormat("fusemap.jed")).toBe(true);
  });

  it("accepts binary and extensionless files", () => {
    expect(isTextFirmwareFormat("patch.bin")).toBe(false);
    expect(isTextFirmwareFormat("patch.rom")).toBe(false);
    expect(isTextFirmwareFormat("patch")).toBe(false);
    expect(isTextFirmwareFormat("C:/some.dir/image.bin")).toBe(false);
  });
});

describe("parseOffsetInput", () => {
  it("parses bare digits as hex — the hex viewer's native language", () => {
    // The whole point of hex-default: 2000 means 0x2000, not decimal.
    expect(parseOffsetInput("2000")).toBe(0x2000);
    expect(parseOffsetInput("8192")).toBe(0x8192);
    expect(parseOffsetInput("0")).toBe(0);
    expect(parseOffsetInput("ff")).toBe(255);
  });

  it("parses hex letters with or without 0x prefix", () => {
    expect(parseOffsetInput("deadbeef")).toBe(0xDEADBEEF);
    expect(parseOffsetInput("0x2000")).toBe(0x2000);
    expect(parseOffsetInput("0XFF")).toBe(255);
    expect(parseOffsetInput("0x1a")).toBe(26);
    expect(parseOffsetInput("C0FFEE")).toBe(0xC0FFEE);
  });

  it("rejects empty and malformed input", () => {
    expect(parseOffsetInput("")).toBeNull();
    expect(parseOffsetInput("   ")).toBeNull();
    expect(parseOffsetInput("0x")).toBeNull();
    expect(parseOffsetInput("xyz")).toBeNull();
    expect(parseOffsetInput("-5")).toBeNull();
    expect(parseOffsetInput("0xZZ")).toBeNull();
    expect(parseOffsetInput("12g")).toBeNull();
    expect(parseOffsetInput("1.5")).toBeNull();
  });
});

describe("planSplice", () => {
  const base = { fileSize: 512, bufferSize: 1024, chipAddr: 0x100 };

  it("defaults to the whole file when start and length are omitted", () => {
    const r = planSplice({ ...base, fileSize: 0x80 });
    expect(r).toEqual({
      ok: true,
      plan: { fileStart: 0, count: 0x80, chipAddr: 0x100, endAddr: 0x17F },
    });
  });

  it("defaults length to the file remainder from an explicit start", () => {
    const r = planSplice({ ...base, fileStart: 0x40, length: undefined });
    expect(r).toMatchObject({ ok: true });
    if (r.ok) {
      expect(r.plan.fileStart).toBe(0x40);
      expect(r.plan.count).toBe(512 - 0x40);
    }
  });

  it("honors an explicit length within the file", () => {
    const r = planSplice({ ...base, fileStart: 0x10, length: 0x20 });
    expect(r).toMatchObject({ ok: true });
    if (r.ok) {
      expect(r.plan.count).toBe(0x20);
      expect(r.plan.endAddr).toBe(0x100 + 0x20 - 1);
    }
  });

  it("refuses a placement exceeding the buffer end", () => {
    // 0x200 bytes at 0x300 in a 0x400 buffer ends exactly at the end — fine.
    expect(planSplice({ fileSize: 0x200, bufferSize: 0x400, chipAddr: 0x200 }).ok).toBe(true);
    // One byte beyond is an error, not a silent truncation.
    const r = planSplice({ fileSize: 0x200, bufferSize: 0x400, chipAddr: 0x201 });
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toMatch(/exceeds the buffer/);
  });

  it("refuses an address at or beyond the buffer end", () => {
    const r = planSplice({ ...base, chipAddr: 1024, length: 1 });
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toMatch(/buffer end/);
  });

  it("refuses a file range extending past the file end", () => {
    const r = planSplice({ ...base, fileStart: 0x100, length: 0x200 });
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toMatch(/past the end of the file/);
  });

  it("refuses a start-in-file at or beyond the file end", () => {
    const r = planSplice({ ...base, fileStart: 512 });
    expect(r.ok).toBe(false);
    if (!r.ok) expect(r.error).toMatch(/end of the file/);
  });

  it("refuses zero and negative lengths and zero-length files", () => {
    expect(planSplice({ ...base, length: 0 }).ok).toBe(false);
    expect(planSplice({ ...base, length: -4 }).ok).toBe(false);
    expect(planSplice({ ...base, fileSize: 0 }).ok).toBe(false);
  });

  it("refuses non-integer inputs", () => {
    expect(planSplice({ ...base, chipAddr: 12.5 }).ok).toBe(false);
    expect(planSplice({ ...base, fileStart: 1.5 }).ok).toBe(false);
    expect(planSplice({ ...base, length: 2.5 }).ok).toBe(false);
  });

  it("accepts a single-byte splice at the last buffer byte", () => {
    const r = planSplice({ fileSize: 100, bufferSize: 1024, chipAddr: 1023, fileStart: 0, length: 1 });
    expect(r).toMatchObject({ ok: true });
    if (r.ok) expect(r.plan.endAddr).toBe(1023);
  });
});
