import { describe, it, expect } from "vitest";
import { decodeBackupCalibration, describeBackupCalibration } from "./calibration";

describe("decodeBackupCalibration", () => {
  it("decodes the validated PIC12F508 backup word 66 0c as MOVLW 0x66", () => {
    const info = decodeBackupCalibration([0x66, 0x0c]);
    expect(info.kind).toBe("movlw");
    expect(info.word).toBe(0xc66);
    expect(info.constant).toBe(0x66);
  });

  it("decodes boundary constants 0x00 and 0xff", () => {
    expect(decodeBackupCalibration([0x00, 0x0c]).constant).toBe(0x00);
    expect(decodeBackupCalibration([0xff, 0x0c]).constant).toBe(0xff);
  });

  it("treats the all-ones word as erased", () => {
    expect(decodeBackupCalibration([0xff, 0x0f]).kind).toBe("erased");
    expect(decodeBackupCalibration([0xff, 0xff]).kind).toBe("erased");
  });

  it("flags non-MOVLW forms as unrecognized", () => {
    // 0x26 0x0c-shaped words ARE movlw (0xc26); a RETLW-ish 0x34xx is not.
    expect(decodeBackupCalibration([0x26, 0x0c]).kind).toBe("movlw");
    expect(decodeBackupCalibration([0x00, 0x00]).kind).toBe("unrecognized");
    expect(decodeBackupCalibration([0x42, 0x08]).kind).toBe("unrecognized");
  });

  it("masks the word to 12 bits — high bits beyond the 12-bit word do not affect the decode", () => {
    // hi byte 0x1c: raw word 0x1c66 masks to 0xc66 — a valid MOVLW 0x66.
    const info = decodeBackupCalibration([0x66, 0x1c]);
    expect(info.word).toBe(0xc66);
    expect(info.kind).toBe("movlw");
    expect(info.constant).toBe(0x66);
  });
});

describe("describeBackupCalibration", () => {
  it("describes the movlw form with the constant", () => {
    const s = describeBackupCalibration(decodeBackupCalibration([0x66, 0x0c]));
    expect(s).toContain("MOVLW instruction");
    expect(s).toContain("constant 0x66");
  });

  it("describes the erased state honestly", () => {
    expect(describeBackupCalibration(decodeBackupCalibration([0xff, 0x0f]))).toContain("erased");
  });

  it("describes unrecognized words without inventing meaning", () => {
    const s = describeBackupCalibration(decodeBackupCalibration([0x00, 0x00]));
    expect(s).toContain("unrecognized");
  });
});
