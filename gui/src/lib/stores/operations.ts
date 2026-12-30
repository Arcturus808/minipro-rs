import { writable, derived, get } from "svelte/store";
import { assessOperationCost, hasRuntimeDetectedCapacity, emmcCostMessage } from "../opCost";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { logs } from "./logs";
import { selectedDevice, refreshProgrammer } from "./device";
import { setHexData, base64ToUint8Array, loadFile, getHexData, confirmOverwriteEdits, clearHexEdits, bufferDirty } from "./hex";

export interface ProgressEvent {
  done: number;
  total: number;
  operation: string;
}

export interface OperationOptions {
  skip_erase: boolean;
  skip_verify: boolean;
  skip_blank: boolean;
  check_device_id: boolean;
  vpp: string | null;
  vcc: string | null;
  vdd: string | null;
  icsp_mode: "zif" | "icsp" | "icsp_no_vcc";
  page: string;
  format: string;
  size_mismatch: string;
  unprotect_before: boolean;
  protect_after_op: boolean;
  pin_check: boolean;
  stability_check: boolean;
}

export const isRunning = writable(false);
export const currentOperation = writable<string | null>(null);
export const activeOperation = writable<"read" | "write" | "verify" | "erase" | "blank_check" | "chip_id" | "logic_test" | "config" | null>(null);
export const progress = writable<ProgressEvent | null>(null);
export const progressPercent = derived(progress, ($p) => {
  if (!$p || $p.total === 0) return 0;
  return Math.round(($p.done / $p.total) * 100);
});

// Listen for progress events from Rust
let unlistenProgress: (() => void) | null = null;

export async function initProgressListener() {
  if (unlistenProgress) return;
  unlistenProgress = await listen<ProgressEvent>("progress", (event) => {
    progress.set(event.payload);
  });
}

export function stopProgressListener() {
  if (unlistenProgress) {
    unlistenProgress();
    unlistenProgress = null;
  }
}

// Listen for log events from Rust backend
interface LogEvent {
  level: "info" | "warn" | "error";
  message: string;
}

let unlistenLog: (() => void) | null = null;

export async function initLogListener() {
  if (unlistenLog) return;
  unlistenLog = await listen<LogEvent>("app-log", (event) => {
    const { level, message } = event.payload;
    switch (level) {
      case "error":
        logs.error(message);
        break;
      case "warn":
        logs.warn(message);
        break;
      default:
        logs.info(message);
        break;
    }
  });
}

export function stopLogListener() {
  if (unlistenLog) {
    unlistenLog();
    unlistenLog = null;
  }
}

function defaultOptions(): OperationOptions {
  return {
    skip_erase: false,
    skip_verify: false,
    skip_blank: false,
    check_device_id: true,
    vpp: null,
    vcc: null,
    vdd: null,
    icsp_mode: "zif",
    page: "code",
    format: "auto",
    size_mismatch: "error",
    unprotect_before: false,
    protect_after_op: false,
    pin_check: true,
    stability_check: false,
  };
}

function deferLog(level: "info" | "warn" | "error", message: string) {
  requestAnimationFrame(() => logs[level](message));
}

function formatDuration(ms: number): string {
  const seconds = ms / 1000;
  if (seconds < 60) {
    return `${seconds.toFixed(1)}s`;
  }
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}m ${s.toFixed(1)}s`;
}

async function runOp<T>(
  name: string,
  fn: () => Promise<T>,
): Promise<T | null> {
  if (!selectedDevice) {
    deferLog("error", "No device selected");
    return null;
  }
  isRunning.set(true);
  currentOperation.set(name);
  progress.set(null);
  deferLog("info", `${name} started...`);

  const start = Date.now();
  try {
    const result = await fn();
    const elapsed = Date.now() - start;
    deferLog("info", `${name} completed in ${formatDuration(elapsed)}`);
    if (result && typeof result === "object" && "bytes" in result) {
      const stats = result as unknown as { bytes: number; crc32: number };
      deferLog("info", `  ${stats.bytes} bytes, CRC-32: ${stats.crc32.toString(16).padStart(8, "0")}`);
    }
    // Void invokes resolve undefined — normalize to a truthy sentinel so
    // callers can gate post-op messages on the return. Errors return null.
    return (result ?? true) as T;
  } catch (e) {
    const elapsed = Date.now() - start;
    const errMsg = String(e);
    // Pre-op gates (pin contact, chip ID) log their own detail and return
    // a terse "aborted (gate)" marker — the op never ran, so report an
    // abort rather than re-logging the reason as a failure.
    const isAbort = errMsg.startsWith("aborted (");
    if (isAbort) {
      deferLog("warn", `${name} ${errMsg}`);
    } else {
      deferLog("error", `${name} failed after ${formatDuration(elapsed)}: ${errMsg}`);
    }
    // If the error looks USB-related, advise the user to replug
    const usbKeywords = ["STALL", "NoDevice", "LIBUSB_ERROR_NO_DEVICE",
      "LIBUSB_ERROR_IO", "LIBUSB_ERROR_PIPE", "DeviceNotFound",
      "endpoint", "USB error", "No programmer connected", "No programmer found"];
    if (usbKeywords.some((kw) => errMsg.includes(kw))) {
      deferLog("warn", "  Try unplugging and replugging the programmer, then click the connection button to reconnect.");
    }
    // If the programmer was unplugged mid-operation, sync the badge state.
    // Skipped on gate aborts: the session is provably alive (the gate just
    // ran), and refreshProgrammer's store write would trip the change
    // effect that clears the pin-test result the gate just emitted.
    if (!isAbort) {
      await refreshProgrammer();
    }
    return null;
  } finally {
    isRunning.set(false);
    currentOperation.set(null);
    progress.set(null);
  }
}

// ── Large-operation cost guardrails ─────────────────────────────────────
// Decision logic lives in ../opCost (pure, unit-tested); this is the
// store-facing shell: read the selected device, assess, and gate behind
// the confirmation dialog when the projected cost is large.
export interface CostConfirm {
  message: string;
}
export const pendingCostConfirm = writable<CostConfirm | null>(null);
let _costResolver: ((ok: boolean) => void) | null = null;

/** Called by the App-level dialog when the user confirms or cancels. */
export function resolveCostConfirm(confirmed: boolean) {
  if (_costResolver) {
    _costResolver(confirmed);
    _costResolver = null;
  }
  pendingCostConfirm.set(null);
}

/**
 * Confirm before starting an operation whose projected cost is large.
 * Resolves true immediately when under every threshold; otherwise shows
 * the cost dialog and waits. `passes` is the read multiplicity (stability
 * reads read the device several times).
 */
async function confirmLargeOperation(
  operation: string,
  passes: number,
  memoryCritical: boolean,
): Promise<boolean> {
  const dev = get(selectedDevice);
  const size = dev?.code_memory_size ?? 0;
  // eMMC and any future runtime-sized parts: the database size is a
  // placeholder and the real capacity is only detected inside the
  // operation's transaction — too late for a numeric estimate. Every
  // real part of that class is deep inside confirm territory, so gate
  // unconditionally with an explanation rather than a projection.
  const runtimeSized = dev != null && hasRuntimeDetectedCapacity(dev.protocol_id, size);
  const message = runtimeSized
    ? emmcCostMessage(operation)
    : assessOperationCost(operation, size, passes, memoryCritical).message;
  if (!runtimeSized && message == null) return true;
  return new Promise<boolean>((resolve) => {
    _costResolver = resolve;
    pendingCostConfirm.set({ message: message ?? "" });
  });
}

export async function doRead(path: string, options: OperationOptions = defaultOptions()) {
  // Prompt before overwriting pending edits (loadFile also checks, but
  // we check before the chip read so we don't waste time reading if cancelled)
  const confirmed = await confirmOverwriteEdits("read from chip");
  if (!confirmed) return;
  if (!(await confirmLargeOperation("read", options.stability_check ? 5 : 1, true))) return;
  await runOp("Read", async () => {
    const result = await invoke("do_read", { path, options });
    // Load the resulting file into the hex viewer
    await loadFile(path);
    return result;
  });
}

export async function doReadToBuffer(options: OperationOptions = defaultOptions()) {
  // Prompt before overwriting pending edits
  const confirmed = await confirmOverwriteEdits("read from chip");
  if (!confirmed) return;
  if (!(await confirmLargeOperation("read", options.stability_check ? 5 : 1, true))) return;
  return await runOp("Read", async () => {
    const result = await invoke<{ base64: string; stats: { bytes: number; crc32: number } }>("read_chip_to_bytes", { options });
    const bytes = base64ToUint8Array(result.base64);
    setHexData(bytes, null); // no file path since we read to memory
    clearHexEdits();
    return result.stats;
  });
}

function uint8ArrayToBase64(data: Uint8Array): string {
  // Chunked conversion to avoid "Maximum call stack size exceeded"
  // when spreading large arrays to String.fromCharCode
  const CHUNK_SIZE = 0x8000; // 32KB chunks
  let result = "";
  for (let i = 0; i < data.length; i += CHUNK_SIZE) {
    const chunk = data.subarray(i, i + CHUNK_SIZE);
    result += String.fromCharCode(...chunk);
  }
  return btoa(result);
}

export async function saveBufferToFile(path: string, format: string = "bin", deviceName?: string) {
  const data = getHexData();
  if (!data) {
    logs.error("No data loaded to save");
    return;
  }
  const base64 = uint8ArrayToBase64(data);
  if (format === "bin" || format === "auto") {
    await invoke("save_bytes_to_file", { path, base64Data: base64 });
  } else {
    await invoke("save_buffer_to_file", { path, base64Data: base64, format, deviceName });
  }
  // Mark buffer as clean after successful save
  bufferDirty.set(false);
}

export async function openFolder(path: string) {
  await invoke("open_folder", { path });
}

export async function doWrite(path: string, options: OperationOptions = defaultOptions()) {
  // Write transfers at least the file size and typically auto-verifies —
  // device size is the honest proxy for cost.
  if (!(await confirmLargeOperation("write", options.skip_verify ? 1 : 2, false))) return;
  await runOp("Write", async () => {
    const result = await invoke("do_write", { path, options });
    if (!options.skip_verify) {
      deferLog("info", "  Verify passed");
    }
    return result;
  });
}

export async function doWriteBytes(options: OperationOptions = defaultOptions()) {
  if (!(await confirmLargeOperation("write", options.skip_verify ? 1 : 2, false))) return;
  await runOp("Write", async () => {
    const data = getHexData();
    if (!data) {
      throw new Error("No data in hex viewer to write");
    }
    const base64 = uint8ArrayToBase64(data);
    const result = await invoke("do_write_bytes", { base64Data: base64, options });
    if (!options.skip_verify) {
      deferLog("info", "  Verify passed");
    }
    return result;
  });
}

export async function doVerify(path: string, options: OperationOptions = defaultOptions()) {
  if (!(await confirmLargeOperation("verify", 1, false))) return;
  await runOp("Verify", async () => {
    await invoke("do_verify", { path, options });
    deferLog("info", "Verify passed");
  });
}

export async function doErase(options: OperationOptions = defaultOptions()) {
  return await runOp("Erase", () => invoke("do_erase", { icspMode: options.icsp_mode, checkDeviceId: options.check_device_id, pinCheck: options.pin_check }));
}

export interface BlankCheckResult {
  is_blank: boolean;
  address: number;
}

export async function doBlankCheck(icspMode: string = "zif", pinCheck: boolean = true) {
  return await runOp("Blank check", () =>
    invoke<BlankCheckResult>("do_blank_check", { icspMode, pinCheck })
  );
}

export interface ChipIdResult {
  id: string;
  expected: string;
  is_match: boolean;
  revision: number | null;
  is_variant: boolean;
  suggestion: string | null;
  suggestion_has_matches: boolean;
  suggestion_unresponsive: boolean;
}

export async function doChipId(icspMode: string = "zif", pinCheck: boolean = true): Promise<ChipIdResult | null> {
  return await runOp("Chip ID", async () => {
    const result = await invoke<ChipIdResult>("do_chip_id", { icspMode, pinCheck });
    return result;
  });
}

export async function doLogicTest(icspMode: string = "zif", vcc: string | null = null) {
  await runOp("Logic test", async () => {
    const result = await invoke<LogicTestResult>("do_logic_test", { icspMode, vcc: vcc || null });
    clearIdentifyResults();
    logicTestResult.set(result);
    if (result.pass) {
      deferLog("info", `Logic test passed — ${result.vectorCount} vectors, ${result.pinCount} pins`);
    } else {
      deferLog("error", `Logic test failed — ${result.errors} error(s) across ${result.vectorCount} vectors`);
    }
    deferLog("info", "Logic test completed");
  });
}

export async function doFirmwareUpdate(path: string) {
  await runOp("Firmware update", async () => {
    await invoke("do_firmware_update", { path });
  });
}

export interface FuseValue {
  name: string;
  value: number;
}

export interface ConfigData {
  cfg_fuses: FuseValue[];
  lock_bits: FuseValue[];
  user_fuses: number[];
  calibration: number[];
  element_size: number;
}

/// Determine the fuse element size (1 or 2 bytes) from the config name.
/// PIC configs use 2-byte elements; all others use 1-byte.
export function fuseElementSize(configName: string | null | undefined): number {
  return configName?.startsWith("pic_") ? 2 : 1;
}

export async function readFuses(icspMode: string, pinCheck: boolean = true): Promise<ConfigData> {
  return await invoke<ConfigData>("read_fuses", { icspMode, pinCheck });
}

// ── Compound verified config write (Phase 2) ─────────────────────────────

export interface FuseMismatch {
  name: string;
  written: number;
  readback: number;
  bits: number;
}

export interface VerifiedWriteResult {
  outcome: "written" | "drift" | "mismatch";
  pre_read: ConfigData | null;
  readback: ConfigData | null;
  mismatches: FuseMismatch[];
}

/** Compound verified config write — pre-read, drift compare, write,
 *  post-read, verify inside one backend transaction. Baseline rows are
 *  null on the no-baseline strong-write path (drift detection skipped);
 *  verification always runs. */
export async function writeFusesVerified(
  cfg: FuseValue[],
  lock: FuseValue[],
  baseline: { cfg: FuseValue[]; lock: FuseValue[] } | null,
  icspMode: string,
  pinCheck: boolean = true,
): Promise<VerifiedWriteResult> {
  return await invoke<VerifiedWriteResult>("write_fuses_verified", {
    cfgFuses: cfg,
    lockBits: lock,
    baseline,
    icspMode,
    pinCheck,
  });
}

export interface LockStatus {
  is_protected: boolean;
  lock_byte: number;
  raw_lock: number[];
  probe_notes: string[];
}

export async function checkLockProtection(icspMode: string): Promise<LockStatus> {
  return await invoke<LockStatus>("check_lock_protection", { icspMode });
}

export interface SpiStatus {
  supported: boolean;
  bytes: number[];
}

export async function spiStatusRead(icspMode: string): Promise<SpiStatus> {
  return await invoke<SpiStatus>("spi_status_read", { icspMode });
}

export async function spiStatusWrite(icspMode: string, value: number): Promise<SpiStatus> {
  return await invoke<SpiStatus>("spi_status_write", { icspMode, value });
}

// ── Pin contact test ────────────────────────────────────────────────────────

export interface PinTestResult {
  supported: boolean;
  pass: boolean;
  bad_pins: number[];
  /** Device pins the mask actually tested — distinguishes tested-good
      from untested (e.g. GND) on the ZIF diagram. */
  expected_pins: number[];
  /** Device pins excluded by design (GND — untestable electrically). */
  untestable_pins?: number[];
  message: string;
}

// ── Logic IC test ───────────────────────────────────────────────────────────

export interface LogicTestResult {
  pinCount: number;
  vectorCount: number;
  vectors: number[];
  step1: number[];
  step2: number[];
  errors: number;
  pass: boolean;
}

/** Current logic-test result. null = no test run yet. */
export const logicTestResult = writable<LogicTestResult | null>(null);

export function clearLogicTestResult(): void {
  logicTestResult.set(null);
}

// ── Logic IC identify (auto-find) ───────────────────────────────────────────

export interface IdentifyResult {
  name: string;
  manufacturer: string;
  pass: boolean;
  errors: number;
}

/** Current identify results. null = no scan run yet. */
export const identifyResults = writable<IdentifyResult[] | null>(null);
/** True while an identify scan is executing. */
export const identifyRunning = writable(false);
/** Seed for the custom-chip editor after a chip-ID mismatch has no database match. */
export const customChipIdPrompt = writable<string | null>(null);

export function clearIdentifyResults(): void {
  identifyResults.set(null);
}

/** Clear the results contents but keep the table visible (empty state). */
export function clearIdentifyResultsContents(): void {
  identifyResults.set([]);
}

export async function doIdentify(pinCount: number, vcc: string | null = null): Promise<void> {
  identifyRunning.set(true);
  try {
    await runOp("Identify", async () => {
      const results = await invoke<IdentifyResult[]>("do_logic_identify", {
        pinCount,
        vcc: vcc || null,
      });
      identifyResults.set(results);
      const passCount = results.filter((r) => r.pass).length;
      if (passCount > 0) {
        deferLog("info", `Identify: ${passCount} of ${results.length} chip(s) matched`);
      } else {
        deferLog("warn", `Identify: no matches found (${results.length} chips tested)`);
      }
      deferLog("info", "Identify completed");
    });
  } finally {
    identifyRunning.set(false);
  }
}

/** Current pin-test result. null = no test run yet. */
export const pinTestResult = writable<PinTestResult | null>(null);
/** True while the pin test is executing. */
export const pinTestRunning = writable(false);

export async function doPinTest(icspMode: string): Promise<void> {
  pinTestRunning.set(true);
  try {
    const result = await invoke<PinTestResult>("do_pin_test", { icspMode });
    pinTestResult.set(result);
    if (result.supported && result.pass) {
      logs.info("Pin test: all pins OK");
    } else if (result.supported && !result.pass) {
      // Every expected pin open almost always means no chip is seated.
      if (result.expected_pins.length > 0 && result.bad_pins.length === result.expected_pins.length) {
        logs.warn(`Pin test: all ${result.bad_pins.length} expected pins open — is a chip seated in the socket?`);
      } else {
        logs.warn(`Pin test: bad contact on ${result.bad_pins.length} pin(s): ${result.bad_pins.join(", ")}`);
      }
    } else {
      logs.warn(`Pin test: ${result.message}`);
    }
  } catch (e) {
    logs.error(`Pin test failed: ${e}`);
    pinTestResult.set(null);
    await refreshProgrammer();
  } finally {
    pinTestRunning.set(false);
  }
}

export function clearPinTestResult(): void {
  pinTestResult.set(null);
}

// Listen for pin-test-result events emitted by the backend during pre-operation
// pin checks. This updates the ZIF diagram highlighting when bad pins are found
// during an operation (not just from the manual Diagnostics button).
let unlistenPinTest: (() => void) | null = null;

export async function initPinTestListener() {
  if (unlistenPinTest) return;
  unlistenPinTest = await listen<PinTestResult>("pin-test-result", (event) => {
    pinTestResult.set(event.payload);
  });
}

export function stopPinTestListener() {
  if (unlistenPinTest) {
    unlistenPinTest();
    unlistenPinTest = null;
  }
}
