<script lang="ts">
  import { onMount } from "svelte";
  import pkg from "../package.json";
  import { theme } from "./lib/stores/theme";
  import { programmer, refreshProgrammer, forceReconnect, setSimulatedProgrammer, selectedDevice, deselectDevice, checkDatabase, voltageOptions, loadVoltageOptions, fuseBitDefs, loadFuseBitDefs, isConnected } from "./lib/stores/device";
  import { logs } from "./lib/stores/logs";
  import { hexLoading, loadFile, hexMeta, getHexData, hexEdits, applyHexEdits, confirmOverwriteEdits } from "./lib/stores/hex";
  import { settings, initSettings, setSetting, type AppSettings } from "./lib/stores/settings";
  import { get } from "svelte/store";
  import { invoke } from "@tauri-apps/api/core";
  import { pickOpenFile, pickSaveFile } from "./lib/file-dialog";
  import { PIN_TEST_SUPPORTED, pinCheckModelOk, t76PinTestOk, hasPinMap } from "./lib/pinTest";
  import { backdropDismiss } from "./lib/backdropDismiss";
  import { decodeBackupCalibration, describeBackupCalibration } from "./lib/calibration";
  import {
    initProgressListener,
    initLogListener,
    initPinTestListener,
    isRunning,
    activeOperation,
    doRead,
    doReadToBuffer,
    doWrite,
    doWriteBytes,
    doVerify,
    doErase,
    doBlankCheck,
    doChipId,
    doLogicTest,
    readFuses,
    writeFusesVerified,
    checkLockProtection,
    spiStatusRead,
    spiStatusWrite,
    clearPinTestResult,
    pinTestResult,
    pinTestRunning,
    logicTestResult,
    clearLogicTestResult,
    identifyResults,
    identifyRunning,
    customChipIdPrompt,
    clearIdentifyResults,
    doIdentify,
    type FuseValue,
    type ConfigData,
    type OperationOptions,
    fuseElementSize,
    pendingCostConfirm,
    resolveCostConfirm,
  } from "./lib/stores/operations";
  import {
    NO_BASELINE,
    writeGate,
    buildMismatchReport,
    resolveDriftChoice,
    type MismatchReport,
    resolveReadArrival,
    seedWorkingFromDefaults,
    mergeReadIntoSchemaOrder,
    configImagesEqual,
    diffConfigImages,
    buildWriteReview,
    isDangerousBit,
    dangerRecoveryText,
    type BaselineState,
  } from "./lib/configState";
  import TerminalLog from "./lib/components/TerminalLog.svelte";
  import DeviceSelector from "./lib/components/DeviceSelector.svelte";
  import DiagnosticsPanel from "./lib/components/DiagnosticsPanel.svelte";
  import ZifSocketDiagram from "./lib/components/ZifSocketDiagram.svelte";
  import IcspConnectorDiagram from "./lib/components/IcspConnectorDiagram.svelte";
  import ProgressPanel from "./lib/components/ProgressPanel.svelte";
  import HexViewer from "./lib/components/HexViewer.svelte";
  import LogicTestGrid from "./lib/components/LogicTestGrid.svelte";
  import IdentifyResults from "./lib/components/IdentifyResults.svelte";
  import SettingsPanel from "./lib/components/SettingsPanel.svelte";
  import FuseBitDecoder from "./lib/components/FuseBitDecoder.svelte";
  import FuseBitPopover from "./lib/components/FuseBitPopover.svelte";
  import {
    batchState,
    batchModeEnabled,
    batchActive,
    batchWaiting,
    startBatch,
    nextChip,
    retryChip,
    stopBatch,
  } from "./lib/stores/batch";

  let themeValue: "system" | "dark" | "light" = $state("system");

  // Operation options
  let skipErase = $state(false);
  let skipVerify = $state(false);
  let skipBlank = $state(false);
  let checkDeviceId = $state(true);
  let pinCheck = $state(true);
  let stabilityCheck = $state(false);
  let unprotectBefore = $state(true);
  let protectAfterOp = $state(false);
  let showAdvanced = $state(false);
  let overrideVpp = $state("");
  let overrideVcc = $state("");
  let overrideVdd = $state("");
  let icspMode = $state("zif");
  let page = $state("code");
  let format = $state("auto");
  let sizeMismatch = $state("error");
  let batchCount = $state(""); // empty = unlimited
  // Serial number config for batch mode
  let serialEnabled = $state(false);
  let serialStart = $state("1");
  let serialAddr = $state("");
  let serialWidth = $state("4");
  let serialFormat = $state("bin");
  let serialEndian = $state("little");
  let serialStep = $state("1");
  let serialChecksum = $state("none");

  // Config data state (fuses, locks, user bytes, calibration)
  // Working image (user intent). Null in reference mode — no provenance-backed
  // values exist, so the panel renders schema-only and Write does not exist.
  let configData = $state<ConfigData | null>(null);
  // Baseline: the app's last verified knowledge of chip truth. Orthogonal to
  // the working image — see configState.ts. (INTERIM Phase 1a: write success
  // sets this from written bytes without read-back verification — the
  // pre-rework behavior; strict write+verify is Phase 2 because reserved-bit
  // readback quirks false-fail naive verification.)
  let configBaseline = $state<BaselineState>(NO_BASELINE);
  // Unique key for the selected device — used to force {#each} block re-creation when switching devices
  let selectedDeviceKey = $derived($selectedDevice?.name ?? "none");
  let showConfigHelp = $state(false);
  const configHelpBackdrop = backdropDismiss(() => (showConfigHelp = false));
  const spiSrHelpBackdrop = backdropDismiss(() => (showSpiSrHelp = false));
  const batchHelpBackdrop = backdropDismiss(() => (showBatchHelp = false));
  const logicHelpBackdrop = backdropDismiss(() => (showLogicHelp = false));
  const fuseWriteConfirmBackdrop = backdropDismiss(() => (showFuseWriteConfirm = false));
  const deviceSwitchBackdrop = backdropDismiss(() => resolveDeviceSwitch(false));
  const configReadConflictBackdrop = backdropDismiss(() => resolveConfigReadConflict("cancel"));
  const driftBackdrop = backdropDismiss(() => resolveDrift("discard"));
  const mismatchBackdrop = backdropDismiss(() => (showMismatchModal = false));
  const defaultsConfirmBackdrop = backdropDismiss(() => (showDefaultsConfirm = false));
  const costConfirmBackdrop = backdropDismiss(() => resolveCostConfirm(false));
  let configExpanded = $state(false);
  // SPI status register (25-series NOR): null = not read yet this session.
  let spiStatus = $state<number | null>(null);
  // Common SR1 bit layout, MSB first. WIP/WEL are chip-driven read-only.
  const SR_BITS = [
    { bit: 7, name: "SRP", ro: false },
    { bit: 6, name: "-", ro: false },
    { bit: 5, name: "-", ro: false },
    { bit: 4, name: "BP2", ro: false },
    { bit: 3, name: "BP1", ro: false },
    { bit: 2, name: "BP0", ro: false },
    { bit: 1, name: "WEL", ro: true },
    { bit: 0, name: "WIP", ro: true },
  ];
  let isSpiNor = $derived(($selectedDevice?.protocol_id ?? -1) === 0x03);
  // Volatile SRAM ("(TEST)" protocol class) — standalone read/verify
  // shows the power-on signature, not stored data; drives the warning banner.
  let isVolatileSram = $derived($selectedDevice?.volatile_sram ?? false);
  let showBatchHelp = $state(false);
  let showFuseWriteConfirm = $state(false);
  // MCU config schema for the selected device (null for non-MCU devices).
  let configSchemaMcu = $derived(
    $selectedDevice?.config && $selectedDevice.config.type === "Mcu"
      ? $selectedDevice.config
      : null,
  );
  // Render rows: schema zipped with working values (null in reference mode).
  // The schema is always database truth and renders in both modes; only
  // values are provenance-sensitive.
  let cfgRows = $derived(
    (configSchemaMcu?.fuses ?? []).map((f, i) => ({
      schema: f,
      index: i,
      value: configData?.cfg_fuses[i]?.value ?? null,
    })),
  );
  let lockRows = $derived(
    (configSchemaMcu?.locks ?? []).map((l, i) => ({
      schema: l,
      index: i,
      value: configData?.lock_bits[i]?.value ?? null,
    })),
  );
  let cfgWriteGate = $derived(writeGate(configBaseline, configData));
  // Dirty mask + per-bit diff (Phase 1b) — derived from data, never event
  // history, so reverting a bit un-dirties it. Exists only against a
  // chip-read baseline: with no baseline there is nothing to diverge from,
  // and the write gate's strong form already carries that meaning. The mask
  // drives highlighting, the revert action, the diff-view write confirmation
  // and precision danger warnings — never byte composition: the complete
  // working image is always written wholesale regardless of how few bits
  // are dirty.
  let configDiff = $derived(
    configBaseline.provenance === "chip" && configData !== null
      ? diffConfigImages(configBaseline.data, configData)
      : null,
  );
  // Panel-vs-chip divergence for provenance copy: true exactly when the
  // working image differs from a chip-read baseline.
  let cfgDivergent = $derived(configDiff !== null && configDiff.count > 0);
  // Write-review structure for the diff-view confirmation — dangerous
  // changes grouped first. Precision replaces the legacy presence-based
  // warning: a dangerous bit appears only when its value actually differs
  // from baseline, so an AVR write that touches no dangerous bits carries
  // no warning at all.
  let writeReview = $derived(
    configDiff !== null
      ? buildWriteReview(configDiff, $fuseBitDefs, $selectedDevice?.invert_fuse_bits ?? false)
      : null,
  );

  // ── Per-bit documentation popover (Phase 1b) ────────────────────────────
  // Opened by the reference-mode cell click or the universal (?) affordance
  // on a bit-name label; both entries open the same popover. The click never
  // edits and never initializes — the executable-hint buttons inside the
  // popover are the only initialization path, an explicit act.
  interface FuseBitInfo {
    section: "fuse" | "lock";
    byteIndex: number;
    bit: number;
    x: number;
    y: number;
  }
  let fuseBitInfo = $state<FuseBitInfo | null>(null);

  function showFuseBitInfo(section: "fuse" | "lock", byteIndex: number, bit: number, x: number, y: number) {
    fuseBitInfo = { section, byteIndex, bit, x, y };
  }

  // Popover content resolution — field metadata joins positionally with the
  // decoder definitions (the same join the cards use). Values come from the
  // three layers: baseline (chip) / working / factory default, each present
  // only when it actually exists.
  let fuseBitInfoContent = $derived.by(() => {
    if (!fuseBitInfo || !$fuseBitDefs) return null;
    const byteDef = (fuseBitInfo.section === "fuse" ? $fuseBitDefs.fuse_bytes : $fuseBitDefs.lock_bytes)[fuseBitInfo.byteIndex];
    const field = byteDef?.fields.find((f) => f.bit === fuseBitInfo!.bit);
    if (!byteDef || !field) return null;
    const rows = fuseBitInfo.section === "fuse" ? cfgRows : lockRows;
    const row = rows[fuseBitInfo.byteIndex];
    const baseArr = configBaseline.provenance === "chip"
      ? (fuseBitInfo.section === "fuse" ? configBaseline.data.cfg_fuses : configBaseline.data.lock_bits)
      : null;
    const chipVal = baseArr?.[fuseBitInfo.byteIndex]?.value ?? null;
    const workVal = row?.value ?? null;
    const mask = 1 << fuseBitInfo.bit;
    return {
      fieldName: field.name,
      description: field.description,
      byteLabel: row?.schema.display_name ?? byteDef.name,
      dangerous: isDangerousBit(field.name),
      recovery: dangerRecoveryText(field.name),
      defaultBit: row ? (row.schema.default_value & mask) !== 0 ? 1 : 0 : 0,
      chipBit: chipVal !== null ? (chipVal & mask) !== 0 ? 1 : 0 : null,
      workingBit: workVal !== null ? (workVal & mask) !== 0 ? 1 : 0 : null,
    };
  });
  // ── Device-reselection dirty-loss guard (Phase 1b) ──────────────────────
  // Selection changes destroy the panel state (baseline + working), so the
  // destruction must be confirmed when the working image is user work that
  // cannot be re-derived: divergent from the chip baseline, or — with no
  // chip baseline — divergent from the factory template. Clean and
  // template-identical images are one-click re-derivable, not user work.
  let showDeviceSwitchConfirm = $state(false);
  let pendingDeviceSwitch = $state<(() => void) | null>(null);
  let deviceSwitchLossCount = $state(0);

  function configWorkLossCount(): number {
    if (!configData || !configSchemaMcu || !$selectedDevice) return 0;
    if (configDiff !== null) return configDiff.count;
    if (configBaseline.provenance !== "chip") {
      const template = seedWorkingFromDefaults(
        configSchemaMcu,
        fuseElementSize($selectedDevice.config_name),
      );
      return diffConfigImages(template, configData).count;
    }
    return 0;
  }

  // The gate every selection-change path routes through: run immediately
  // when nothing would be lost, otherwise hold the action for confirmation.
  function requestDeviceChange(action: () => void) {
    const loss = configWorkLossCount();
    if (loss === 0) {
      action();
      return;
    }
    deviceSwitchLossCount = loss;
    pendingDeviceSwitch = action;
    showDeviceSwitchConfirm = true;
  }

  function resolveDeviceSwitch(confirmed: boolean) {
    const action = pendingDeviceSwitch;
    showDeviceSwitchConfirm = false;
    pendingDeviceSwitch = null;
    if (confirmed && action) action();
  }

  // Read-conflict resolution state: a read that would clobber a divergent
  // working image is held until the user chooses.
  let showConfigReadConflict = $state(false);
  let pendingConfigRead = $state<ConfigData | null>(null);
  let showDriftModal = $state(false);
  let driftFreshRead = $state<ConfigData | null>(null);
  let showMismatchModal = $state(false);
  let mismatchReport = $state<MismatchReport | null>(null);
  // Drift modal: how many bits the chip moved since the panel's baseline —
  // the precision the user needs to judge whether the swap was a bit or a
  // wholesale change. driftFreshRead non-null implies the modal is open.
  let driftBitCount = $derived(
    driftFreshRead && configBaseline.provenance === "chip"
      ? diffConfigImages(configBaseline.data, driftFreshRead).count
      : null,
  );
  // Load-defaults confirmation: shown only when the working image diverges
  // from the template — i.e. the action would actually destroy user work.
  let showDefaultsConfirm = $state(false);
  let showLogicHelp = $state(false);
  let showSpiSrHelp = $state(false);

  // Identify (auto-find) state
  let identifyPinCount = $state<number | null>(null);
  let identifyVcc = $state("5");
  const IDENTIFY_PIN_OPTIONS = [8, 14, 16, 20, 24, 28, 40];

  // Close help/confirm modals on Escape (global listener — modals don't receive focus on open)
  $effect(() => {
    if (!showConfigHelp && !showBatchHelp && !showFuseWriteConfirm && !showLogicHelp && !showSpiSrHelp && !showConfigReadConflict && !showDefaultsConfirm && !showDeviceSwitchConfirm && !showDriftModal && !showMismatchModal) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        showConfigHelp = false;
        showBatchHelp = false;
        showFuseWriteConfirm = false;
        showLogicHelp = false;
        showSpiSrHelp = false;
        showDefaultsConfirm = false;
        if (showConfigReadConflict) resolveConfigReadConflict("cancel");
        if (showDriftModal) resolveDrift("discard");
        if (showMismatchModal) showMismatchModal = false;
        if (showDeviceSwitchConfirm) resolveDeviceSwitch(false);
      }
    };
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  });

  // F1 opens logic test help when logic test panel is active
  $effect(() => {
    if ($activeOperation !== "logic_test") return;
    const handler = (e: KeyboardEvent) => {
      if (e.key === "F1" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        showLogicHelp = !showLogicHelp;
      }
    };
    document.addEventListener("keydown", handler);
    return () => document.removeEventListener("keydown", handler);
  });

  // Device selection resets the config panel to reference mode: no working
  // image, no baseline. Defaults are never populated — they are a template the
  // user must explicitly load, never a silent initial state. Uses $effect.pre
  // (runs before DOM update) so state is fresh before the template re-renders
  // with the new $selectedDevice.
  $effect.pre(() => {
    // Track the device selection — this read is what re-fires the effect
    // when the user selects, switches, or deselects a device. Without it
    // the effect reads nothing reactive and runs only once at mount.
    void $selectedDevice;
    configData = null;
    configBaseline = NO_BASELINE;
    pendingConfigRead = null;
    showConfigReadConflict = false;
    driftFreshRead = null;
    showDriftModal = false;
    mismatchReport = null;
    showMismatchModal = false;
    // SPI status register is per-chip, not per-device-selection — clear it.
    spiStatus = null;
  });

  // Reload voltage override options when programmer or device changes.
  // Resets any pending override values since they may not be valid for the
  // new model/device combination.
  $effect(() => {
    $programmer;
    $selectedDevice;
    loadVoltageOptions();
    loadFuseBitDefs();
    overrideVpp = "";
    overrideVcc = "";
    overrideVdd = "";
    // Clear stale pin-test and logic-test results when device or programmer changes.
    // Identify results are NOT cleared here — selecting a device from the
    // identify results list triggers this effect, and we want results to persist.
    clearPinTestResult();
    clearLogicTestResult();
  });

  // Clear identify results only when the programmer changes (connect/disconnect),
  // not when the device changes (e.g. selecting from identify results).
  $effect(() => {
    $programmer;
    clearIdentifyResults();
  });

  // Auto-switch tabs when device type changes to an incompatible operation.
  // Separate effect to avoid making $activeOperation a dependency of the
  // results-clearing effect.
  $effect(() => {
    $selectedDevice;
    if (
      isLogicDevice &&
      $activeOperation &&
      ["read", "write", "verify", "erase", "blank_check", "chip_id"].includes(
        $activeOperation,
      )
    ) {
      selectOp("logic_test");
    } else if (isNonLogicDevice && $activeOperation === "logic_test") {
      selectOp("read");
    }
  });

  // Active operation label for the options panel
  let opLabel = $derived($activeOperation ? $activeOperation.replace("_", " ") : "");
  // Serial overflow detection — returns error message if any chip in the batch overflows
  let serialOverflow = $derived.by(() => {
    if (!serialEnabled) return null;
    const startVal = parseInt(serialStart, serialStart.startsWith("0x") ? 16 : 10);
    if (isNaN(startVal)) return null;
    const stepVal = parseInt(serialStep, 10) || 1;
    const widthVal = parseInt(serialWidth, 10) || 4;
    if (serialFormat !== "bin") return null; // only binary format has overflow
    const maxVal = widthVal === 1 ? 0xFF : widthVal === 2 ? 0xFFFF : widthVal === 4 ? 0xFFFFFFFF : Number.MAX_SAFE_INTEGER;
    const count = batchCount.trim() ? parseInt(batchCount.trim(), 10) : null;
    if (count && count > 0) {
      const lastVal = startVal + (count - 1) * stepVal;
      if (lastVal > maxVal) {
        return `Overflow: chip ${count} serial 0x${lastVal.toString(16).toUpperCase()} exceeds ${widthVal}-byte max 0x${maxVal.toString(16).toUpperCase()}`;
      }
    } else {
      // Unlimited — find first chip that overflows
      for (let chip = 1; chip <= 100000; chip++) {
        const val = startVal + (chip - 1) * stepVal;
        if (val > maxVal) {
          return `Overflow: chip ${chip} serial 0x${val.toString(16).toUpperCase()} exceeds ${widthVal}-byte max 0x${maxVal.toString(16).toUpperCase()}`;
        }
      }
    }
    return null;
  });
  // Serial preview string — shows batch scope and serial range
  let serialPreview = $derived.by(() => {
    const startVal = parseInt(serialStart, serialStart.startsWith("0x") ? 16 : 10);
    if (isNaN(startVal)) return "";
    const stepVal = parseInt(serialStep, 10) || 1;
    const widthVal = parseInt(serialWidth, 10) || 4;
    const count = batchCount.trim() ? parseInt(batchCount.trim(), 10) : null;
    const addrLabel = serialAddr.trim() || "0x????";
    const fmtLabel = serialFormat === "ascii" ? "ASCII" : serialFormat === "bcd" ? "BCD" : `${widthVal} bytes`;
    if (count && count > 0) {
      const lastVal = startVal + (count - 1) * stepVal;
      return `Chip 1 of ${count}: serial ${startVal} → ${lastVal}, ${fmtLabel} at ${addrLabel}`;
    } else {
      const v2 = startVal + stepVal;
      const v3 = startVal + stepVal * 2;
      return `Chip 1 (unlimited): serial ${startVal}, ${v2}, ${v3}, ... ${fmtLabel} at ${addrLabel}`;
    }
  });
  // Logic ICs only support logic test — disable other operation tabs
  let isLogicDevice = $derived($selectedDevice?.chip_type === "Logic");
  // Non-Logic devices can't use logic test — disable that tab
  let isNonLogicDevice = $derived($selectedDevice !== null && $selectedDevice.chip_type !== "Logic");
  let isEraseUnsupported = $derived($selectedDevice !== null && !$selectedDevice.can_erase);
  // Lever position: TL866A/CS/II+ have lever at top (pin 1 end);
  // T48/T56/T76 have lever at bottom (opposite pin 1).
  let leverAtTop = $derived(
    !$programmer || ["TL866A", "TL866CS", "TL866II+"].includes($programmer.model)
  );

  // Start button label per operation. Config is absent by design: the strip
  // button never renders for it — config is an interactive surface whose
  // actions live in the lower-surface panel, not a one-shot operation.
  let startButtonLabel = $derived(
    $activeOperation ? `Start ${opLabel}` : ""
  );
  let opFileHint = $derived(
    $activeOperation === "write" ? "You will be prompted to select a file to write to the chip" :
    $activeOperation === "verify" ? "You will be prompted to select a file to verify against" :
    null
  );
  let hasHexData = $derived(!!$hexMeta?.data && $hexMeta.data.length > 0);
  let hasPendingHexEdits = $derived($hexEdits.size > 0);

  // Pin contact check checkbox disabled state — needs a supported model
  // (T76 additionally requires a plain DIP device), ZIF mode, and a
  // device with pin-map data.
  let pinCheckDisabled = $derived(
    !$programmer ||
    !$selectedDevice ||
    icspMode !== "zif" ||
    !pinCheckModelOk($programmer.model, $selectedDevice) ||
    !hasPinMap($selectedDevice)
  );
  let pinCheckTooltip = $derived(
    !$programmer ? "No programmer connected" :
    icspMode !== "zif" ? "Not available in ICSP mode" :
    !PIN_TEST_SUPPORTED.has($programmer?.model ?? "") ? "Not supported on this programmer model" :
    $programmer?.model === "T76" && $selectedDevice && !t76PinTestOk($selectedDevice) ? "T76 pin test supports plain DIP packages only" :
    !hasPinMap($selectedDevice) ? "Device has no pin-map data" :
    "Test pin contact before operation"
  );

  // Panel widths as fractions of window width (persisted as percentages)
  let leftPercent = $state(0.20);
  let rightPercent = $state(0.25);

  // Computed pixel widths based on current window width
  let leftWidth = $derived(Math.round(window.innerWidth * leftPercent));
  let rightWidth = $derived(Math.round(window.innerWidth * rightPercent));

  // Drag state
  let dragMode: "left" | "right" | null = $state(null);
  let dragStartX = $state(0);
  let dragStartLeftPct = $state(0);
  let dragStartRightPct = $state(0);

  function startDrag(mode: "left" | "right", e: MouseEvent) {
    dragMode = mode;
    dragStartX = e.clientX;
    dragStartLeftPct = leftPercent;
    dragStartRightPct = rightPercent;
    e.preventDefault();
  }

  function onMouseMove(e: MouseEvent) {
    if (!dragMode) return;
    const deltaPx = e.clientX - dragStartX;
    const winW = window.innerWidth;
    if (dragMode === "left") {
      const newPct = dragStartLeftPct + (deltaPx / winW);
      leftPercent = Math.max(0.15, Math.min(0.35, newPct));
    } else if (dragMode === "right") {
      // Dragging right splitter right → right panel gets narrower
      const newPct = dragStartRightPct - (deltaPx / winW);
      rightPercent = Math.max(0.20, Math.min(0.45, newPct));
    }
  }

  function stopDrag() {
    if (dragMode) {
      setSetting("leftPanelPercent", leftPercent);
      setSetting("rightPanelPercent", rightPercent);
    }
    dragMode = null;
  }

  onMount(() => {
    theme.init();
    theme.subscribe((t) => {
      themeValue = t;
    });
    initProgressListener();
    initLogListener();
    initPinTestListener();
    // Settings hydration gates the first programmer refresh: the serial
    // mask is passed per-invocation, read from the settings store at call
    // time. A refresh racing ahead of hydration reads the DEFAULTS
    // (masking off) and caches the real serial in the programmer store for
    // the rest of the session — probabilistically, depending on disk
    // timing. `.catch` first so a settings-file failure resolves the gate
    // anyway — connectivity must never depend on hydration succeeding.
    const settingsReady = initSettings().catch(() => {});
    settingsReady.then(() => {
      const s = $settings;
      skipErase = s.skipErase;
      skipVerify = s.skipVerify;
      icspMode = s.icspMode;
      leftPercent = s.leftPanelPercent;
      rightPercent = s.rightPanelPercent;
      page = s.defaultPage;
      format = s.defaultFormat;
      sizeMismatch = s.defaultSizeMismatch;
      if (s.theme !== themeValue) {
        theme.set(s.theme);
      }
      // Re-apply a persisted simulated-programmer selection — the backend
      // env var is per-process, so a saved choice must be reinstalled each
      // launch (the standalone set-var run below connects it).
      if (s.simulatedModel) {
        setSimulatedProgrammer(s.simulatedModel).catch(() => {});
      }
    });

    setTimeout(() => {
      checkDatabase().then((ok) => {
        if (!ok) {
          logs.error("Chip database (infoic.xml / logicic.xml) not found. Searches will not work.");
        }
      });

      settingsReady.then(() => {
        refreshProgrammer().catch(() => {
          logs.warn("No programmer detected on startup");
        });
      });
    }, 100);

    // Save window size on resize (debounced)
    let resizeTimeout: ReturnType<typeof setTimeout>;
    const onResize = () => {
      clearTimeout(resizeTimeout);
      resizeTimeout = setTimeout(() => {
        setSetting("windowWidth", window.innerWidth);
        setSetting("windowHeight", window.innerHeight);
      }, 500);
    };
    window.addEventListener("resize", onResize);

    return () => {
      window.removeEventListener("resize", onResize);
      clearTimeout(resizeTimeout);
    };
  });

  $effect(() => {
    const s = $settings;
    if (s.theme && s.theme !== themeValue) {
      theme.set(s.theme);
    }
    // React to panel width resets from SettingsPanel
    leftPercent = s.leftPanelPercent;
    rightPercent = s.rightPanelPercent;
  });

  $effect(() => {
    setSetting("icspMode", icspMode as "zif" | "icsp" | "icsp_no_vcc");
  });

  function setTheme(t: "system" | "dark" | "light") {
    theme.set(t);
    setSetting("theme", t);
  }

  function getCfgValue(index: number): number {
    return configData?.cfg_fuses[index]?.value ?? 0xff;
  }

  function setCfgValue(index: number, value: number) {
    if (!configData) return;
    configData = {
      ...configData,
      cfg_fuses: configData.cfg_fuses.map((fv, i) => i === index ? { ...fv, value } : fv),
    };
  }

  // Hex digit count for fuse display: 2 for 1-byte elements, 4 for 2-byte
  // (PIC). Derived from the device, not configData — reference mode has no
  // configData but still renders the schema.
  function fuseHexDigits(): number {
    return fuseElementSize($selectedDevice?.config_name) === 2 ? 4 : 2;
  }

  // Max fuse value: 0xFF for 1-byte elements, 0xFFFF for 2-byte (PIC).
  function fuseMaxValue(): number {
    return fuseElementSize($selectedDevice?.config_name) === 2 ? 0xFFFF : 0xFF;
  }

  // Input width in ch units: 2-digit hex needs ~4ch, 4-digit needs ~6ch.
  function fuseInputWidth(): string {
    return fuseElementSize($selectedDevice?.config_name) === 2 ? "6ch" : "4ch";
  }

  function formatFuseHex(value: number): string {
    return value.toString(16).padStart(fuseHexDigits(), '0').toUpperCase();
  }

  function getLockValue(index: number): number {
    return configData?.lock_bits[index]?.value ?? 0xff;
  }

  function setLockValue(index: number, value: number) {
    if (!configData) return;
    configData = {
      ...configData,
      lock_bits: configData.lock_bits.map((fv, i) => i === index ? { ...fv, value } : fv),
    };
  }

  // Load factory defaults — the explicit, loud template-adoption action.
  // Seeds the working image from the database template; never touches the
  // baseline. This is the conversion of a silent trap into a declared intent.
  //
  // Never silently destructive: when the working image diverges from the
  // template, replacing it discards user work, so the action confirms first.
  // When the working image already IS the template (or doesn't exist), the
  // seeding is a no-op or a fresh start — no confirmation needed.
  function loadFactoryDefaults() {
    if (!configSchemaMcu || !$selectedDevice) return;
    if (configData !== null) {
      const template = seedWorkingFromDefaults(
        configSchemaMcu,
        fuseElementSize($selectedDevice.config_name),
      );
      if (!configImagesEqual(configData, template)) {
        showDefaultsConfirm = true;
        return;
      }
    }
    applyFactoryDefaults();
  }

  function applyFactoryDefaults() {
    if (!configSchemaMcu || !$selectedDevice) return;
    showDefaultsConfirm = false;
    configData = seedWorkingFromDefaults(
      configSchemaMcu,
      fuseElementSize($selectedDevice.config_name),
    );
    logs.info("Factory defaults loaded as working values — not read from chip");
  }

  // Config read — shared by the operation action button and the reference-mode
  // CTA. A read that would clobber a divergent working image is held for the
  // conflict-resolution prompt instead of silently replacing user work.
  async function doReadConfig() {
    if (!configSchemaMcu || !$selectedDevice) return;
    try {
      const read = await readFuses(icspMode, pinCheck);
      const schemaDefaults = [
        ...configSchemaMcu.fuses.map((f) => ({ name: f.name, value: f.default_value })),
        ...configSchemaMcu.locks.map((l) => ({ name: l.name, value: l.default_value })),
      ];
      const incoming = mergeReadIntoSchemaOrder(configSchemaMcu, read, schemaDefaults);
      const total = incoming.cfg_fuses.length + incoming.lock_bits.length;
      if (resolveReadArrival(configData, incoming) === "adopt") {
        configData = incoming;
        configBaseline = { provenance: "chip", data: incoming };
        logs.info(`Config read — ${total} fuse/lock values, ${incoming.user_fuses.length} user bytes, ${incoming.calibration.length} calibration bytes`);
      } else {
        pendingConfigRead = incoming;
        showConfigReadConflict = true;
      }
    } catch (e) {
      logs.error(`Config read failed: ${e}`);
    }
  }

  // Three-way resolution of a read/working-image conflict. Baseline updates
  // in every non-cancel outcome — the read is chip truth regardless of what
  // happens to the draft. "keep" is the factory-reset workflow: baseline
  // becomes chip truth, working stays user intent.
  function resolveConfigReadConflict(choice: "replace" | "keep" | "cancel") {
    const incoming = pendingConfigRead;
    showConfigReadConflict = false;
    pendingConfigRead = null;
    if (!incoming) return;
    if (choice === "cancel") {
      logs.info("Config read result discarded — panel unchanged");
      return;
    }
    configBaseline = { provenance: "chip", data: incoming };
    if (choice === "replace") {
      configData = incoming;
      logs.info("Config read — working values replaced with chip values");
    } else {
      logs.info("Config read — chip values recorded as baseline; working values kept");
    }
  }

  // Byte display label for write-review lines — the schema display name
  // ("Low Fuse") via the same positional join the rows use, falling back to
  // the raw byte name when the schema is unavailable.
  function byteDisplayLabel(section: "fuse" | "lock", byteIndex: number): string {
    const rows = section === "fuse" ? cfgRows : lockRows;
    return rows[byteIndex]?.schema.display_name ?? rows[byteIndex]?.schema.name ?? `byte ${byteIndex}`;
  }

  // Revert the working image to the chip baseline — the undo-covering
  // action for config edits (the spec deliberately rejects full undo/redo;
  // revert-to-baseline covers the need in a panel where sessions flip a
  // few bits). Deep copy: working and baseline must never share references.
  async function saveCalibrationBackup() {
    const bytes = configData?.calibration;
    if (!bytes || bytes.length === 0) return;
    const devName = ($selectedDevice?.name ?? "pic").replace(/[\/:*?"<>|@]/g, "_");
    const path = await pickSaveFile("Save calibration backup", `${devName}-osccal-backup.bin`, [
      { name: "Binary", extensions: ["bin"] },
    ]);
    if (!path) return;
    try {
      const base64 = btoa(String.fromCharCode(...bytes));
      await invoke("save_bytes_to_file", { path, base64Data: base64 });
      logs.info(`Calibration backup saved to ${path}`);
    } catch (e) {
      logs.error(`Failed to save calibration backup: ${e}`);
    }
  }

  function revertConfigChanges() {
    if (configBaseline.provenance !== "chip" || !configData) return;
    configData = {
      ...configBaseline.data,
      cfg_fuses: configBaseline.data.cfg_fuses.map((f) => ({ ...f })),
      lock_bits: configBaseline.data.lock_bits.map((l) => ({ ...l })),
      user_fuses: [...configBaseline.data.user_fuses],
      calibration: [...configBaseline.data.calibration],
    };
    logs.info("Working values reverted to the chip's values");
  }

  async function writeAllFuses() {
    if (!configData) return;
    showFuseWriteConfirm = true;
  }

  // Adopt backend config rows as baseline through the same schema-order
  // merge a plain read uses — the baseline must be indistinguishable from
  // read-acquired truth regardless of which path delivered it.
  function adoptRowsAsBaseline(read: ConfigData) {
    if (!configSchemaMcu) return null;
    const schemaDefaults = [
      ...configSchemaMcu.fuses.map((f) => ({ name: f.name, value: f.default_value })),
      ...configSchemaMcu.locks.map((l) => ({ name: l.name, value: l.default_value })),
    ];
    return mergeReadIntoSchemaOrder(configSchemaMcu, read, schemaDefaults);
  }

  // Phase 2: the write is a compound operation — the backend pre-reads,
  // drift-compares against the baseline, writes, re-reads, and verifies
  // inside one transaction. The baseline transitions here are data-derived
  // from verified bytes only, never intended bytes.
  async function doWriteFuses() {
    if (!configData || !configSchemaMcu) return;
    showFuseWriteConfirm = false;
    const chipBaseline = configBaseline.provenance === "chip" ? configBaseline.data : null;
    try {
      const result = await writeFusesVerified(
        configData.cfg_fuses,
        configData.lock_bits,
        chipBaseline
          ? { cfg: chipBaseline.cfg_fuses, lock: chipBaseline.lock_bits }
          : null,
        icspMode,
        pinCheck,
      );
      if (result.outcome === "written" && result.readback) {
        const adopted = adoptRowsAsBaseline(result.readback);
        if (adopted) configBaseline = { provenance: "chip", data: adopted };
        logs.info("Config written to chip — read-back verification passed");
      } else if (result.outcome === "mismatch" && result.readback) {
        // The write completed mechanically but some implemented bits didn't
        // take. The readback is still exact verified chip truth — adopt it
        // as baseline and let the surviving working image's diff show
        // precisely what didn't take.
        const adopted = adoptRowsAsBaseline(result.readback);
        if (adopted) configBaseline = { provenance: "chip", data: adopted };
        mismatchReport = buildMismatchReport(
          result.mismatches,
          configSchemaMcu,
          $fuseBitDefs,
          $selectedDevice?.invert_fuse_bits ?? false,
        );
        showMismatchModal = true;
        logs.warn(`Config write incomplete — ${mismatchReport.totalBits} bit(s) did not take; panel now shows actual chip state`);
      } else if (result.outcome === "drift" && result.pre_read) {
        // Drift abort: NOTHING was written. The fresh pre-write read is
        // chip truth and must be absorbed — the resolution modal decides
        // what happens to the working image.
        const fresh = adoptRowsAsBaseline(result.pre_read);
        if (fresh) {
          driftFreshRead = fresh;
          showDriftModal = true;
          logs.warn("Config write aborted — the chip's configuration has changed since the panel last read it; nothing was written");
        }
      }
    } catch (e) {
      // Errors that provably predate the write — the pin-contact gate
      // abort and the backend's pre-write: prefix — leave the chip
      // untouched, so baseline confidence survives. Everything else (write
      // or post-write failure, timeout, USB disaster) may leave fuses
      // partially written: prior knowledge is no longer trustworthy. The
      // working image survives either way — user intent must not vaporize
      // when hardware hiccups.
      const msg = String(e);
      if (msg.startsWith("aborted (") || msg.includes("pre-write:")) {
        logs.error(`Config write did not start: ${msg} — nothing was written`);
      } else {
        configBaseline = { provenance: "invalidated" };
        logs.error(`Config write failed: ${e} — chip state is now unknown; read the chip before trusting the panel`);
      }
    }
  }

  // Drift-absorption resolution. "replace"/"keep" both adopt the fresh read
  // as baseline (differing only in the working image's fate); "discard"
  // cannot keep the old baseline — drift is proof those bytes are no longer
  // chip truth, so the baseline invalidates and the write gate degrades to
  // the strong form until the chip is re-read.
  function resolveDrift(choice: "replace" | "keep" | "discard") {
    const fresh = driftFreshRead;
    showDriftModal = false;
    driftFreshRead = null;
    if (!fresh) return;
    const effect = resolveDriftChoice(choice, fresh);
    configBaseline = effect.baseline;
    if (effect.replaceWorking) {
      configData = fresh;
      logs.info("Working values replaced with the chip's current values");
    } else if (choice === "keep") {
      logs.info("Chip's current values recorded as baseline; working values kept — review the diff before writing again");
    } else {
      logs.info("Fresh read discarded — chip state treated as unknown; read the chip before trusting the panel");
    }
  }

  // ── SPI status register (25-series NOR) ──────────────────────────────────
  function srHex(): string {
    return spiStatus === null ? "--" : spiStatus.toString(16).padStart(2, "0").toUpperCase();
  }

  function toggleSrBit(bit: number, on: boolean) {
    if (spiStatus === null) return;
    spiStatus = on ? spiStatus | (1 << bit) : spiStatus & ~(1 << bit);
  }

  async function readSpiStatus() {
    try {
      const r = await spiStatusRead(icspMode);
      if (!r.supported) {
        logs.warn("SPI status register is not available for this device.");
        return;
      }
      spiStatus = r.bytes[0] ?? 0;
      logs.info(`SPI status register: 0x${srHex()}`);
      if (spiStatus & 0x7c) {
        logs.warn("Block-protect bits are set — the chip may refuse erase/write.");
      }
    } catch (e) {
      logs.error(`SPI status read failed: ${e}`);
    }
  }

  async function writeSpiStatus() {
    if (spiStatus === null) return;
    if (spiStatus & 0x7c) {
      logs.warn("BP/SRP bits are non-volatile — they persist across power cycles. Protect Off clears BP bits.");
    }
    try {
      const r = await spiStatusWrite(icspMode, spiStatus);
      if (!r.supported) {
        logs.warn("SPI status register is not available for this device.");
        return;
      }
      spiStatus = r.bytes[0] ?? 0;
      logs.info(`SPI status register written — read-back 0x${srHex()}`);
    } catch (e) {
      logs.error(`SPI status write failed: ${e}`);
    }
  }

  function isDangerousFuse(name: string): boolean {
    const lower = name.toLowerCase();
    return [
      "rstdisbl", "disable reset", "rstdis",
      "spien", "enable spi", "disable spi",
      "jtagen", "jtag",
      "dwen", "debugwire",
    ].some((k) => lower.includes(k));
  }

  function getOptions(): OperationOptions {
    return {
      skip_erase: skipErase,
      skip_verify: skipVerify,
      skip_blank: skipBlank,
      check_device_id: checkDeviceId,
      vpp: overrideVpp || null,
      vcc: overrideVcc || null,
      vdd: overrideVdd || null,
      icsp_mode: icspMode as OperationOptions["icsp_mode"],
      page,
      format,
      size_mismatch: sizeMismatch,
      unprotect_before: unprotectBefore,
      protect_after_op: protectAfterOp,
      pin_check: pinCheck,
      stability_check: stabilityCheck,
    };
  }

  function selectOp(op: "read" | "write" | "verify" | "erase" | "blank_check" | "chip_id" | "logic_test" | "config") {
    activeOperation.set(op);
    showAdvanced = false;
    checkDeviceId = true;
    switch (op) {
      case "read":
        page = "code";
        format = "auto";
        stabilityCheck = false;
        break;
      case "write":
        page = "code";
        format = "auto";
        skipErase = false;
        skipVerify = false;
        skipBlank = false;
        unprotectBefore = true;
        protectAfterOp = false;
        sizeMismatch = "error";
        break;
      case "verify":
        page = "code";
        format = "auto";
        sizeMismatch = "error";
        break;
      case "config":
        // Tab entry has no hardware side effects and does not reinitialize
        // the panel — state is per device selection, and a dirty working
        // image survives tab switches.
        break;
      case "erase":
      case "blank_check":
      case "chip_id":
      case "logic_test":
        break;
    }
  }

  async function warnIfLocked() {
    try {
      const status = await checkLockProtection(icspMode);
      if (status.probe_notes?.length) {
        logs.info(`READ_LOCK probe: ${status.probe_notes.join(' | ')}`);
      } else if (status.raw_lock?.length) {
        logs.info(`READ_LOCK raw: ${status.raw_lock.map((b) => b.toString(16).padStart(2, '0')).join(' ')}`);
      }
      if (status.is_protected) {
        logs.warn(`Lock bits are active (0x${status.lock_byte.toString(16).toUpperCase().padStart(fuseHexDigits(), '0')}). This chip may be read/write protected.`);
      }
    } catch {
      // Ignore — programmer might not be connected
    }
  }

  function isAllBlank(data: Uint8Array | null): boolean {
    if (!data || data.length === 0) return false;
    return data.every((b) => b === 0xff);
  }

  async function warnIfVariant() {
    const name = $selectedDevice?.name;
    if (!name?.includes("@")) return;
    const base = name.split("@")[0];
    try {
      await invoke("get_device_info", { name: base });
      logs.warn(`Package variant selected (${name}). The data read may be incorrect or garbage. For reliable flash operations, select "${base}" instead.`);
    } catch {
      logs.info(`Package variant (${name}) — verify the package matches the physical chip; a mismatched variant produces garbage data.`);
    }
  }

  async function onWriteFromFile() {
    await warnIfLocked();
    await warnIfVariant();
    const path = await pickOpenFile("Select file to write to chip", get(settings).defaultDirectory);
    if (path) {
      await setSetting("defaultDirectory", path.substring(0, path.lastIndexOf("\\") || path.lastIndexOf("/")));
      if ($batchModeEnabled) {
        const count = batchCount.trim() ? parseInt(batchCount.trim(), 10) || null : null;
        let serialConfig = null;
        if (serialEnabled) {
          if (!serialAddr.trim()) {
            logs.error("Serial number injection enabled but address is empty. Enter a target address (e.g., 0x1FF0) or disable serial injection.");
            return;
          }
          const startVal = parseInt(serialStart, serialStart.startsWith("0x") ? 16 : 10);
          if (isNaN(startVal)) {
            logs.error("Serial number injection enabled but start value is invalid. Enter a number (e.g., 1 or 0x0001) or disable serial injection.");
            return;
          }
          if (serialOverflow) {
            logs.error(serialOverflow + " — reduce count, lower start, increase width, or decrease step.");
            return;
          }
          serialConfig = {
            start: startVal,
            address: parseInt(serialAddr, serialAddr.startsWith("0x") ? 16 : 10),
            width: parseInt(serialWidth, 10),
            format: serialFormat as "bin" | "ascii" | "bcd",
            endian: serialEndian as "little" | "big",
            step: parseInt(serialStep, 10),
            checksum: serialChecksum as "none" | "xor" | "crc8",
          };
        }
        await startBatch(path, getOptions(), count, serialConfig);
      } else {
        await doWrite(path, getOptions());
      }
    }
  }

  async function onWriteFromHex() {
    await warnIfLocked();
    await warnIfVariant();
    if (hasPendingHexEdits) {
      applyHexEdits();
      logs.info("Applied pending hex edits before write");
    }
    await doWriteBytes(getOptions());
  }

  async function onStart() {
    const op = $activeOperation;
    if (!op) return;

    switch (op) {
      case "read":
        await warnIfLocked();
        await warnIfVariant();
        await doReadToBuffer(getOptions());
        if (isAllBlank(getHexData())) {
          logs.warn("Read returned all 0xFF bytes. The chip may be read-protected (lock bits active) or blank.");
        }
        break;
      case "write":
        // When hex data exists, onStart shouldn't be called directly;
        // the UI shows separate buttons instead.
        await onWriteFromFile();
        break;
      case "verify": {
        await warnIfLocked();
        await warnIfVariant();
        const path = await pickOpenFile("Select file to verify against", get(settings).defaultDirectory);
        if (path) {
          await setSetting("defaultDirectory", path.substring(0, path.lastIndexOf("\\") || path.lastIndexOf("/")));
          await doVerify(path, getOptions());
        }
        break;
      }
      case "erase":
        if (await doErase(getOptions())) {
          logs.info("Chip erased successfully");
        }
        break;
      case "blank_check": {
        const bcResult = await doBlankCheck(icspMode, pinCheck);
        if (bcResult) {
          if (bcResult.is_blank) {
            logs.info("Chip is blank");
          } else {
            logs.info(`Chip is not blank at 0x${bcResult.address.toString(16).padStart(8, '0').toUpperCase()}`);
          }
        }
        break;
      }
      case "chip_id": {
        const chipResult = await doChipId(icspMode, pinCheck);
        if (chipResult) {
          const expectedVal = parseInt(chipResult.expected, 16);
          if (expectedVal === 0) {
            logs.info(`Chip ID: ${chipResult.id} (no expected value in database)`);
          } else if (chipResult.is_match && chipResult.id !== chipResult.expected && chipResult.revision != null) {
            logs.info(`Chip ID: ${chipResult.id} (device matches expected ${chipResult.expected}; silicon rev 0x${chipResult.revision.toString(16)})`);
          } else if (chipResult.is_match) {
            logs.info(`Chip ID: ${chipResult.id} (matches expected ID)`);
          } else if (chipResult.is_variant) {
            logs.info(`Chip ID: ${chipResult.id} (differs from expected ${chipResult.expected} — ${$selectedDevice?.name ?? "the selected device"} is a package-variant entry; the base chip may report a different ID)`);
          } else {
            logs.warn(`Chip ID mismatch: read ${chipResult.id}, expected ${chipResult.expected}`);
            customChipIdPrompt.set(
              chipResult.suggestion && !chipResult.suggestion_has_matches && !chipResult.suggestion_unresponsive
                ? ($selectedDevice?.name ?? null)
                : null,
            );
          }
          if (chipResult.suggestion) {
            logs.warn(chipResult.suggestion);
          }
        }
        break;
      }
      case "logic_test":
        await doLogicTest(icspMode, overrideVcc || null);
        break;
    }
  }

  async function onLoadFile() {
    const path = await pickOpenFile("Open file to inspect");
    if (!path) return;
    // Prompt before overwriting pending edits
    const confirmed = await confirmOverwriteEdits("load a file");
    if (!confirmed) return;
    hexLoading.set(true);
    try {
      const dev = get(selectedDevice);
      const size = dev?.code_memory_size ?? 0;
      await loadFile(path, size > 0 ? size : undefined);
      logs.info(`File loaded: ${path}`);
    } finally {
      hexLoading.set(false);
    }
  }
</script>

<svelte:window onmousemove={onMouseMove} onmouseup={stopDrag} />

<div class="h-screen flex flex-col bg-surface-50-950 text-surface-950-50" class:cursor-col-resize={dragMode !== null} class:select-none={dragMode !== null}>
  <!-- Top bar -->
  <header
    class="flex items-center justify-between px-4 py-2 border-b border-surface-200-800 bg-surface-100-900"
  >
    <div class="flex items-center gap-3">
      <h1 class="text-lg font-bold">MINIPRO-RS</h1>
      <span class="text-xs opacity-60 font-mono">v{pkg.version}</span>
      <button
        class="flex items-center gap-1.5 cursor-pointer hover:opacity-80 transition-opacity"
        onclick={async () => {
          logs.info("Reconnecting programmer... (this may take up to 20s)");
          try {
            await forceReconnect();
            if ($programmer) {
              logs.info(
                $programmer.simulated
                  ? `Simulated programmer connected: ${$programmer.model} — no real hardware`
                  : `Programmer reconnected: ${$programmer.model} (FW ${$programmer.firmware})`,
              );
            }
          } catch (e: any) {
            const msg = typeof e === "string" ? e : e?.message || "Unknown error";
            logs.warn(msg);
          }
        }}
        title={$programmer
          ? "Programmer connected. If operations fail with USB errors, try unplugging and replugging the device, then click here to reconnect."
          : "No programmer detected. Unplug the USB cable, wait 20-30 seconds, plug it back in, then click here to reconnect. On Windows, if this is a new device, you may need to install the WinUSB driver with Zadig (https://zadig.akeo.ie/)."}
      >
        {#if $programmer}
          {#if $programmer.simulated}
            <span
              class="badge bg-amber-600 text-white text-xs flex items-center gap-1"
              title="Simulated programmer — chip operations will fail. Change in Settings → Simulation."
            >
              <svg xmlns="http://www.w3.org/2000/svg" class="h-3 w-3" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2.5">
                <path stroke-linecap="round" stroke-linejoin="round" d="M12 9v3m0 4h.01M10.29 3.86L1.82 18a2 2 0 001.71 3h16.94a2 2 0 001.71-3L13.71 3.86a2 2 0 00-3.42 0z" />
              </svg>
              {$programmer.model} · simulated
            </span>
          {:else}
            <span class="badge bg-emerald-600 text-white text-xs flex items-center gap-1">
              <svg xmlns="http://www.w3.org/2000/svg" class="h-3 w-3" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2.5">
                <path stroke-linecap="round" stroke-linejoin="round" d="M5 13l4 4L19 7" />
              </svg>
              {$programmer.model} connected
            </span>
          {/if}
        {:else}
          <span class="badge bg-red-600 text-white text-xs flex items-center gap-1">
            <svg xmlns="http://www.w3.org/2000/svg" class="h-3 w-3" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2.5">
              <path stroke-linecap="round" stroke-linejoin="round" d="M6 18L18 6M6 6l12 12" />
            </svg>
            No programmer
          </span>
        {/if}
        <svg xmlns="http://www.w3.org/2000/svg" class="h-3 w-3 text-surface-600-400" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
          <path stroke-linecap="round" stroke-linejoin="round" d="M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9m0 0H9m11 11v-5h-.581m0 0a8.003 8.003 0 01-15.357-2m15.357 2H15" />
        </svg>
      </button>
    </div>

    <div class="flex items-center gap-2">
      <SettingsPanel />
      <span class="text-xs opacity-60">Theme:</span>
      <div class="segment bg-surface-200-800 rounded p-0.5 flex gap-0.5">
        <button
          class="p-1.5 rounded transition-colors"
          class:preset-tonal-primary={themeValue === "system"}
          class:hover:preset-tonal={themeValue !== "system"}
          onclick={() => setTheme("system")}
          title="System"
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
            <path stroke-linecap="round" stroke-linejoin="round" d="M9.75 17L9 20l-1 1h8l-1-1-.75-3M3 13h18M5 17h14a2 2 0 002-2V5a2 2 0 00-2-2H5a2 2 0 00-2 2v10a2 2 0 002 2z" />
          </svg>
        </button>
        <button
          class="p-1.5 rounded transition-colors"
          class:preset-tonal-primary={themeValue === "dark"}
          class:hover:preset-tonal={themeValue !== "dark"}
          onclick={() => setTheme("dark")}
          title="Dark"
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
            <path stroke-linecap="round" stroke-linejoin="round" d="M20.354 15.354A9 9 0 018.646 3.646 9.003 9.003 0 0012 21a9.003 9.003 0 008.354-5.646z" />
          </svg>
        </button>
        <button
          class="p-1.5 rounded transition-colors"
          class:preset-tonal-primary={themeValue === "light"}
          class:hover:preset-tonal={themeValue !== "light"}
          onclick={() => setTheme("light")}
          title="Light"
        >
          <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
            <path stroke-linecap="round" stroke-linejoin="round" d="M12 3v1m0 16v1m9-9h-1M4 12H3m15.364 6.364l-.707-.707M6.343 6.343l-.707-.707m12.728 0l-.707.707M6.343 17.657l-.707.707M16 12a4 4 0 11-8 0 4 4 0 018 0z" />
          </svg>
        </button>
      </div>
    </div>
  </header>

  <!-- Main content -->
  <main class="flex-1 flex overflow-hidden">
    <!-- Left sidebar: Device selector + Diagnostics -->
    <aside class="flex flex-col border-r border-surface-200-800 gap-2 p-2 shrink-0" style="width: {leftWidth}px;">
      <div class="flex-1 min-h-0">
        <DeviceSelector guardSelectionChange={requestDeviceChange} />
      </div>
      <!-- Diagnostics is capped at half the sidebar with internal scroll:
           result cards (health check, SRAM test) grow the panel, and
           uncapped shrink-0 would let them compress the device selector
           into illegible overlap. The cap doubles as the selector's floor. -->
      <div class="shrink-0 max-h-[50%] overflow-y-auto">
        <DiagnosticsPanel />
      </div>
    </aside>

    <!-- Left splitter -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex,a11y_no_noninteractive_element_interactions -->
    <div
      class="w-1 shrink-0 cursor-col-resize hover:bg-primary-500/30 transition-colors self-stretch flex items-center justify-center"
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      onmousedown={(e) => startDrag("left", e)}
      onkeydown={(e) => { if (e.key === "ArrowLeft" || e.key === "ArrowRight") { leftPercent = Math.max(10, Math.min(60, leftPercent + (e.key === "ArrowLeft" ? -2 : 2))); e.preventDefault(); } }}
      title="Drag to resize"
    >
      <div class="w-0.5 h-8 rounded-full bg-surface-300-700"></div>
    </div>

    <!-- Center: Operations + Hex viewer -->
    <section class="flex-1 flex flex-col p-4 gap-4 overflow-hidden min-w-0">
      <!-- Operations panel -->
      <div class="card preset-filled-surface-100-900 border border-surface-200-800 p-4 shrink-0">
        <div class="flex items-center gap-2 mb-3">
          <h2 class="text-sm font-semibold">Operations</h2>
          <select
            class="select text-xs"
            style="width: auto;"
            title="Programming interface"
            bind:value={icspMode}
          >
            <option value="zif">ZIF socket</option>
            <option value="icsp">ICSP</option>
            <option value="icsp_no_vcc">ICSP (no VCC)</option>
          </select>
        </div>

        <div class="flex flex-wrap gap-1.5 mb-3">
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("read")}
            disabled={$isRunning || isLogicDevice}
            class:opacity-60={!$selectedDevice || isLogicDevice}
            title={isLogicDevice ? "Not applicable for logic ICs" : undefined}
            class:border-transparent={$activeOperation !== "read"}
            class:preset-tonal={$activeOperation !== "read"}
            class:border-primary-500={$activeOperation === "read"}
            class:preset-tonal-primary={$activeOperation === "read"}
          >
            Read
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("write")}
            disabled={$isRunning || isLogicDevice}
            class:opacity-60={!$selectedDevice || isLogicDevice}
            title={isLogicDevice ? "Not applicable for logic ICs" : undefined}
            class:border-transparent={$activeOperation !== "write"}
            class:preset-tonal={$activeOperation !== "write"}
            class:border-primary-500={$activeOperation === "write"}
            class:preset-tonal-primary={$activeOperation === "write"}
          >
            Write
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("verify")}
            disabled={$isRunning || isLogicDevice}
            class:opacity-60={!$selectedDevice || isLogicDevice}
            title={isLogicDevice ? "Not applicable for logic ICs" : undefined}
            class:border-transparent={$activeOperation !== "verify"}
            class:preset-tonal={$activeOperation !== "verify"}
            class:border-primary-500={$activeOperation === "verify"}
            class:preset-tonal-primary={$activeOperation === "verify"}
          >
            Verify
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("erase")}
            disabled={$isRunning || isLogicDevice}
            class:opacity-60={!$selectedDevice || isLogicDevice}
            title={isLogicDevice ? "Not applicable for logic ICs" : undefined}
            class:border-transparent={$activeOperation !== "erase"}
            class:preset-tonal={$activeOperation !== "erase"}
            class:border-primary-500={$activeOperation === "erase"}
            class:preset-tonal-primary={$activeOperation === "erase"}
          >
            Erase
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("blank_check")}
            disabled={$isRunning || isLogicDevice}
            class:opacity-60={!$selectedDevice || isLogicDevice}
            title={isLogicDevice ? "Not applicable for logic ICs" : undefined}
            class:border-transparent={$activeOperation !== "blank_check"}
            class:preset-tonal={$activeOperation !== "blank_check"}
            class:border-primary-500={$activeOperation === "blank_check"}
            class:preset-tonal-primary={$activeOperation === "blank_check"}
          >
            Blank Check
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("chip_id")}
            disabled={$isRunning || isLogicDevice}
            class:opacity-60={!$selectedDevice || isLogicDevice}
            title={isLogicDevice ? "Not applicable for logic ICs" : undefined}
            class:border-transparent={$activeOperation !== "chip_id"}
            class:preset-tonal={$activeOperation !== "chip_id"}
            class:border-primary-500={$activeOperation === "chip_id"}
            class:preset-tonal-primary={$activeOperation === "chip_id"}
          >
            Chip ID
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("logic_test")}
            disabled={$isRunning || isNonLogicDevice}
            class:opacity-60={!$selectedDevice || isNonLogicDevice}
            title={isNonLogicDevice ? "Not applicable for this device type" : undefined}
            class:border-transparent={$activeOperation !== "logic_test"}
            class:preset-tonal={$activeOperation !== "logic_test"}
            class:border-primary-500={$activeOperation === "logic_test"}
            class:preset-tonal-primary={$activeOperation === "logic_test"}
          >
            Logic Test
          </button>
          <button
            class="btn px-2 py-1 text-sm border"
            onclick={() => selectOp("config")}
            disabled={$isRunning || ($selectedDevice !== null && !$selectedDevice.config && !isSpiNor)}
            class:opacity-60={!$selectedDevice}
            class:border-transparent={$activeOperation !== "config"}
            class:preset-tonal={$activeOperation !== "config"}
            class:border-primary-500={$activeOperation === "config"}
            class:preset-tonal-primary={$activeOperation === "config"}
          >
            Config
          </button>
          <button
            class="btn preset-tonal px-2 py-1 text-sm"
            onclick={onLoadFile}
            disabled={$isRunning || $hexLoading}
          >
            Load File
          </button>
        </div>

        <!-- Options -->
        {#if $activeOperation}
          <div class="border-t border-surface-200-800 pt-3">
            {#if $activeOperation === "logic_test" && (!$selectedDevice || $selectedDevice.chip_type !== "Logic")}
              <!-- logic_test with no Logic device selected: show Identify UI -->
              <div class="border border-dashed border-surface-300-600 rounded-lg p-4">
                <p class="text-sm font-medium opacity-70 mb-1">Select a logic IC</p>
                <p class="text-xs opacity-50 mb-3">To automatically identify a logic IC, insert it into the ZIF socket (pin 1 at the top{leverAtTop ? ", aligned with the lever" : ", opposite the lever"}), then select its pin count and VCC below and click Identify. Matching results will appear in the table below — click "Select" on a result to choose that device.</p>
                <div class="flex flex-wrap items-end gap-4">
                  <div>
                    <span id="identify-pin-count-label" class="text-xs font-semibold uppercase tracking-wider opacity-60 block mb-1.5">Pin Count</span>
                    <div class="flex flex-wrap gap-1.5" role="group" aria-labelledby="identify-pin-count-label">
                      {#each IDENTIFY_PIN_OPTIONS as p}
                        <button
                          class="btn text-xs px-2.5 py-1 {identifyPinCount === p ? 'preset-tonal-primary font-semibold' : 'preset-tonal'}"
                          onclick={() => identifyPinCount = p}
                          disabled={$isRunning || $identifyRunning}
                        >{p}</button>
                      {/each}
                    </div>
                  </div>
                  <div>
                    <label for="identify-vcc" class="text-xs font-semibold uppercase tracking-wider opacity-60 block mb-1.5">VCC</label>
                    <select id="identify-vcc" class="select text-xs w-24" bind:value={identifyVcc} disabled={$isRunning || $identifyRunning}>
                      <option value="5">5V</option>
                      <option value="3.3">3.3V</option>
                      <option value="2.5">2.5V</option>
                      <option value="1.8">1.8V</option>
                    </select>
                  </div>
                  <button
                    class="btn preset-filled-primary-500 px-3 py-1.5 text-sm font-semibold disabled:opacity-40"
                    onclick={() => doIdentify(identifyPinCount!, identifyVcc)}
                    disabled={!identifyPinCount || !$isConnected || $isRunning || $identifyRunning}
                    title={!identifyPinCount ? "Select a pin count" : !$isConnected ? "No programmer connected" : "Test chip against all matching logic ICs"}
                  >
                    {$identifyRunning ? "Identifying..." : "Identify"}
                  </button>
                </div>
                {#if !$isConnected}
                  <p class="text-xs text-amber-700-200 mt-2">Connect a programmer to use Identify.</p>
                {/if}
              </div>
            {:else if $selectedDevice && ($activeOperation !== "config" || $selectedDevice.config || isSpiNor)}
            {#if $activeOperation !== "config"}
            <div class="flex items-center justify-between mb-2">
              <span class="text-xs font-semibold uppercase tracking-wider opacity-60">Options for {opLabel}</span>
              <button
                class="text-xs opacity-50 hover:opacity-100 underline transition-opacity"
                onclick={() => selectOp($activeOperation!)}
                disabled={$isRunning}
              >
                Reset defaults
              </button>
            </div>
            {/if}
            <div class="space-y-2 mb-3">
              {#if $activeOperation === "erase" && isEraseUnsupported}
                <div class="bg-amber-500/10 border border-amber-500/20 rounded-md px-3 py-1.5">
                  <p class="text-xs text-amber-700-200 font-medium">This device does not support electrical erase. UV EPROMs must be erased with UV light.</p>
                </div>
              {/if}
              {#if $selectedDevice && !$selectedDevice.has_chip_id && ($activeOperation === "read" || $activeOperation === "write" || $activeOperation === "verify")}
                <div class="bg-amber-500/10 border border-amber-500/20 rounded-md px-3 py-1.5">
                  <p class="text-xs text-amber-700-200 font-medium">Warning: This device does not support chip ID verification. Ensure the correct chip is inserted.</p>
                </div>
              {/if}
              {#if isVolatileSram && ($activeOperation === "read" || $activeOperation === "verify" || $activeOperation === "write")}
                <div class="bg-amber-500/10 border border-amber-500/20 rounded-md px-3 py-1.5">
                  <p class="text-xs text-amber-700-200 font-medium">
                    {#if $activeOperation === "write"}
                      Volatile SRAM — keep "Skip verify" unchecked: verify is the read-back that proves the write.
                    {:else}
                      Volatile SRAM — the chip loses its contents on power-off, so a standalone {$activeOperation} returns the power-on signature, not stored data. Use Write + Verify to test it.
                    {/if}
                    {#if $selectedDevice?.name.includes("(TEST)")} If the backup cell is live, use the "(RW)" database entry instead.{/if}
                  </p>
                </div>
              {/if}
              {#each $selectedDevice?.warnings ?? [] as warning}
                <div class="bg-red-500/10 border border-red-500/30 rounded-md px-3 py-1.5">
                  <p class="text-xs text-red-300 font-medium">⚠ {warning}</p>
                </div>
              {/each}
              <!-- Row 1: Format, Page, Size diff -->
              {#if $activeOperation === "read" || $activeOperation === "write" || $activeOperation === "verify"}
                <div class="flex flex-wrap items-center gap-6 text-sm">
                  <div class="flex items-center gap-2">
                    <span class="opacity-60">Format:</span>
                    <select class="select text-sm" bind:value={format}>
                      <option value="auto">Auto</option>
                      <option value="bin">Binary</option>
                      <option value="ihex">Intel HEX</option>
                      <option value="srec">SREC</option>
                      <option value="jedec">JEDEC</option>
                    </select>
                  </div>
                  <div class="flex items-center gap-2">
                    <span class="opacity-60">Page:</span>
                    <select class="select text-sm" bind:value={page}>
                      <option value="code">Code</option>
                      <option value="data">Data</option>
                      <option value="user">User</option>
                    </select>
                  </div>
                  {#if $activeOperation === "write" || $activeOperation === "verify"}
                    <div class="flex items-center gap-2">
                      <span class="opacity-60 whitespace-nowrap">Size diff:</span>
                      <select class="select text-sm" bind:value={sizeMismatch}>
                        <option value="error">Error</option>
                        <option value="warn">Warn</option>
                        <option value="ignore">Ignore</option>
                      </select>
                    </div>
                  {/if}
                  <label class="flex items-center gap-2" title="Verify chip ID before operation">
                    <input type="checkbox" class="checkbox" bind:checked={checkDeviceId} />
                    Chip ID check
                  </label>
                  <label class="flex items-center gap-2" title={pinCheckTooltip}>
                    <input type="checkbox" class="checkbox" bind:checked={pinCheck} disabled={pinCheckDisabled} />
                    Pin Contact Check
                  </label>
                  {#if $activeOperation === "read"}
                    <label class="flex items-center gap-2" title="Read the chip 5 times and compare passes — saves the majority-vote image if reads disagree">
                      <input type="checkbox" class="checkbox" bind:checked={stabilityCheck} />
                      Stability check
                    </label>
                  {/if}
                </div>
              {/if}
              <!-- Row 2: Checkboxes + Advanced toggle -->
              {#if $activeOperation === "write"}
                <div class="flex flex-wrap items-center gap-6 text-sm">
                  <label class="flex items-center gap-2">
                    <input type="checkbox" class="checkbox" bind:checked={skipErase} />
                    Skip erase
                  </label>
                  <label class="flex items-center gap-2">
                    <input type="checkbox" class="checkbox" bind:checked={skipVerify} />
                    Skip verify
                  </label>
                  <label class="flex items-center gap-2" title="Skip writing pages that are all blank (0xFF)">
                    <input type="checkbox" class="checkbox" bind:checked={skipBlank} />
                    Skip blank
                  </label>
                  {#if $selectedDevice?.off_protect_before && $programmer?.model !== "T48" && $programmer?.model !== "T76"}
                    <span class="w-px h-4 bg-surface-300-700 mx-2"></span>
                    <label class="flex items-center gap-2" title="Disable write protection before writing (recommended for protected chips)">
                      <input type="checkbox" class="checkbox" bind:checked={unprotectBefore} />
                      Unprotect before write
                    </label>
                  {/if}
                  {#if $selectedDevice?.protect_after && $programmer?.model !== "T48"}
                    <label class="flex items-center gap-2" title="Re-enable write protection after successful write">
                      <input type="checkbox" class="checkbox" bind:checked={protectAfterOp} />
                      Re-protect after write
                    </label>
                  {/if}
                  <span class="w-px h-4 bg-surface-300-700 mx-2"></span>
                  <button
                    class="text-xs opacity-70 hover:opacity-100 underline transition-opacity"
                    onclick={() => showAdvanced = !showAdvanced}
                    type="button"
                  >
                    {showAdvanced ? "▲ Hide Advanced" : "▼ Advanced"}
                  </button>
                </div>
                <!-- Expanded: Voltage overrides -->
                {#if showAdvanced}
                  {#if $voltageOptions && ($voltageOptions.vcc || $voltageOptions.vpp)}
                    <div class="flex flex-wrap items-center gap-6 text-sm bg-surface-100-900 rounded-md p-2">
                      {#if $voltageOptions.vpp}
                        <div class="flex items-center gap-2">
                          <span class="opacity-60">VPP:</span>
                          <select class="select text-xs" bind:value={overrideVpp}>
                            <option value="">Default ({$selectedDevice?.voltages?.vpp === "—" || $selectedDevice?.voltages?.vpp === "?" ? $selectedDevice?.voltages?.vpp ?? "—" : `${$selectedDevice?.voltages?.vpp}V`})</option>
                            {#each $voltageOptions.vpp as v}
                              <option value={v}>{v}V</option>
                            {/each}
                          </select>
                        </div>
                      {/if}
                      {#if $voltageOptions.vcc}
                        <div class="flex items-center gap-2">
                          <span class="opacity-60">VCC:</span>
                          <select class="select text-xs" bind:value={overrideVcc}>
                            <option value="">Default ({$selectedDevice?.voltages?.vcc === "—" || $selectedDevice?.voltages?.vcc === "?" ? $selectedDevice?.voltages?.vcc ?? "—" : `${$selectedDevice?.voltages?.vcc}V`})</option>
                            {#each $voltageOptions.vcc as v}
                              <option value={v}>{v}V</option>
                            {/each}
                          </select>
                        </div>
                      {/if}
                      {#if $voltageOptions.vcc && !$voltageOptions.is_logic}
                        <div class="flex items-center gap-2">
                          <span class="opacity-60">VDD:</span>
                          <select class="select text-xs" bind:value={overrideVdd}>
                            <option value="">Default ({$selectedDevice?.voltages?.vdd === "—" || $selectedDevice?.voltages?.vdd === "?" ? $selectedDevice?.voltages?.vdd ?? "—" : `${$selectedDevice?.voltages?.vdd}V`})</option>
                            {#each $voltageOptions.vcc as v}
                              <option value={v}>{v}V</option>
                            {/each}
                          </select>
                        </div>
                      {/if}
                      <button
                        class="text-xs opacity-60 hover:opacity-100 underline"
                        onclick={() => { overrideVpp = ""; overrideVcc = ""; overrideVdd = ""; }}
                        type="button"
                      >
                        Reset voltages
                      </button>
                    </div>
                  {:else}
                    <div class="text-xs opacity-50 italic p-2">
                      Voltage overrides not supported for this device
                    </div>
                  {/if}
                {/if}
              {/if}
              {#if $activeOperation === "erase"}
                <div class="flex flex-wrap items-center gap-6 text-sm">
                  <label class="flex items-center gap-2" title="Verify chip ID before operation">
                    <input type="checkbox" class="checkbox" bind:checked={checkDeviceId} />
                    Chip ID check
                  </label>
                  <label class="flex items-center gap-2" title={pinCheckTooltip}>
                    <input type="checkbox" class="checkbox" bind:checked={pinCheck} disabled={pinCheckDisabled} />
                    Pin Contact Check
                  </label>
                </div>
              {/if}
              {#if $activeOperation === "blank_check" || $activeOperation === "chip_id"}
                <div class="flex flex-wrap items-center gap-6 text-sm">
                  <label class="flex items-center gap-2" title={pinCheckTooltip}>
                    <input type="checkbox" class="checkbox" bind:checked={pinCheck} disabled={pinCheckDisabled} />
                    Pin Contact Check
                  </label>
                </div>
              {/if}
              {#if $activeOperation === "logic_test"}
                <div class="flex flex-wrap items-center gap-6 text-sm">
                  {#if $voltageOptions?.vcc}
                    <div class="flex items-center gap-2">
                      <span class="opacity-60">VCC:</span>
                      <select class="select text-xs" bind:value={overrideVcc}>
                        <option value="">Default ({$selectedDevice?.voltages?.vcc === "—" || $selectedDevice?.voltages?.vcc === "?" ? $selectedDevice?.voltages?.vcc ?? "—" : `${$selectedDevice?.voltages?.vcc}V`})</option>
                        {#each $voltageOptions.vcc as v}
                          <option value={v}>{v}V</option>
                        {/each}
                      </select>
                    </div>
                  {/if}
                  <button
                    class="opacity-50 hover:opacity-100 transition-opacity p-1 rounded border border-transparent hover:border-surface-200-800"
                    onclick={() => showLogicHelp = true}
                    title="Logic test help (F1)"
                    aria-label="Logic test help"
                  >
                    <svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 24 24" stroke-width="1.5" stroke="currentColor" class="w-4 h-4">
                      <path stroke-linecap="round" stroke-linejoin="round" d="M11.25 11.25l.041-.02a.75.75 0 011.063.852l-.708 2.836a.75.75 0 001.063.852l.041-.021M21 12a9 9 0 11-18 0 9 9 0 0118 0zm-9-3.75h.008v.008H12V8.25z" />
                    </svg>
                  </button>
                  {#if $selectedDevice?.chip_type === "Logic"}
                    <div class="flex-1"></div>
                    <button
                      class="text-xs px-2.5 py-1 opacity-60 hover:opacity-100 underline transition-opacity"
                      onclick={() => requestDeviceChange(() => void deselectDevice())}
                      disabled={$isRunning || $identifyRunning}
                      title="Deselect this device to identify an unknown logic IC"
                    >
                      Identify unknown logic IC
                    </button>
                  {/if}
                </div>
              {/if}
              {#if $activeOperation === "config"}
                {#if configSchemaMcu}
                  <div class="flex flex-wrap items-center gap-6 text-sm mb-2">
                    <label class="flex items-center gap-2" title={pinCheckTooltip}>
                      <input type="checkbox" class="checkbox" bind:checked={pinCheck} disabled={pinCheckDisabled} />
                      Pin Contact Check
                    </label>
                  </div>
                {/if}
              {/if}
            </div>

            <!-- Batch mode toggle (write only) -->
            {#if $activeOperation === "write" && !$batchActive}
              <div class="flex items-center gap-3 py-2 px-3 rounded-lg bg-surface-100-900 border border-surface-200-800">
                <label class="flex items-center gap-2 cursor-pointer text-sm">
                  <input type="checkbox" bind:checked={$batchModeEnabled} class="accent-primary-600" />
                  <span>Batch Mode</span>
                </label>
                {#if $batchModeEnabled}
                  <input
                    type="text"
                    bind:value={batchCount}
                    placeholder="unlimited"
                    class="w-24 px-2 py-1 text-sm rounded border border-surface-200-800 bg-transparent"
                    title="Number of chips to program (empty = unlimited)"
                  />
                  <span class="text-xs opacity-50">chips</span>
                {/if}
              </div>

              <!-- Serial number config (only when batch mode is on) -->
              {#if $batchModeEnabled}
                <div class="flex flex-col gap-2 py-2 px-3 rounded-lg bg-surface-100-900 border border-surface-200-800">
                  <div class="flex items-center gap-2">
                    <label class="flex items-center gap-2 cursor-pointer text-sm">
                      <input type="checkbox" bind:checked={serialEnabled} class="accent-primary-600" />
                      <span>Serial Number Injection</span>
                    </label>
                    <button
                      class="opacity-50 hover:opacity-100 transition-opacity p-1 rounded border border-transparent hover:border-surface-200-800"
                      onclick={() => showBatchHelp = true}
                      title="Serial number injection help"
                      aria-label="Serial number injection help"
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                        <path stroke-linecap="round" stroke-linejoin="round" d="M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
                      </svg>
                    </button>
                  </div>
                  {#if serialEnabled}
                    <div class="grid grid-cols-3 gap-2 text-xs">
                      <!-- Row 1: Where and what -->
                      <label class="flex flex-col gap-1">
                        <span class="opacity-60">Address (hex, required)</span>
                        <input type="text" bind:value={serialAddr} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent font-mono" placeholder="0x????" />
                      </label>
                      <label class="flex flex-col gap-1">
                        <span class="opacity-60">Start value</span>
                        <input type="text" bind:value={serialStart} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent font-mono" placeholder="1" />
                      </label>
                      <label class="flex flex-col gap-1">
                        <span class="opacity-60">Step</span>
                        <input type="text" bind:value={serialStep} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent font-mono" placeholder="1" />
                      </label>
                      <!-- Row 2: How to encode -->
                      <label class="flex flex-col gap-1">
                        <span class="opacity-60">Format</span>
                        <select bind:value={serialFormat} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent">
                          <option value="bin">Binary</option>
                          <option value="ascii">ASCII</option>
                          <option value="bcd">BCD</option>
                        </select>
                      </label>
                      <label class="flex flex-col gap-1">
                        <span class="opacity-60">Width (bytes)</span>
                        <select bind:value={serialWidth} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent">
                          <option value="1">1</option>
                          <option value="2">2</option>
                          <option value="4">4</option>
                          <option value="8">8</option>
                        </select>
                      </label>
                      <label class="flex flex-col gap-1">
                        <span class="opacity-60">Endian</span>
                        <select bind:value={serialEndian} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent">
                          <option value="little">Little</option>
                          <option value="big">Big</option>
                        </select>
                      </label>
                      <!-- Row 3: Optional -->
                      <label class="flex flex-col gap-1 col-span-3">
                        <span class="opacity-60">Checksum</span>
                        <select bind:value={serialChecksum} class="px-2 py-1 rounded border border-surface-200-800 bg-transparent">
                          <option value="none">None</option>
                          <option value="xor">XOR</option>
                          <option value="crc8">CRC-8</option>
                        </select>
                      </label>
                    </div>
                    <!-- Live preview -->
                    <div class="text-xs opacity-50 font-mono mt-1">
                      {serialPreview}
                    </div>
                    {#if serialOverflow}
                      <div class="text-xs text-red-600 dark:text-red-400 font-medium mt-1">
                        ⚠ {serialOverflow}
                      </div>
                    {/if}
                  {/if}
                </div>
              {/if}
            {/if}

            <!-- Batch progress panel (write only) -->
            {#if $batchActive && $activeOperation === "write"}
              <div class="flex flex-col gap-3 p-4 rounded-lg bg-surface-100-900 border-2 border-primary-500">
                <div class="flex items-center justify-between">
                  <span class="text-sm font-semibold">
                    Batch: Chip {$batchState.chipNumber}{$batchState.total ? ` / ${$batchState.total}` : ""}
                  </span>
                  <span class="text-xs opacity-60">
                    {$batchState.passed} passed · {$batchState.failed} failed
                  </span>
                </div>
                {#if $batchState.lastError}
                  <div class="text-xs text-red-500 bg-red-100 dark:bg-red-900/20 rounded px-2 py-1">
                    Last error: {$batchState.lastError}
                  </div>
                {/if}
                {#if $batchWaiting}
                  <div class="flex gap-2">
                    {#if $batchState.lastError}
                      <button
                        class="btn preset-tonal-warning flex-1 px-4 py-2 text-sm font-semibold"
                        onclick={retryChip}
                      >
                        Retry Chip
                      </button>
                    {/if}
                    <button
                      class="btn preset-filled-primary-500 flex-1 px-4 py-2 text-sm font-semibold"
                      onclick={nextChip}
                    >
                      {#if $batchState.lastError}Skip & Next{:else}Next Chip{/if}
                    </button>
                    <button
                      class="btn preset-tonal-error px-4 py-2 text-sm font-semibold"
                      onclick={stopBatch}
                    >
                      Stop Batch
                    </button>
                  </div>
                {:else}
                  <div class="text-sm opacity-60 text-center py-2">
                    Programming chip {$batchState.chipNumber}...
                  </div>
                {/if}
              </div>
            {/if}

            <!-- Start button — one-shot operations only. Config is an
                 interactive surface, not a one-shot: its actions (Read in the
                 reference CTA or edit-mode footer, Write in the footer) live
                 in the lower-surface panel where they belong, so the strip
                 renders no start button for it. -->
            {#if $activeOperation !== "config"}
            <div class="flex flex-col gap-2">
              {#if opFileHint && !($activeOperation === "write" && hasHexData)}
                <span class="text-xs opacity-60 text-center">{opFileHint}</span>
              {/if}
              {#if $activeOperation === "write" && hasHexData}
                <div class="flex flex-col gap-2">
                  {#if hasPendingHexEdits}
                    <span class="text-xs text-amber-500 text-center">{ $hexEdits.size } pending edit{ $hexEdits.size === 1 ? "" : "s" } will be applied</span>
                  {/if}
                  <button
                    class="btn preset-filled-primary-500 px-6 py-2 text-sm font-semibold disabled:opacity-40"
                    onclick={onWriteFromHex}
                    disabled={$isRunning || !$selectedDevice || $batchActive}
                  >
                    <span>Write from Hex Buffer</span>
                    <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 20 20" fill="currentColor">
                      <path fill-rule="evenodd" d="M10.293 3.293a1 1 0 011.414 0l6 6a1 1 0 010 1.414l-6 6a1 1 0 01-1.414-1.414L14.586 11H3a1 1 0 110-2h11.586l-4.293-4.293a1 1 0 010-1.414z" clip-rule="evenodd" />
                    </svg>
                  </button>
                  <button
                    class="btn preset-tonal px-6 py-2 text-sm font-semibold disabled:opacity-40"
                    onclick={onWriteFromFile}
                    disabled={$isRunning || !$selectedDevice || $batchActive}
                  >
                    <span>Write from File</span>
                    <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 20 20" fill="currentColor">
                      <path fill-rule="evenodd" d="M10.293 3.293a1 1 0 011.414 0l6 6a1 1 0 010 1.414l-6 6a1 1 0 01-1.414-1.414L14.586 11H3a1 1 0 110-2h11.586l-4.293-4.293a1 1 0 010-1.414z" clip-rule="evenodd" />
                    </svg>
                  </button>
                </div>
              {:else}
                <button
                  class="btn preset-filled-primary-500 px-8 py-2.5 text-base font-semibold disabled:opacity-40"
                  onclick={onStart}
                  disabled={$isRunning || !$selectedDevice || ($activeOperation === "erase" && isEraseUnsupported)}
                >
                  <span>{startButtonLabel}</span>
                  <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" viewBox="0 0 20 20" fill="currentColor">
                    <path fill-rule="evenodd" d="M10.293 3.293a1 1 0 011.414 0l6 6a1 1 0 010 1.414l-6 6a1 1 0 01-1.414-1.414L14.586 11H3a1 1 0 110-2h11.586l-4.293-4.293a1 1 0 010-1.414z" clip-rule="evenodd" />
                  </svg>
                </button>
              {/if}
            </div>
            {/if}
            {:else}
              <div class="border border-dashed border-surface-300-600 rounded-lg p-6 text-center">
                <svg xmlns="http://www.w3.org/2000/svg" class="h-8 w-8 mx-auto mb-2 opacity-40" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.5">
                  <path stroke-linecap="round" stroke-linejoin="round" d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z" />
                </svg>
                {#if !$selectedDevice}
                  <p class="text-sm font-medium opacity-70 mb-1">No device selected</p>
                  <p class="text-xs opacity-50">Search for your chip in the Device Selector (left panel) to enable this operation.</p>
                {:else if $activeOperation === "config" && !$selectedDevice.config}
                  <p class="text-sm font-medium opacity-70 mb-1">No configuration available</p>
                  <p class="text-xs opacity-50">This device does not have fuses or lock bits. Select an MCU or PLD in the Device Selector to use this operation.</p>
                {/if}
              </div>
            {/if}
          </div>
        {:else}
          <div class="border-t border-surface-200-800 pt-3">
            <p class="text-sm opacity-50">Select an operation above to configure options.</p>
          </div>
        {/if}

        <!-- Progress panel -->
        <ProgressPanel />
      </div>

      <!-- Config editor / Hex viewer / Logic test grid / Identify results -->
      <div class="flex-1 min-h-0">
        {#if $activeOperation === "config"}
          {#if configSchemaMcu}
            <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full flex flex-col overflow-hidden">
              <!-- Fixed header — provenance state never scrolls away -->
              <div class="shrink-0 px-3 pt-3 pb-2 space-y-2 border-b border-surface-200-800">
                {#if configData === null}
                  <!-- Reference mode: no values exist. Schema below is the
                       interactive datasheet; the two initialization paths
                       are the only ways into edit mode. -->
                  <div class="bg-surface-100-900 border border-surface-300-700 rounded-md px-3 py-2.5 space-y-2">
                    <p class="text-xs opacity-70">No values yet — the layout below is reference only. Read the chip to see its actual configuration, or load factory defaults to edit the template.</p>
                    <div class="flex gap-2">
                      <button
                        class="btn preset-filled-primary-500 text-xs px-3 py-1.5 font-semibold"
                        onclick={doReadConfig}
                        disabled={$isRunning || !$isConnected}
                        title={!$isConnected ? "No programmer connected" : "Read all fuse and lock values from the chip"}
                      >
                        Read Config from Chip
                      </button>
                      <button
                        class="btn preset-tonal text-xs px-3 py-1.5"
                        onclick={loadFactoryDefaults}
                        title="Load database factory defaults as editable working values — a template, not chip data"
                      >
                        Load factory defaults
                      </button>
                    </div>
                  </div>
                {:else if configBaseline.provenance === "invalidated"}
                  <div class="bg-error-500/10 border border-error-500/30 rounded-md px-3 py-1.5">
                    <p class="text-xs text-error-700-300 font-medium">Write incomplete — chip state unknown. Values shown are your working copy; read the chip before trusting them.</p>
                  </div>
                {:else if configBaseline.provenance === "none"}
                  <div class="bg-amber-500/10 border border-amber-500/20 rounded-md px-3 py-1.5">
                    <p class="text-xs text-amber-700-200 font-medium">Factory defaults — the chip's actual values are unknown until you read them.</p>
                  </div>
                {:else if cfgDivergent}
                  <div class="bg-primary-500/10 border border-primary-500/20 rounded-md px-3 py-1.5">
                    <p class="text-xs text-primary-700-200 font-medium">Values below differ from the chip's — writing will program exactly what you see.</p>
                  </div>
                {:else}
                  <div class="bg-primary-500/10 border border-primary-500/20 rounded-md px-3 py-1.5">
                    <p class="text-xs text-primary-700-200 font-medium">Values from the chip.</p>
                  </div>
                {/if}
                {#if $selectedDevice?.invert_fuse_bits && configExpanded}
                  <div class="bg-primary-500/10 border border-primary-500/20 rounded-md px-3 py-2">
                    <p class="text-xs text-primary-700-200 font-medium">AVR fuse convention: bit = 0 means programmed (active), bit = 1 means unprogrammed</p>
                  </div>
                {/if}
              </div>
              <!-- Scrollable values region -->
              <div class="flex-1 min-h-0 overflow-y-auto px-3 py-3 space-y-3">
                <!-- Collapsible fuse/lock bit editor -->
                <div class="bg-surface-100-900 rounded-lg overflow-hidden">
                  <!-- Toggle header with collapsed summary -->
                  <div class="w-full flex items-center gap-2 px-3 py-2">
                    <button
                      class="flex items-center gap-2 text-sm font-semibold opacity-70 hover:opacity-100 transition-opacity"
                      onclick={() => configExpanded = !configExpanded}
                      aria-expanded={configExpanded}
                    >
                      <svg
                        class="h-4 w-4 transition-transform shrink-0"
                        style:transform={configExpanded ? "rotate(90deg)" : "rotate(0deg)"}
                        xmlns="http://www.w3.org/2000/svg"
                        fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2"
                      >
                        <path stroke-linecap="round" stroke-linejoin="round" d="M9 5l7 7-7 7" />
                      </svg>
                      <span class="uppercase tracking-wider">Config</span>
                    </button>
                    <button
                      class="opacity-50 hover:opacity-100 transition-opacity p-1 rounded border border-transparent hover:border-surface-200-800 shrink-0"
                      onclick={() => showConfigHelp = true}
                      title="Config help"
                      aria-label="Config help"
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                        <path stroke-linecap="round" stroke-linejoin="round" d="M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
                      </svg>
                    </button>
                    <div class="flex-1"></div>
                    {#if configData !== null}
                      <button
                        class="text-xs opacity-50 hover:opacity-100 underline transition-opacity shrink-0"
                        onclick={loadFactoryDefaults}
                        disabled={$isRunning}
                        title="Replace working values with database factory defaults"
                      >
                        Load factory defaults
                      </button>
                    {/if}
                  </div>
                    <!-- Collapsed: hex summary — inputs in edit mode,
                         display text in reference mode (no input elements
                         exist without provenance-backed values). -->
                    {#if !configExpanded}
                      <div class="flex flex-wrap items-center gap-x-3 gap-y-1 ml-2 flex-1">
                        {#each cfgRows as row}
                          <div class="flex items-center gap-1">
                            <span class="text-xs font-mono opacity-50" title="{row.schema.name} — factory default: 0x{formatFuseHex(row.schema.default_value)}">{row.schema.display_name}:</span>
                            {#if row.value === null}
                              <span class="text-xs font-mono px-1 py-0.5 opacity-40 select-none">{"-".repeat(fuseHexDigits())}</span>
                            {:else}
                              <input
                                type="text"
                                class="input text-xs font-mono px-1 py-0.5"
                                style:width={fuseInputWidth()}
                                value={formatFuseHex(row.value)}
                                onchange={(e) => {
                                  const v = parseInt(e.currentTarget.value, 16);
                                  if (!isNaN(v) && v >= 0 && v <= fuseMaxValue()) setCfgValue(row.index, v);
                                }}
                                onclick={(e) => e.stopPropagation()}
                                maxlength={fuseHexDigits()}
                                class:cfg-dirty-hex={(configDiff?.xorFuse[row.index] ?? 0) !== 0}
                              />
                            {/if}
                          </div>
                        {/each}
                        {#each lockRows as row}
                          <div class="flex items-center gap-1">
                            <span class="text-xs font-mono opacity-50" title="{row.schema.name} — factory default: 0x{formatFuseHex(row.schema.default_value)}">{row.schema.display_name}:</span>
                            {#if row.value === null}
                              <span class="text-xs font-mono px-1 py-0.5 opacity-40 select-none">{"-".repeat(fuseHexDigits())}</span>
                            {:else}
                              <input
                                type="text"
                                class="input text-xs font-mono px-1 py-0.5"
                                style:width={fuseInputWidth()}
                                value={formatFuseHex(row.value)}
                                onchange={(e) => {
                                  const v = parseInt(e.currentTarget.value, 16);
                                  if (!isNaN(v) && v >= 0 && v <= fuseMaxValue()) setLockValue(row.index, v);
                                }}
                                onclick={(e) => e.stopPropagation()}
                                maxlength={fuseHexDigits()}
                                class:cfg-dirty-hex={(configDiff?.xorLock[row.index] ?? 0) !== 0}
                              />
                            {/if}
                          </div>
                        {/each}
                      </div>
                    {/if}
                  <!-- Expanded: full bit-level decoder -->
                  {#if configExpanded}
                    <div class="px-3 pb-3">
                      {#key selectedDeviceKey}
                      <div class="flex flex-wrap gap-3">
                        {#if $fuseBitDefs}
                          {@const totalCards = cfgRows.length + lockRows.length}
                          {@const singleCard = totalCards === 1}
                          <!-- Bit-level fuse decoder (AVR configs with known bit layouts) -->
                          {#if cfgRows.length > 0}
                            <div class="flex flex-wrap gap-2 flex-1 items-stretch">
                              {#each cfgRows as row}
                                {@const byteDef = $fuseBitDefs.fuse_bytes[row.index]}
                                {#if byteDef}
                                  <FuseBitDecoder
                                    byteDef={byteDef}
                                    value={row.value}
                                    defaultValue={row.schema.default_value}
                                    displayName={row.schema.display_name}
                                    invertFuseBits={$selectedDevice?.invert_fuse_bits ?? false}
                                    onchange={(v) => setCfgValue(row.index, v)}
                                    isSingleCard={singleCard}
                                    dirtyMask={configDiff?.xorFuse[row.index] ?? 0}
                                    onshowinfo={(bit, x, y) => showFuseBitInfo("fuse", row.index, bit, x, y)}
                                  />
                                {:else}
                                  <!-- Fallback: no bit def for this fuse byte -->
                                  <div class="bg-surface-100-900 rounded-lg p-3 space-y-2">
                                    <div class="flex items-center justify-between">
                                      <span class="text-xs font-semibold opacity-70 uppercase tracking-wider">{row.schema.display_name}</span>
                                      <div class="flex items-center gap-2">
                                        <span class="text-xs font-mono opacity-50">0x</span>
                                        {#if row.value === null}
                                          <span class="text-xs font-mono px-1 py-0.5 opacity-40 select-none">{"-".repeat(fuseHexDigits())}</span>
                                        {:else}
                                          <input
                                            type="text"
                                            class="input text-xs font-mono px-1 py-0.5"
                                            style:width={fuseInputWidth()}
                                            value={formatFuseHex(row.value)}
                                            onchange={(e) => {
                                              const v = parseInt(e.currentTarget.value, 16);
                                              if (!isNaN(v) && v >= 0 && v <= fuseMaxValue()) setCfgValue(row.index, v);
                                            }}
                                            maxlength={fuseHexDigits()}
                                            class:cfg-dirty-hex={(configDiff?.xorFuse[row.index] ?? 0) !== 0}
                                          />
                                        {/if}
                                      </div>
                                    </div>
                                  </div>
                                {/if}
                              {/each}
                            </div>
                          {/if}
                          {#if lockRows.length > 0}
                            <div class="flex flex-col gap-2 flex-1 items-start">
                              {#each lockRows as row (selectedDeviceKey + '-lock-' + row.index)}
                                {@const byteDef = $fuseBitDefs.lock_bytes[row.index]}
                                {#if byteDef}
                                  <FuseBitDecoder
                                    byteDef={byteDef}
                                    value={row.value}
                                    defaultValue={row.schema.default_value}
                                    displayName={row.schema.display_name}
                                    invertFuseBits={$selectedDevice?.invert_fuse_bits ?? false}
                                    onchange={(v) => setLockValue(row.index, v)}
                                    isSingleCard={singleCard}
                                    dirtyMask={configDiff?.xorLock[row.index] ?? 0}
                                    onshowinfo={(bit, x, y) => showFuseBitInfo("lock", row.index, bit, x, y)}
                                  />
                                {:else}
                                  <div class="bg-surface-100-900 rounded-lg p-3 space-y-2">
                                    <div class="flex items-center justify-between">
                                      <span class="text-xs font-semibold opacity-70 uppercase tracking-wider">{row.schema.display_name}</span>
                                      <div class="flex items-center gap-2">
                                        <span class="text-xs font-mono opacity-50">0x</span>
                                        {#if row.value === null}
                                          <span class="text-xs font-mono px-1 py-0.5 opacity-40 select-none">{"-".repeat(fuseHexDigits())}</span>
                                        {:else}
                                          <input
                                            type="text"
                                            class="input text-xs font-mono px-1 py-0.5"
                                            style:width={fuseInputWidth()}
                                            value={formatFuseHex(row.value)}
                                            onchange={(e) => {
                                              const v = parseInt(e.currentTarget.value, 16);
                                              if (!isNaN(v) && v >= 0 && v <= fuseMaxValue()) setLockValue(row.index, v);
                                            }}
                                            maxlength={fuseHexDigits()}
                                            class:cfg-dirty-hex={(configDiff?.xorLock[row.index] ?? 0) !== 0}
                                          />
                                        {/if}
                                      </div>
                                    </div>
                                  </div>
                                {/if}
                              {/each}
                            </div>
                          {/if}
                        {:else}
                          <!-- Hex-only fallback (no bit definitions available) -->
                          {#if cfgRows.length > 0}
                            <div class="bg-surface-100-900 rounded-lg p-3 space-y-2 flex-1 min-w-[240px]">
                              <span class="text-xs font-semibold opacity-70 uppercase tracking-wider">Fuses</span>
                              {#each cfgRows as row}
                                <div class="flex items-center gap-3">
                                  <span class="text-xs font-mono font-semibold opacity-70 w-12">{row.schema.name}</span>
                                  {#if row.value === null}
                                    <span class="text-xs font-mono px-1 py-0.5 opacity-40 select-none">{"-".repeat(fuseHexDigits())}</span>
                                  {:else}
                                    <input
                                      type="text"
                                      class="input text-xs font-mono px-1 py-0.5"
                                      style:width={fuseInputWidth()}
                                      value={formatFuseHex(row.value)}
                                      onchange={(e) => {
                                        const v = parseInt(e.currentTarget.value, 16);
                                        if (!isNaN(v) && v >= 0 && v <= fuseMaxValue()) setCfgValue(row.index, v);
                                      }}
                                      class:cfg-dirty-hex={(configDiff?.xorFuse[row.index] ?? 0) !== 0}
                                    />
                                  {/if}
                                  <span class="flex items-center gap-2 text-xs flex-1">
                                    <span class={isDangerousFuse(row.schema.name) ? "text-red-500 font-semibold" : ""}>{row.schema.display_name}</span>
                                    {#if isDangerousFuse(row.schema.name)}<span class="text-red-500 text-[10px]" title="Dangerous — may disable programming access">!</span>{/if}
                                  </span>
                                </div>
                              {/each}
                            </div>
                          {/if}
                          {#if lockRows.length > 0}
                            <div class="bg-surface-100-900 rounded-lg p-3 space-y-2 flex-1 min-w-[240px]">
                              <span class="text-xs font-semibold opacity-70 uppercase tracking-wider">Lock Bits</span>
                              {#each lockRows as row}
                                <div class="flex items-center gap-3">
                                  <span class="text-xs font-mono font-semibold opacity-70 w-12">{row.schema.name}</span>
                                  {#if row.value === null}
                                    <span class="text-xs font-mono px-1 py-0.5 opacity-40 select-none">{"-".repeat(fuseHexDigits())}</span>
                                  {:else}
                                    <input
                                      type="text"
                                      class="input text-xs font-mono px-1 py-0.5"
                                      style:width={fuseInputWidth()}
                                      value={formatFuseHex(row.value)}
                                      onchange={(e) => {
                                        const v = parseInt(e.currentTarget.value, 16);
                                        if (!isNaN(v) && v >= 0 && v <= fuseMaxValue()) setLockValue(row.index, v);
                                      }}
                                      class:cfg-dirty-hex={(configDiff?.xorLock[row.index] ?? 0) !== 0}
                                    />
                                  {/if}
                                  <span class="flex items-center gap-2 text-xs flex-1">
                                    <span>{row.schema.display_name}</span>
                                  </span>
                                </div>
                              {/each}
                            </div>
                          {/if}
                        {/if}
                      </div>
                      {/key}
                    </div>
                  {/if}
                </div>
                {#if (configData?.user_fuses.length ?? 0) > 0}
                  <div class="bg-surface-100-900 rounded-lg p-3 space-y-2">
                    <span class="text-xs font-semibold opacity-70 uppercase tracking-wider">User/ID Fuses</span>
                    <div class="text-xs font-mono opacity-70">{configData?.user_fuses.map(b => b.toString(16).padStart(2, '0').toUpperCase()).join(' ')}</div>
                  </div>
                {/if}
                {#if (configData?.calibration.length ?? 0) > 0}
                  {@const calib = decodeBackupCalibration(configData?.calibration ?? [])}
                  <div class="bg-surface-100-900 rounded-lg p-3 space-y-2">
                    <span class="text-xs font-semibold opacity-70 uppercase tracking-wider">Factory Calibration — backup copy</span>
                    <div class="text-xs font-mono opacity-70">{configData?.calibration.map(b => b.toString(16).padStart(2, '0').toUpperCase()).join(' ')}</div>
                    <div class="text-xs opacity-70">{describeBackupCalibration(calib)}</div>
                    <div class="text-xs opacity-50">Recovered from configuration memory — survives chip erase. Writing the main calibration word back is not currently possible; treat erase as destructive to oscillator calibration.</div>
                    <div>
                      <button
                        class="btn text-xs px-2 py-1 preset-tonal"
                        onclick={saveCalibrationBackup}
                        title="Save the backup calibration bytes to a file (raw binary, same format as CLI -c calibration)"
                      >
                        Save backup…
                      </button>
                    </div>
                  </div>
                {/if}
              </div>
              <!-- Fixed footer — the action buttons never scroll out of
                   reach. Read is the quiet truth-refresh; Write carries
                   the danger styling because it is the consequential act. -->
              {#if configData !== null}
                <div class="shrink-0 border-t border-surface-200-800 px-3 py-2 flex gap-2">
                  <button
                    class="btn text-sm px-3 py-2 font-semibold opacity-60 hover:opacity-100 disabled:opacity-30 transition-opacity"
                    onclick={revertConfigChanges}
                    disabled={!cfgDivergent || $isRunning}
                    title={cfgDivergent
                      ? `Discard ${configDiff?.count ?? 0} changed bit${(configDiff?.count ?? 0) === 1 ? "" : "s"} — restore the chip's values`
                      : "No changes to revert — working values match the chip"}
                  >
                    Revert Changes
                  </button>
                  <button
                    class="btn preset-tonal text-sm px-3 py-2 flex-1 font-semibold"
                    onclick={doReadConfig}
                    disabled={$isRunning || !$isConnected}
                    title={!$isConnected ? "No programmer connected" : "Re-read all fuse and lock values from the chip"}
                  >
                    Read Config from Chip
                  </button>
                  <button
                    class="btn preset-tonal-error text-sm px-3 py-2 flex-1 font-semibold"
                    onclick={writeAllFuses}
                    disabled={cfgWriteGate === "disabled-clean" || $isRunning}
                    title={cfgWriteGate === "disabled-clean"
                      ? "No changes to write — working values match the chip"
                      : cfgWriteGate === "strong-confirm"
                        ? "Write without a chip read — unconditional overwrite of unknown configuration"
                        : "Write working values to the chip"}
                  >
                    Write Config to Chip
                  </button>
                </div>
              {/if}
            </div>
          {:else if isSpiNor}
            <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full overflow-y-auto p-3">
              <!-- 25-series SPI NOR: status register panel (no MCU fuses) -->
              <div class="col-span-2 space-y-3">
                <div class="bg-surface-100-900 rounded-lg p-3 space-y-3">
                  <div class="flex items-center gap-2">
                    <span class="uppercase tracking-wider text-sm font-semibold opacity-70">SPI Status Register</span>
                    <button
                      class="opacity-50 hover:opacity-100 transition-opacity p-1 rounded border border-transparent hover:border-surface-200-800 shrink-0"
                      onclick={() => showSpiSrHelp = true}
                      title="Status register help"
                      aria-label="Status register help"
                    >
                      <svg xmlns="http://www.w3.org/2000/svg" class="h-4 w-4" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="2">
                        <path stroke-linecap="round" stroke-linejoin="round" d="M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z" />
                      </svg>
                    </button>
                    <div class="flex-1"></div>
                    <span class="text-xs font-mono opacity-50">SR:</span>
                    <input
                      type="text"
                      class="input text-xs font-mono px-1 py-0.5 w-14 text-center"
                      value={spiStatus === null ? "" : srHex()}
                      placeholder="--"
                      onchange={(e) => {
                        const v = parseInt(e.currentTarget.value, 16);
                        if (!isNaN(v) && v >= 0 && v <= 0xff) spiStatus = v;
                      }}
                      onclick={(e) => e.stopPropagation()}
                      maxlength={2}
                    />
                    <button
                      class="btn preset-tonal text-xs px-2.5 py-1 disabled:opacity-40"
                      onclick={readSpiStatus}
                      disabled={$isRunning || !$isConnected}
                    >
                      Read
                    </button>
                    <button
                      class="btn preset-tonal text-xs px-2.5 py-1 disabled:opacity-40"
                      onclick={writeSpiStatus}
                      disabled={$isRunning || !$isConnected || spiStatus === null}
                    >
                      Write
                    </button>
                  </div>
                  <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
                    {#each SR_BITS as bit}
                      <label
                        class="flex items-center gap-1 text-xs font-mono"
                        class:opacity-40={bit.ro}
                        title={bit.ro ? `${bit.name} — driven by the chip, read-only` : undefined}
                      >
                        <input
                          type="checkbox"
                          class="checkbox"
                          disabled={bit.ro || spiStatus === null}
                          checked={spiStatus !== null && (spiStatus & (1 << bit.bit)) !== 0}
                          onchange={(e) => toggleSrBit(bit.bit, e.currentTarget.checked)}
                        />
                        {bit.name}{bit.ro ? " (RO)" : ""}
                      </label>
                    {/each}
                  </div>
                  <p class="text-xs opacity-60">
                    Block-protect (BP) and SRP bits are non-volatile — they persist across power cycles.
                    WEL/WIP are driven by the chip. Bit names follow the common SR1 layout; extended parts
                    (e.g. MX25L8006E, BP0–BP3 in bits 2–5) differ — check the datasheet.
                  </p>
                </div>
              </div>
            </div>
          {:else}
            <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full flex items-center justify-center">
              <p class="text-sm opacity-50">No configuration data for this device.</p>
            </div>
          {/if}
        {:else if $activeOperation === "logic_test"}
          {#if !$selectedDevice || $selectedDevice.chip_type !== "Logic"}
            <!-- "Select a logic IC" mode: results table always visible -->
            {#if $identifyResults && $identifyResults.length > 0}
              <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full overflow-hidden">
                <IdentifyResults results={$identifyResults} guardSelectionChange={requestDeviceChange} />
              </div>
            {:else}
              <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full overflow-hidden">
                <IdentifyResults results={[]} guardSelectionChange={requestDeviceChange} />
              </div>
            {/if}
          {:else if $identifyResults}
            <!-- Logic device selected but identify results still visible -->
            <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full overflow-hidden">
              <IdentifyResults results={$identifyResults} guardSelectionChange={requestDeviceChange} />
            </div>
          {:else if $logicTestResult}
            <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full overflow-hidden">
              <LogicTestGrid result={$logicTestResult} />
            </div>
          {:else}
            <div class="card preset-filled-surface-100-900 border border-surface-200-800 h-full flex items-center justify-center">
              <div class="text-center">
                <svg xmlns="http://www.w3.org/2000/svg" class="h-8 w-8 mx-auto mb-2 opacity-40" fill="none" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.5">
                  <path stroke-linecap="round" stroke-linejoin="round" d="M3.75 3v5.25M21 3v5.25M3.75 13.5h16.5M3.75 18.75h16.5M3 9v9M21 9v9" />
                </svg>
                <p class="text-sm font-medium opacity-70 mb-1">No test results yet</p>
                <p class="text-xs opacity-50">Click "Start Logic Test" above to run the test vector suite.</p>
              </div>
            </div>
          {/if}
        {:else}
          <HexViewer />
        {/if}
      </div>
    </section>

    <!-- Right splitter -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex,a11y_no_noninteractive_element_interactions -->
    <div
      class="w-1 shrink-0 cursor-col-resize hover:bg-primary-500/30 transition-colors self-stretch flex items-center justify-center"
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      onmousedown={(e) => startDrag("right", e)}
      onkeydown={(e) => { if (e.key === "ArrowLeft" || e.key === "ArrowRight") { rightPercent = Math.max(10, Math.min(60, rightPercent + (e.key === "ArrowLeft" ? -2 : 2))); e.preventDefault(); } }}
      title="Drag to resize"
    >
      <div class="w-0.5 h-8 rounded-full bg-surface-300-700"></div>
    </div>

    <!-- Right sidebar: Terminal log + ZIF diagram -->
    <aside class="flex flex-col border-l border-surface-200-800 gap-2 p-2 shrink-0" style="width: {rightWidth}px;">
      <div class="flex-1 min-h-0">
        <TerminalLog />
      </div>
      <div class="shrink-0">
        {#if icspMode !== "zif"}
          <IcspConnectorDiagram />
        {:else}
          <ZifSocketDiagram badPins={$pinTestResult?.bad_pins ?? []} expectedPins={$pinTestResult?.expected_pins ?? []} untestablePins={$pinTestResult?.untestable_pins ?? []} pinTestActive={$pinTestResult?.supported && $pinTestResult?.pass !== undefined} previewPinCount={!$selectedDevice && $activeOperation === "logic_test" ? identifyPinCount : null} identifyMode={!$selectedDevice && $activeOperation === "logic_test"} />
          {#if $pinTestResult}
            <div class="border border-surface-200-800 p-2 mt-1 flex items-start justify-between gap-2">
              <div>
                {#if $pinTestResult.supported && $pinTestResult.pass}
                  <div class="flex items-center gap-2 text-sm text-success-500-400">
                    <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2"><path d="M16.667 5L7.5 14.167 3.333 10"/></svg>
                    All pins OK
                  </div>
                  <p class="text-xs opacity-60 mt-1">All contacted pins passed.</p>
                {:else if $pinTestResult.supported && !$pinTestResult.pass}
                  <div class="flex items-center gap-2 text-sm text-error-500-400">
                    <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2"><path d="M10 1.667L18.333 16.667H1.667L10 1.667z M10 7.5v5 M10 14.167v0.833"/></svg>
                    Bad contact on {$pinTestResult.bad_pins.length} pin(s)
                  </div>
                  <div class="text-xs font-mono text-error-500-400 mt-1">
                    Bad pins: {$pinTestResult.bad_pins.join(", ")}
                  </div>
                  {#if $pinTestResult.expected_pins.length > 0 && $pinTestResult.bad_pins.length === $pinTestResult.expected_pins.length}
                    <p class="text-xs opacity-60 mt-1">Every expected pin is open — is a chip seated in the socket?</p>
                  {:else}
                    <p class="text-xs opacity-60 mt-1">Check chip insertion and socket contacts for the highlighted pins.</p>
                  {/if}
                {:else}
                  <div class="text-sm text-warning-500-400">{$pinTestResult.message}</div>
                {/if}
              </div>
              <button
                class="shrink-0 text-xs px-2 py-1 border border-surface-200-800 hover:bg-surface-200-800 opacity-70 hover:opacity-100 transition-opacity"
                onclick={() => clearPinTestResult()}
              >Clear</button>
            </div>
          {/if}
        {/if}
      </div>
    </aside>
  </main>

  {#if showConfigHelp}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={configHelpBackdrop.onmousedown}
      onmouseup={configHelpBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 380px; max-width: 480px; max-height: 80vh; overflow-y: auto;">
        <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;">
          <div style="font-size: 15px; font-weight: 600;">Config &amp; Fuses Help</div>
          <button
            style="padding: 2px 8px; border: none; background: transparent; cursor: pointer; font-size: 16px; opacity: 0.6;"
            onclick={() => showConfigHelp = false}
            title="Close"
          >✕</button>
        </div>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Fuse Basics</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>Fuses are non-volatile configuration bits that control chip behavior (clock source, watchdog, reset, etc.)</li>
          <li>Edit each fuse via its <b>hex input</b> field or by clicking individual <b>bit cells</b> in the decoder grid. Both stay in sync — editing hex updates the bits, and clicking bits updates the hex.</li>
          <li>For <b>AVR</b> chips: programmed = bit is 0 (active-low). The decoder shows "Programmed"/"Unprogrammed" labels.<br>For <b>PIC</b> and others: programmed = bit is 1. The decoder shows raw 1/0 values.</li>
          <li><b>AVR</b> fuse bytes are 8-bit. <b>PIC</b> config words vary by family: 12-bit (baseline PIC10F/PIC12F5/PIC16F), 14-bit (mid-range PIC12F/PIC16F), or 16-bit (PIC18F, packed as high:low byte).</li>
          <li>Before any read, the panel is a <b>reference</b>: the layout, bit names, and descriptions render with no values — factory defaults appear in tooltips only, never as values.<br><b>Read Config from Chip</b> establishes the chip baseline and enters edit mode. <b>Load factory defaults</b> explicitly seeds the template as working values (the factory-reset workflow).<br><b>Write Config to Chip</b> writes all fuses and lock bits — without a prior read it is an unconditional overwrite and the confirmation says so. Every write first re-reads the chip (aborting if it changed since the baseline) and verifies the result by read-back; the panel only ever trusts verified bytes.</li>
<li>For <b>baseline PICs</b> (PIC10F2xx / PIC12F5xx / PIC16F5xx) a <b>factory calibration</b> card may appear: the backup copy of the oscillator calibration constant, recovered from configuration memory — where it survives chip erase. The main calibration word in program memory does <b>not</b>: erase destroys it irreversibly, and it cannot be rewritten with this software. Record the constant (Save backup on the card) before experimenting. The card shows the factory original — it cannot tell you whether the chip's active calibration word is currently intact.</li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Bit-Level Decoder</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>Each config word is displayed as a grid of clickable bit cells (MSB left, LSB right) with named fields and descriptions below.</li>
          <li>Click a bit cell to toggle that bit. The hex value updates automatically.</li>
          <li>Multi-bit fields (e.g. FOSC3:FOSC0, BBSIZ1:BBSIZ0) are shown as individual bits — toggle each bit separately.</li>
          <li>Coverage: all 18 AVR config variants and all database-referenced PIC config variants have bit-level definitions. A few PIC configs with database/datasheet discrepancies fall back to hex-only input (no bit grid).</li>
          <li>Bit definitions are sourced from avr-libc, Microchip datasheets, and gputils configuration documentation.</li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Dangerous Fuses <span style="color: #dc2626;">(!)</span></div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li><b style="color: #dc2626;">RSTDISBL</b> — disables the reset pin. After writing, you can't reprogram via ISP. Requires high-voltage programming to recover.</li>
          <li><b style="color: #dc2626;">SPIEN</b> — disables SPI programming. If disabled, you can't reprogram via SPI. Requires parallel or HV programming to recover.</li>
          <li><b style="color: #dc2626;">JTAGEN</b> — disables JTAG. May lock out JTAG-based debuggers.</li>
          <li><b style="color: #dc2626;">DWEN</b> — enables debugWIRE, which can interfere with normal ISP programming.</li>
          <li>These fuses are highlighted in <span style="color: #dc2626;">red</span>. Double-check before writing.</li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Lock Bits</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>Lock bits control read/write protection of the chip's flash memory.</li>
          <li>Setting lock bits can prevent future reads or writes. Clearing them usually requires a chip erase.</li>
          <li>For <b>AVR</b>: only the LB bits (bits 1:0) control external ISP read/write. BLB0 and BLB1 only affect internal SPM/LPM access and do not prevent external programming. The app only warns when LB bits indicate external protection.</li>
          <li>For <b>PIC</b>: config words include code protection bits (CP, CPB, CPD, WRT, WRTC, WRTB, WRTD, EBTR). Setting these can prevent future reads or writes. A chip erase is usually required to clear them.</li>
          <li>Read the chip's lock protection status before writing (the app warns if the chip is locked).</li>
        </ul>

        <div style="text-align: center; margin-top: 12px; font-size: 11px; opacity: 0.5;">
          Press <span style="font-family: 'Hack', 'Consolas', monospace;">Esc</span> or click outside to close
        </div>
      </div>
    </div>
  {/if}

  {#if showSpiSrHelp}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={spiSrHelpBackdrop.onmousedown}
      onmouseup={spiSrHelpBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 380px; max-width: 480px; max-height: 80vh; overflow-y: auto;">
        <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;">
          <div style="font-size: 15px; font-weight: 600;">SPI Status Register Help</div>
          <button
            style="padding: 2px 8px; border: none; background: transparent; cursor: pointer; font-size: 16px; opacity: 0.6;"
            onclick={() => showSpiSrHelp = false}
            title="Close"
          >✕</button>
        </div>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">What it is</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>25-series SPI NOR flash chips carry a status register controlling write protection — the same register XGPro shows as radio buttons + a hex field.</li>
          <li><b>Read</b> fetches the live register. <b>Write</b> sends the edited byte and shows the read-back, so you can see what actually stuck.</li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Bits (common SR1 layout)</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li><b>WIP</b> (bit 0) — write in progress. Driven by the chip, read-only.</li>
          <li><b>WEL</b> (bit 1) — write-enable latch. Driven by the chip, read-only.</li>
          <li><b>BP0–BP2</b> (bits 2–4) — block protect: which memory regions refuse erase/write. <b>Non-volatile</b> on most parts.</li>
          <li><b>SRP</b> (bit 7) — status-register protect: can lock the SR itself (with /WP low).</li>
          <li>Layouts vary: Macronix parts like MX25L8006E use <b>BP0–BP3</b> in bits 2–5 and call bit 7 <b>SRWD</b>; others put TB/SEC/CMP in bits 3–6. Check the datasheet.</li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Caution</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>BP/SRP bits <b>survive power cycles</b> — a write can leave the chip permanently protected until cleared.</li>
          <li>Recovery: write <b>0x00</b>, or use <b>Protect Off</b> (clears BP bits on T76, verified).</li>
          <li>Verified working on T76, TL866A, and T48. If your programmer reports no register, the panel shows a warning instead.</li>
        </ul>

        <div style="text-align: center; margin-top: 12px; font-size: 11px; opacity: 0.5;">
          Press <span style="font-family: 'Hack', 'Consolas', monospace;">Esc</span> or click outside to close
        </div>
      </div>
    </div>
  {/if}

  {#if showBatchHelp}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={batchHelpBackdrop.onmousedown}
      onmouseup={batchHelpBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 380px; max-width: 500px; max-height: 80vh; overflow-y: auto;">
        <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;">
          <div style="font-size: 15px; font-weight: 600;">Serial Number Injection Help</div>
          <button
            style="padding: 2px 8px; border: none; background: transparent; cursor: pointer; font-size: 16px; opacity: 0.6;"
            onclick={() => showBatchHelp = false}
            title="Close"
          >✕</button>
        </div>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Serial Number Injection</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>Injects a unique serial number into each chip during batch programming.</li>
          <li>The serial is written at the specified address in the chip's memory, overwriting the firmware data at that location.</li>
          <li>The firmware file is read fresh for each chip and patched in memory — the original file is not modified.</li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Fields</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li><b>Address</b> — byte offset in the chip's memory where the serial is written (hex, e.g., <span style="font-family: 'Hack', 'Consolas', monospace;">0x1FF0</span>). Required.</li>
          <li><b>Start value</b> — serial number for the first chip (decimal or hex with <span style="font-family: 'Hack', 'Consolas', monospace;">0x</span> prefix). Default: 1.</li>
          <li><b>Step</b> — increment per chip. Default: 1. Can be 0 for the same serial on every chip.</li>
          <li><b>Format</b> — how the serial is encoded:
            <ul style="padding-left: 18px; margin-top: 4px;">
              <li><b>Binary</b> — raw bytes in the specified width and endianness</li>
              <li><b>ASCII</b> — zero-padded decimal string (e.g., <span style="font-family: 'Hack', 'Consolas', monospace;">00000001</span>)</li>
              <li><b>BCD</b> — binary-coded decimal, two digits per byte</li>
            </ul>
          </li>
          <li><b>Width</b> — number of bytes written (1, 2, 4, or 8). For ASCII, this determines the string length.</li>
          <li><b>Endian</b> — byte order for binary format (little-endian or big-endian). Ignored for ASCII/BCD.</li>
          <li><b>Checksum</b> — optional checksum appended after the serial bytes:
            <ul style="padding-left: 18px; margin-top: 4px;">
              <li><b>None</b> — no checksum</li>
              <li><b>XOR</b> — XOR of all serial bytes</li>
              <li><b>CRC-8</b> — CRC-8/CCITT of all serial bytes</li>
            </ul>
          </li>
        </ul>

        <div style="font-size: 13px; font-weight: 600; margin-bottom: 6px; opacity: 0.8;">Validation</div>
        <ul style="font-size: 12px; line-height: 1.5; padding-left: 18px; margin: 0 0 14px 0;">
          <li>The live preview shows the serial range and encoding (e.g., "Chip 1 of 10: serial 1 → 10, 4 bytes at 0x1FF0").</li>
          <li>Overflow detection warns if the serial value exceeds the width's maximum (e.g., 0xFFFF for 2-byte) and blocks batch start.</li>
          <li>Empty address or invalid start value blocks batch start with an error in the terminal log.</li>
        </ul>

        <div style="text-align: center; margin-top: 12px; font-size: 11px; opacity: 0.5;">
          Press <span style="font-family: 'Hack', 'Consolas', monospace;">Esc</span> or click outside to close
        </div>
      </div>
    </div>
  {/if}

  {#if showLogicHelp}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={logicHelpBackdrop.onmousedown}
      onmouseup={logicHelpBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 360px; max-width: 460px; max-height: 80vh; overflow-y: auto;">
        <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 16px;">
          <div style="font-size: 15px; font-weight: 600;">Logic Test Help</div>
          <button
            style="padding: 2px 8px; border: none; background: transparent; cursor: pointer; font-size: 16px; opacity: 0.6;"
            onclick={() => showLogicHelp = false}
            title="Close"
          >✕</button>
        </div>

        <p style="font-size: 12px; line-height: 1.5; margin: 0 0 14px 0; opacity: 0.7;">
          The test result grid uses single-character symbols to represent the expected state of each pin per test vector. A red cell with a dash suffix (e.g. <span style="font-family: 'Hack', 'Consolas', monospace; color: #e53e3e;">H-</span>) indicates a mismatch — the pin did not match the expected state.
        </p>

        <table style="width: 100%; font-size: 12px; border-collapse: collapse;">
          <thead>
            <tr style="border-bottom: 1px solid var(--modal-border-color, #ccc);">
              <th style="text-align: left; padding: 4px 8px; width: 60px;">Symbol</th>
              <th style="text-align: left; padding: 4px 8px;">Meaning</th>
            </tr>
          </thead>
          <tbody>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">0</td><td style="padding: 4px 8px;">Input Low (drive pin LOW)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">1</td><td style="padding: 4px 8px;">Input High (drive pin HIGH)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">L</td><td style="padding: 4px 8px;">Output Low (expect pin to read LOW)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">H</td><td style="padding: 4px 8px;">Output High (expect pin to read HIGH)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">C</td><td style="padding: 4px 8px;">Pulse Input (clock strobe)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">Z</td><td style="padding: 4px 8px;">High Impedance (open-collector; HIGH with pull-up, LOW with pull-down)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">X</td><td style="padding: 4px 8px;">Ignore (don't test this pin)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">G</td><td style="padding: 4px 8px;">GND (ground pin)</td></tr>
            <tr><td style="padding: 4px 8px; font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">V</td><td style="padding: 4px 8px;">VCC (power pin)</td></tr>
          </tbody>
        </table>

        <p style="font-size: 11px; line-height: 1.5; margin: 14px 0 0 0; opacity: 0.5;">
          Only <span style="font-family: 'Hack', 'Consolas', monospace;">L</span>, <span style="font-family: 'Hack', 'Consolas', monospace;">H</span>, and <span style="font-family: 'Hack', 'Consolas', monospace;">Z</span> pins are tested. Input, power, ground, and ignored pins are never marked as errors.
        </p>

        <div style="font-size: 12px; font-weight: 600; margin: 14px 0 6px 0; opacity: 0.8;">Color Legend</div>
        <div style="display: flex; flex-wrap: wrap; gap: 8px; font-size: 11px;">
          <div style="display: flex; align-items: center; gap: 4px;">
            <span style="display: inline-flex; align-items: center; justify-content: center; width: 20px; height: 16px; border-radius: 3px; background: rgba(59, 130, 246, 0.15); border: 1px solid rgba(59, 130, 246, 0.3); color: rgb(59, 130, 246); font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">0</span>
            Input
          </div>
          <div style="display: flex; align-items: center; gap: 4px;">
            <span style="display: inline-flex; align-items: center; justify-content: center; width: 20px; height: 16px; border-radius: 3px; background: rgba(34, 197, 94, 0.15); border: 1px solid rgba(34, 197, 94, 0.3); color: rgb(34, 197, 94); font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">H</span>
            Output OK
          </div>
          <div style="display: flex; align-items: center; gap: 4px;">
            <span style="display: inline-flex; align-items: center; justify-content: center; width: 20px; height: 16px; border-radius: 3px; background: rgba(239, 68, 68, 0.2); border: 1px solid rgba(239, 68, 68, 0.5); color: rgb(239, 68, 68); font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">L-</span>
            Mismatch
          </div>
          <div style="display: flex; align-items: center; gap: 4px;">
            <span style="display: inline-flex; align-items: center; justify-content: center; width: 20px; height: 16px; border-radius: 3px; background: rgba(100, 116, 139, 0.08); border: 1px solid rgba(100, 116, 139, 0.15); color: rgba(100, 116, 139, 0.6); font-family: 'Hack', 'Consolas', monospace; font-weight: 600;">X</span>
            Ignore
          </div>
        </div>

        <div style="margin-top: 14px; padding: 10px 12px; border-radius: 5px; background: var(--caution-bg, rgba(234, 179, 8, 0.1)); border: 1px solid var(--caution-border, rgba(234, 179, 8, 0.25));">
          <p style="font-size: 11px; line-height: 1.5; margin: 0; color: var(--caution-text, rgb(234, 179, 8));">
            <strong>Functional test only.</strong> The logic test verifies that outputs match the expected truth table — it does not measure timing, voltage levels, or supply current. A chip that passes may still be out of datasheet spec (e.g. running at an unsupported voltage or with degraded drive strength). Use the VCC override to test at the chip's rated voltage for best results.
          </p>
        </div>

        <div style="text-align: center; margin-top: 12px; font-size: 11px; opacity: 0.5;">
          <span style="font-family: 'Hack', 'Consolas', monospace;">F1</span> to toggle · <span style="font-family: 'Hack', 'Consolas', monospace;">Esc</span> or click outside to close · <span style="font-family: 'Hack', 'Consolas', monospace;">Ctrl+Scroll</span> to zoom grid
        </div>
      </div>
    </div>
  {/if}

  {#if showDefaultsConfirm}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={defaultsConfirmBackdrop.onmousedown}
      onmouseup={defaultsConfirmBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 360px; max-width: 440px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Load Factory Defaults?</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px;">
          This replaces the working values in the panel with the database template — your current edits will be discarded.
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end;">
          <button
            style="padding: 6px 14px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 13px;"
            onclick={() => showDefaultsConfirm = false}
          >Cancel</button>
          <button
            style="padding: 6px 14px; border: none; background: #dc2626; color: white; border-radius: 4px; cursor: pointer; font-size: 13px; font-weight: 600;"
            onclick={applyFactoryDefaults}
          >Load Defaults</button>
        </div>
      </div>
    </div>
  {/if}

  {#if showConfigReadConflict}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={configReadConflictBackdrop.onmousedown}
      onmouseup={configReadConflictBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 380px; max-width: 460px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Config Read Complete</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px;">
          The chip's values differ from the values in the panel. Keep the panel's values, replace them with the chip's, or discard this read.
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap;">
          <button
            style="padding: 6px 12px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 12px;"
            onclick={() => resolveConfigReadConflict("cancel")}
            title="Discard the read result entirely — nothing changes"
          >Cancel</button>
          <button
            style="padding: 6px 12px; border: none; background: var(--primary-500, #3b82f6); color: white; border-radius: 4px; cursor: pointer; font-size: 12px; font-weight: 600;"
            onclick={() => resolveConfigReadConflict("keep")}
            title="Keep your working values; chip values become the baseline they are measured against — the factory-reset workflow"
          >Keep Working Values</button>
          <button
            style="padding: 6px 12px; border: none; background: #dc2626; color: white; border-radius: 4px; cursor: pointer; font-size: 12px; font-weight: 600;"
            onclick={() => resolveConfigReadConflict("replace")}
            title="Discard your working values and adopt the chip's values"
          >Replace with Chip Values</button>
        </div>
      </div>
    </div>
  {/if}

  {#if showDriftModal}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={driftBackdrop.onmousedown}
      onmouseup={driftBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 400px; max-width: 480px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Write Aborted — Chip Has Changed</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 10px;">
          The chip's configuration no longer matches what the panel last read{#if driftBitCount !== null}&nbsp;({driftBitCount} bit{driftBitCount === 1 ? "" : "s"} changed){/if} — <b>nothing was written.</b> The chip may have been swapped, erased, or written outside the panel.
        </div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px;">
          The chip's current values have just been read. Choose what happens to them — the write can be retried afterward with correct information.
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap;">
          <button
            style="padding: 6px 12px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 12px;"
            onclick={() => resolveDrift("discard")}
            title="Discard the fresh read — chip state becomes unknown and the write gate degrades to the unconditional-overwrite form until the chip is re-read"
          >Discard Read</button>
          <button
            style="padding: 6px 12px; border: none; background: var(--primary-500, #3b82f6); color: white; border-radius: 4px; cursor: pointer; font-size: 12px; font-weight: 600;"
            onclick={() => resolveDrift("keep")}
            title="Keep your working values; the chip's current values become the baseline they are measured against — the diff then shows exactly what the write would change"
          >Keep Working Values</button>
          <button
            style="padding: 6px 12px; border: none; background: #dc2626; color: white; border-radius: 4px; cursor: pointer; font-size: 12px; font-weight: 600;"
            onclick={() => resolveDrift("replace")}
            title="Discard your working values and adopt the chip's current values"
          >Replace with Chip Values</button>
        </div>
      </div>
    </div>
  {/if}

  {#if showMismatchModal && mismatchReport}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={mismatchBackdrop.onmousedown}
      onmouseup={mismatchBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 400px; max-width: 520px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Write Incomplete — {mismatchReport.totalBits} Bit{mismatchReport.totalBits === 1 ? "" : "s"} Did Not Take</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 10px;">
          The write completed, but read-back verification found these bits in a different state than written:
        </div>
        <div style="font-size: 12px; font-family: monospace; margin-bottom: 12px; max-height: 180px; overflow-y: auto; border: 1px solid var(--modal-border-color, #e5e5e5); border-radius: 4px; padding: 8px;">
          {#each mismatchReport.lines as line}
            <div style="padding: 2px 0;">
              <b>{byteDisplayLabel(line.section, line.byteIndex)}</b> · {line.fieldName ?? `bit ${line.bit}`}: written {line.intendedLabel}, reads {line.actualLabel}
            </div>
          {/each}
        </div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 10px;">
          {#if mismatchReport.involvesLockBits}
            Lock bits are one-way: once programmed they clear only by <b>chip erase</b> — erase the chip, then write again.
          {:else if mismatchReport.involvesProtectionBits}
            Code-protection bits are one-way: once programmed they clear only by <b>chip erase</b> — erase the chip, then write again.
          {:else}
            Common causes: one-way or protected bits, worn memory cells, or unstable contact during the write.
          {/if}
        </div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px; opacity: 0.75;">
          The panel now shows the chip's actual verified state — the remaining difference is exactly what didn't take.
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end;">
          <button
            style="padding: 6px 14px; border: none; background: var(--primary-500, #3b82f6); color: white; border-radius: 4px; cursor: pointer; font-size: 13px; font-weight: 600;"
            onclick={() => (showMismatchModal = false)}
          >OK</button>
        </div>
      </div>
    </div>
  {/if}

  {#if fuseBitInfo && fuseBitInfoContent}
    <FuseBitPopover
      fieldName={fuseBitInfoContent.fieldName}
      bit={fuseBitInfo.bit}
      byteLabel={fuseBitInfoContent.byteLabel}
      invertFuseBits={$selectedDevice?.invert_fuse_bits ?? false}
      description={fuseBitInfoContent.description}
      dangerous={fuseBitInfoContent.dangerous}
      recovery={fuseBitInfoContent.recovery}
      defaultBit={fuseBitInfoContent.defaultBit}
      chipBit={fuseBitInfoContent.chipBit}
      workingBit={fuseBitInfoContent.workingBit}
      x={fuseBitInfo.x}
      y={fuseBitInfo.y}
      isReference={configData === null}
      canRead={$isConnected}
      onclose={() => fuseBitInfo = null}
      onread={doReadConfig}
      onloaddefaults={loadFactoryDefaults}
    />
  {/if}

  {#if $pendingCostConfirm}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={costConfirmBackdrop.onmousedown}
      onmouseup={costConfirmBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 380px; max-width: 480px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Large Operation</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px;">
          {$pendingCostConfirm.message}
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end;">
          <button
            style="padding: 6px 14px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 13px;"
            onclick={() => resolveCostConfirm(false)}
          >Cancel</button>
          <button
            style="padding: 6px 14px; border: none; background: var(--primary-500, #3b82f6); color: white; border-radius: 4px; cursor: pointer; font-size: 13px; font-weight: 600;"
            onclick={() => resolveCostConfirm(true)}
          >Proceed</button>
        </div>
      </div>
    </div>
  {/if}

  {#if showDeviceSwitchConfirm}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={deviceSwitchBackdrop.onmousedown}
      onmouseup={deviceSwitchBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 340px; max-width: 420px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Discard config changes?</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px;">
          Edits in the config panel have not been written to the chip — switching devices will discard them
          ({deviceSwitchLossCount === 1 ? "1 bit" : `${deviceSwitchLossCount} bits`}).
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end;">
          <button
            style="padding: 6px 14px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 13px;"
            onclick={() => resolveDeviceSwitch(false)}
          >Cancel</button>
          <button
            style="padding: 6px 14px; border: none; background: #dc2626; color: white; border-radius: 4px; cursor: pointer; font-size: 13px; font-weight: 600;"
            onclick={() => resolveDeviceSwitch(true)}
          >Discard and Switch</button>
        </div>
      </div>
    </div>
  {/if}

  {#if showFuseWriteConfirm}
    <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
    <div
      style="position: fixed; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 50; background: rgba(0,0,0,0.4);"
      onmousedown={fuseWriteConfirmBackdrop.onmousedown}
      onmouseup={fuseWriteConfirmBackdrop.onmouseup}
    >
      <div style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 20px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 360px; max-width: 440px;">
        <div style="font-size: 15px; font-weight: 600; margin-bottom: 14px;">Write Config to Chip?</div>
        <div style="font-size: 12px; line-height: 1.5; margin-bottom: 14px;">
          {#if cfgWriteGate === "strong-confirm"}
            This will write all fuse and lock bit values to the chip.
            <div style="color: #dc2626; margin-top: 8px; font-weight: 600;">
              Caution: Every fuse and lock bit will be overwritten unconditionally — the chip's current configuration is unknown, so no comparison is possible. If this chip is locked or write-protected, erase it first — chip erase clears lock bits.
            </div>
          {:else if writeReview}
            <!-- Diff review — the user verifies exactly what they intended.
                 Only changed bits appear; dangerous changes group at the top
                 because they are the ones that can cost programming access. -->
            <div style="margin-bottom: 6px;">
              {writeReview.totalBits === 1 ? "1 bit will change" : `${writeReview.totalBits} bits will change`} — the write programs the complete panel state, not only the changes:
            </div>
            <div style="max-height: 40vh; overflow-y: auto; margin: 0 -4px; padding: 0 4px;">
              {#if writeReview.dangerous.length > 0}
                <div style="color: #dc2626; font-weight: 600; margin: 8px 0 4px;">
                  ⚠ Dangerous — can cost programming access:
                </div>
                {#each writeReview.dangerous as line}
                  <div style="margin: 0 0 8px 4px; padding-left: 8px; border-left: 3px solid #dc2626;">
                    <div style="font-weight: 600; font-family: monospace;">
                      {byteDisplayLabel(line.section, line.byteIndex)} · {line.fieldName ?? `bit ${line.bit}`}:
                      {line.fromLabel} → {line.toLabel}
                    </div>
                    {#if line.description}
                      <div style="opacity: 0.75;">{line.description}</div>
                    {/if}
                    {#if line.recovery}
                      <div style="color: #dc2626;">{line.recovery}</div>
                    {/if}
                  </div>
                {/each}
              {/if}
              {#if writeReview.normal.length > 0}
                {#if writeReview.dangerous.length > 0}
                  <div style="font-weight: 600; margin: 8px 0 4px; opacity: 0.8;">Other changes:</div>
                {/if}
                {#each writeReview.normal as line}
                  <div style="margin: 0 0 6px 4px; padding-left: 8px; border-left: 3px solid #f59e0b;">
                    <div style="font-weight: 600; font-family: monospace;">
                      {byteDisplayLabel(line.section, line.byteIndex)} · {line.fieldName ?? `bit ${line.bit}`}:
                      {line.fromLabel} → {line.toLabel}
                    </div>
                    {#if line.description}
                      <div style="opacity: 0.75;">{line.description}</div>
                    {/if}
                  </div>
                {/each}
              {/if}
            </div>
          {/if}
        </div>
        <div style="display: flex; gap: 8px; justify-content: flex-end;">
          <button
            style="padding: 6px 14px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 13px;"
            onclick={() => showFuseWriteConfirm = false}
          >Cancel</button>
          <button
            style="padding: 6px 14px; border: none; background: #dc2626; color: white; border-radius: 4px; cursor: pointer; font-size: 13px; font-weight: 600;"
            onclick={doWriteFuses}
          >{cfgWriteGate === "strong-confirm" ? "Overwrite Everything" : "Write Config"}</button>
        </div>
      </div>
    </div>
  {/if}
</div>
