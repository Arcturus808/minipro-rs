<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { get } from "svelte/store";
  import { Segment } from "@skeletonlabs/skeleton-svelte";
  import { deselectDevice, selectDevice as selectDeviceStore } from "../stores/device";
  import { doChipId } from "../stores/operations";
  import {
    CUSTOM_SECTIONS,
    cloneCustomChip,
    deleteCustomChip,
    exportCustomEntries,
    importCustomEntries,
    listCustomEntries,
    listManufacturerSuggestions,
    openCustomOverlayDir,
    previewCustomImport,
    rankUnifiedDonors,
    updateCustomChip,
    validateCustomChip,
    createLogicChip,
    cloneLogicChip,
    donorIsLogic,
    getLogicChipDonorDetails,
    inferLogicPinTypes,
    parseVectorRow,
    parseVectorRowsFromSpan,
    spanAttr,
    updateLogicChip,
    validLogicSymbolForRole,
    vectorRowsToWire,
    type CustomDonor,
    type CustomEntry,
    type CustomImportPreview,
    type ChipFormInput,
  } from "../customChips";
  import { moveIndex, boundaryIndex } from "../deviceNav";
  import { pickOpenFile, pickSaveFile } from "../file-dialog";
  import { settings, setSetting } from "../stores/settings";
  import { backdropDismiss } from "../backdropDismiss";
  import ConfirmDialog from "./ConfirmDialog.svelte";
  import LogicVectorEditor from "./LogicVectorEditor.svelte";

  let {
    initialName = "",
    onClose = () => {},
  }: {
    initialName?: string;
    onClose?: () => void;
  } = $props();

  const SECTION_LABELS: Record<string, string> = {
    INFOIC: "TL866A/CS",
    INFOIC2PLUS: "II+ / T48 / T56",
    INFOICT76: "T76",
  };
  const PARAMS = [
    ["pulse_delay", "Pulse delay"],
    ["code_memory_size", "Code memory bytes"],
    ["data_memory_size", "Data memory bytes"],
    ["data_memory2_size", "Data memory 2 bytes"],
    ["page_size", "Page size bytes"],
    ["pages_per_block", "Pages per block"],
    ["read_buffer_size", "Read buffer bytes"],
    ["write_buffer_size", "Write buffer bytes"],
    ["blank_value", "Blank value"],
    ["voltages", "Packed voltages (expert)"],
  ] as const;
  const NAND_ONLY_PARAMS = new Set(["pages_per_block"]);
  const CUSTOM_EDITOR_BACKDROP_INSET = 40;
  const MIN_CUSTOM_EDITOR_WIDTH = 720;
  const MIN_CUSTOM_EDITOR_HEIGHT = 480;
  const XG_VCC: Record<number, string> = {0x00:"5",0x01:"3.3",0x02:"4",0x03:"4.5",0x04:"5.5",0x05:"6.5",0x06:"1.8",0x07:"2.5",0x08:"3",0x09:"1.2",0x0a:"4.75",0x0b:"5.25",0x0c:"5.75",0x0d:"6",0x0e:"6.25"};
  const TL866A_VCC: Record<number, string> = {0x00:"5",0x01:"4",0x02:"3.3",0x03:"6.5",0x04:"5.5",0x05:"4.5"};
  const XG_VPP: Record<number, string> = {0x00:"12",0x10:"9",0x20:"9.5",0x30:"10",0x40:"11",0x50:"11.5",0x60:"12.5",0x70:"13",0x80:"13.5",0x90:"14",0xa0:"14.5",0xb0:"15.5",0xc0:"16",0xd0:"16.5",0xe0:"17",0xf0:"18",0xf1:"25",0xf2:"21"};
  const TL866A_VPP: Record<number, string> = {0x00:"12.5",0x10:"16",0x20:"21",0x30:"13.5",0x40:"10",0x50:"14",0x60:"18",0x70:"17"};

  type LogicalEntry = {
    name: string;
    group: string;
    donor: string;
    note: string;
    chipId: string;
    database: string;
    sections: string[];
    rows: CustomEntry[];
  };

  let mode = $state<"clone" | "update">("clone");
  let originalName = $state("");
  let entries = $state<CustomEntry[]>([]);
  let fileWarnings = $state<string[]>([]);
  let groupSuggestions = $state<string[]>([]);
  let overlayPath = $state<string | null>(null);
  let logicOverlayPath = $state<string | null>(null);
  let donors = $state<CustomDonor[]>([]);
  let donorQuery = $state("");
  let donor = $state<CustomDonor | null>(null);
  let entryKind = $state<"memory" | "logic">("memory");
  let logicVoltage = $state("5V");
  let logicPins = $state(14);
  let logicRows = $state<string[][]>([]);
  let logicPinTypes = $state<string[]>([]);
  let logicHistoryEpoch = $state(0);
  let logicDonorLoading = $state(false);
  let name = $state("");
  let group = $state("");
  let chipId = $state("");
  let note = $state("");
  let sections = $state<string[]>(["INFOIC2PLUS"]);
  let overrides = $state<Record<string, string>>({});
  let loading = $state(true);
  let donorLoading = $state(false);
  let validating = $state(false);
  let saving = $state(false);
  let errors = $state<string[]>([]);
  let warnings = $state<string[]>([]);
  let status = $state("");
  let showAdvanced = $state(false);
  let showHelp = $state(false);
  const editorBackdrop = backdropDismiss(() => void requestClose());
  const editorHelpBackdrop = backdropDismiss(() => (showHelp = false));
  let readingChipId = $state(false);
  let donorRequestSeq = 0;
  let exportSelection = $state<Set<string>>(new Set());
  let exporting = $state(false);
  let importPreview = $state<CustomImportPreview | null>(null);
  let importPath = $state("");
  let importSelection = $state<Set<string>>(new Set());
  let importing = $state(false);
  let formBaselineSnapshot = $state<string | null>(null);
  let logicVectorBaselineSnapshot = $state<string | null>(null);
  type ConfirmationRequest = {
    title: string;
    message: string;
    confirmLabel: string;
    resolve: (confirmed: boolean) => void;
  };
  let activeConfirmation = $state<ConfirmationRequest | null>(null);
  let vectorTableExpanded = $state(false);
  let modalEl: HTMLDivElement;
  let customModalWidth = $state<number | null>(normalizePersistedEditorDimension(get(settings).customEditorWidth));
  let customModalHeight = $state<number | null>(normalizePersistedEditorDimension(get(settings).customEditorHeight));
  let modalResizeSaveTimeout: ReturnType<typeof setTimeout> | null = null;
  let modalResizeSession: {
    pointerId: number;
    startX: number;
    startY: number;
    startWidth: number;
    startHeight: number;
    moved: boolean;
  } | null = null;
  let suppressModalResizeClick = false;

  let logicalEntries = $derived.by(() => {
    const map = new Map<string, LogicalEntry>();
    for (const row of entries) {
      const key = `${row.database}:${row.name.toLowerCase()}`;
      const cur = map.get(key) ?? {
        name: row.name,
        group: row.group,
        donor: row.donor ?? "",
        note: row.note ?? "",
        chipId: row.chip_id ?? "",
        database: row.database,
        sections: [],
        rows: [],
      };
      if (!cur.sections.includes(row.section)) cur.sections.push(row.section);
      cur.rows.push(row);
      if (!cur.donor && row.donor) cur.donor = row.donor;
      if (!cur.note && row.note) cur.note = row.note;
      if (!cur.chipId && row.chip_id) cur.chipId = row.chip_id;
      map.set(key, cur);
    }
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
  });

  let donorSectionNames = $derived(new Set((donor?.sections ?? []).map((s) => s.section)));
  let summarySections = $derived(
    (donor?.sections ?? []).filter((s) => sections.includes(s.section)),
  );
  let primarySection = $derived(summarySections[0] ?? donor?.sections[0] ?? null);
  let capacityText = $derived.by(() => {
    const bytes = primarySection?.code_memory_size ?? 0;
    if (!bytes) return "unknown capacity";
    if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(bytes % (1024 * 1024) ? 1 : 0)} MB`;
    return `${Math.round(bytes / 1024)} KB`;
  });
  let voltageText = $derived.by(() => {
    if (!primarySection) return "voltages unknown";
    const raw = primarySection.voltages;
    const tl866a = primarySection.section === "INFOIC";
    const vccTable = tl866a ? TL866A_VCC : XG_VCC;
    const vppTable = tl866a ? TL866A_VPP : XG_VPP;
    const fmt = (table: Record<number, string>, code: number) => table[code] ? `${table[code]}V` : `code 0x${code.toString(16)}`;
    return `VCC ${fmt(vccTable, (raw >> 8) & 0x0f)} · VDD ${fmt(vccTable, (raw >> 12) & 0x0f)} · VPP ${fmt(vppTable, raw & 0xff)}`;
  });
  let canSave = $derived(
    !saving &&
      name.trim().length > 0 &&
      group.trim().length > 0 &&
      (entryKind === "logic"
        ? logicRows.length > 0 && logicPins >= 4 && logicPins <= 64
        : sections.length > 0 && (mode === "update" || donor !== null)),
  );
  let logicHistoryBase = $derived(
    mode === "update"
      ? `update:${originalName}`
      : donor && donorIsLogic(donor)
        ? `logic-donor:${donor.name}`
        : "blank-logic-entry",
  );
  let logicHistoryKey = $derived(`${logicHistoryBase}:${logicHistoryEpoch}`);
  let vectorFocusActive = $derived(vectorTableExpanded && entryKind === "logic" && !importPreview);
  let customModalStyle = $derived.by(() => {
    const rules: string[] = [];
    if (customModalWidth !== null) rules.push(`width: min(${customModalWidth}px, 100%)`);
    if (customModalHeight !== null) rules.push(`height: min(${customModalHeight}px, 100%)`);
    return rules.join("; ");
  });

  function normalizePersistedEditorDimension(value: number | null): number | null {
    return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
  }

  function clampEditorDimension(value: number, minimum: number, available: number): number {
    const maximum = Math.max(1, available);
    const effectiveMinimum = Math.min(minimum, maximum);
    return Math.round(Math.max(effectiveMinimum, Math.min(value, maximum)));
  }

  function clampEditorWidth(value: number): number {
    return clampEditorDimension(value, MIN_CUSTOM_EDITOR_WIDTH, window.innerWidth - CUSTOM_EDITOR_BACKDROP_INSET);
  }

  function clampEditorHeight(value: number): number {
    return clampEditorDimension(value, MIN_CUSTOM_EDITOR_HEIGHT, window.innerHeight - CUSTOM_EDITOR_BACKDROP_INSET);
  }

  function persistCustomEditorSize() {
    if (modalResizeSaveTimeout) {
      clearTimeout(modalResizeSaveTimeout);
      modalResizeSaveTimeout = null;
    }
    void Promise.all([
      setSetting("customEditorWidth", customModalWidth),
      setSetting("customEditorHeight", customModalHeight),
    ]).catch(() => {});
  }

  function scheduleCustomEditorSizeSave() {
    if (modalResizeSaveTimeout) clearTimeout(modalResizeSaveTimeout);
    modalResizeSaveTimeout = setTimeout(() => {
      modalResizeSaveTimeout = null;
      persistCustomEditorSize();
    }, 400);
  }

  function resetCustomEditorSize() {
    customModalWidth = null;
    customModalHeight = null;
    persistCustomEditorSize();
  }

  function startCustomEditorResize(e: PointerEvent) {
    if (e.button !== 0 || !modalEl) return;
    e.preventDefault();
    const rect = modalEl.getBoundingClientRect();
    modalResizeSession = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      startWidth: rect.width,
      startHeight: rect.height,
      moved: false,
    };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function moveCustomEditorResize(e: PointerEvent) {
    const session = modalResizeSession;
    if (!session || e.pointerId !== session.pointerId) return;
    e.preventDefault();
    const dx = e.clientX - session.startX;
    const dy = e.clientY - session.startY;
    if (Math.abs(dx) > 2 || Math.abs(dy) > 2) session.moved = true;
    customModalWidth = clampEditorWidth(session.startWidth + dx);
    customModalHeight = clampEditorHeight(session.startHeight + dy);
  }

  function endCustomEditorResize(e: PointerEvent) {
    const session = modalResizeSession;
    if (!session || e.pointerId !== session.pointerId) return;
    e.preventDefault();
    modalResizeSession = null;
    const target = e.currentTarget as HTMLElement;
    if (target.hasPointerCapture(e.pointerId)) target.releasePointerCapture(e.pointerId);
    if (session.moved) {
      suppressModalResizeClick = true;
      setTimeout(() => suppressModalResizeClick = false, 0);
    }
    persistCustomEditorSize();
  }

  function clickCustomEditorResize(e: MouseEvent) {
    if (suppressModalResizeClick) {
      suppressModalResizeClick = false;
      return;
    }
    if (e.detail === 0 || e.detail >= 2) resetCustomEditorSize();
  }

  function keydownCustomEditorResize(e: KeyboardEvent) {
    const step = e.shiftKey ? 40 : 8;
    const rect = modalEl?.getBoundingClientRect();
    if (!rect) return;
    let resized = false;
    if (e.key === "ArrowLeft") {
      customModalWidth = clampEditorWidth(rect.width - step);
      resized = true;
    } else if (e.key === "ArrowRight") {
      customModalWidth = clampEditorWidth(rect.width + step);
      resized = true;
    } else if (e.key === "ArrowUp") {
      customModalHeight = clampEditorHeight(rect.height - step);
      resized = true;
    } else if (e.key === "ArrowDown") {
      customModalHeight = clampEditorHeight(rect.height + step);
      resized = true;
    } else if (e.key === "Home") {
      e.preventDefault();
      resetCustomEditorSize();
      return;
    }
    if (!resized) return;
    e.preventDefault();
    scheduleCustomEditorSizeSave();
  }

  onDestroy(() => {
    if (modalResizeSaveTimeout) {
      clearTimeout(modalResizeSaveTimeout);
      modalResizeSaveTimeout = null;
      persistCustomEditorSize();
    }
    settleConfirmation(false);
  });

  function canonicalSections(list: string[]): string[] {
    return [...list].sort((a, b) => CUSTOM_SECTIONS.indexOf(a as any) - CUSTOM_SECTIONS.indexOf(b as any));
  }

  function logicVectorSnapshot(): string {
    return JSON.stringify({
      voltage: logicVoltage.trim() || "5V",
      pins: logicPins ?? 0,
      vectors: vectorRowsToWire(logicRows),
    });
  }

  function formSnapshot(): string {
    const shared = {
      mode,
      entryKind,
      donor: mode === "clone" ? donor?.name ?? donorQuery.trim() : "",
      name: name.trim(),
      group: group.trim(),
      note: note.trim(),
    };
    if (entryKind === "logic") {
      return JSON.stringify({
        ...shared,
        voltage: logicVoltage.trim() || "5V",
        pins: logicPins ?? 0,
        vectors: vectorRowsToWire(logicRows),
      });
    }
    return JSON.stringify({
      ...shared,
      chipId: chipId.trim(),
      sections: canonicalSections(sections),
      overrides: PARAMS
        .map(([key]) => [key, (overrides[key] ?? "").trim()])
        .filter(([, value]) => value.length > 0),
    });
  }

  function markFormClean() {
    formBaselineSnapshot = formSnapshot();
  }

  function markLogicVectorClean() {
    logicVectorBaselineSnapshot = logicVectorSnapshot();
  }

  let formDirty = $derived(formBaselineSnapshot !== null && formSnapshot() !== formBaselineSnapshot);
  let logicVectorDirty = $derived(logicVectorBaselineSnapshot !== null && logicVectorSnapshot() !== logicVectorBaselineSnapshot);

  function blankLogicRows(pinCount = logicPins, count = 4): string[][] {
    return Array.from({ length: count }, () => Array.from({ length: pinCount }, () => "X"));
  }

  function resetLogicForm(pinCount = 14) {
    logicVoltage = "5V";
    logicPins = pinCount;
    logicRows = blankLogicRows(pinCount);
    logicPinTypes = Array.from({ length: pinCount }, () => "mixed");
    logicHistoryEpoch++;
    markLogicVectorClean();
  }

  function setEntryKind(kind: "memory" | "logic") {
    if (mode === "update" || entryKind === kind) return;
    entryKind = kind;
    vectorTableExpanded = false;
    donor = null;
    errors = [];
    warnings = [];
    if (kind === "logic" && logicRows.length === 0) resetLogicForm();
  }

  function onEntryKindChange(details: { value: string | null }) {
    if (details.value === "memory" || details.value === "logic") setEntryKind(details.value);
  }

  function resetClone(query = "") {
    mode = "clone";
    originalName = "";
    donor = null;
    vectorTableExpanded = false;
    entryKind = "memory";
    resetLogicForm();
    donorQuery = query;
    name = query;
    group = "";
    chipId = "";
    note = "";
    sections = ["INFOIC2PLUS"];
    overrides = {};
    errors = [];
    warnings = [];
    status = "";
    markFormClean();
  }

  function requestConfirmation(title: string, message: string, confirmLabel: string): Promise<boolean> {
    if (activeConfirmation) return Promise.resolve(false);
    return new Promise<boolean>((resolve) => {
      activeConfirmation = { title, message, confirmLabel, resolve };
    });
  }

  function settleConfirmation(confirmed: boolean) {
    const confirmation = activeConfirmation;
    if (!confirmation) return;
    activeConfirmation = null;
    confirmation.resolve(confirmed);
  }

  async function confirmDiscardChanges(action: string, confirmLabel: string): Promise<boolean> {
    if (!formDirty) return true;
    return requestConfirmation(
      "Discard unsaved changes?",
      `This custom entry has unsaved changes. ${action} will discard them.`,
      confirmLabel,
    );
  }

  async function confirmLogicVectorReplacement(): Promise<boolean> {
    if (!logicVectorDirty) return true;
    return requestConfirmation(
      "Replace vector edits?",
      "Choosing a logic donor replaces the current vector table and its voltage/pin-count settings. Unsaved vector edits will be discarded.",
      "Replace vectors",
    );
  }

  async function requestClose() {
    if (await confirmDiscardChanges("Closing this editor", "Close without saving")) onClose();
  }

  async function requestResetClone(query = "") {
    if (await confirmDiscardChanges("Starting a new entry", "Discard and start new")) resetClone(query);
  }

  async function requestSelectLogical(entry: LogicalEntry) {
    if (await confirmDiscardChanges("Switching entries", "Discard and switch")) selectLogical(entry);
  }

  /** Second line under an entry name in the sidebar — also surfaced in
   *  full via the row tooltip, since the sidebar width truncates it. */
  function entryMetaLine(entry: LogicalEntry): string {
    const detail = entry.database !== "infoic"
      ? "logic vectors"
      : `${entry.sections.length} programmer section${entry.sections.length === 1 ? "" : "s"}`;
    return `${entry.group} · ${detail}`;
  }

  /** Arrow-key movement in the entries sidebar: moves DOM focus between
   *  the row buttons without activating anything — activation loads an
   *  entry into the editor (possibly through the unsaved-changes guard),
   *  so it stays a deliberate Enter/click. Checkboxes are skipped: from
   *  any control of row `index`, arrows land on the next row's button. */
  function keydownEntryRow(e: KeyboardEvent, index: number) {
    const len = logicalEntries.length;
    let target = -1;
    if (e.key === "ArrowDown") target = moveIndex(len, index, 1);
    else if (e.key === "ArrowUp") target = moveIndex(len, index, -1);
    else if (e.key === "Home") target = boundaryIndex(len, false);
    else if (e.key === "End") target = boundaryIndex(len, true);
    else return;
    e.preventDefault();
    if (target < 0 || target === index) return;
    modalEl?.querySelector<HTMLButtonElement>(`[data-entry-index="${target}"]`)?.focus();
  }

  async function loadEntries() {
    const [result, suggestions] = await Promise.all([
      listCustomEntries(),
      listManufacturerSuggestions().catch(() => [] as string[]),
    ]);
    entries = result.entries;
    fileWarnings = result.warnings;
    overlayPath = result.infoic_path;
    logicOverlayPath = result.logicic_path;
    groupSuggestions = suggestions;
  }

  async function rankDonors() {
    const seq = ++donorRequestSeq;
    const q = donorQuery.trim();
    if (!q) {
      donors = [];
      donorLoading = false;
      return;
    }
    donorLoading = true;
    try {
      const ranked = await rankUnifiedDonors(q, 12);
      if (seq !== donorRequestSeq || q !== donorQuery.trim()) return;
      donors = ranked;
    } catch (e) {
      if (seq === donorRequestSeq) errors = [String(e)];
    } finally {
      if (seq === donorRequestSeq) donorLoading = false;
    }
  }

  async function chooseDonor(d: CustomDonor) {
    if (donorIsLogic(d) && !(await confirmLogicVectorReplacement())) return;
    donor = d;
    donorQuery = d.name;
    if (!group.trim()) group = d.manufacturer;
    errors = [];
    if (!donorIsLogic(d)) {
      entryKind = "memory";
      const available = d.sections.map((s) => s.section);
      sections = sections.filter((s) => available.includes(s));
      if (sections.length === 0 && available.length > 0) sections = [available[0]];
      return;
    }
    entryKind = "logic";
    sections = [];
    logicDonorLoading = true;
    try {
      const details = await getLogicChipDonorDetails(d.name);
      logicVoltage = details.voltage;
      logicPins = details.pins;
      logicRows = details.vectors.map(parseVectorRow);
      if (logicRows.length === 0) logicRows = blankLogicRows(details.pins);
      logicPinTypes = inferLogicPinTypes(logicRows, details.pins);
      logicHistoryEpoch++;
      markLogicVectorClean();
    } catch (e) {
      errors = [String(e)];
    } finally {
      logicDonorLoading = false;
    }
  }

  function overridesFromSpans(rows: CustomEntry[]): Record<string, string> {
    const out: Record<string, string> = {};
    for (const [key] of PARAMS) {
      for (const row of rows) {
        const match = row.span.match(new RegExp(`${key}="([^"]*)"`));
        if (match) {
          out[key] = match[1];
          break;
        }
      }
    }
    return out;
  }

  function logicalEntryIsLogic(entry: LogicalEntry): boolean {
    return entry.rows.some((row) => row.database === "logicic");
  }

  function logicalEntryAliases(entry: LogicalEntry): string[] {
    return [...new Set(entry.rows.flatMap((row) => (spanAttr(row.span, "name") ?? row.name).split(",").map((alias) => alias.trim().toLowerCase())))];
  }

  function selectLogical(entry: LogicalEntry) {
    mode = "update";
    vectorTableExpanded = false;
    originalName = entry.name;
    name = entry.name;
    group = entry.group;
    chipId = entry.chipId;
    note = entry.note;
    donorQuery = entry.donor;
    donor = null;
    const logicRow = logicalEntryIsLogic(entry) ? entry.rows.find((row) => row.database === "logicic") : undefined;
    entryKind = logicRow ? "logic" : "memory";
    if (logicRow) {
      sections = [];
      overrides = {};
      logicVoltage = spanAttr(logicRow.span, "voltage") || "5V";
      logicPins = parseInt(spanAttr(logicRow.span, "pins") || "14", 10) || 14;
      logicRows = parseVectorRowsFromSpan(logicRow.span);
      if (logicRows.length === 0) logicRows = blankLogicRows(logicPins);
      logicPinTypes = inferLogicPinTypes(logicRows, logicPins);
      logicHistoryEpoch++;
      markLogicVectorClean();
    } else {
      sections = entry.sections.filter((s) => CUSTOM_SECTIONS.includes(s as any));
      overrides = overridesFromSpans(entry.rows);
      resetLogicForm();
    }
    errors = [];
    warnings = [];
    status = "";
    markFormClean();
    if (entry.donor) void rankDonors();
  }

  function formInput(): ChipFormInput {
    return {
      donorName: donor?.name ?? donorQuery.trim(),
      originalName,
      sections,
      group: group.trim(),
      name: name.trim(),
      chipId: chipId.trim() ? chipId.trim() : mode === "update" ? "" : null,
      note: note.trim() ? note.trim() : mode === "update" ? "" : null,
      attrs: PARAMS
        .map(([key]) => ({ key, value: (overrides[key] ?? "").trim() }))
        .filter((a) => a.value.length > 0),
    };
  }

  function logicInput() {
    return {
      group: group.trim(),
      name: name.trim(),
      voltage: logicVoltage.trim() || "5V",
      pins: logicPins,
      note: note.trim() ? note.trim() : mode === "update" ? "" : null,
      vectors: vectorRowsToWire(logicRows),
    };
  }

  function validateLogicNow(): boolean {
    errors = [];
    warnings = [];
    if (!logicPins || logicPins < 4 || logicPins > 64) errors.push("Pin count must be between 4 and 64.");
    if (!["1.8V", "2.5V", "3.3V", "5V"].includes(logicVoltage.trim())) errors.push("Logic test voltage must be one of 1.8V, 2.5V, 3.3V, or 5V.");
    if (logicRows.length === 0) errors.push("At least one vector row is required.");
    if (logicRows.some((row) => row.length !== logicPins)) errors.push("Every vector row must match the entry pin count.");
    for (let c = 0; c < logicPins; c++) {
      const syms = logicRows.map((row) => (row[c] ?? "").toUpperCase());
      if (syms.some((x) => !"01LHCXZGV".includes(x) || x.length !== 1)) errors.push(`Pin ${c + 1}: vector symbols must be one of 0 1 L H C X Z G V.`);
      if (syms.some((x) => !validLogicSymbolForRole(logicPinTypes[c], x))) errors.push(`Pin ${c + 1}: one or more cells conflict with its selected pin role.`);
      if (syms.includes("G") && syms.some((x) => x !== "G" && x !== "X")) errors.push(`Pin ${c + 1}: GND columns cannot mix G with other symbols.`);
      if (syms.includes("V") && syms.some((x) => x !== "V" && x !== "X")) errors.push(`Pin ${c + 1}: VCC columns cannot mix V with other symbols.`);
    }
    const flat = logicRows.flat().map((x) => x.toUpperCase());
    if (!flat.includes("G")) warnings.push("No G pin appears in the vector data.");
    if (!flat.includes("V")) warnings.push("No VCC pin appears in the vector data.");
    return errors.length === 0;
  }

  async function validateNow(silent = true): Promise<boolean> {
    if (!name.trim() || !group.trim()) return false;
    if (entryKind === "logic") return validateLogicNow();
    if (sections.length === 0) return false;
    if (mode === "clone" && !donor) return false;
    validating = true;
    try {
      const result = await validateCustomChip(mode, formInput());
      errors = result.errors;
      warnings = result.warnings;
      return result.valid;
    } catch (e) {
      if (!silent) errors = [String(e)];
      return false;
    } finally {
      validating = false;
    }
  }

  async function readInsertedChipId() {
    readingChipId = true;
    errors = [];
    try {
      const target = mode === "clone" ? donor?.name : originalName;
      if (!target) {
        errors = ["Choose a device to copy from before reading the inserted chip ID."];
        return;
      }
      // The ID command needs a transaction template. Use the donor for a new
      // clone, or the existing overlay entry when editing one.
      await selectDeviceStore(target);
      const result = await doChipId("zif", true);
      if (result) chipId = result.id;
    } catch (e) {
      errors = [String(e)];
    } finally {
      readingChipId = false;
    }
  }

  async function save() {
    saving = true;
    errors = [];
    warnings = [];
    status = "";
    try {
      if (!(await validateNow(false))) {
        if (errors.length === 0) errors = ["Fix the highlighted form errors before saving."];
        return;
      }
      if (entryKind === "logic") {
        const input = logicInput();
        const result =
          mode === "clone"
            ? donor
              ? await cloneLogicChip({ donorName: donor.name, ...input })
              : await createLogicChip(input)
            : await updateLogicChip(originalName, input);
        mode = "update";
        originalName = result.entries[0]?.name ?? input.name;
        warnings = result.warnings;
        status = `Saved '${input.group} :: ${input.name}' (${result.entries.length} logic entr${result.entries.length === 1 ? "y" : "ies"} written).`;
        await deselectDevice();
        await loadEntries();
        markFormClean();
        markLogicVectorClean();
        return;
      }
      const input = formInput();
      const result = mode === "clone"
        ? await cloneCustomChip(input)
        : await updateCustomChip(originalName, input);
      warnings = result.warnings;
      status = `${mode === "clone" ? "Created" : "Updated"} ${result.entries.length} section entr${result.entries.length === 1 ? "y" : "ies"}${result.backup ? `; malformed original backed up` : ""}`;
      await deselectDevice();
      await loadEntries();
      if (result.entries[0]) {
        mode = "update";
        originalName = result.entries[0].name;
      }
      markFormClean();
    } catch (e) {
      errors = [String(e)];
    } finally {
      saving = false;
    }
  }

  function duplicateLogicEntry() {
    if (mode !== "update" || entryKind !== "logic") return;
    const primary = name.split(",")[0]?.trim() || name.trim();
    mode = "clone";
    originalName = "";
    donor = null;
    donorQuery = "";
    name = `${primary}-COPY`;
    errors = [];
    warnings = [];
    status = "Duplicating the loaded logic entry — edit the name, then Create entry.";
  }

  async function removeEntry() {
    const confirmed = await requestConfirmation(
      "Delete custom entry?",
      `Delete the custom entry '${originalName}'? This removes it from your overlay file; built-in devices are not affected.`,
      "Delete entry",
    );
    if (!confirmed) return;
    saving = true;
    errors = [];
    try {
      const result = await deleteCustomChip(originalName, entryKind === "logic" ? "logicic" : "infoic");
      warnings = result.warnings;
      const message = `Deleted ${result.removed} entr${result.removed === 1 ? "y" : "ies"}`;
      await deselectDevice();
      await loadEntries();
      resetClone(name);
      status = message;
    } catch (e) {
      errors = [String(e)];
    } finally {
      saving = false;
    }
  }

  function toggleSection(section: string) {
    sections = sections.includes(section)
      ? sections.filter((s) => s !== section)
      : [...sections, section].sort((a, b) => CUSTOM_SECTIONS.indexOf(a as any) - CUSTOM_SECTIONS.indexOf(b as any));
  }

  // ── Import/export sharing ─────────────────────────────────────────────

  type ImportRow = {
    name: string;
    group: string;
    donor: string;
    sections: string[];
    errors: string[];
    warnings: string[];
  };

  let importRows = $derived.by((): ImportRow[] => {
    if (!importPreview) return [];
    const map = new Map<string, ImportRow>();
    for (const entry of importPreview.entries) {
      const key = entry.name.toLowerCase();
      const cur = map.get(key) ?? {
        name: entry.name,
        group: entry.group,
        donor: entry.donor ?? "",
        sections: [],
        errors: [],
        warnings: [],
      };
      if (!cur.sections.includes(entry.section)) cur.sections.push(entry.section);
      for (const e of entry.errors) if (!cur.errors.includes(e)) cur.errors.push(e);
      for (const w of entry.warnings) if (!cur.warnings.includes(w)) cur.warnings.push(w);
      map.set(key, cur);
    }
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
  });

  let importableCount = $derived(
    importRows.filter((r) => r.errors.length === 0 && importSelection.has(r.name.toLowerCase())).length,
  );

  function toggleExportSelect(key: string) {
    const next = new Set(exportSelection);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    exportSelection = next;
  }

  async function exportSelected() {
    if (exportSelection.size === 0) return;
    const path = await pickSaveFile("Export custom entries", "custom-entries.xml", [
      { name: "Custom entry export", extensions: ["xml"] },
    ]);
    if (!path) return;
    exporting = true;
    errors = [];
    status = "";
    try {
      // Unit-separator prefixes keep the memory and logic namespaces distinct:
      // both overlays may legitimately contain the same device name.
      const names = logicalEntries
        .filter((e) => exportSelection.has(`${e.database}:${e.name.toLowerCase()}`))
        .map((e) => `${e.database}\u001f${e.name}`);
      const deduped = [...new Set(names)];
      const result = await exportCustomEntries(deduped, path);
      status = `Exported ${result.exported.length} entr${result.exported.length === 1 ? "y" : "ies"} to ${result.files.join(" and ")}`;
      exportSelection = new Set();
    } catch (e) {
      errors = [String(e)];
    } finally {
      exporting = false;
    }
  }

  async function startImport() {
    const path = await pickOpenFile("Import custom entries");
    if (!path) return;
    cancelImport();
    errors = [];
    status = "";
    try {
      const preview = await previewCustomImport(path);
      importPreview = preview;
      importPath = path;
      importSelection = new Set(
        preview.entries
          .filter((e) => e.errors.length === 0)
          .map((e) => e.name.toLowerCase()),
      );
    } catch (e) {
      errors = [String(e)];
    }
  }

  function cancelImport() {
    importPreview = null;
    importPath = "";
    importSelection = new Set();
  }

  function toggleImportEntry(key: string) {
    const next = new Set(importSelection);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    importSelection = next;
  }

  async function confirmImport() {
    if (!importPreview || importableCount === 0) return;
    importing = true;
    errors = [];
    try {
      const names = importRows
        .filter((r) => r.errors.length === 0 && importSelection.has(r.name.toLowerCase()))
        .map((r) => r.name);
      const result = await importCustomEntries(importPath, names);
      warnings = result.warnings;
      status = `Imported ${result.imported.length} entr${result.imported.length === 1 ? "y" : "ies"}${result.backup ? "; malformed original backed up" : ""}`;
      cancelImport();
      await deselectDevice();
      await loadEntries();
    } catch (e) {
      errors = [String(e)];
    } finally {
      importing = false;
    }
  }

  $effect(() => {
    const handler = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (e.defaultPrevented) return;
        e.preventDefault();
        if (activeConfirmation) settleConfirmation(false);
        else if (showHelp) showHelp = false;
        else if (importPreview) cancelImport();
        else if (vectorFocusActive) vectorTableExpanded = false;
        else void requestClose();
      }
    };
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  });

  let rankTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    const q = donorQuery;
    if (rankTimer) clearTimeout(rankTimer);
    rankTimer = setTimeout(() => void rankDonors(), 300);
    return () => { if (rankTimer) clearTimeout(rankTimer); };
  });

  let validateTimer: ReturnType<typeof setTimeout> | null = null;
  $effect(() => {
    void name; void group; void chipId; void note; void sections; void overrides; void donor; void entryKind; void logicRows; void logicPins; void logicVoltage; void logicPinTypes;
    if (validateTimer) clearTimeout(validateTimer);
    validateTimer = setTimeout(() => void validateNow(), 700);
    return () => { if (validateTimer) clearTimeout(validateTimer); };
  });

  onMount(async () => {
    loading = true;
    if (initialName) {
      donorQuery = initialName;
      name = initialName;
    }
    try {
      await loadEntries();
      if (initialName) {
        const wanted = initialName.trim().toLowerCase();
        const existing = logicalEntries.find((entry) => logicalEntryAliases(entry).includes(wanted));
        if (existing) selectLogical(existing);
      }
      await rankDonors();
      markFormClean();
    } catch (e) {
      errors = [String(e)];
    } finally {
      if (formBaselineSnapshot === null) markFormClean();
      loading = false;
    }
  });
</script>

<div class="custom-modal-backdrop" role="presentation" onmousedown={editorBackdrop.onmousedown} onmouseup={editorBackdrop.onmouseup}>
  <div class="custom-modal" bind:this={modalEl} style={customModalStyle} role="dialog" aria-modal="true" aria-label="Custom device entry editor">
    <div class="flex items-center justify-between px-4 py-3 border-b border-surface-200-800">
      <div>
        <h2 class="text-base font-semibold">Custom Device Entries</h2>
        <p class="text-xs opacity-60">Create memory chip variants or custom logic test-vector entries</p>
      </div>
      <div class="flex items-center gap-2">
        <button class="btn preset-tonal text-xs px-2 py-1" onclick={() => showHelp = true} title="Custom device entry help">?</button>
        <button class="text-lg opacity-60 hover:opacity-100 px-2" onclick={() => void requestClose()} title="Close">✕</button>
      </div>
    </div>

    {#if loading}
      <div class="p-8 text-sm opacity-60">Loading custom entries…</div>
    {:else}
      <div class="editor-body" class:vector-focus={vectorFocusActive}>
        {#if !vectorFocusActive}
        <aside class="entry-list">
          <button class="btn preset-tonal text-xs w-full py-2" onclick={() => void requestResetClone(initialName)}>+ New custom entry</button>
          <div class="flex gap-2 mt-2">
            <button class="btn preset-tonal text-xs flex-1 py-1" disabled={exporting} onclick={startImport} title="Import entries shared by another user">Import…</button>
            <button class="btn preset-tonal text-xs flex-1 py-1" disabled={exporting || exportSelection.size === 0} onclick={exportSelected} title={exportSelection.size === 0 ? "Tick entries below to export them" : "Export ticked entries as a shareable file"}>
              {exporting ? "Exporting…" : exportSelection.size > 0 ? `Export (${exportSelection.size})…` : "Export…"}
            </button>
          </div>
          <div class="text-xs font-semibold uppercase tracking-wide opacity-60 mt-3 mb-1">Custom entries</div>
          {#if logicalEntries.length === 0}
            <p class="text-xs opacity-50 py-3">No custom entries yet.</p>
          {:else}
            {#each logicalEntries as entry, i (entry.database + entry.name)}
              {@const key = `${entry.database}:${entry.name.toLowerCase()}`}
              <div class="entry-item">
                <input
                  type="checkbox"
                  class="entry-check"
                  checked={exportSelection.has(key)}
                  onchange={() => toggleExportSelect(key)}
                  onkeydown={(e) => keydownEntryRow(e, i)}
                  title="Select for export"
                />
                <button
                  class="entry-row {mode === 'update' && originalName === entry.name && (entryKind === 'logic') === logicalEntryIsLogic(entry) ? 'entry-row-active' : ''}"
                  data-entry-index={i}
                  onclick={() => void requestSelectLogical(entry)}
                  onkeydown={(e) => keydownEntryRow(e, i)}
                  title={`Edit ${entry.name} — ${entryMetaLine(entry)}`}
                >
                  <span class="entry-name font-mono text-xs font-semibold">{entry.name}</span>
                  <span class="text-[11px] opacity-70 truncate">{entryMetaLine(entry)}</span>
                </button>
              </div>
            {/each}
          {/if}
          {#if overlayPath || logicOverlayPath}
            <div class="mt-auto min-w-0 pt-3 text-[11px] opacity-60">
              <div class="flex items-center gap-1.5">
                <span class="shrink-0 font-semibold">Overlay files</span>
                <button
                  class="ml-auto shrink-0 opacity-70 hover:opacity-100 transition-opacity"
                  onclick={() => openCustomOverlayDir()}
                  title="Open overlay folder"
                >
                  <svg xmlns="http://www.w3.org/2000/svg" class="h-3.5 w-3.5" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                    <path stroke-linecap="round" stroke-linejoin="round" d="M5 19a2 2 0 01-2-2V7a2 2 0 012-2h4l2 2h4a2 2 0 012 2v1M5 19h14a2 2 0 002-2v-5a2 2 0 00-2-2H9a2 2 0 00-2 2v5a2 2 0 01-2 2z" />
                  </svg>
                </button>
              </div>
              {#if overlayPath}<div class="break-all mt-1"><span class="font-semibold">Memory:</span> {overlayPath}</div>{/if}
              {#if logicOverlayPath}<div class="break-all mt-1"><span class="font-semibold">Logic:</span> {logicOverlayPath}</div>{/if}
            </div>
          {/if}
        </aside>
        {/if}

        <div class="editor-right">
          <main class="editor-main" class:vector-focus-main={vectorFocusActive}>
          {#if importPreview}
            <div class="text-sm font-semibold">Import preview ({importPreview.database}) — {importPath.split(/[\\/]/).pop()}</div>
            <p class="text-[13px] opacity-75 mt-1 leading-relaxed">
              Entries with errors cannot be imported. Untick any entries you do not want —
              imported entries appear in the list on the left alongside any you created yourself.
            </p>
            <div class="import-box mt-2">
              {#each importRows as row (row.name.toLowerCase())}
                {@const key = row.name.toLowerCase()}
                {@const broken = row.errors.length > 0}
                <label class="import-row {broken ? 'import-row-broken' : ''}">
                  <input type="checkbox" disabled={broken} checked={importSelection.has(key)} onchange={() => toggleImportEntry(key)} />
                  <div class="min-w-0 flex-1">
                    <div class="flex items-center gap-2 flex-wrap">
                      <span class="font-mono text-sm font-semibold">{row.name}</span>
                      <span class="text-[13px] opacity-70">{row.group} · {row.sections.join(", ")}{row.donor ? ` · from ${row.donor}` : ""}</span>
                      {#if broken}
                        <span class="import-badge import-badge-error">cannot import</span>
                      {:else if row.warnings.length > 0}
                        <span class="import-badge import-badge-warn">{row.warnings.some((w) => w.includes("shadows built-in")) ? "overrides built-in" : "warning"}</span>
                      {/if}
                    </div>
                    {#each row.errors as e}<div class="text-[13px] import-error-text">{e}</div>{/each}
                    {#each row.warnings as w}<div class="text-[13px] import-warn-text">{w}</div>{/each}
                  </div>
                </label>
              {/each}
            </div>

            {#if errors.length > 0}
              <div class="notice error">{#each errors as e}<div>{e}</div>{/each}</div>
            {/if}

          {:else}
          {#if !vectorFocusActive}
          {#if fileWarnings.length > 0}
            <div class="notice caution">{#each fileWarnings as w}<div>{w}</div>{/each}</div>
          {/if}

          {#if mode === 'clone'}
            <div class="flex items-center gap-2 mb-3 text-xs">
              <span id="custom-entry-kind-label" class="font-semibold">Entry type</span>
              <Segment
                value={entryKind}
                onValueChange={onEntryKindChange}
                name="custom-entry-kind"
                labelledby="custom-entry-kind-label"
                padding="p-0.5"
                gap="gap-0.5"
                rounded="rounded"
                indicatorRounded="rounded"
                classes="entry-kind-segment"
              >
                <Segment.Item value="memory" classes="entry-kind-segment-item">Memory device</Segment.Item>
                <Segment.Item value="logic" classes="entry-kind-segment-item">Logic test vectors</Segment.Item>
              </Segment>
            </div>
          {/if}
          <div class={entryKind === 'logic' ? "grid grid-cols-1 md:grid-cols-4 gap-3" : "grid grid-cols-1 md:grid-cols-2 gap-3"}>
            <label class={entryKind === 'logic' ? "field md:col-span-4" : "field md:col-span-2"}>
              <span>Copy from device{entryKind === 'logic' ? ' (optional)' : ''}</span>
              <input
                value={donorQuery}
                disabled={mode === 'update'}
                placeholder="Start typing a similar supported device…"
                oninput={(e) => {
                  donorQuery = e.currentTarget.value;
                  if (donor && donor.name !== donorQuery.trim()) donor = null;
                }}
              />
              {#if mode === 'update'}<small>The source device is fixed after creation.</small>{:else if entryKind === 'logic'}<small>Logic entries may also be created from scratch; donor vectors provide a useful starting point.</small>{/if}
            </label>

            {#if mode === 'clone'}
              <div class={entryKind === 'logic' ? "md:col-span-4 donor-box" : "md:col-span-2 donor-box"} aria-busy={donorLoading}>
                {#if donors.length > 0}
                  {#each donors as d (d.name)}
                    {@const query = donorQuery.trim().toUpperCase()}
                    {@const queryBase = query.split('@')[0]}
                    {@const donorName = d.name.toUpperCase()}
                    {@const donorBase = donorName.split('@')[0]}
                    <button class="donor-row {donor?.name === d.name ? 'donor-active' : ''}" onclick={() => void chooseDonor(d)}>
                      <span class="font-mono text-xs font-semibold">{d.name}</span>
                      {#if donorIsLogic(d)}<span class="donor-badge donor-badge-logic">logic vectors</span>{/if}
                      {#if donorName === query}
                        <span class="donor-badge">exact name</span>
                      {:else if donorBase === queryBase}
                        <span class="donor-badge">package variant</span>
                      {/if}
                      <span class="ml-auto text-xs opacity-60">{d.manufacturer}</span>
                    </button>
                  {/each}
                  {#if donorLoading}
                    <div class="donor-status">Updating…</div>
                  {/if}
                {:else if donorLoading}
                  <div class="donor-empty">Finding similar devices…</div>
                {:else}
                  <div class="donor-empty">No similar supported device found. Memory entries require a donor; logic vector entries can still be created from scratch.</div>
                {/if}
              </div>
            {/if}

            <label class={entryKind === 'logic' ? "field md:col-span-2" : "field"}>
              <span>Custom device name / aliases</span>
              <input bind:value={name} placeholder="e.g. XM25QH32B, XM25QH32B-ALT" title="These names are saved on your custom entry and used in device search." />
              <small>First name is primary; additional comma-separated names are aliases.</small>
            </label>
            <label class={entryKind === 'logic' ? "field md:col-span-2" : "field"}>
              <span>Manufacturer / group</span>
              <input bind:value={group} placeholder="XMC" list="manufacturer-group-suggestions" />
              <datalist id="manufacturer-group-suggestions">
                {#each groupSuggestions as suggestion}
                  <option value={suggestion}></option>
                {/each}
              </datalist>
            </label>
            {#if entryKind === 'memory'}
            <label class="field">
              <span>Expected chip ID</span>
              <div class="flex items-center gap-2">
                <input class="flex-1 min-w-0" bind:value={chipId} placeholder="0x00000000 until measured" />
                <span title={mode === "clone" && !donor ? "Choose a device to copy from first" : "Measure the chip ID of the inserted device and fill this field"}>
                  <button type="button" class="btn preset-tonal text-xs px-2 py-1 whitespace-nowrap" disabled={readingChipId || (mode === "clone" && !donor)} onclick={readInsertedChipId}>{readingChipId ? "Reading…" : "Read ID"}</button>
                </span>
              </div>
              <small>Hex, 0x prefix optional. Blank saves zero.</small>
            </label>
            {/if}
            {#if entryKind === 'logic'}
              <label class="field">
                <span>Test voltage</span>
                <select bind:value={logicVoltage}>
                  <option value="1.8V">1.8V</option>
                  <option value="2.5V">2.5V</option>
                  <option value="3.3V">3.3V</option>
                  <option value="5V">5V</option>
                </select>
              </label>
              <label class="field">
                <span>Pin count</span>
                <input type="number" min="4" max="64" bind:value={logicPins} />
              </label>
            {/if}
            <label class={entryKind === 'logic' ? "field md:col-span-2" : "field"}>
              <span>Note</span>
              <input bind:value={note} placeholder="Second-source part, board reference…" />
            </label>
          </div>

          {#if entryKind === 'memory'}
          <div class="mt-3">
            <div class="text-xs font-semibold mb-1">Supported programmer families</div>
            <div class="flex flex-wrap gap-3">
              {#each CUSTOM_SECTIONS as section}
                {@const available = mode === 'update' || donorSectionNames.size === 0 || donorSectionNames.has(section)}
                <label class="flex items-center gap-2 text-xs {available ? '' : 'opacity-40'}" title={available ? '' : 'The selected device is not supported on this programmer family'}>
                  <input type="checkbox" checked={sections.includes(section)} disabled={!available} onchange={() => toggleSection(section)} />
                  {SECTION_LABELS[section]} <span class="opacity-50">({section})</span>
                </label>
              {/each}
            </div>
          </div>

          {/if}

          {#if donor && entryKind === 'memory'}
            <div class="notice info">
              Selected device summary: {capacityText}, {primarySection?.pin_count ?? "?"} pins, {voltageText},
              protocol 0x{(primarySection?.protocol_id ?? 0).toString(16)},
              {summarySections.length} selected section{summarySections.length === 1 ? "" : "s"}.
              Protocol, pin routing, package, flags, and unknown attributes are copied unchanged.
            </div>
          {/if}

          {#if mode === 'clone' && donor && entryKind === 'logic'}
            <div class="notice info">
              Logic donor selected: {logicPins} pins at {logicVoltage}, {logicRows.length} vector row{logicRows.length === 1 ? "" : "s"} loaded for editing. Change any output cells to X to relax implementation-specific measurements.
            </div>
          {/if}
          {/if}

          {#if entryKind === 'logic'}
            {#if logicDonorLoading}
              <div class="notice info">Loading donor vectors…</div>
            {/if}
            <LogicVectorEditor bind:rows={logicRows} bind:pinTypes={logicPinTypes} bind:expanded={vectorTableExpanded} pins={logicPins} voltage={logicVoltage} disabled={saving} historyKey={logicHistoryKey} />
          {:else}
          <div class="mt-3 border border-surface-200-800 rounded">
            <button class="w-full text-left px-3 py-2 text-xs font-semibold" onclick={() => showAdvanced = !showAdvanced}>
              {showAdvanced ? "▾" : "▸"} Parameter overrides <span class="font-normal opacity-60">(empty fields {mode === "update" ? "keep their current values" : "copy from the selected device"})</span>
            </button>
            {#if showAdvanced}
              <div class="grid grid-cols-1 md:grid-cols-2 gap-2 p-3 border-t border-surface-200-800">
                {#each PARAMS as [key, label]}
                  {@const nandOnly = NAND_ONLY_PARAMS.has(key)}
                  {@const isNandDonor = primarySection?.chip_type === 6 || primarySection?.chip_type === 7}
                  {#if !nandOnly || isNandDonor || (overrides[key] ?? "") !== ""}
                    <label class="field compact">
                      <span>{label}</span>
                      <input value={overrides[key] ?? ""} oninput={(e) => overrides = { ...overrides, [key]: e.currentTarget.value }} placeholder="decimal or 0x hex" />
                    </label>
                  {/if}
                {/each}
                <p class="text-[11px] opacity-60 md:col-span-2">
                  Voltage encodings are model-specific. The packed voltages field is exposed only for expert use;
                  incorrect values can select incorrect programming voltages.
                </p>
              </div>
            {/if}
          </div>
          {/if}

          {/if}
          </main>
          <div class="editor-footer">
            {#if errors.length > 0 || warnings.length > 0 || status}
              <div class="editor-notices">
                {#if errors.length > 0}
                  <div class="notice error">{#each errors as e}<div>{e}</div>{/each}</div>
                {/if}
                {#if warnings.length > 0}
                  <div class="notice caution">{#each warnings as w}<div>{w}</div>{/each}</div>
                {/if}
                {#if status}
                  <div class="notice success">{status}</div>
                {/if}
              </div>
            {/if}
            <div class="editor-actions">
            {#if importPreview}
              <button class="btn preset-filled-primary-500 text-sm px-4 py-2" disabled={importing || importableCount === 0} onclick={confirmImport}>
                {importing ? "Importing…" : `Import ${importableCount} entr${importableCount === 1 ? "y" : "ies"}`}
              </button>
              <button class="btn preset-tonal text-sm px-3 py-2 ml-auto" disabled={importing} onclick={cancelImport}>Cancel</button>
            {:else}
              <button class="btn preset-filled-primary-500 text-sm px-4 py-2" disabled={!canSave} onclick={save}>
                {saving ? "Saving…" : validating ? "Validating…" : mode === 'clone' ? "Create entry" : "Save changes"}
              </button>
              {#if mode === 'update'}
                {#if entryKind === 'logic'}
                  <button class="btn preset-tonal text-sm px-3 py-2" disabled={saving} onclick={duplicateLogicEntry}>
                    Copy entry
                  </button>
                {/if}
                <button class="btn preset-tonal-error text-sm px-3 py-2" disabled={saving} onclick={removeEntry}>
                  Delete entry
                </button>
              {/if}
              <button class="btn preset-tonal text-sm px-3 py-2 ml-auto" onclick={() => void requestClose()}>Close</button>
            {/if}
            </div>
          </div>
        </div>
      </div>
    {/if}

    <button
      type="button"
      class="modal-resize-handle"
      aria-label="Resize custom device entries editor. Drag or use arrow keys. Press Enter to restore the default size."
      title="Drag to resize. Arrow keys resize (Shift for larger steps); Enter, Space, or double-click restores the default size."
      onpointerdown={startCustomEditorResize}
      onpointermove={moveCustomEditorResize}
      onpointerup={endCustomEditorResize}
      onpointercancel={endCustomEditorResize}
      onclick={clickCustomEditorResize}
      onkeydown={keydownCustomEditorResize}
    >
      <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
        <path d="M13 3 3 13" />
        <path d="M13 8 8 13" />
        <path d="M13 13h.01" />
      </svg>
    </button>

    {#if showHelp}
      <div class="help-backdrop" onmousedown={editorHelpBackdrop.onmousedown} onmouseup={editorHelpBackdrop.onmouseup} role="presentation">
        <div class="help-modal">
          <div class="flex justify-between items-center mb-3">
            <h3 class="font-semibold">About custom device entries</h3>
            <button onclick={() => showHelp = false} class="opacity-60 hover:opacity-100">✕</button>
          </div>
          <div class="space-y-3 text-xs leading-relaxed opacity-85">
            <p>Custom device entries are personal database records. <strong>Memory devices</strong> describe variants that reuse the programming method and pinout of a supported device; they cannot make the programmer support a different chip family. <strong>Logic entries</strong> are test-vector tables for logic ICs and can be created from scratch or copied from a pin-compatible donor.</p>
            <p><strong>Choose memory donors carefully.</strong> Suggestions are ordered by name, memory family, capacity, and package similarity — not by compatibility confidence. Package, pin count, memory class, and capacity should match. Programming settings, pin routing, package flags, and unknown attributes copy unchanged. Start with the expected chip ID zero, perform a careful program/read test, then record the real ID.</p>
            <p><strong>Logic entries are the vectors.</strong> Cloning is useful for second-source parts and for relaxing implementation-specific outputs with X. Vector rows execute in order without a reset between rows, and the full sequence runs twice for output pull-up/pull-down measurement. Keyboard edits, paste, row/column operations, and pin-role changes can be undone with Ctrl+Z and redone with Ctrl+Y or Ctrl+Shift+Z. Use the in-editor test button to iterate before saving. After a test, mismatches are marked directly in the vector table: Expected remains the editing view, while Measured is a read-only inspection view showing measured low, high, high-impedance (Z), or indeterminate (!) output states. Copied results follow the active view; a trailing `-` marks a mismatch.</p>
            <p><strong>Vector-table focus mode.</strong> The diagonal-arrow button at the end of the vector toolbar hides entry navigation, metadata fields, and pin definitions so the table can use the available modal width and height. Vector editing, validation, clipboard, undo/redo, and hardware-test controls remain visible; selection, zoom, undo history, and test results are preserved. Use the button or Escape to return to the normal layout — Escape leaves focus mode before it closes the editor.</p>
            <p><strong>Editor size is adjustable.</strong> Drag the bottom-right grip to resize the modal; the size is remembered across editor sessions and application restarts. Focus the grip and use arrow keys for keyboard resizing (Shift for larger steps). Enter, Space, or double-click restores the adaptive default, as does Settings → Reset layout &amp; font size.</p>
            <p><strong>Unsaved changes are protected.</strong> Closing the editor, switching entries, starting a new entry, or replacing edited vectors with a donor opens an in-app confirmation with explicit Cancel and destructive-action buttons before discarding persistable changes. Escape cancels that confirmation without closing the editor. Pin-role choices are validation aids rather than saved XML data; vector symbols themselves are what the entry stores.</p>
            <p><strong>Using an existing name creates an override.</strong> If a custom entry uses the same name or alias as a built-in device, the custom version takes precedence; the built-in device remains unchanged underneath.</p>
            <p>Your entries live in personal overlay files — custom-infoic.xml for memory devices, custom-logicic.xml for logic vectors — in the per-user data directory. Exact paths are shown at the bottom of the entries list. They merge over whichever built-in database is active, so database updates never overwrite them. Writes are atomic; malformed hand-edits are backed up before modification.</p>
            <p><strong>Sharing entries.</strong> Tick entries in the list and use Export to write shareable overlay files. Import validates before writing: collisions with existing custom entries are refused, while built-in overrides and references to unknown source devices are flagged for confirmation.</p>
          </div>
        </div>
      </div>
    {/if}

    <ConfirmDialog
      open={activeConfirmation !== null}
      title={activeConfirmation?.title ?? ""}
      message={activeConfirmation?.message ?? ""}
      confirmLabel={activeConfirmation?.confirmLabel ?? "Confirm"}
      onConfirm={() => settleConfirmation(true)}
      onCancel={() => settleConfirmation(false)}
    />
  </div>
</div>

<style>
  .custom-modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(0, 0, 0, 0.45);
    padding: 20px;
  }
  .custom-modal {
    position: relative;
    width: min(1280px, 100%);
    height: min(880px, 100%);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    border-radius: 8px;
    border: 1px solid var(--modal-border-color);
    background: var(--bg-color);
    color: var(--modal-text-color);
    box-shadow: 0 10px 32px rgba(0, 0, 0, 0.35);
  }
  .modal-resize-handle {
    position: absolute;
    right: 2px;
    bottom: 2px;
    z-index: 4;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    appearance: none;
    background: transparent;
    color: var(--modal-text-color);
    opacity: 0.42;
    cursor: nwse-resize;
    touch-action: none;
  }
  .modal-resize-handle:hover, .modal-resize-handle:focus-visible {
    opacity: 0.85;
  }
  .modal-resize-handle:focus-visible {
    outline: 2px solid var(--color-primary-500, #3b82f6);
    outline-offset: 1px;
    border-radius: 3px;
  }
  .modal-resize-handle svg {
    display: block;
    width: 16px;
    height: 16px;
    margin-left: 2px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
  }
  .editor-body {
    min-height: 0;
    flex: 1;
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
  }
  .editor-body.vector-focus {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  .entry-list {
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px;
    border-right: 1px solid var(--modal-border-color);
  }
  .entry-row {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    width: 100%;
    padding: 6px 8px;
    border-radius: 5px;
    text-align: left;
  }
  .entry-row:hover:not(:disabled), .entry-row-active { background: rgba(59, 130, 246, 0.12); }
  .entry-row:disabled { opacity: 0.45; }
  .entry-name {
    width: 100%;
    max-width: 100%;
    overflow: hidden;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow-wrap: anywhere;
    white-space: normal;
  }
  .entry-item {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .entry-item .entry-row { flex: 1; min-width: 0; }
  .entry-check { flex-shrink: 0; accent-color: var(--color-primary-500, #3b82f6); }
  .import-box {
    display: flex;
    flex-direction: column;
    max-height: 380px;
    overflow-y: auto;
    border: 1px solid var(--modal-border-color);
    border-radius: 5px;
  }
  .import-row {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 7px 9px;
    border-bottom: 1px solid var(--modal-border-color);
  }
  .import-row:last-child { border-bottom: none; }
  .import-row input { margin-top: 2px; accent-color: var(--color-primary-500, #3b82f6); }
  .import-row-broken { opacity: 0.6; }
  .import-badge {
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
  }
  .import-badge-error { border: 1px solid rgba(153, 27, 27, 0.45); background: rgba(153, 27, 27, 0.1); color: #991b1b; }
  .import-badge-warn { border: 1px solid var(--caution-border); background: var(--caution-bg); color: var(--caution-text); }
  .import-error-text { color: #991b1b; opacity: 1; }
  .import-warn-text { color: var(--caution-text); opacity: 0.95; }
  :global(.dark) .import-badge-error { background: rgba(248, 113, 113, 0.15); border-color: rgba(248, 113, 113, 0.4); color: #f87171; }
  :global(.dark) .import-error-text { color: #f87171; }
  .editor-right {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .editor-main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 14px;
  }
  .editor-main.vector-focus-main {
    overflow: hidden;
    display: flex;
    flex-direction: column;
    padding: 10px;
  }
  .editor-footer {
    flex: none;
    border-top: 1px solid var(--modal-border-color);
    background: var(--bg-color);
  }
  .editor-notices {
    max-height: 112px;
    overflow-y: auto;
    display: grid;
    gap: 8px;
    padding: 8px 14px 0;
  }
  .editor-notices .notice { margin-top: 0; }
  .editor-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 30px 10px 14px;
  }
  :global(.entry-kind-segment-item) {
    padding: 3px 9px;
    font-size: 11px;
    line-height: 1.25rem;
  }
  .field { display: flex; flex-direction: column; gap: 3px; font-size: 12px; }
  .field span { font-weight: 600; opacity: 0.75; }
  .field small { font-size: 11px; opacity: 0.65; }
  .field input, .field select {
    width: 100%;
    border: 1px solid var(--modal-border-color);
    border-radius: 5px;
    padding: 6px 8px;
    background: transparent;
    color: inherit;
  }
  .field input:disabled, .field select:disabled { opacity: 0.55; }
  .field.compact input { padding: 4px 7px; font-size: 11px; }
  .donor-box {
    position: relative;
    display: flex;
    flex-direction: column;
    min-height: 0;
    max-height: 145px;
    overflow-y: auto;
    border: 1px solid var(--modal-border-color);
    border-radius: 5px;
  }
  .donor-box[aria-busy="true"] .donor-row { opacity: 0.65; }
  .donor-badge {
    padding: 1px 5px;
    border: 1px solid var(--modal-border-color);
    border-radius: 999px;
    font-size: 10px;
    opacity: 0.65;
    white-space: nowrap;
  }
  .donor-empty {
    margin: auto;
    padding: 8px;
    font-size: 12px;
    opacity: 0.5;
  }
  .donor-status {
    position: sticky;
    bottom: 0;
    padding: 3px 8px;
    background: var(--bg-color);
    font-size: 10px;
    opacity: 0.6;
    text-align: right;
  }
  .donor-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 8px;
    border-bottom: 1px solid var(--modal-border-color);
    text-align: left;
  }
  .donor-row:hover, .donor-active { background: rgba(59, 130, 246, 0.12); }
  .notice {
    margin-top: 10px;
    padding: 8px 10px;
    border-radius: 5px;
    font-size: 11px;
    line-height: 1.35;
  }
  .notice.info { background: rgba(59, 130, 246, 0.1); border: 1px solid rgba(59, 130, 246, 0.25); }
  .notice.caution { background: var(--caution-bg); border: 1px solid var(--caution-border); color: var(--caution-text); }
  .notice.error { background: rgba(220, 38, 38, 0.1); border: 1px solid rgba(220, 38, 38, 0.25); color: #dc2626; }
  .notice.success { background: rgba(34, 197, 94, 0.1); border: 1px solid rgba(34, 197, 94, 0.25); color: #16a34a; }
  .help-backdrop {
    position: absolute;
    inset: 0;
    z-index: 5;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(0, 0, 0, 0.35);
  }
  .help-modal {
    width: min(520px, 90%);
    max-height: 80%;
    overflow-y: auto;
    padding: 18px;
    border-radius: 7px;
    border: 1px solid var(--modal-border-color);
    background: var(--bg-color);
    color: var(--modal-text-color);
    box-shadow: 0 6px 22px rgba(0,0,0,0.3);
  }
  @media (max-width: 760px) {
    .editor-body { grid-template-columns: 1fr; grid-template-rows: auto minmax(0, 1fr); }
    .entry-list { max-height: 160px; border-right: none; border-bottom: 1px solid var(--modal-border-color); }
  }
</style>
