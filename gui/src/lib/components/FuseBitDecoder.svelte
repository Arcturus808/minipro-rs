<script lang="ts">
  import type { FuseByteDef } from "../stores/device";

  // ── Props ────────────────────────────────────────────────────────────────
  interface Props {
    /** Fuse byte/word definition (bit fields) from the backend. */
    byteDef: FuseByteDef;
    /** Current raw value (0 to 2^width - 1), or null in reference mode —
     *  no provenance-backed value exists, so the card renders the schema
     *  with indeterminate cells and no input elements at all. */
    value: number | null;
    /** Database factory default for this byte — documentation only, never
     *  rendered as a value; appears in tooltips (a documentation position). */
    defaultValue: number;
    /** Display name for this fuse byte (e.g., "Low Fuse", "Config Word 1"). */
    displayName: string;
    /** True for AVR devices (bit=0 means programmed). */
    invertFuseBits: boolean;
    /** Callback when the raw value changes. */
    onchange: (value: number) => void;
    /** When true, card is the only one on screen — scale up to fill space. */
    isSingleCard?: boolean;
    /** XOR mask of bits differing from the chip baseline (Phase 1b dirty
     *  tracking) — derived from data, so a reverted bit un-highlights.
     *  Zero when clean or when no baseline exists. */
    dirtyMask?: number;
    /** Opens the per-bit documentation popover — the reference-mode cell
     *  click and the universal (?) affordance both report through here.
     *  Coordinates anchor the popover near the trigger. */
    onshowinfo?: (bit: number, x: number, y: number) => void;
  }

  let {
    byteDef,
    value,
    defaultValue,
    displayName,
    invertFuseBits,
    onchange,
    isSingleCard = false,
    dirtyMask = 0,
    onshowinfo,
  }: Props = $props();

  /** Reference mode: no value exists — schema renders, values do not. */
  let isReference = $derived(value === null);

  // ── Width-derived values ──────────────────────────────────────────────────

  /** Number of bits in this config word (8, 12, 14, or 16). */
  let width = $derived(byteDef.width || 8);

  // Maximum storable value: based on element size, not bit width.
  // PIC config words have unused upper bits filled with 1s (mask
  // normalization), so valid values can exceed (1 << width) - 1.
  // 8-bit configs: 0xFF, 12/14/16-bit configs: 0xFFFF.
  let maxValue = $derived(width <= 8 ? 0xFF : 0xFFFF);

  /** Number of hex digits needed to display the value.
   *  PIC config words (12/14/16-bit) are stored as 2-byte values with
   *  unused upper bits filled to 1s via mask normalization, so they
   *  always need 4 hex digits (e.g. 0xFFFF), not 3 for 12-bit. */
  let hexDigits = $derived(width <= 8 ? 2 : 4);

  /** Sorted fields (MSB first) — $derived tracks byteDef reactivity. */
  let sortedFields = $derived(
    [...byteDef.fields].sort((a, b) => b.bit - a.bit)
  );

  /** Number of grid columns = number of defined fields. */
  let gridCols = $derived(byteDef.fields.length);

  /** Column width in px — smaller for wider words. */
  let colWidth = $derived(gridCols > 8 ? '34px' : '42px');

  /** Full grid-template-columns style string. */
  let gridTemplate = $derived(`repeat(${gridCols}, ${colWidth})`);

  // ── Bit helpers ──────────────────────────────────────────────────────────

  /** Check if a specific bit is set in the current value. */
  function isBitSet(bit: number): boolean {
    if (value === null) return false;
    return (value & (1 << bit)) !== 0;
  }

  /** Toggle a single bit and emit the new value. */
  function toggleBit(bit: number) {
    if (value === null) return;
    const newValue = value ^ (1 << bit);
    onchange(newValue);
  }

  /** Report a documentation request for a bit, anchored at the triggering
   *  element's position (or the mouse event coordinates when available). */
  function requestInfo(bit: number, e: MouseEvent | KeyboardEvent) {
    if (!onshowinfo) return;
    if (e instanceof MouseEvent) {
      onshowinfo(bit, e.clientX + 8, e.clientY + 8);
    } else {
      const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
      onshowinfo(bit, rect.right + 8, rect.top);
    }
  }

  /** A bit is dirty when it differs from the chip baseline. */
  function isBitDirty(bit: number): boolean {
    return (dirtyMask & (1 << bit)) !== 0;
  }

  /** The byte as a whole is dirty when any bit differs — drives the hex
   *  input highlight, the byte-level summary of the same information. */
  let byteDirty = $derived(dirtyMask !== 0);

  // ── Dangerous bit detection ──────────────────────────────────────────────
  // AVR: SPIEN/RSTDISBL/DWEN programmed (0) can disable programming access.
  // PIC: LVP/WRTC/CP/CPD/DEBUG cleared (0) can lock out programming or
  //   block code readback. All follow the same "0 is the dangerous state"
  //   convention, so the existing bit-danger-programmed CSS class works
  //   for both AVR (programmed=0) and PIC (set=1, danger when 0).

  const DANGEROUS_BITS = new Set([
    // AVR
    "RSTDISBL",
    "DWEN",
    "SPIEN",
    "OCDEN",
    "JTAGEN",
    // PIC
    "LVP",
    "WRTC",
    "CP",
    "CPD",
    "DEBUG",
  ]);

  function isDangerousField(name: string): boolean {
    return DANGEROUS_BITS.has(name.toUpperCase());
  }

  // ── Bit display ──────────────────────────────────────────────────────────

  /** For AVR: "Programmed" when bit=0, "Unprogrammed" when bit=1.
   *  For non-AVR: just "1" or "0". */
  function bitStateLabel(bit: number): string {
    const isSet = isBitSet(bit);
    if (invertFuseBits) {
      return isSet ? "Unprogrammed" : "Programmed";
    }
    return isSet ? "1" : "0";
  }

  /** CSS class for a bit checkbox based on its state. */
  function bitClass(bit: number, fieldName: string): string {
    const isSet = isBitSet(bit);
    const danger = isDangerousField(fieldName);
    if (invertFuseBits) {
      // AVR: programmed (bit=0) = active. Danger when programmed (0).
      const programmed = !isSet;
      if (programmed && danger) return "bit-danger-programmed";
      if (programmed) return "bit-programmed";
      return "bit-unprogrammed";
    } else {
      // PIC: bit=1 is set/active. Danger when cleared (0) for LVP/WRTC/CP/CPD/DEBUG.
      if (!isSet && danger) return "bit-danger-programmed";
      if (isSet) return "bit-programmed";
      return "bit-unprogrammed";
    }
  }

  /** Semantic label for a bit value — shared by live state and factory default. */
  function bitValueLabel(raw: number, bit: number): string {
    const isSet = (raw & (1 << bit)) !== 0;
    if (invertFuseBits) {
      return isSet ? "Unprogrammed" : "Programmed";
    }
    return isSet ? "1" : "0";
  }

  /** Full tooltip text for a bit cell: name, description, factory default,
   *  state (edit mode only), danger warning — identity documentation in
   *  both modes. The factory default is schema documentation and appears in
   *  both modes — a documentation position, never a value position. State
   *  comparison (on-chip/working/default) is popover-exclusive: it cannot
   *  fit in a tooltip, which is what makes the two complements rather than
   *  substitutes. */
  function bitTooltip(bit: number): string {
    const field = byteDef.fields.find((f) => f.bit === bit);
    if (!field) return "Reserved / unused";
    const danger = isDangerousField(field.name) ? " ⚠ Dangerous — may disable programming access" : "";
    const def = ` — factory default: ${bitValueLabel(defaultValue, bit)}`;
    if (isReference) return `${field.name}: ${field.description}${def}${danger}`;
    return `${field.name}: ${field.description} (${bitStateLabel(bit)})${def}${danger}`;
  }

  // ── Raw hex input ────────────────────────────────────────────────────────

  let hexInput = $derived((value ?? 0).toString(16).padStart(hexDigits, "0").toUpperCase());

  function onHexChange(e: Event) {
    const target = e.currentTarget as HTMLInputElement;
    const v = parseInt(target.value, 16);
    if (!isNaN(v) && v >= 0 && v <= maxValue) {
      onchange(v);
    }
  }
</script>

<div class="fuse-card bg-surface-100-900 rounded-lg p-3 space-y-2" style:zoom={isSingleCard ? 1.4 : 1}>
  <div class="flex items-center justify-between gap-2">
    <span class="text-sm font-semibold opacity-70 uppercase tracking-wider whitespace-nowrap">{displayName}</span>
    <div class="flex items-center gap-1 shrink-0">
      <span class="text-sm font-mono opacity-50">0x</span>
      {#if isReference}
        <span
          class="text-sm font-mono px-1 py-0.5 opacity-40 select-none"
          style:width="{hexDigits + 2}ch"
          title="Not read yet — no value exists. Read the chip or load factory defaults to edit."
        >{"-".repeat(hexDigits)}</span>
      {:else}
        <input
          type="text"
          class="input text-sm font-mono px-1 py-0.5"
          class:cfg-dirty-hex={byteDirty}
          style:width="{hexDigits + 2}ch"
          value={hexInput}
          onchange={onHexChange}
          maxlength={hexDigits}
          title="Raw hex value — editing this updates all bits below"
        />
      {/if}
    </div>
  </div>

  <!-- Bit-level grid: MSB on left, LSB on right — only defined bits, not reserved. -->
  <div class="grid gap-1.5 {gridCols > 8 ? 'bit-grid-wide' : ''}" style:grid-template-columns={gridTemplate} style:justify-content="start">
    {#each sortedFields as field (field.bit)}
      <div class="flex flex-col items-center gap-1">
        <span class="text-xs font-mono opacity-40">{field.bit}</span>
        {#if isReference}
          <button
            class="bit-cell bit-indeterminate"
            title={bitTooltip(field.bit)}
            aria-label="{field.name} bit {field.bit} — no value, open documentation"
            onclick={(e) => requestInfo(field.bit, e)}
          >
            –
          </button>
        {:else}
          <button
            class="bit-cell {bitClass(field.bit, field.name)}"
            class:bit-dirty={isBitDirty(field.bit)}
            onclick={() => toggleBit(field.bit)}
            title={bitTooltip(field.bit)}
            aria-label="{field.name} bit {field.bit}"
          >
            {isBitSet(field.bit) ? "1" : "0"}
          </button>
        {/if}
        <button
          class="bit-name-label bit-info-trigger"
          class:bit-dirty-label={!isReference && isBitDirty(field.bit)}
          title="Documentation for {field.name}"
          aria-label="Documentation for {field.name}"
          onclick={(e) => requestInfo(field.bit, e)}
        >
          {field.name}{#if isDangerousField(field.name)}<span class="text-red-500"> ⚠</span>{/if}<span class="bit-info-hint">?</span>
        </button>
      </div>
    {/each}
  </div>
</div>

<style>
  /* Card border — more visible than border-surface-200-800.
     width: fit-content prevents flexbox from stretching the card beyond its bit grid. */
  .fuse-card {
    border: 1px solid rgb(148 163 184 / 0.4);
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.08);
    width: fit-content;
    max-width: 100%;
  }

  .bit-cell {
    width: 36px;
    height: 36px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 5px;
    font-family: monospace;
    font-size: 14px;
    font-weight: 600;
    cursor: pointer;
    border: 1px solid;
    transition: all 0.15s;
  }

  /* For wider words (12-16 bits), use smaller cells so they fit in wrapped columns */
  .bit-grid-wide .bit-cell {
    width: 28px;
    height: 28px;
    font-size: 12px;
  }

  .bit-name-label {
    font-family: monospace;
    font-size: 11px;
    text-align: center;
    line-height: 1.1;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.7;
  }

  /* The (?) documentation trigger is chromeless — it reads as the label
     itself, with the hint glyph appearing on hover/focus. */
  .bit-info-trigger {
    background: transparent;
    border: none;
    padding: 0;
    cursor: pointer;
    color: inherit;
  }

  .bit-info-trigger:hover,
  .bit-info-trigger:focus-visible {
    opacity: 1;
  }

  .bit-info-hint {
    display: inline-block;
    margin-left: 2px;
    font-size: 9px;
    opacity: 0.35;
    transition: opacity 0.15s;
    vertical-align: super;
  }

  .bit-info-trigger:hover .bit-info-hint,
  .bit-info-trigger:focus-visible .bit-info-hint {
    opacity: 0.9;
  }

  .bit-grid-wide .bit-name-label {
    font-size: 9px;
  }

  .bit-programmed {
    background: rgb(59 130 246 / 0.2);
    border-color: rgb(59 130 246 / 0.4);
    color: rgb(59 130 246);
  }

  .bit-unprogrammed {
    background: rgb(100 116 139 / 0.1);
    border-color: rgb(100 116 139 / 0.2);
    color: rgb(100 116 139);
  }

  .bit-danger-programmed {
    background: rgb(239 68 68 / 0.2);
    border-color: rgb(239 68 68 / 0.5);
    color: rgb(239 68 68);
  }

  .bit-reserved {
    background: rgb(100 116 139 / 0.05);
    border-color: rgb(100 116 139 / 0.1);
    color: rgb(100 116 139 / 0.4);
    cursor: default;
  }

  /* Dirty (differs from the chip baseline) — amber overlay in the hex
     viewer's pending-edit visual language. The base state color is
     preserved: amber marks the diff, blue/red/slate keep their meaning. */
  .bit-dirty {
    border-color: rgb(245 158 11) !important;
    box-shadow: 0 0 0 1.5px rgb(245 158 11 / 0.55);
  }

  .bit-dirty-label {
    color: rgb(217 119 6);
    opacity: 1;
    font-weight: 600;
  }

  .bit-indeterminate {
    background: transparent;
    border-color: rgb(100 116 139 / 0.25);
    border-style: dashed;
    color: rgb(100 116 139 / 0.5);
  }

  .bit-cell:hover:not(.bit-reserved):not(.bit-indeterminate) {
    transform: scale(1.1);
  }
</style>
