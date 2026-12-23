<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { programmer, refreshProgrammer, selectedDevice } from "../stores/device";
  import { logs } from "../stores/logs";
  import { doFirmwareUpdate } from "../stores/operations";
  import { doPinTest, pinTestResult, pinTestRunning, clearPinTestResult } from "../stores/operations";
  import { isRunning, currentOperation, progress } from "../stores/operations";
  import { settings } from "../stores/settings";
  import { pickOpenFile, pickSaveFile, confirmDialog } from "../file-dialog";
  import { backdropDismiss } from "../backdropDismiss";
  import { PIN_TEST_SUPPORTED, t76PinTestOk, hasPinMap } from "../pinTest";

  const HARDWARE_CHECK_SUPPORTED = new Set([
    "TL866II+",
    "T48",
    "T56",
    "T76",
  ]);

  const FIRMWARE_UPDATE_SUPPORTED = new Set([
    "TL866A",
    "TL866CS",
    "TL866II+",
    "T48",
    "T76",
  ]);

  // Pin test: TL866II+ uses upstream's per-pin bit-bang (0x2D-0x36);
  // T48 has its own single-command pin detect (0x3E → 7-byte contact
  // bitmap, documented at proghq.org/wiki/XGecu_Protocol and used by
  // XGPro's "Pin Detect" — upstream never implemented it, ported from
  // USB captures). T76's 0x3E is also a real contact test — 32-byte
  // reply, 48-ZIF bitmap at bytes 16-21 (upstream MR !304 captures) —
  // but only for plain DIP packages in the ZIF. TL866A/CS and T56 are
  // unimplemented. Model/package eligibility lives in ../pinTest so the
  // pre-op checkbox in App.svelte applies the same rules.
  const hardwareCheckSupported = $derived(
    $programmer ? HARDWARE_CHECK_SUPPORTED.has($programmer.model) : false,
  );

  const firmwareUpdateSupported = $derived(
    $programmer ? FIRMWARE_UPDATE_SUPPORTED.has($programmer.model) : false,
  );

  const pinTestSupported = $derived(
    $programmer ? PIN_TEST_SUPPORTED.has($programmer.model) : false,
  );

  // Pin test requires a device with pin_map data and ZIF mode; on T76
  // the device must also be a plain DIP package.
  const pinTestEnabled = $derived(
    pinTestSupported
      && $programmer !== null
      && $selectedDevice !== null
      && hasPinMap($selectedDevice)
      && $settings.icspMode === "zif"
      && ($programmer.model !== "T76" || t76PinTestOk($selectedDevice))
      && !$pinTestRunning,
  );

  // Menu-row idiom for the diagnostic actions — bare rows with a hover
  // wash instead of bordered buttons; ~10px less chrome per row and the
  // same look the reference-picker/clear controls already use.
  const actionClass =
    "w-full text-left text-sm px-2 py-1 cursor-pointer enabled:hover:bg-surface-200-800 disabled:opacity-40 disabled:cursor-not-allowed";

  // TL866A/CS clones are ubiquitous — vendor firmware ≥03.2.86
  // (MiniPro 6.85) is reported to detect them and disable boot mode,
  // bricking the unit until boot mode is forced in hardware; 03.2.85
  // (MiniPro 6.82) is widely reported as the last clone-tolerant
  // release. Warn on every firmware-update path.
  const CLONE_RISK_MODELS = new Set(["TL866A", "TL866CS"]);

  // Confirm-dialog clone warning for TL866A/CS. The generic counterfeit-
  // unit paragraph applies to every flash on these models; the file-
  // specific line keys on the *selected file's* version — ≥03.2.86 is
  // the reported brick vector, 03.2.85 the reported-tolerant release.
  function cloneNoteFor(model: string, fileVersion: string | null): string {
    if (!CLONE_RISK_MODELS.has(model)) return "";
    const base =
      "\n\nCLONE WARNING: many TL866A/CS units in circulation are clones, often without the owner's knowledge. Proceed only if you know your unit is genuine.";
    const v = fileVersion ? parseFwVersion(fileVersion) : null;
    if (v && (v[1] > 2 || (v[1] === 2 && v[2] >= 86))) {
      return `${base}\n\nThis file is ${fileVersion} (MiniPro 6.85+), reported to contain anti-clone logic that erases the PIC — on a counterfeit unit it bricks the device, recoverable only by forcing boot mode in hardware.`;
    }
    if (v && v[1] === 2 && v[2] === 85) {
      return `${base}\n\nThis file is ${fileVersion} (MiniPro 6.82), widely reported as the last clone-tolerant release — but no vendor payload is certified clone-safe.`;
    }
    return `${base}\n\nVendor firmware ≥03.2.86 (MiniPro 6.85) is reported to carry anti-clone logic that bricks counterfeit units; no vendor payload is certified clone-safe.`;
  }

  function parseFwVersion(v: string): number[] | null {
    const m = String(v).match(/(\d+)\.(\d+)\.(\d+)/);
    return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
  }

  // Confirm-dialog warning for TL866A/CS units already running
  // firmware ≥03.2.84: the software reset produces an unstable
  // bootloader session — the update may stall, and the device may
  // fail to reappear and cannot recover by itself. The user needs
  // the replug instruction *before* starting, not in the post-mortem
  // log: the core's warning text only reaches the log after the op
  // returns.
  function unstableSessionNote(model: string, installedFw: string): string {
    if (!CLONE_RISK_MODELS.has(model)) return "";
    const v = parseFwVersion(installedFw);
    if (!v || !(v[1] > 2 || (v[1] === 2 && v[2] >= 84))) return "";
    return `\n\nUNSTABLE BOOTLOADER WARNING: firmware ${installedFw} can enter an unstable bootloader session — the update may stall, or the device may fail to reappear afterward and cannot recover by itself. If either happens, unplug the programmer, wait ~20 seconds, plug it back in, and run the update again — it will resume in bootloader mode, or the intact application will boot.`;
  }

  // Extra confirm-dialog note comparing installed vs candidate firmware.
  // The first version component is the hardware revision — but only on
  // models that report one: T48/T56/T76 hardcode it to 0, and their file
  // prefixes are product-line labels (installed 00.1.03 vs file 01.1.35
  // on a T48 is a routine upgrade, not a revision mismatch). Gate the
  // warning on a real hw byte (TL866A/II+) and compare {major}.{minor}.
  function firmwareVersionNote(installed: string, file: string): string {
    const a = parseFwVersion(installed);
    const b = parseFwVersion(file);
    if (!a || !b) return "";
    if (a[0] !== 0 && a[0] !== b[0]) {
      return `\n\nWARNING: hardware revision differs — installed ${installed}, file ${file}. Flashing a different revision can brick the device.`;
    }
    const cmp = b[1] - a[1] || b[2] - a[2];
    if (cmp < 0) {
      return `\n\nNote: this is a DOWNGRADE (installed ${installed}, file ${file}).`;
    }
    if (cmp === 0) {
      return `\n\nFile version matches installed (${installed}) — reflash only to recover from a fault.`;
    }
    return `\n\nFile version: ${file} (installed: ${installed}).`;
  }

  interface DownloadedFw {
    path: string;
    model: string;
    version: string;
  }

  // Chooser state: multiple downloaded images match the connected model —
  // show them explicitly instead of silently taking the newest (for
  // TL866A/CS the newest is the clone-bricking one). `null` = hidden.
  let fwChooserFiles = $state<DownloadedFw[] | null>(null);
  const fwChooserBackdrop = backdropDismiss(() => (fwChooserFiles = null));
  let fwChooserPath = $state("");

  // Per-version descriptors for the chooser — only versions with a
  // meaningful safety distinction get a label.
  const FW_VERSION_LABELS: Record<string, string> = {
    "03.2.85": "MiniPro 6.82 — last release widely reported clone-tolerant",
    "03.2.86": "MiniPro 6.85 — latest; reported to brick counterfeit units",
  };

  let isDark = $derived(
    $settings.theme === "dark" ||
    ($settings.theme === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches)
  );

  async function updateFirmware() {
    // Prefer firmware images previously fetched by the algorithm
    // downloader — the firmware-<model>-*.dat naming makes the match
    // model-safe by construction (TL866CS maps to the shared TL866A
    // image in the backend). Multiple matches are an explicit choice,
    // never silent newest-first.
    if (!$programmer) return;
    let path: string | null = null;
    let fileVersion: string | null = null;
    try {
      const found = await invoke<DownloadedFw[]>("find_downloaded_firmware", {
        model: $programmer.model,
        customDir: $settings.customDbDir ?? null,
      });
      if (found.length === 1) {
        path = found[0].path;
        fileVersion = found[0].version;
      } else if (found.length > 1) {
        // Clone-risk models preselect the OLDEST image (safer for
        // counterfeits); other models preselect newest.
        const pre = CLONE_RISK_MODELS.has($programmer.model)
          ? found[found.length - 1]
          : found[0];
        fwChooserPath = pre.path;
        fwChooserFiles = found;
        return; // the chooser modal continues the flow
      }
    } catch {
      // resolution failure is non-fatal — fall through to the picker
    }
    if (!path) {
      path = await pickOpenFile("Select firmware file (update.dat, UpdateII.dat, updateT76.dat)");
      if (!path) return;
      // Recover the version from a bundled-name pattern when the user
      // picked one of the downloaded files by hand.
      fileVersion = /-(\d+\.\d+\.\d+)\.dat$/i.exec(path)?.[1] ?? null;
    }
    await confirmFirmwareUpdate(path, fileVersion);
  }

  function chooserConfirm() {
    const fw = fwChooserFiles?.find((f) => f.path === fwChooserPath);
    fwChooserFiles = null;
    if (fw) confirmFirmwareUpdate(fw.path, fw.version);
  }

  async function chooserBrowse() {
    fwChooserFiles = null;
    const path = await pickOpenFile("Select firmware file (update.dat, UpdateII.dat, updateT76.dat)");
    if (path) {
      confirmFirmwareUpdate(path, /-(\d+\.\d+\.\d+)\.dat$/i.exec(path)?.[1] ?? null);
    }
  }

  async function confirmFirmwareUpdate(path: string, fileVersion: string | null) {
    if (!$programmer) return;
    const fileName = path.split(/[\\/]/).pop() ?? path;
    const versionNote = fileVersion
      ? firmwareVersionNote($programmer.firmware, fileVersion)
      : "";
    const cloneNote = cloneNoteFor($programmer.model, fileVersion);
    const unstableNote = unstableSessionNote($programmer.model, $programmer.firmware);
    const confirmed = await confirmDialog(
      "Firmware Update — EXPERIMENTAL",
      `WARNING: This feature is experimental and has not been fully validated.\n\nThis will erase and reflash your programmer's firmware.\n\nDo NOT disconnect the device during the update, or it may become bricked.\nIf the update fails, leave the device plugged in and try again — the bootloader is preserved and recovery is usually possible.\n\nSelected file: ${fileName}${versionNote}${cloneNote}${unstableNote}\n\nProceed at your own risk?`,
      "warning",
    );
    if (!confirmed) return;
    await doFirmwareUpdate(path);
    await refreshProgrammer();
  }

  async function checkOvc() {
    try {
      const r = await invoke<any>("check_overcurrent");
      logs.info(r.safe ? "Overcurrent check: OK" : `Overcurrent! flag=${r.ovc_flag}`);
    } catch (e) {
      logs.error(`OVC failed: ${e}`);
      await refreshProgrammer();
    }
  }

  async function runHardwareCheck() {
    try {
      const r = await invoke<{ supported: boolean; pass: boolean; message: string }>("run_hardware_check");
      if (r.supported && r.pass) {
        logs.info("Hardware check: PASS");
      } else {
        logs.warn(`Hardware check: ${r.message}`);
      }
    } catch (e) {
      logs.error(`Hardware check failed: ${e}`);
      await refreshProgrammer();
    }
  }

  async function runPinTest() {
    await doPinTest($settings.icspMode);
  }

  // ── Chip health check (read-only stability diagnostic) ────────────────────

  interface HealthRegion {
    start: number;
    len: number;
    unstable: number;
  }

  interface HealthCheckResult {
    verdict: string;
    deviceName: string;
    size: number;
    passesRequested: number;
    passesCompleted: number;
    idRunsCompleted: number;
    uniqueChipIds: string[];
    unstableBytes: number;
    flipsUp: number;
    flipsDown: number;
    periodicity: number | null;
    regions: HealthRegion[];
    passErrors: string[];
    chipIdErrors: string[];
    notes: string[];
    referenceMismatches: number | null;
    consensusB64: string | null;
  }

  let healthRunning = $state(false);
  let healthResult = $state<HealthCheckResult | null>(null);
  let healthRefCompare = $state(false);
  let healthRefPath = $state<string | null>(null);

  const healthCheckEnabled = $derived(
    $programmer !== null
      && $selectedDevice !== null
      && !healthRunning
      && !(healthRefCompare && !healthRefPath),
  );

  async function pickHealthReference() {
    const p = await pickOpenFile("Select reference image (bin / ihex / srec)");
    if (p) healthRefPath = p;
  }

  async function runHealthCheck() {
    healthRunning = true;
    healthResult = null;
    try {
      healthResult = await invoke<HealthCheckResult>("run_health_check", {
        icspMode: $settings.icspMode,
        pinCheck: true,
        passes: 5,
        referencePath: healthRefCompare ? healthRefPath : null,
      });
    } catch (e) {
      logs.error(`Health check failed: ${e}`);
      await refreshProgrammer();
    } finally {
      healthRunning = false;
    }
  }

  async function saveConsensus() {
    if (!healthResult?.consensusB64) return;
    const path = await pickSaveFile(
      "Save consensus dump",
      `${healthResult.deviceName}-consensus.bin`,
      [{ name: "Binary", extensions: ["bin"] }],
    );
    if (!path) return;
    try {
      await invoke("save_bytes_to_file", { path, base64Data: healthResult.consensusB64 });
      logs.info(`Consensus dump saved to ${path}`);
    } catch (e) {
      logs.error(`Save failed: ${e}`);
    }
  }

  function verdictClass(v: string): string {
    if (v === "STABLE") return "text-green-500";
    if (v === "TRANSPORT-ERROR") return "text-red-500";
    return "text-amber-500";
  }

  // ── SRAM test (volatile-memory powered write+verify diagnostic) ────────────
  interface SramTestResult {
    deviceName: string;
    bytes: number;
    passed: number;
    total: number;
    results: { name: string; mismatch: [number, number, number] | null }[];
  }

  let sramRunning = $state(false);
  let sramResult = $state<SramTestResult | null>(null);

  const sramTestEnabled = $derived(
    $programmer !== null && ($selectedDevice?.volatile_sram ?? false) && !sramRunning && !$isRunning,
  );

  async function runSramTest() {
    sramRunning = true;
    sramResult = null;
    // The backend holds the global op lock and emits standard progress
    // events — mirror runOp's store protocol so ProgressPanel renders and
    // the operation buttons disable honestly for the duration.
    isRunning.set(true);
    currentOperation.set("SRAM test");
    progress.set(null);
    try {
      sramResult = await invoke<SramTestResult>("run_sram_test", {
        icspMode: $settings.icspMode,
        pinCheck: true,
      });
    } catch (e) {
      logs.error(`SRAM test failed: ${e}`);
      await refreshProgrammer();
    } finally {
      isRunning.set(false);
      currentOperation.set(null);
      progress.set(null);
      sramRunning = false;
    }
  }
</script>

<div class="border border-surface-200-800 p-2">
  <h3 class="text-sm font-semibold mb-2">Programmer Diagnostics</h3>
  {#if $programmer}
    <div class="text-xs space-y-0.5 mb-2">
      <div class="flex gap-2"><span class="opacity-60 w-10">Model</span><span>{$programmer.model}</span></div>
      <div class="flex gap-2"><span class="opacity-60 w-10">FW</span><span>{$programmer.firmware}</span></div>
      <div class="flex gap-2"><span class="opacity-60 w-10">SN</span><span>{$programmer.serial_number}</span></div>
    </div>
  {:else}
    <p class="text-sm opacity-50 mb-2">No programmer detected.</p>
  {/if}
  <details class="text-sm">
    <summary class="cursor-pointer opacity-70 hover:opacity-100 select-none py-1">Diagnostics</summary>
    <div class="space-y-1 mt-1">
      <button class={actionClass} onclick={checkOvc} disabled={!$programmer}>Check Overcurrent</button>
      {#if hardwareCheckSupported}
        <button class={actionClass} onclick={runHardwareCheck} disabled={!$programmer}>Hardware Check</button>
      {:else}
        <button class={actionClass} disabled title="Not supported on this programmer model">Hardware Check</button>
      {/if}
      {#if firmwareUpdateSupported}
        <button class={actionClass} onclick={updateFirmware} disabled={!$programmer}>Firmware Update</button>
      {:else}
        <button class={actionClass} disabled title="Not supported on this programmer model">Firmware Update</button>
      {/if}
      {#if pinTestSupported}
        <button
          class={actionClass}
          onclick={runPinTest}
          disabled={!pinTestEnabled}
          title={$settings.icspMode !== "zif" ? "Pin test requires ZIF mode" : !$selectedDevice ? "Select a device first" : !hasPinMap($selectedDevice) ? "No pin-map data for this device" : $programmer?.model === "T76" && !t76PinTestOk($selectedDevice) ? "T76 pin test supports plain DIP packages only" : "Run ZIF socket pin-contact test"}
        >
          {#if $pinTestRunning}
            Pin Contact Test (running...)
          {:else}
            Pin Contact Test
          {/if}
        </button>
      {:else}
        <button class={actionClass} disabled title="Not supported on this programmer model">Pin Contact Test</button>
      {/if}
      <div class="flex items-center gap-x-2 flex-wrap">
        <button
          class={actionClass + " flex-1 min-w-0"}
          onclick={runHealthCheck}
          disabled={!healthCheckEnabled}
          title={!$selectedDevice ? "Select a device first" : healthRefCompare && !healthRefPath ? "Choose a reference file or uncheck the option" : "Read-only check: repeated chip-ID and full reads to flag marginal chips"}
        >
          {#if healthRunning}
            Chip Health Check (running...)
          {:else}
            Chip Health Check
          {/if}
        </button>
        <label class="flex items-center gap-1.5 pr-1 text-xs cursor-pointer whitespace-nowrap flex-shrink-0" title="After the read passes, compare the image against a known-good file — catches consistent corruption that repeated reads can't">
          <input type="checkbox" bind:checked={healthRefCompare} disabled={healthRunning} />
          Compare reads against file
        </label>
      </div>
      {#if healthRefCompare}
        <div class="flex items-center gap-1 px-1 pl-5 text-xs">
          <button
            class="opacity-80 hover:opacity-100 underline truncate flex-1 text-left disabled:opacity-40"
            onclick={pickHealthReference}
            disabled={healthRunning}
            title="Known-good image (bin / ihex / srec) — e.g. the file that was written to this chip"
          >
            {healthRefPath ? healthRefPath.split(/[\\/]/).pop() : "choose file…"}
          </button>
          {#if healthRefPath}
            <button class="opacity-60 hover:opacity-100 px-0.5" onclick={() => (healthRefPath = null)} title="Clear reference">×</button>
          {/if}
        </div>
      {/if}
      {#if $selectedDevice?.volatile_sram}
        <div class="bg-amber-500/10 border border-amber-500/20 rounded-md px-3 py-1.5">
          <p class="text-xs text-amber-700-200 font-medium">
            Volatile SRAM — every read pass is a fresh power-on, so the report characterizes the power-on signature, not stored data. Use the SRAM Test below for the meaningful powered test.
          </p>
        </div>
      {/if}
      {#if healthResult}
        <div class="text-xs border border-surface-200-800 p-2 mt-1 space-y-1">
          <div class="flex items-center justify-between gap-2">
            <span>
              Verdict:
              <span class={"font-semibold " + verdictClass(healthResult.verdict)}>{healthResult.verdict}</span>
              — {healthResult.deviceName}
            </span>
            <button class="opacity-60 hover:opacity-100 px-1" onclick={() => (healthResult = null)} title="Dismiss result">Clear</button>
          </div>
          <div class="opacity-80">
            {healthResult.passesCompleted}/{healthResult.passesRequested} read passes,
            {healthResult.idRunsCompleted} chip-ID reads
            {#if healthResult.uniqueChipIds.length > 0}
              ({healthResult.uniqueChipIds.join(", ")})
            {/if}
          </div>
          <details>
            <summary class="cursor-pointer opacity-70 hover:opacity-100 select-none">Details</summary>
            {#if healthResult.unstableBytes > 0}
              <div>
                Unstable bytes: <span class="font-semibold">{healthResult.unstableBytes}</span>
                — flips 0→1: {healthResult.flipsUp}, 1→0: {healthResult.flipsDown}
                {#if healthResult.periodicity}
                  , dominant spacing every {healthResult.periodicity} bytes
                {/if}
              </div>
              {#each healthResult.regions.slice(0, 6) as r}
                <div class="opacity-80">
                  0x{r.start.toString(16).padStart(6, "0")}..0x{(r.start + r.len - 1).toString(16).padStart(6, "0")}: {r.unstable} unstable
                </div>
              {/each}
              {#if healthResult.regions.length > 6}
                <div class="opacity-60">… and {healthResult.regions.length - 6} more regions</div>
              {/if}
            {/if}
            {#if healthResult.referenceMismatches !== null}
              <div class={healthResult.referenceMismatches > 0 ? "text-amber-500" : "opacity-80"}>
                Reference mismatches: {healthResult.referenceMismatches}
              </div>
            {/if}
            {#each healthResult.passErrors as e}
              <div class="text-red-500">{e}</div>
            {/each}
            {#each healthResult.chipIdErrors as e}
              <div class="text-red-500">{e}</div>
            {/each}
            {#each healthResult.notes as n}
              <div class="opacity-80">{n}</div>
            {/each}
            {#if healthResult.consensusB64}
              <button
                class={actionClass}
                onclick={saveConsensus}
              >
                Save consensus dump (majority-vote reconstruction)
              </button>
            {/if}
          </details>
        </div>
      {/if}
      <button
        class={actionClass}
        onclick={runSramTest}
        disabled={!sramTestEnabled}
        title={!$selectedDevice ? "Select a device first" : !$selectedDevice.volatile_sram ? "Only for volatile SRAM (TEST-class) devices" : "Powered SRAM test: writes and verifies several fill patterns while the chip stays powered — overwrites the chip"}
      >
        {#if sramRunning}
          SRAM Test (running...)
        {:else}
          SRAM Test
        {/if}
      </button>
      {#if sramResult}
        <div class="text-xs border border-surface-200-800 p-2 mt-1 space-y-1">
          <div class="flex items-center justify-between gap-2">
            <span>
              SRAM test:
              <span class={"font-semibold " + (sramResult.passed === sramResult.total ? "text-green-500" : "text-amber-500")}>
                {sramResult.passed}/{sramResult.total} patterns passed
              </span>
              — {sramResult.deviceName}
            </span>
            <button class="opacity-60 hover:opacity-100 px-1" onclick={() => (sramResult = null)} title="Dismiss result">Clear</button>
          </div>
          <div class="opacity-80">{sramResult.bytes} bytes per pattern</div>
          <details>
            <summary class="cursor-pointer opacity-70 hover:opacity-100 select-none">Per-pattern detail</summary>
            {#each sramResult.results as r}
              <div class="opacity-80">
                {r.name} —
                {#if r.mismatch}
                  <span class="text-red-500">FAIL at 0x{r.mismatch[0].toString(16).padStart(6, "0")}: expected 0x{r.mismatch[1].toString(16).padStart(2, "0")}, got 0x{r.mismatch[2].toString(16).padStart(2, "0")}</span>
                {:else}
                  OK
                {/if}
              </div>
            {/each}
          </details>
        </div>
      {/if}
    </div>
  </details>
</div>

{#if fwChooserFiles}
  <div
    class="fixed inset-0 bg-black/50 z-50 flex items-center justify-center"
    onmousedown={fwChooserBackdrop.onmousedown}
    onmouseup={fwChooserBackdrop.onmouseup}
    onkeydown={(e) => { if (e.key === 'Escape') fwChooserFiles = null; }}
    role="dialog"
    aria-modal="true"
    tabindex="-1"
  >
    <div class={`rounded-lg shadow-xl w-full max-w-md p-6 border ${isDark ? 'bg-slate-800 text-white border-slate-600' : 'bg-white text-gray-900 border-gray-300'}`}>
      <h2 class="text-lg font-semibold pb-1">Select firmware image</h2>
      <p class={`text-xs pb-3 ${isDark ? 'text-gray-400' : 'text-gray-500'}`}>
        Multiple downloaded images match this programmer — choose deliberately.
        The versions are not interchangeable.
      </p>
      <div class="space-y-2 pb-4">
        {#each fwChooserFiles as fw}
          <label class="flex items-start gap-2 text-sm cursor-pointer rounded p-1 hover:bg-primary-500/10">
            <input type="radio" class="mt-1" bind:group={fwChooserPath} value={fw.path} />
            <span class="min-w-0">
              <span class="font-mono">{fw.version}</span>
              {#if FW_VERSION_LABELS[fw.version]}
                <span class={`text-xs ${isDark ? 'text-gray-400' : 'text-gray-500'}`}> — {FW_VERSION_LABELS[fw.version]}</span>
              {/if}
              <div class="text-xs opacity-60 font-mono truncate">{fw.path.split(/[\\/]/).pop()}</div>
            </span>
          </label>
        {/each}
      </div>
      <div class="flex items-center gap-2">
        <button
          class="btn preset-filled-primary-500 text-xs"
          onclick={chooserConfirm}
        >
          Use selected
        </button>
        <button
          class="btn preset-tonal text-xs"
          onclick={chooserBrowse}
        >
          Choose different file…
        </button>
        <button
          class="btn preset-tonal text-xs ml-auto"
          onclick={() => { fwChooserFiles = null; }}
        >
          Cancel
        </button>
      </div>
    </div>
  </div>
{/if}
