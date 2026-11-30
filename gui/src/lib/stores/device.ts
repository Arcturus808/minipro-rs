import { writable, derived, get } from "svelte/store";
import { invoke } from "@tauri-apps/api/core";
import { logs } from "./logs";
import { settings } from "./settings";

/** Serial mask from Settings, or null when masking is off. */
function serialMask(): string | null {
  const s = get(settings);
  return s.maskSerial && s.maskSerialValue.trim() ? s.maskSerialValue : null;
}

export interface ProgrammerInfo {
  model: string;
  firmware: string;
  serial_number: string;
  hardware_version: string;
  simulated: boolean;
}

export interface FuseField {
  name: string;
  display_name: string;
  mask: number;
  default_value: number;
}

export interface ChipConfig {
  type: "Mcu" | "Pld";
  fuses: FuseField[];
  locks: FuseField[];
}

export interface DeviceInfo {
  name: string;
  manufacturer: string;
  chip_type: string;
  pin_count: number;
  package_type: string;
  voltages: {
    vpp: string;
    vdd: string;
    vcc: string;
  };
  code_memory_size: number;
  data_memory_size: number;
  can_erase: boolean;
  has_chip_id: boolean;
  config: ChipConfig | null;
  /** True for AVR-family devices where fuse bit=0 means programmed. */
  invert_fuse_bits: boolean;
  /** Config name from the XML `<config name="...">` attribute (e.g., "avr_11").
   *  Used to look up fuse bit definitions. */
  config_name: string | null;
  /** Raw pin_map value from the database (lower byte = index into <maps>).
   *  0 means no contact-test data (use pin_count fallback for placement). */
  pin_map: number;
  /** True if chip has off_protect_before flag (needs unprotect before write). */
  off_protect_before: boolean;
  /** True if chip has protect_after flag (can be write-protected after write). */
  protect_after: boolean;
  /** ICSP wiring-class index (package_details bits 8–15). 0 = no ICSP. */
  icsp: number;
  /** flags.prog_support == MP_ICSP_ONLY — programmable on the ICSP header only. */
  icsp_only: boolean;
  /** Raw protocol_id — 0x03 selects the SPI status register panel (25-series NOR). */
  protocol_id: number;
  /** Volatile SRAM ("(TEST)" protocol class): contents don't survive
   *  power-off — standalone read/verify shows the power-on signature,
   *  not stored data. */
  volatile_sram: boolean;
  /** Selection-time warnings for dangerous/misleading database entries
   *  (Device::warnings — e.g. the TMS2716 wrong-pinout clone). */
  warnings: string[];
  /** True when this device came from the user's custom overlay. */
  custom: boolean;
  /** True when the custom entry shadows a built-in alias. */
  custom_override: boolean;
}

export interface IcspWire {
  header_pin: number;
  signal: string;
  chip_pin: number;
}

export interface IcspWiring {
  title: string;
  /** False = generic MCU target; labels are signal names, not pin numbers. */
  numbered: boolean;
  /** Label per chip pin; index 0 is pin 1 (or signal row when !numbered). */
  chip_labels: string[];
  wires: IcspWire[];
  notes: string[];
}

export async function getIcspWiring(model: string, icspClass: number): Promise<IcspWiring | null> {
  return await invoke<IcspWiring | null>("get_icsp_wiring", { model, icspClass });
}

export interface PinMap {
  /** ZIF pin numbers to drive as GND during contact test. */
  gnd_table: number[];
  /** ZIF pin numbers that must make electrical contact (chip footprint). */
  mask: number[];
}

export interface VoltageOptions {
  vcc: string[] | null;
  vpp: string[] | null;
  is_logic: boolean;
}

// ── Fuse bit definitions (from backend get_fuse_bit_defs) ───────────────────

export interface FuseBitField {
  name: string;
  description: string;
  bit: number;
}

export interface FuseByteDef {
  name: string;
  /** Bit width of the config word (8 for AVR, 12/14/16 for PIC). */
  width: number;
  fields: FuseBitField[];
}

export interface FuseConfigDef {
  fuse_bytes: FuseByteDef[];
  lock_bytes: FuseByteDef[];
}

export const programmer = writable<ProgrammerInfo | null>(null);
export const selectedDevice = writable<DeviceInfo | null>(null);
export const deviceList = writable<string[]>([]);
export const isConnected = derived(programmer, ($p) => $p !== null);
export const dbAvailable = writable<boolean | null>(null);
export const voltageOptions = writable<VoltageOptions | null>(null);
export const fuseBitDefs = writable<FuseConfigDef | null>(null);

export async function refreshProgrammer() {
  try {
    const info = await invoke<ProgrammerInfo>("get_programmer_info", { serialMask: serialMask() });
    programmer.set(info);
  } catch (e) {
    programmer.set(null);
    throw e;
  }
}

export async function forceReconnect() {
  try {
    const info = await invoke<ProgrammerInfo>("force_reconnect", { serialMask: serialMask() });
    programmer.set(info);
  } catch (e) {
    programmer.set(null);
    throw e;
  }
}

/// Enable/disable simulated-programmer mode at runtime. `model` is the
/// display model ("T48", …) or null to turn simulation off. The backend
/// sets/clears MINIPRO_SIMULATE_PROGRAMMER and re-resolves; simulation
/// wins over real hardware while enabled.
export async function setSimulatedProgrammer(model: string | null) {
  try {
    const info = await invoke<ProgrammerInfo>("set_simulated_programmer", { model, serialMask: serialMask() });
    programmer.set(info);
    // Log the transition explicitly — without it the log's last line can
    // name a simulated model while the badge already shows real hardware.
    logs.info(
      info.simulated
        ? `Simulated programmer enabled: ${info.model} — no real hardware; chip operations will fail`
        : `Simulation disabled — real programmer connected: ${info.model} (FW ${info.firmware})`,
    );
  } catch (e) {
    // Clearing sim with no hardware attached errors after the env var was
    // already unset — the store must drop the stale simulated info anyway.
    programmer.set(null);
    if (model === null) {
      logs.info("Simulation disabled — no programmer detected");
    }
    throw e;
  }
}

export async function checkDatabase() {
  try {
    const ok = await invoke<boolean>("check_database");
    dbAvailable.set(ok);
    return ok;
  } catch (e) {
    dbAvailable.set(false);
    return false;
  }
}

export async function searchDevices(query: string) {
  const results = await invoke<string[]>("search_devices", { query });
  deviceList.set(results);
  return results;
}

export async function selectDevice(name: string) {
  const info = await invoke<DeviceInfo>("select_device", { name });
  selectedDevice.set(info);
}

export async function deselectDevice() {
  await invoke("deselect_device");
  selectedDevice.set(null);
  voltageOptions.set(null);
  fuseBitDefs.set(null);
}

export async function loadVoltageOptions(): Promise<void> {
  try {
    const opts = await invoke<VoltageOptions>("get_voltage_options");
    voltageOptions.set(opts);
  } catch {
    voltageOptions.set(null);
  }
}

/**
 * Load fuse bit definitions for the currently selected device.
 * Sets the store to null if no definitions are available (frontend falls
 * back to hex-only input in that case).
 */
export async function loadFuseBitDefs(): Promise<void> {
  const dev = get(selectedDevice);
  if (!dev?.config_name) {
    fuseBitDefs.set(null);
    return;
  }
  try {
    const defs = await invoke<FuseConfigDef | null>("get_fuse_bit_defs", {
      configName: dev.config_name,
      chipName: dev.name,
    });
    fuseBitDefs.set(defs);
  } catch {
    fuseBitDefs.set(null);
  }
}

export interface DbDirStatus {
  customDir: string | null;
  active: boolean;
}

export async function getDbStatus(): Promise<DbDirStatus> {
  return invoke<DbDirStatus>("get_db_status");
}

export async function setCustomDbDir(dir: string | null): Promise<void> {
  await invoke("set_custom_db_dir", { dir });
}

/**
 * Clear the selected device after a database directory change.
 * The backend has already reloaded device names; the next searchDevices()
 * call will return results from the new database.
 */
export async function reloadDatabase(): Promise<void> {
  await deselectDevice();
  deviceList.set([]);
}

// ── Device favorites (shared between DeviceSelector and IdentifyResults) ────

export interface FavoriteEntry {
  name: string;
  manufacturer: string;
}

const FAVORITES_KEY = "minipro_device_favorites";

function loadFavorites(): FavoriteEntry[] {
  try {
    const raw = localStorage.getItem(FAVORITES_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    // Migrate old format (array of strings) to new format
    if (parsed.length > 0 && typeof parsed[0] === "string") {
      return parsed.map((name: string) => ({ name, manufacturer: "" }));
    }
    return parsed as FavoriteEntry[];
  } catch {
    return [];
  }
}

export const favorites = writable<FavoriteEntry[]>(loadFavorites());

// Persist to localStorage whenever favorites change
favorites.subscribe((favs) => {
  localStorage.setItem(FAVORITES_KEY, JSON.stringify(favs));
});

export function isFavorite(name: string): boolean {
  return get(favorites).some((f) => f.name === name);
}

export function toggleFavorite(name: string, manufacturer?: string): void {
  if (isFavorite(name)) {
    favorites.update((favs) => favs.filter((f) => f.name !== name));
  } else {
    favorites.update((favs) => [...favs, { name, manufacturer: manufacturer ?? "" }]);
  }
}
