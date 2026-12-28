<script lang="ts">
  // Per-bit documentation popover — the interactive-datasheet surface of the
  // config panel (ROADMAP.md config-provenance spec). Opened by clicking a
  // reference-mode cell or the universal (?) affordance on a bit-name label;
  // both entries open this same component. Content per bit: name and index,
  // programmed/unprogrammed meaning, factory default, hardware effect, risk
  // and recovery implications, and — once a baseline exists — the three-value
  // display (on-chip / working / default) with differ-markers.
  //
  // Positioning: fixed at the trigger coordinates, clamped to the viewport.
  // A transparent fixed backdrop handles outside-click dismissal — the
  // popover is semi-modal by design: it does not track panel scrolling.

  interface Props {
    fieldName: string;
    bit: number;
    /** Byte display name for context ("Low Fuse"). */
    byteLabel: string;
    invertFuseBits: boolean;
    /** Plain-language hardware effect from the decoder definitions. */
    description: string;
    dangerous: boolean;
    /** Recovery implication text for dangerous bits. */
    recovery: string | null;
    /** Factory-default bit value (0/1) — documentation, always present. */
    defaultBit: number;
    /** Baseline (chip) bit value, or null when no baseline exists. */
    chipBit: number | null;
    /** Working bit value, or null in reference mode. */
    workingBit: number | null;
    /** Anchor coordinates (viewport px). */
    x: number;
    y: number;
    /** Reference mode: the executable hint footer renders. */
    isReference: boolean;
    /** Programmer connected — gates the inline Read button. */
    canRead: boolean;
    onclose: () => void;
    onread: () => void;
    onloaddefaults: () => void;
  }

  let {
    fieldName,
    bit,
    byteLabel,
    invertFuseBits,
    description,
    dangerous,
    recovery,
    defaultBit,
    chipBit,
    workingBit,
    x,
    y,
    isReference,
    canRead,
    onclose,
    onread,
    onloaddefaults,
  }: Props = $props();

  const WIDTH = 320;
  // Conservative height estimate for clamping — content varies with the
  // three-value rows and the executable-hint footer.
  const HEIGHT_EST = 400;

  let posX = $derived(Math.max(8, Math.min(x, globalThis.innerWidth - WIDTH - 8)));
  let posY = $derived(Math.max(8, Math.min(y, globalThis.innerHeight - HEIGHT_EST - 8)));

  function bitLabel(raw: number): string {
    if (invertFuseBits) return raw === 0 ? "Programmed (0)" : "Unprogrammed (1)";
    return String(raw);
  }

  /** Working differs from chip — the differ-marker for the three-value rows. */
  let workingDiffers = $derived(
    chipBit !== null && workingBit !== null && workingBit !== chipBit,
  );

  function onKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events,a11y_no_static_element_interactions -->
<div
  style="position: fixed; inset: 0; z-index: 40;"
  onmousedown={(e) => { if (e.target === e.currentTarget) onclose(); }}
>
  <div
    role="dialog"
    aria-label="{fieldName} documentation"
    style="position: fixed; left: {posX}px; top: {posY}px; width: {WIDTH}px; z-index: 41;
           background: var(--bg-color, #fff); color: var(--modal-text-color, #1a1a1a);
           border: 1px solid var(--modal-border-color, #ccc); border-radius: 8px;
           box-shadow: 0 8px 30px rgba(0,0,0,0.25); padding: 14px 16px; font-size: 12px; line-height: 1.5;"
  >
    <div style="display: flex; align-items: baseline; gap: 6px; margin-bottom: 8px;">
      <span style="font-size: 14px; font-weight: 700; font-family: monospace;">
        {fieldName}{#if dangerous}<span style="color: #dc2626;"> ⚠</span>{/if}
      </span>
      <span style="opacity: 0.55; font-size: 11px;">{byteLabel} · bit {bit}</span>
      <span style="flex: 1;"></span>
      <button
        style="border: none; background: transparent; cursor: pointer; opacity: 0.5; font-size: 14px; padding: 0 2px;"
        onclick={onclose}
        aria-label="Close"
        title="Close"
      >✕</button>
    </div>

    <div style="margin-bottom: 10px;">{description}</div>

    {#if invertFuseBits}
      <div style="opacity: 0.65; margin-bottom: 10px; font-size: 11px;">
        AVR fuse convention: 0 = programmed, 1 = unprogrammed.
      </div>
    {/if}

    <!-- Value positions. Factory default is always documentation; chip and
         working rows appear only when those values actually exist — the
         documentation-vs-value positional discipline applies here too. -->
    <div style="display: grid; grid-template-columns: auto 1fr; gap: 2px 10px; margin-bottom: 10px; font-family: monospace; font-size: 12px;">
      {#if chipBit !== null}
        <span style="opacity: 0.6;">On chip:</span>
        <span>{bitLabel(chipBit)}</span>
      {/if}
      {#if workingBit !== null}
        <span style="opacity: 0.6;">Working:</span>
        <span>
          {bitLabel(workingBit)}{#if workingDiffers}<span style="color: #d97706; font-weight: 700;" title="Differs from the chip"> ●</span>{/if}
        </span>
      {/if}
      <span style="opacity: 0.6;">Factory default:</span>
      <span style="opacity: 0.8;">{bitLabel(defaultBit)}</span>
    </div>

    {#if dangerous && recovery}
      <div style="border-left: 3px solid #dc2626; padding-left: 8px; margin-bottom: 10px; color: #dc2626;">
        {recovery}
      </div>
    {/if}

    {#if isReference}
      <!-- The executable hint — initialization is always an explicit act,
           never a side effect of seeking documentation. -->
      <div style="border-top: 1px solid var(--modal-border-color, #ddd); padding-top: 10px; margin-top: 4px;">
        <div style="opacity: 0.7; margin-bottom: 6px;">To edit these values:</div>
        <div style="display: flex; gap: 8px;">
          <button
            style="padding: 5px 10px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 12px; font-weight: 600;{canRead ? "" : " opacity: 0.4; cursor: default;"}"
            disabled={!canRead}
            title={canRead ? "Read all fuse and lock values from the chip" : "No programmer connected"}
            onclick={() => { onclose(); onread(); }}
          >Read Config from Chip</button>
          <button
            style="padding: 5px 10px; border: 1px solid #ccc; background: transparent; border-radius: 4px; cursor: pointer; font-size: 12px;"
            title="Load database factory defaults as working values"
            onclick={() => { onclose(); onloaddefaults(); }}
          >Load factory defaults</button>
        </div>
      </div>
    {/if}
  </div>
</div>
