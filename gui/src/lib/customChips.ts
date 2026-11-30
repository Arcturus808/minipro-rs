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

export function deleteCustomChip(name: string): Promise<CustomWriteResult> {
  return invoke("delete_custom_chip_entry", { name });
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
