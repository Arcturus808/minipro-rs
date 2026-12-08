import { invoke } from "@tauri-apps/api/core";

export interface CustomEntry {
  database: string;
  section: string;
  group: string;
  name: string;
  donor: string | null;
  note: string | null;
  chip_id: string | null;
  span: string;
}

export interface CustomEntriesResult {
  entries: CustomEntry[];
  warnings: string[];
  infoic_path: string | null;
  logicic_path: string | null;
}

export interface DonorSection {
  section: string;
  group: string;
  chip_type: number;
  protocol_id: number;
  pin_map: number;
  pin_count: number;
  code_memory_size: number;
  data_memory_size: number;
  voltages: number;
  pulse_delay: number;
}

export interface CustomDonor {
  name: string;
  manufacturer: string;
  score: number;
  sections: DonorSection[];
}

export interface CustomValidation {
  valid: boolean;
  errors: string[];
  warnings: string[];
}

export interface CustomWriteResult {
  entries: CustomEntry[];
  removed: number;
  warnings: string[];
  path: string;
  backup: string | null;
}

export interface AttrInput {
  key: string;
  value: string;
}

export interface ChipFormInput {
  donorName?: string;
  originalName?: string;
  sections: string[];
  group: string;
  name: string;
  chipId: string | null;
  note: string | null;
  attrs: AttrInput[];
}

export const CUSTOM_SECTIONS = ["INFOIC", "INFOIC2PLUS", "INFOICT76"] as const;

export function listCustomEntries(): Promise<CustomEntriesResult> {
  return invoke("list_custom_chip_entries");
}

export function listManufacturerSuggestions(): Promise<string[]> {
  return invoke("list_manufacturer_suggestions");
}

export function openCustomOverlayDir(): Promise<void> {
  return invoke("open_custom_overlay_dir");
}

export function rankCustomDonors(query: string, limit = 12): Promise<CustomDonor[]> {
  return invoke("rank_custom_chip_donors", { query, limit });
}

/** Unified memory + logic donor search. Logic hits self-tag with a LOGIC section. */
export function rankUnifiedDonors(query: string, limit = 12): Promise<CustomDonor[]> {
  return invoke("rank_unified_donors", { query, limit });
}

export function donorIsLogic(donor: CustomDonor | null | undefined): boolean {
  return !!donor?.sections.some((s) => s.section === "LOGIC");
}

export function validateCustomChip(mode: "clone" | "update", input: ChipFormInput): Promise<CustomValidation> {
  return invoke("validate_custom_chip_entry", {
    input: {
      mode,
      originalName: input.originalName ?? null,
      donorName: input.donorName ?? null,
      sections: input.sections,
      group: input.group,
      name: input.name,
      chipId: input.chipId,
      note: input.note,
      attrs: input.attrs,
    },
  });
}

export function cloneCustomChip(input: ChipFormInput): Promise<CustomWriteResult> {
  return invoke("clone_custom_chip_entry", {
    input: {
      donorName: input.donorName,
      sections: input.sections,
      group: input.group,
      name: input.name,
      chipId: input.chipId,
      note: input.note,
      attrs: input.attrs,
    },
  });
}

export function updateCustomChip(originalName: string, input: ChipFormInput): Promise<CustomWriteResult> {
  return invoke("update_custom_chip_entry", {
    originalName,
    input: {
      sections: input.sections,
      group: input.group,
      name: input.name,
      chipId: input.chipId,
      note: input.note,
      attrs: input.attrs,
    },
  });
}

export function deleteCustomChip(name: string, database?: string): Promise<CustomWriteResult> {
  return invoke("delete_custom_chip_entry", { name, database: database ?? null });
}

export interface LogicEntryInput {
  group: string;
  name: string;
  voltage: string;
  pins: number;
  note: string | null;
  /** One string per vector row, symbols separated by spaces: "0 0 H L …". */
  vectors: string[];
}

export interface LogicCloneInput {
  donorName: string;
  group: string;
  name: string;
  note: string | null;
  voltage?: string | null;
  pins?: number | null;
  vectors?: string[] | null;
}

export interface LogicDonorDetails {
  name: string;
  group: string;
  voltage: string;
  pins: number;
  note: string | null;
  vectors: string[];
}

export interface LogicVectorTestResult {
  pinCount: number;
  vectorCount: number;
  vectors: number[];
  step1: number[];
  step2: number[];
  errors: number;
  pass: boolean;
}

export function createLogicChip(input: LogicEntryInput): Promise<CustomWriteResult> {
  return invoke("create_logic_chip_entry", { input });
}

export function cloneLogicChip(input: LogicCloneInput): Promise<CustomWriteResult> {
  return invoke("clone_logic_chip_entry", { input });
}

export function updateLogicChip(originalName: string, input: LogicEntryInput): Promise<CustomWriteResult> {
  return invoke("update_logic_chip_entry", { originalName, input });
}

export function getLogicChipDonorDetails(donorName: string): Promise<LogicDonorDetails> {
  return invoke("get_logic_chip_donor_details", { donorName });
}

export function testLogicVectors(input: { voltage: string; pins: number; vectors: string[] }): Promise<LogicVectorTestResult> {
  return invoke("test_logic_vectors", { input });
}

/** Convert editor rows (one symbol per cell) to the backend wire format. */
export function vectorRowsToWire(rows: string[][]): string[] {
  return rows.map((row) => row.map((c) => (c || "X").toUpperCase()).join(" "));
}

/** Parse the wire/XML row shape into editor cells. Unspaced runs expand to
 * individual symbols, mirroring the backend parser. */
export function parseVectorRow(row: string): string[] {
  return row
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .flatMap((token) => [...token])
    .map((c) => c.toUpperCase());
}

/** Extract vector rows from a custom logic entry's raw XML span. This is a
 * read-only display parser; all writes still go through the backend. */
export function parseVectorRowsFromSpan(span: string): string[][] {
  const rows: string[][] = [];
  const re = /<vector\b[^>]*>([\s\S]*?)<\/vector>/g;
  for (let match = re.exec(span); match; match = re.exec(span)) {
    rows.push(parseVectorRow(match[1]));
  }
  return rows;
}

/** Whether a cell symbol is compatible with the editor-only pin role.
 * Roles are validation guidance, not persisted XML data; `mixed` is the
 * escape hatch for vendor-legitimate direction-changing columns. */
export function validLogicSymbolForRole(role: string | undefined, symbol: string): boolean {
  const sym = symbol.toUpperCase();
  if (!"01LHCXZGV".includes(sym) || sym.length !== 1) return false;
  switch (role ?? "mixed") {
    case "input":
    case "clock":
      return ["0", "1", "C", "X"].includes(sym);
    case "output":
      return ["L", "H", "Z", "X"].includes(sym);
    case "ground":
      return sym === "G";
    case "vcc":
      return sym === "V";
    case "unused":
      return sym === "X";
    default:
      return true;
  }
}

/** Infer editor pin roles from a vector matrix. X is neutral for inference;
 * power columns with occasional X still infer as power so the stricter role
 * validation can surface the missing power cell. */
export function inferLogicPinTypes(rows: string[][], pinCount: number): string[] {
  return Array.from({ length: pinCount }, (_, col) => {
    const syms = rows.map((row) => (row[col] ?? "X").toUpperCase()).filter((s) => s !== "X");
    if (syms.length === 0) return "mixed";
    if (syms.every((s) => s === "G")) return "ground";
    if (syms.every((s) => s === "V")) return "vcc";
    if (syms.every((s) => s === "0" || s === "1")) return "input";
    if (syms.every((s) => s === "0" || s === "1" || s === "C")) return syms.includes("C") ? "clock" : "input";
    if (syms.every((s) => s === "L" || s === "H" || s === "Z")) return "output";
    return "mixed";
  });
}

export function spanAttr(span: string, key: string): string | null {
  return span.match(new RegExp(`${key}="([^"]*)"`))?.[1] ?? null;
}

export interface CustomExportResult {
  files: string[];
  exported: string[];
}

export interface ImportEntryPreview {
  section: string;
  group: string;
  name: string;
  aliases: string[];
  donor: string | null;
  errors: string[];
  warnings: string[];
}

export interface CustomImportPreview {
  database: string;
  entries: ImportEntryPreview[];
}

export interface CustomImportResult {
  imported: string[];
  warnings: string[];
  path: string;
  backup: string | null;
}

export function exportCustomEntries(names: string[], path: string): Promise<CustomExportResult> {
  return invoke("export_custom_entries", { names, path });
}

export function previewCustomImport(path: string): Promise<CustomImportPreview> {
  return invoke("preview_custom_import", { path });
}

export function importCustomEntries(path: string, names: string[]): Promise<CustomImportResult> {
  return invoke("import_custom_entries", { path, names });
}
