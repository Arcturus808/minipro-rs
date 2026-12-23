<script lang="ts">
  // Insert-file-at-offset dialog — splices a binary file (or a chosen range
  // of one) into the hex buffer as pending edits. Self-contained except for
  // the `oninserted` callback, which the parent uses to scroll the viewer to
  // the spliced region. Validation is pure arithmetic from lib/hexSplice.ts;
  // see docs/GUI-INTERNALS.md for the design contract.

  import { invoke } from "@tauri-apps/api/core";
  import { get } from "svelte/store";
  import { pickOpenFile } from "../file-dialog";
  import { settings } from "../stores/settings";
  import { logs } from "../stores/logs";
  import { base64ToUint8Array, getHexByte, setHexEditsBatch } from "../stores/hex";
  import { isTextFirmwareFormat, parseOffsetInput, planSplice } from "../hexSplice";
  import { backdropDismiss } from "../backdropDismiss";

  let {
    open,
    bufferSize,
    onclose,
    oninserted,
  }: {
    open: boolean;
    bufferSize: number;
    onclose: () => void;
    oninserted: (chipAddr: number, count: number) => void;
  } = $props();

  const backdrop = backdropDismiss(() => onclose());

  let filePath = $state<string | null>(null);
  let fileBytes = $state<Uint8Array | null>(null);
  let fileError = $state<string | null>(null);
  let chipAddrInput = $state("");
  let fileStartInput = $state("");
  let lengthInput = $state("");
  let inserting = $state(false);
  let addrInputRef = $state<HTMLInputElement | null>(null);

  // Reset the dialog every time it opens — a splice is a one-shot action,
  // and stale fields from a previous file would be surprising.
  $effect(() => {
    if (open) {
      filePath = null;
      fileBytes = null;
      fileError = null;
      chipAddrInput = "";
      fileStartInput = "";
      lengthInput = "";
      inserting = false;
    }
  });

  function basename(path: string): string {
    return path.split(/[\\/]/).pop() ?? path;
  }

  async function browse() {
    const picked = await pickOpenFile(
      "Select binary file to insert",
      get(settings).defaultDirectory ?? undefined,
    );
    if (!picked) return;
    if (isTextFirmwareFormat(picked)) {
      filePath = null;
      fileBytes = null;
      fileError =
        "Intel HEX / SREC / JEDEC files carry their own addresses and can't be placed at an explicit offset — load the file normally, or convert it to binary first.";
      return;
    }
    try {
      const base64 = await invoke<string>("read_file_bytes", { path: picked });
      fileBytes = base64ToUint8Array(base64);
      filePath = picked;
      fileError = null;
      addrInputRef?.focus();
    } catch (e) {
      filePath = null;
      fileBytes = null;
      fileError = `Cannot read file: ${e}`;
    }
  }

  // Live validation — the plan is recomputed on every keystroke so the
  // dialog shows exactly what will happen (or exactly why it can't) before
  // the user commits.
  let validation = $derived.by(() => {
    if (!fileBytes) return { state: "no-file" as const };
    const chipAddr = parseOffsetInput(chipAddrInput);
    if (chipAddr === null) {
      return { state: "invalid" as const, error: chipAddrInput.trim() === "" ? null : "Buffer address must be hexadecimal." };
    }
    const fileStart = fileStartInput.trim() === "" ? undefined : parseOffsetInput(fileStartInput) ?? -1;
    const length = lengthInput.trim() === "" ? undefined : parseOffsetInput(lengthInput) ?? -1;
    if (fileStart === -1) return { state: "invalid" as const, error: "Start-in-file must be hexadecimal." };
    if (length === -1) return { state: "invalid" as const, error: "Length must be hexadecimal." };
    const result = planSplice({ fileSize: fileBytes.length, bufferSize, chipAddr, fileStart, length });
    if (!result.ok) return { state: "invalid" as const, error: result.error };
    return { state: "valid" as const, plan: result.plan };
  });

  function fmt(n: number): string {
    return "0x" + n.toString(16).toUpperCase();
  }

  async function confirm() {
    if (validation.state !== "valid" || !fileBytes || inserting) return;
    inserting = true;
    try {
      const { plan } = validation;
      const entries: [number, number][] = [];
      for (let i = 0; i < plan.count; i++) {
        entries.push([plan.chipAddr + i, fileBytes[plan.fileStart + i]]);
      }
      const changed = setHexEditsBatch(entries, getHexByte);
      logs.info(
        `Insert: ${basename(filePath ?? "")} — ${plan.count} byte${plan.count === 1 ? "" : "s"} spliced at ${fmt(plan.chipAddr)}–${fmt(plan.endAddr)} as pending edits` +
          (changed < plan.count ? ` (${plan.count - changed} already matching)` : ""),
      );
      oninserted(plan.chipAddr, plan.count);
      onclose();
    } finally {
      inserting = false;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    } else if (e.key === "Enter" && validation.state === "valid") {
      // Only confirm from text inputs — Enter on Browse must browse.
      const target = e.target as HTMLElement;
      if (target?.tagName !== "INPUT") return;
      e.preventDefault();
      confirm();
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
  <div
    style="position: absolute; top: 0; left: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; z-index: 10; background: rgba(0,0,0,0.3);"
    onmousedown={backdrop.onmousedown}
    onmouseup={backdrop.onmouseup}
  >
    <div
      style="background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a); border: 1px solid var(--modal-border-color, #ccc); border-radius: 6px; padding: 16px; box-shadow: 0 4px 16px rgba(0,0,0,0.2); min-width: 460px; max-width: 560px;"
      onkeydown={handleKeydown}
    >
      <div style="font-size: 14px; font-weight: 600; margin-bottom: 4px;">Insert File at Offset</div>
      <div style="font-size: 12px; opacity: 0.6; margin-bottom: 12px;">
        Splices a binary file into the buffer as pending edits — review them in the viewer, then Apply or write. All numbers are hexadecimal.
      </div>

      <div style="display: flex; align-items: center; gap: 8px; margin-bottom: 12px;">
        <button
          style="padding: 5px 10px; border: 1px solid #ccc; border-radius: 4px; background: transparent; color: inherit; cursor: pointer; font-size: 12px; flex-shrink: 0;"
          onclick={browse}
        >Browse…</button>
        <div style="font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; opacity: {filePath ? 1 : 0.5};" title={filePath ?? ""}>
          {#if filePath && fileBytes}
            {basename(filePath)} — {fileBytes.length} bytes ({fmt(fileBytes.length)})
          {:else if fileError}
            <span style="color: #dc2626;">no file selected</span>
          {:else}
            no file selected
          {/if}
        </div>
      </div>
      {#if fileError}
        <div style="font-size: 12px; color: #dc2626; margin-bottom: 12px; line-height: 1.4;">{fileError}</div>
      {/if}

      <div style="display: flex; gap: 10px; margin-bottom: 10px;">
        <label style="flex: 1;">
          <div style="font-size: 11px; opacity: 0.6; margin-bottom: 3px;">Buffer address (required)</div>
          <input
            bind:this={addrInputRef}
            bind:value={chipAddrInput}
            type="text"
            placeholder="2000"
            disabled={!fileBytes}
            style="width: 100%; padding: 5px 7px; border: 1px solid #ccc; border-radius: 4px; font-family: 'Hack', 'Consolas', 'Courier New', monospace; font-size: 13px; outline: none; background: transparent; color: inherit; box-sizing: border-box;"
          />
        </label>
        <label style="flex: 1;">
          <div style="font-size: 11px; opacity: 0.6; margin-bottom: 3px;">Start in file (default 0)</div>
          <input
            bind:value={fileStartInput}
            type="text"
            placeholder="0"
            disabled={!fileBytes}
            style="width: 100%; padding: 5px 7px; border: 1px solid #ccc; border-radius: 4px; font-family: 'Hack', 'Consolas', 'Courier New', monospace; font-size: 13px; outline: none; background: transparent; color: inherit; box-sizing: border-box;"
          />
        </label>
        <label style="flex: 1;">
          <div style="font-size: 11px; opacity: 0.6; margin-bottom: 3px;">Length (default: rest)</div>
          <input
            bind:value={lengthInput}
            type="text"
            placeholder="all"
            disabled={!fileBytes}
            style="width: 100%; padding: 5px 7px; border: 1px solid #ccc; border-radius: 4px; font-family: 'Hack', 'Consolas', 'Courier New', monospace; font-size: 13px; outline: none; background: transparent; color: inherit; box-sizing: border-box;"
          />
        </label>
      </div>

      <div style="font-size: 12px; min-height: 18px; margin-bottom: 10px; line-height: 1.4;">
        {#if validation.state === "valid"}
          <span style="color: #16a34a;">
            Inserts {validation.plan.count} byte{validation.plan.count === 1 ? "" : "s"} at {fmt(validation.plan.chipAddr)}–{fmt(validation.plan.endAddr)}
            {#if validation.plan.fileStart !== 0 || validation.plan.count !== fileBytes?.length}
              (file range {fmt(validation.plan.fileStart)}+{fmt(validation.plan.count)})
            {/if}
          </span>
        {:else if validation.state === "invalid" && validation.error}
          <span style="color: #dc2626;">{validation.error}</span>
        {/if}
      </div>

      <div style="display: flex; justify-content: flex-end; gap: 8px;">
        <button
          style="padding: 6px 12px; border: 1px solid #ccc; border-radius: 4px; background: transparent; color: inherit; cursor: pointer; font-size: 13px;"
          onclick={onclose}
        >Cancel</button>
        <button
          style="padding: 6px 12px; border: none; border-radius: 4px; background: #d97706; color: white; cursor: pointer; font-size: 13px; opacity: {validation.state === "valid" && !inserting ? 1 : 0.5};"
          disabled={validation.state !== "valid" || inserting}
          onclick={confirm}
        >{inserting ? "Inserting…" : "Insert as pending edits"}</button>
      </div>
    </div>
  </div>
{/if}
