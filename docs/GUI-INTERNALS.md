# GUI Internals — Feature Documentation

Feature-level internals for the Tauri GUI — read this before working on
any GUI code: authoring conventions (stores, Tauri gotchas, data
handling, components), dev workflows, the hex viewer, pin test, logic
test/identify, config/fuse panel, and terminal rendering. Universal
workflow rules (build, git/CI, releases) remain in the root AGENTS.md.

## Development workflows

**Fast iteration (UI work with a real backend):** `cd gui && npm run tauri -- dev`
— vite dev server + debug Rust backend. Svelte/CSS/TS changes hot-reload
instantly AND Tauri commands work; `src-tauri` edits rebuild and relaunch.
**Caveat:** only `gui/src-tauri` is watched — changes in `crates/` (e.g.
`icsp.rs` wiring tables) require restarting `npm run tauri -- dev`.
(`npm run dev` alone serves only the frontend — `invoke()` calls fail.)

**Testing without hardware:** simulated-programmer mode reports a
connected programmer of a chosen model (`TL866A`, `TL866CS`, `TL866II+`,
`T48`, `T56`, `T76`) without opening USB —
`get_programmer_info`/`force_reconnect` skip hardware and synthesize the
model. Device search, device info, and the ICSP/ZIF diagrams work; chip
operations fail. Enable it per frontend: **GUI** — Settings → Simulation
dropdown (persists; status badge shows "simulated"); **TUI** —
`minipro-tui --simulate T76`; **any** — `MINIPRO_SIMULATE_PROGRAMMER`
env var (`MINIPRO_FAKE_PROGRAMMER` still works, deprecated).

```powershell
cd gui
$env:MINIPRO_SIMULATE_PROGRAMMER = "T76"
npm run tauri -- dev
# Back to real hardware in the same shell:
Remove-Item Env:MINIPRO_SIMULATE_PROGRAMMER
```

**Masking the real serial in screenshots:** `MINIPRO_SERIAL_OVERRIDE=<text>`
replaces the serial shown in `ProgrammerInfo` across CLI, TUI, and GUI —
the real value is still read from the device; only the displayed string
changes. Use for doc/README screenshots on real hardware (everything else
— firmware version, badge, diagnostics — stays authentic). Empty/unset
means pass-through.

The GUI has a no-shell equivalent: **Settings → Privacy → Mask serial
number** (persisted `maskSerial` + `maskSerialValue` settings; the default
fake is a realistic T48-format string). The frontend passes the mask as
`serialMask` on `get_programmer_info`/`force_reconnect`/`set_simulated_programmer`
and the backend applies it in `masked_serial()` at every
`ProgrammerInfoDto` construction site — the real serial never reaches a
frontend store while masking is on, and toggling re-fetches the cached
info so the display updates without a USB reconnect. `serial_number` in
the DTO is already the *masked* value by the time Svelte sees it.

**Frontend verification gates:** `npm run check` must report zero
errors/warnings; `npm test` runs the Vitest helper suite. Pure matrix,
selection, clipboard-shape, fill, and history logic should live outside
Svelte event handlers so it remains testable there.

**Pre-commit verification (release exe, no installers):**

```powershell
# The running .exe locks the output binary on Windows — kill it first.
Get-Process minipro-gui -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 1
cd gui && npm run tauri -- build --no-bundle
Start-Process "gui\src-tauri\target\release\minipro-gui.exe"
```

**When release-mode testing matters:** dev-vs-prod differences (devUrl vs
embedded assets, CSP), integer-overflow behavior (debug panics, release
wraps — relevant to protocol/checksum code), startup/parse performance
(debug Rust is noticeably slower on the 19 MB database), and
installer/resource bundling — the last only via full `npm run tauri -- build`,
which is required during release prep.

## Button hierarchy and hover behavior

Use the Skeleton preset vocabulary rather than per-button hover colors:
tonal for standard actions, filled primary for the one forward action on a
surface, tonal warning/error for semantic destructive or recovery actions,
and plain ghost-style buttons only for true tertiary affordances. Persistent
dialogs place `Close` bottom-right, separated from commit actions.

Neutral `preset-tonal` has one central correction in `app.css`: Skeleton
represents its light-theme resting tint as translucent black, so the shared
brightness-filter hover is a no-op in light mode. The override raises the
light-theme surface tint directly while preserving the dark-theme filter
behavior. Do not reintroduce per-button hover tint classes; tune that single
override if hover feedback needs adjustment.

Selection states are mutually exclusive classes, never base-plus-conditional:
write `class:preset-tonal={!selected}` + `class:preset-tonal-primary={selected}`
rather than a static `preset-tonal` base with `class:preset-tonal-primary`
layered on. The two utilities have equal specificity, and Tailwind emits
neutral `.preset-tonal` after `.preset-tonal-primary` in the bundle, so the
layered form renders the neutral 5% tint over the primary one and the
selected state becomes invisible (this regression shipped silently in the
operations row during the preset migration and was caught in release-prep
screenshot review). The same applies to any colored tonal/filled variant
combined with its neutral counterpart.

Modal backdrops use `backdropDismiss` (`src/lib/backdropDismiss.ts`) for
light-dismiss — never a bare `onclick` with `target === currentTarget`,
which closes the dialog when a drag starts inside the modal and ends on
the backdrop (click targets the press/release common ancestor). One
instance per modal at component init; bind its `onmousedown`/`onmouseup`
on the backdrop element. Gesture semantics are vitest-pinned in
`backdropDismiss.test.ts`; see KNOWN-BUGS.md for the full trap writeup.

Skeleton Svelte component implementations (for example `Segment`) keep utility
classes inside `node_modules`, which Tailwind v4 does not scan by default.
`app.css` therefore contains an intentional
`@source "../node_modules/@skeletonlabs/skeleton-svelte/dist"` entry. Without
it the component renders but its borders, selection indicator, rounding, and
contrast states are missing. Do not remove that source entry when pruning
apparently unused CSS.

## Store Patterns (CRITICAL)

### Rule 1: All state lives in writable stores
NEVER use module-level variables for state that components read.

```ts
// BAD — _hexData is invisible to Svelte reactivity
let _hexData: Uint8Array | null = null;
export const hexMeta = writable({ size: 0, path: null });

// GOOD — everything the component needs is in the store
interface HexState {
  data: Uint8Array | null;
  path: string | null;
  size: number;
}
export const hexState = writable<HexState>({ data: null, path: null, size: 0 });
```

### Rule 2: Read store data directly in templates
Do NOT extract store values into local variables. Read `$store.field`
directly in `{#each}` and `{#if}` blocks.

```svelte
<!-- GOOD -->
{#each $hexState.data.slice(0, 16) as b}
  <span>{b.toString(16).padStart(2, '0')}</span>
{/each}

<!-- BAD — data may not update reactively -->
<script>
  let bytes = $derived($hexState.data);  // avoid this pattern
</script>
{#each bytes as b}...{/each}
```

### Rule 3: Loading state is part of the store
Keep `loading` in the same store as the data, or in a dedicated companion
store. Never infer loading from "data is null."

```ts
export const hexLoading = writable(false);
```

## Tauri / WebView2 Gotchas

### Dialogs freeze the JS event loop
When a Tauri native file dialog is open, the WebView2 thread is paused.
**Any reactive update that triggers DOM work during or immediately after
the dialog can deadlock.**

**Rules:**
1. Do NOT call `tick()` after a dialog closes.
2. Do NOT update stores that trigger heavy DOM updates (e.g., 16,000-row
   `{#each}`) inside the same microtask as the dialog close.
3. If you must update stores after a dialog, wrap in
   `requestAnimationFrame(() => { ... })` or `setTimeout(..., 0)`.
4. Prefer moving `logs.info()` calls **outside** `loadFile()` and into the
   caller, after the dialog scope has exited.

### DevTools
DevTools must be enabled in **both** places:

```toml
# gui/src-tauri/Cargo.toml
tauri = { version = "2", features = ["devtools"] }
```

```json
// gui/src-tauri/tauri.conf.json
"app": {
  "windows": [ ... ],
  "security": { "csp": null },
  "devtools": true
}
```

Right-click → Inspect and F12 will not work otherwise.

### Tauri window permissions (Tauri 2.x)
Adding `window:default` to capabilities does **not** work. Use specific
granular permissions:

```json
"permissions": [
  "core:window:allow-set-size",
  "core:window:allow-center"
]
```

### Tauri v2 command parameter naming
Tauri v2 automatically camelCases top-level invoke keys before matching
them to Rust function parameter names. The Rust parameter names must use
camelCase to match.

**Rule:** When JS sends `{ snake_case: value }`, Tauri converts it to
`camelCase`. Rust params must match that camelCase.

```ts
// JS invoke — Tauri auto-converts keys to camelCase
await invoke("write_fuses", { cfg_fuses: cfg, lock_bits: lock, icsp_mode });
// Tauri converts: cfg_fuses -> cfgFuses, lock_bits -> lockBits, icsp_mode -> icspMode
```

```rust
// Rust handler — parameter names must match camelCase keys
#[tauri::command]
pub async fn write_fuses(cfgFuses: Vec<FuseValueDto>, lockBits: Vec<FuseValueDto>, icspMode: String) { ... }
```

**Note:** This only applies to top-level invoke keys. Nested objects (like
`options`) are serialized directly by serde and are not affected by
Tauri's key mapping.

**Commands using this convention:**
| Command | JS sends | Rust expects |
|---------|----------|--------------|
| `write_fuses` | `cfg_fuses`, `lock_bits`, `icsp_mode` | `cfgFuses`, `lockBits`, `icspMode` |
| `save_bytes_to_file` | `base64Data` | `base64Data` |
| `do_erase`, `do_blank_check`, `do_chip_id`, `do_logic_test`, `read_fuses`, `check_lock_protection` | `icspMode` | `icspMode` (already camelCase in JS) |
| `do_logic_identify` | `pinCount`, `vcc` | `pinCount`, `vcc` |

## Data Handling

### Large binary files
- The Rust backend returns file bytes as **base64** strings via
  `invoke("read_file_bytes")`.
- Convert to `Uint8Array` with `atob()` in the frontend.
- **Do NOT fear Svelte reactivity with 256KB Uint8Arrays.** The browser
  handles 16,384 `<div>` rows natively. Only optimize with virtual
  scrolling if profiling shows a real problem.
- When rendering hex rows, use direct array indexing (`data[offset + j]`)
  instead of `.slice()` inside reactive blocks.

### Base64 encoding large arrays
`String.fromCharCode(...data)` crashes with "Maximum call stack size
exceeded" for arrays >65K elements. Chunk the conversion:

```ts
const CHUNK = 0x8000; // 32KB
let result = "";
for (let i = 0; i < data.length; i += CHUNK) {
  result += String.fromCharCode(...data.subarray(i, i + CHUNK));
}
return btoa(result);
```

## Component Conventions

1. **Use Svelte 5 runes exclusively.** Prefer `$state` for local variables,
   `$derived` for computed values, and `$effect` for side effects. Do NOT
   use legacy `$:` syntax.
2. **No virtual scrolling until needed.** Start with native
   `overflow: auto` and `{#each}`. Browser scrolling is highly optimized.
3. **Loading indicators** should be conditional on a dedicated loading
   store, not inferred from data absence:
   ```svelte
   {#if $hexLoading}
     <Spinner />
   {:else if $hexState.data}
     <HexRows data={$hexState.data} />
   {:else}
     <EmptyState />
   {/if}
   ```

## Project Structure

```
gui/
  src/
    App.svelte                 — main layout, operations panel, draggable splitters
    lib/
      stores/
        hex.ts                 — file data, loading state
        operations.ts          — chip read/write/verify/erase/blank-check/chip-id/logic-test/config
        batch.ts               — batch programming state (chip counter, pass/fail, Next Chip flow, serial number injection config)
        logs.ts                — terminal log entries
        device.ts              — connected programmer + IC database + shared favorites store
        settings.ts            — persisted app preferences (includes panel widths)
      components/
        HexViewer.svelte         — hex dump with offset/hex/ascii, save/open/clear, in-place editing, smart diff (Compare button)
        TerminalLog.svelte       — scrollable log panel with copy/clear
        DeviceSelector.svelte    — search + paginated IC list, custom-entry badges/entry points (syncs from external selection via $effect). Keyboard model: single-select listbox — arrows move the selection itself across the visual row sequence (autodetect → favorites → results, DOM order), page boundaries flip pages in paginated mode, ArrowDown/Up in the search input enters the list combobox-style, Home/End jump to the ends. Enter/Space on rows is select-only (Enter-as-deselect would punish the confirm habit after arrow navigation); deselect lives on the footer Clear button. Rows are roving-tabindex `role="option"` (0 only on the selected row, so Tab enters the list at the selection; with nothing selected the entry path is search-input arrows). Selection ordering is monotonic-guarded against key-repeat invoke races (`selectSeq`), and focus ordering against overlapping navigation ticks (`navRun`).
        CustomChipEditor.svelte  — unified Custom Device Entries modal (memory clone/update/delete + logic vector create/edit/copy/delete); all XML mutation stays behind Tauri commands
        ConfirmDialog.svelte     — reusable controlled Skeleton/Zag alert dialog for explicit destructive confirmations (promise-mediated in the custom-entry editor)
        DiagnosticsPanel.svelte  — overcurrent, calibration, hardware check, firmware update, pin test, chip health check (collapsible; actions render as borderless menu rows via the shared `actionClass` string)
        ZifSocketDiagram.svelte  — ZIF socket placement diagram (right sidebar, below terminal log; shown when icspMode is "zif"); highlights bad pins in red with "PIN N" labels when pin test results are active, good occupied pins in green on pass
        IcspConnectorDiagram.svelte — ICSP connector diagram (right sidebar; shown when icspMode is "icsp" or "icsp_no_vcc"); renders pin numbering plus per-class signal wiring when a verified table exists
        FuseBitDecoder.svelte   — AVR fuse bit decoder (8-bit grid with named fields, shown in config panel when fuseBitDefs store is non-null)
        LogicTestGrid.svelte    — zoomable color-coded logic test result grid (Ctrl+Scroll zoom, copy-to-clipboard TSV)
        LogicVectorEditor.svelte — editable logic vector grid with pin-role panel, keyboard/paste bulk entry, rectangular selection, row/column operations, fill-handle pattern expansion, transaction undo/redo, test-before-save, and inline Expected/Measured hardware-result diffing
        IdentifyResults.svelte  — logic IC identify results table (passing matches only, Select/favorite/deselect buttons)
        SettingsPanel.svelte     — theme, defaults, layout reset, custom database directory picker
        ProgressPanel.svelte     — operation progress + cancel
      customChips.ts             — typed custom-chip command invoke boundary (camelCase nested inputs)
      logicVectorEditing.ts      — pure vector-document matrix/history helpers (immutable transactions, undo/redo stacks, geometry resize) with Vitest coverage
      deviceNav.ts               — pure device-list navigation helpers (visual-order sequence construction, section-aware position resolution, clamped movement) with Vitest coverage
      file-dialog.ts             — Tauri dialog wrappers (file open/save, directory picker)
  src-tauri/
    src/
      commands.rs                — all Rust command handlers (includes set_custom_db_dir, get_db_status, get_fuse_bit_defs)
      fuse_defs.rs               — AVR fuse bit definitions (static data keyed by infoic.xml config name, with chip-prefix overrides for mixed configs)
      lib.rs                     — Tauri app builder + plugin init (reads saved customDbDir on startup); registers tauri-plugin-single-instance first — a second launch focuses the existing "main" window (unminimize/show/set_focus) and exits, preventing shared-state races (favorites.txt, settings.json, algorithm cache) and dead USB-claim attempts. Dev/--no-bundle exes find the XMLs via the Tauri resource dir (gui/src-tauri/resources/) — NOT the shared resolver's exe_dir/../../data candidate, which only covers root-workspace binaries (target/release/minipro, minipro-tui)
      state.rs                   — AppState (USB handle, selected device, db_paths cache, db_dir_invalid flag); `search_device_names` returns every substring match — no result cap, so broad queries can't silently drop late-file manufacturers; `base_device_names` tracks unmerged base aliases for custom-override badges
    Cargo.toml
    tauri.conf.json
```


## Large-operation cost guardrails

Operation launchers in `operations.ts` gate behind `confirmLargeOperation()`
before starting: reads (memory-critical — the image lands in the hex viewer)
and writes/verifies (time-only). Decision logic lives in `lib/opCost.ts` as
pure functions (`assessOperationCost` plus the formatting helpers) with no
Tauri/store dependencies so it stays unit-testable; `opCost.test.ts` pins
the threshold behavior.

- **Thresholds** — reads confirm at 128 MB+ of device capacity (the scale
  the hex-viewer memory cost becomes machine-threatening: the pipeline
  multiplies capacity roughly 3–5× system-wide — buffer, base64 IPC,
  webview copies), and any operation type confirms when projected transfer
  time passes five minutes. Stability reads count their pass multiplicity.
- **Projection** — the throughput constant (0.7 MB/s, measured on a T48
  reading SPI flash) is shared with the CLI's stderr notes and the core's
  `ESTIMATED_TRANSFER_BYTES_PER_SEC`: conservative and universal by design,
  since protocol transaction overhead dominates USB bandwidth everywhere.
- **Runtime-sized devices (eMMC)** — protocol 0x31 carries a 512-byte
  placeholder size in the database; the true capacity is detected from
  EXT_CSD when the operation's transaction begins, too late for a numeric
  pre-launch estimate. `hasRuntimeDetectedCapacity()` recognizes the
  placeholder case and the gate fires unconditionally with an explanation
  instead of a projection (every real eMMC part is deep inside confirm
  territory). The CLI does not need this fallback — its warnings run after
  `begin_transaction`, so capacity detection has already happened and the
  numeric estimate is real.
- **UX** — the confirmation is a hand-rolled modal in `App.svelte` driven by
  the `pendingCostConfirm` store, following the `pendingEditsPrompt`
  resolver pattern (store + module-level promise resolver +
  `resolveCostConfirm`). The message names the concrete cost (memory range
  and/or duration) and points at the CLI's `--offset`/`--length` partial
  ranges as the practical tool for large devices until file-backed viewing
  (direction 3) lands. Cancelling aborts the launch before any hardware
  access; the operation never starts.

## Custom device entry editor

`CustomChipEditor.svelte` is a modal owned by `DeviceSelector`, not a
permanent tab. Entry points: the `+ Custom` button, the empty-search action,
SPI-autodetect no-match state, the Edit link on a selected user-defined
entry, and `customChipIdPrompt` after a chip-ID mismatch with no database
match. The prompt store lives in `operations.ts` because the operation is
orchestrated in `App.svelte` while the action is rendered by
`DeviceSelector`.

The Svelte component is only form state plus command invocation. Donor
ranking, validation, clone/update/delete XML planning, malformed-overlay
backup, and atomic writes all live behind the custom-chip Tauri commands;
never reconstruct or edit overlay XML in TypeScript. `customChips.ts` is the
single typed boundary — nested input objects must use camelCase keys.

Update-mode tri-state semantics are easy to regress: null `chipId`/`note`
means preserve, while an empty string means clear. The form prepopulates the
existing values, so blank user input intentionally sends empty strings in
update mode. Clone mode sends null for blank fields and core defaults the
chip ID to zero.

The same modal now branches by `entryKind`. Memory entries keep the donor +
section + parameter-override form. Logic entries replace those memory-only
controls with voltage/pin-count metadata and `LogicVectorEditor.svelte`.
The donor picker is unified across both databases; logic hits self-tag by
carrying a `LOGIC` section in `CustomDonor.sections`. Selecting a logic
donor is asynchronous (`get_logic_chip_donor_details`) because the ranked
row does not carry vectors. Scratch logic creation is valid and primary:
no donor is required when the entry-kind segment is Logic test vectors.

The entry-kind selector uses Skeleton's `Segment` radio-group component. Use
the neutral inverse selection indicator rather than filled primary there:
filled primary remains reserved for forward actions such as Create entry.
The modal's right side is a fixed-height flex column with a scrollable
`.editor-main` and a persistent `.editor-footer`; action buttons and current
validation/status notices stay visible while long vector content scrolls.
The modal itself defaults to `width: min(1280px, 100%)` and
`height: min(880px, 100%)` so large application windows get a larger editing
surface while smaller windows still shrink the modal inside the padded
backdrop. User sizing is frontend shell state persisted through the
`customEditorWidth`/`customEditorHeight` settings keys; `null` means the
adaptive default. The bottom-right grip is a keyboard-focusable button using
pointer capture: drag resizes both dimensions, arrow keys resize one
dimension at a time, and Enter/Space/double-click clears the overrides. The
footer reserves enough right padding for the grip so it cannot overlap Close.

Persisted dimensions are applied as `min(<size>px, 100%)` inline. That is
intentional: shrinking the main window clamps the visible modal without
discarding the user's preferred size, and enlarging the window restores it.
Keep the minimum-size clamping in the resize logic rather than fixed CSS so
very small windows can still use all available space. Modal dimensions are
view state, not dirty state; Settings → Reset layout & font size clears them.
One shell size is shared by memory, logic, import-preview, normal, and focus
layouts.

Vector-table focus mode is a coordinated parent/child layout state. The
parent binds `vectorTableExpanded` into `LogicVectorEditor.svelte`; when the
vector toolbar toggle sets it, the parent hides the entry sidebar and all
metadata/donor controls while the vector editor hides its pin-definition
panel. `.editor-main` switches to a non-scrolling flex column and the vector
grid becomes the primary vertical/horizontal scroller. Do not implement this
as a separate modal or recreate the vector editor: preserving the component
instance is what keeps rows, undo history, selection, active cell, zoom,
hardware results, and Expected/Measured state intact. Focus mode is ephemeral
view state, not dirty state; entry-kind/context changes reset it, and Escape
collapses it before invoking the modal's guarded close flow.

Unsaved-change handling belongs in this component rather than the vector
editor because the destructive context switches are modal-level actions. It
compares canonical snapshots of persistable form state, not undo history:
successful saves and entry loads establish clean baselines, exact reverts are
clean, and ephemeral view/editor-only state is excluded. Every close path
must call the shared guarded close helper; do not reintroduce direct
`onClose()` bindings. Sidebar entry switches and new-entry creation use the
same guard, while logic donor replacement is guarded against a separate
voltage/pin-count/vector-matrix baseline so ordinary donor-search typing is
not itself treated as vector replacement.

Confirmations use `ConfirmDialog.svelte`, a controlled Skeleton/Zag
`alertdialog`, rather than native Tauri `ask` prompts. The editor stores one
active request containing the title/message/action label plus its promise
resolver; concurrent destructive requests return false rather than stacking
dialogs. Cancel is the initial focus, focus remains trapped while open,
clicking the backdrop is intentionally inert, and Escape means cancel. Zag
listens for Escape in capture phase and prevents it, so the editor's own
bubble-phase Escape handler checks `defaultPrevented` before applying the
focus-mode/import/help/close ordering. Do not bypass this layering: without
it one Escape keypress can close both the confirmation and the parent editor.
The confirmation buttons use an explicit `:focus` outline because WebView2
does not necessarily render `:focus-visible` for programmatic initial focus.
Delete-entry uses the same component; a future Save/Discard/Cancel flow still
needs explicit validation-failure behavior before it is safe to add.

Sidebar grouping must key logical entries by database kind + name. Memory
and logic overlays are independent namespaces: the same name may legitimately
exist in both, and merging those rows would make one kind uneditable. Export
selection carries the same kind prefix across IPC (an internal ASCII unit
separator encoding); a bare name would export same-named entries from both
overlays even when only one sidebar row was ticked.

Long entry names are handled by wrapping/clamping the primary name to two
lines (`overflow-wrap: anywhere` is required for unbroken part-number-like
strings) plus a full-name row tooltip. Do not replace this with horizontal
sidebar scrolling: panning a navigation list hides row starts/checkboxes and
makes similarly prefixed entries harder to scan. A continuously draggable
entry-sidebar splitter was deliberately deferred after vector focus mode and
whole-modal resizing; revisit it only if two-line wrapping plus tooltips
proves insufficient in real use.

Vector editor invariants:

- Pin roles are editing guidance only, never persisted. Infer them from
  vector symbols when loading donor/custom rows, but keep `mixed` as the
  legitimate vendor-shaped input+output column escape hatch.
- The vector table intentionally uses `width: max-content`. Skeleton's global
  table styles force ordinary tables to `width: 100%`; relying on
  `min-width: max-content` alone allowed WebView2 to compress columns in the
  constrained normal layout instead of producing the grid's horizontal
  scrollbar. Pin headers stick vertically (`top: 0`), vector-number row
  headers stick horizontally (`left: 0`), and the top-left `Vec` corner must
  have both offsets so it remains stationary in either scroll direction.
- Rows are `string[][]` in the editor and convert only at the invoke
  boundary (`vectorRowsToWire` / `parseVectorRow`). Pasting accepts TSV,
  CSV, whitespace rows, contiguous symbol runs, and the editor's own copied
  header/vector-number column. Rows created by add/insert or automatic paste
  expansion seed strict power roles (`G`/`V`) rather than starting as all
  `X`; otherwise every new row would falsely conflict with GND/VCC roles.
  Printable-key cell entry must ignore Ctrl/Meta/Alt-modified keys so Ctrl+V
  reaches the paste event instead of being treated as a literal `V` cell edit.
- Vector selection is one normalized contiguous rectangle backed by
  anchor/focus coordinates; row, column, and all-table selections are
  full-width/full-height rectangles rather than separate shapes.
  `activeRow`/`activeCol` remain the editing cursor, while `selectionKind`
  only controls directional extension. Mouse drag and Shift+click select
  rectangles, row/pin headers click or drag-select rows and columns
  (pin-header clicks also choose the column-fill target), and the supported
  keyboard idioms are Shift+Arrow, Shift+Space, Ctrl+Space, Ctrl+Shift+Space,
  and Ctrl+A. Mutation entry points collapse/re-clamp selection around the
  restored or resized matrix. Ctrl+C copies only the normalized rectangle as a bare symbol matrix;
  Copy table remains the explicit whole-table export with headers/vector
  numbers. Ctrl+X copies the rectangle before clearing it. Delete/Backspace
  and cut clear the rectangle with role-safe neutral symbols (`X` except
  strict power pins, which remain `G`/`V`); clipboard failure must prevent the
  destructive half of cut. A multi-cell selection is the paste target: one
  copied cell fills it, exact-dimension multiples tile without partial
  repetition, and otherwise the source pastes once from the top-left clipped
  to the selection. Ragged whitespace rows preserve holes rather than
  overwriting those cells. A single active cell retains the legacy permissive
  anchored paste, including full-row pin-one alignment and automatic downward
  row expansion. Paste leaves the affected rectangle selected; clear/cut leave
  the source rectangle selected. Each is one undo transaction.
- The vector context menu uses one compact action set for data cells and
  row/column headers. Right-clicking inside the current rectangle preserves
  that rectangle while moving the active cursor to the clicked cell;
  right-clicking outside it selects the clicked cell, row, or column first.
  Column-header menus disable row-structural actions because they have no
  meaningful row context. The menu can also be opened with Shift+F10 or the
  keyboard Menu key; it starts with focus on the menu container rather than a
  destructive item, Arrow/Home/End navigates enabled actions, Enter/Space
  activates, and menu key events stop propagation so Escape closes only the
  menu rather than the parent custom-entry modal. Paste overwrite delegates
  to the same range-aware paste path as Ctrl+V. Paste as new rows below
  parses the same clipboard formats, inserts complete rows below the selected
  rectangle aligned to pin 1, seeds missing cells with role-safe neutral
  symbols, clips excess columns with a warning, selects the inserted block,
  and commits as one undo transaction. Fill selection with X is deliberately
  literal and permissive, unlike role-safe Delete/Backspace clearing; strict
  power cells can therefore become visibly invalid `X`.
- Structural row insert/duplicate/delete operations use the rows
  geometrically intersected by the visible selection, regardless of whether
  that selection was created by cell dragging, row/column headers, or
  keyboard shortcuts. The menu labels disclose multi-row counts. Insertion
  places that many neutral rows above or below the selected row span,
  duplication copies complete rows in order immediately below the source
  block, and deletion removes the complete intersected rows. Deletion is
  disabled whenever it would leave the table empty. Toolbar buttons use the
  same row span but keep static visible labels, with counts confined to
  tooltips: selection-dependent control widths can move the grid during an
  active drag and create a hit-testing/layout feedback loop. The vector grid
  also disables native text selection so header-initiated drags remain row or
  column selection gestures rather than browser text selection.
- The lower-right fill handle deliberately does not use the spreadsheet
  one-axis diagonal constraint. Vector fills only repeat discrete symbols —
  they never extrapolate numeric series or formulas — so the drag target is
  the rectangular bounding box formed by the source selection and pointer
  cell. The source rectangle supplies a two-dimensional periodic pattern and
  remains unchanged; every other cell in the bounding box is overwritten,
  including partial repetitions. Pure horizontal and vertical fills are the
  one-dimensional cases of the same rule. During the drag the normal solid
  selection perimeter is replaced by a dashed perimeter around the complete
  bounding rectangle; release commits one undo transaction and selects that
  rectangle. Filling is permissive across pin roles and relies on the normal
  invalid-cell rendering/validation rather than silently coercing symbols.
- User-level document mutations go through the transaction-aware helpers in
  `logicVectorEditing.ts`; do not assign replacement row/pin-type state
  directly in event handlers. One action is one undo transaction even when
  it touches many cells: cell entry/delete, paste expansion, fill-handle
  expansion, row operations, and column fills are batched. Pin-role edits are
  included in the same history because roles affect validation and subsequent
  keyboard entry.
  No-op mutations do not pollute the undo stack, a new mutation clears redo,
  and history is capped rather than growing without bound.
- Undo/redo restores rows plus editor-only pin roles, but pin-role-only
  transactions do not invalidate hardware results because roles never reach
  the tester. Vector-changing transactions do invalidate results. History
  is cleared when the parent reloads a donor/entry (`historyKey` includes a
  load epoch) or when pin-count normalization changes matrix dimensions;
  those external replacements are not themselves undoable.
- `testLogicVectors` invokes `test_logic_vectors`, not `do_logic_test` —
  the former builds an ephemeral in-memory device so users can test unsaved
  rows without selecting or saving a database entry.
- Hardware results are projected onto the editable vector table rather than
  embedding a duplicate `LogicTestGrid` in the modal. The compact result
  strip uses another neutral `Segment` control for Expected/Measured.
  Expected mode preserves editing and paints mismatched outputs red;
  Measured mode is read-only for vector mutations and displays measured
  output cells as `0`, `1`, `Z`, or `!` (contradictory pull-up/pull-down
  readings). Tooltips retain the exact expected state and raw pass readings.
  `Copy results` follows the active result view: expected symbols in Expected
  mode, measured `0`/`1`/`Z`/`!` output symbols in Measured mode, with `-`
  mismatch suffixes in either case. Vector/result copy successes use transient
  button-local `Copied` feedback, as in the terminal log; persistent editor
  messages are reserved for validation, read-only explanations, and errors.
  Keep result metadata and the view/copy controls in separate flex groups:
  the read-only indicator appears only in Measured
  mode, and flat flexible spacing would otherwise move the segmented control
  horizontally when it appears.
- A successful test records a fingerprint of voltage, pin count, and the
  wire-format rows. If any tested input changes, the result is discarded
  automatically; this prevents annotations from a previous table shape from
  surviving donor reloads, geometry edits, or externally refreshed rows.
- The detailed failure list is secondary diagnostics, not the primary diff.
  It is capped to twelve detailed lines, height-limited to roughly six
  visible lines, and scrolls internally so empty-socket or large-vector
  failures cannot consume the modal.
- Duplicating an existing custom logic entry keeps the loaded rows and
  switches to clone mode with no donor; save then uses scratch create. Do
  not silently convert that into a donor clone — the copy must preserve the
  exact loaded custom rows and must not inherit donor provenance.
- The DIP artwork geometry is coupled to the pin-row pitch: rows are 24 px
  high with a 2 px column gap, so `DIP_ROW_PITCH` is 26 and the SVG pin
  stubs are centered on those row centerlines. Change row height, column
  gap, pitch, and stub y positions together or pin alignment drifts. The
  package must scroll with the pin rows rather than stick in the viewport;
  decoupling those coordinates breaks alignment on large pin counts. The
  donor picker is shrink-to-fit; reserving its full multi-row height for a
  single donor pushed even simple 14-pin logic entries below the fold.

Custom provenance badges are zero-width in the results list: custom names
use a theme-aware emerald accent, deliberate overrides use amber, and the
tooltip explains which is which. Override detection is backend-computed
against `AppState.base_device_names` (the same model scope as the cached
visible list), not by string comparisons in Svelte.

## Hex Viewer Layout

Use `ch` (character-width) units for columns so spacing scales with font size:

```svelte
<!-- Offset column: 8 hex chars + 1ch padding -->
<span style="width: 9ch;">{formatOffset(offset)}</span>

<!-- Hex bytes: 32 chars + 15 spaces = 47ch, rounded up -->
<span style="width: 48ch;">{bytes.map(b => formatHex(b)).join(' ')}</span>

<!-- ASCII: natural width -->
<span>{bytes.map(b => toAscii(b)).join('')}</span>
```

## Hex Viewer Hotkeys

| Hotkey | Action |
|--------|--------|
| Ctrl+S | Save buffer to file (commits pending edits first) |
| Ctrl+C | Copy selected bytes as hex string (uses Tauri clipboard plugin) |
| Ctrl+V | Paste hex bytes from clipboard at cursor (parses hex, C-style, or continuous) |
| Ctrl+A | Select all bytes |
| Ctrl+Z | Undo last edit |
| Ctrl+Shift+Z / Ctrl+Y | Redo last undone edit |
| Ctrl+Home | Jump to first byte |
| Ctrl+End | Jump to last byte |
| Ctrl+G | Go to offset (opens goto dialog) |

**Numeric inputs are hexadecimal everywhere in the hex viewer** — the
go-to-offset dialog, Trim/Pad size, and all Insert-file fields parse bare
digits as hex (`2000` means 0x2000); a `0x` prefix is accepted but not
required, and there is no decimal mode. The one shared parser is
`parseOffsetInput` in `src/lib/hexSplice.ts` — import it rather than
re-rolling `parseInt` call sites. Rationale: the viewer's offsets, bytes,
and diff positions are all hex, so users copy hex into these fields;
decimal-default parsing turned the common paste into a silent wrong
address. Validating surfaces echo the canonical hex interpretation before
committing (the insert dialog's live summary, the pad action's log line),
so a rare decimal-thinker's mistake is visible pre-commit.
| Tab | Switch between hex and ASCII panes on the same byte |
| Ctrl+F | Open find dialog (hex or ASCII search) |
| Ctrl+Scroll | Increase/decrease font size (10-16px, 1px per notch) |
| F3 / Shift+F3 | Navigate find matches or diff results (whichever was last activated) |
| ? / F1 | Toggle help overlay |
| Escape | Close help overlay, find dialog, or goto dialog |

### Selection model

- **Click** a byte — selects it (amber) and opens the edit input (bright amber)
- **Drag** — selects a range of bytes
- **Arrow keys** — move edit cursor, clear selection
- Selection persists for copy/paste even while editing

### Find vs Diff F3 navigation

F3 navigates whichever mode was most recently activated (`lastNavMode` state).
Running a Find sets `lastNavMode = "find"`. Running a Compare sets
`lastNavMode = "diff"`. Clearing one mode falls back to the other if it has
results. Both sets of highlights can coexist visually (blue for find, red for
diffs), but F3 only moves one cursor at a time.

### Interpretive diff diagnostics (hints)

`smart_diff` (in `crates/minipro-core/src/diff.rs`) does not stop at byte
positions: `analyze_diff` runs over every completed comparison and attaches
`hints: Vec<DiffHint>` to the `DiffResult` — structured `kind` + preformatted
one-line `message`, so the CLI `--diff` report and the GUI banners share
wording. Three detectors, deliberately conservative (fail-silent over
cry-wolf, because a hint that false-positives trains users to ignore the
honest ones):

- **Shift** — reference content found in the buffer at a constant
  displacement. Voting scheme: up to 12 eight-byte needles sampled evenly
  from the reference's compared region; uniform/all-erase needles skipped
  (no positional information); a needle votes only when it occurs *exactly
  once* in the buffer (absent = corruption abstains, repetitive =
  self-disqualified). Verdict needs ≥ 3 votes at one nonzero displacement,
  a strict majority of voting needles, and strictly more votes than
  displacement zero — so sparse corruption of a correctly-placed image,
  whose needles vote zero, can never produce a verdict. Relevance-gated on
  ≥ 16 diffs, which also keeps the common small-diff compare cheap.
- **Lane** — ≥ 8 diffs with ≥ 95% confinement to one address parity.
  Random corruption lands ~50/50 and stays silent.
- **Blank** — the whole buffer is uniform erase-value while the reference
  carries non-erase content in the compared region. A fact, not a
  heuristic; gated off when the comparison is equal (two blank images are
  not a puzzle).

Analysis lives in core rather than the frontend because both full buffers
exist together only inside `do_smart_diff` — the reference file never
crosses to TypeScript. GUI rendering: one amber banner per hint below the
compare status (same styling as the anomalous-tail warning; info icon for
Shift/Lane, warning triangle for Blank), plus a `Compare hint:` line in the
terminal log (warn-level for Blank). Negative controls are unit-tested in
`diff.rs` — random corruption, in-place sparse corruption, repetitive
data, mixed lanes, and sub-threshold counts must all stay silent; do not
loosen the thresholds without extending those tests.

### Pending edits and dirty flag

- **`hexEdits`** — sparse map of pending byte edits (not yet applied to buffer)
- **`bufferDirty`** — true when the buffer has been modified by Apply, Trim, or
  Pad but not yet saved to disk
- Read and Open operations call `confirmOverwriteEdits()` before replacing the
  buffer. If pending edits or an unsaved buffer exist, a Svelte-based confirm
  modal appears (not a native dialog — avoids WebView2 JS event loop freeze).
- `setHexData()` clears `bufferDirty`. `applyHexEdits()`, `trimTrailing()`, and
  `padToSize()` set it. `saveBufferToFile()` clears it.
- Undo/redo history is cleared by `clearHexEdits()` (called by Apply, Reset, and
  `loadFile`).
- **Undo is transactioned** — the undo/redo stacks hold `EditEntry[][]`, one
  array per user action. A single-byte edit is a one-element transaction;
  `setHexEditsBatch()` (the insert-file splice) records its whole byte set as
  one transaction, so Ctrl+Z reverts the entire splice atomically rather than
  corrupting it byte-by-byte. Batch entries capture each byte's prior edit
  state, so undo restores collided pre-existing edits faithfully.

### Insert file at offset

The "Insert file…" toolbar button opens `InsertFileDialog.svelte`, which
splices a binary file (or a range of one) into the buffer **as pending
edits** — no new write-path logic anywhere: the splice inherits the
pending-edit highlight, transactioned undo, the pre-write apply step, and
diff visibility for free. Composition is the design; do not add a parallel
insert path that writes the buffer directly.

- **Range arithmetic is pure** — `src/lib/hexSplice.ts` (`planSplice`,
  `parseOffsetInput`, `isTextFirmwareFormat`) is store/Tauri-free and
  vitest-covered (`hexSplice.test.ts`); the store-level batch semantics are
  covered in `hexBatchEdits.test.ts`. Keep the math out of the component.
- **Validation posture:** refuse rather than guess. Placement past the
  buffer end is an error (the buffer is chip-shaped; oversized placement is
  an addressing mistake, and the error text suggests an explicit length if
  a partial tail is truly intended). A file range past the file end is an
  error. Text firmware formats (hex/srec/mot/jed) are refused at browse
  time — they carry their own addresses.
- **Collision semantics:** splice bytes overwrite existing pending edits in
  range (latest intent wins — same as re-editing a byte by hand), and the
  undo transaction restores them. Bytes whose effective value already
  matches are skipped to keep the edit map honest.
- **Dialog conventions:** validates live on every keystroke with either a
  concrete green summary (range, end address) or a red reason; Insert is
  disabled unless the plan is valid. Enter confirms only from text inputs
  (Enter on Browse must browse). The dialog resets fully on each open and
  closes when a different buffer loads (buffer-identity effect keyed on
  `path`, same as Trim/Pad).
- File bytes are read once at browse time through `read_file_bytes` (binary
  extensions pass through raw) and held in memory — sized for patch
  workflows; a multi-hundred-KB splice is possible but the per-byte edit
  map makes it heavy, which is acceptable since real patches are small.

### Clipboard

Uses `tauri-plugin-clipboard-manager` (not `navigator.clipboard`) to avoid the
WebView2 clipboard permission prompt. The plugin is registered in `lib.rs` and
the permissions are in `capabilities/default.json`.

### Entropy indicator

Per-row Shannon entropy bar in the gutter between offset and hex columns.
Computed in TypeScript on rendered byte values (works in diff mode too).
Normalized to 0.0–1.0, mapped to four color tiers (green/yellow-green/amber/red).
Toggle via `showEntropyBar` setting in Settings panel (off by default).
Gutter column is always rendered (1ch wide) to avoid layout shift when toggled.

### Help overlays

The hex viewer, config/fuses panel, batch serial injection, and logic test
panel all have help overlays triggered by an "i" icon and/or keyboard
shortcut (?/F1 for hex viewer). Modal with grouped content, dismissed by
Escape, backdrop click, or ✕ button. Global keydown listener handles Escape
(modal doesn't receive focus on open).

The logic test help modal explains the single-character vector symbols
(0, 1, L, H, C, Z, X, G, V) used in the test result table, matching the
XGPro definitions.

**Modal convention:** every fullscreen overlay must cap its height and
scroll — `max-height: 80vh`/`max-h-[85vh]` + `overflow-y: auto` — because
an unbounded card overflows the window once content outgrows it (the
Settings modal shipped without a cap and clipped its own Close button;
fixed via a flex-column card, pinned header, scrollable body). Follow the
pinned-header + scrollable-body pattern whenever the content can grow.

## Pin-contact test (GUI)

The Diagnostics panel has a "Pin Contact Test" button that runs the ZIF socket
contact test and highlights bad pins on the ZIF socket diagram. This
matches XGPro's "Pin Detect" feature.

**Pre-operation gate:** A "Pin Contact Check" checkbox in the operations
panel runs the pin test automatically before read, write, verify, erase,
blank check, chip ID, and config (fuse read/write) operations. When
checked (default, matching XGPro), the test runs after `begin_transaction`
and before the operation-specific command — the measurement itself must
happen on idle pin drivers, so the protocol implementations end the
transaction, measure, and re-begin internally (see the per-model notes
below and KNOWN-BUGS.md). The result is emitted to the
ZIF diagram on both pass and fail (`emit_pin_test_result` is
unconditional — a pass proves the check ran and shows which pins were
measured). If bad pins are found, the operation is aborted.
The checkbox is disabled on unsupported models, in ICSP mode, or when
the device has no pin-map data. SPI autodetect runs the pin check
automatically on supported models (no checkbox) — autodetect is aborted
if bad pins are found, since poor contact produces garbage JEDEC IDs.

**Abort reporting:** gate failures (pin check, chip-ID check) emit their
detail once at warn/error level, then return a terse
`"aborted (<gate>)"` marker string. `runOp` in `operations.ts` detects
the `aborted (` prefix and logs `<op> aborted (<gate>)` at warn level —
without it the frontend would re-log the whole gate reason as
`<op> failed: …`, double-reporting and mislabeling a never-ran op as a
failure. Keep new pre-op gates on the same marker convention.

The abort path also skips `refreshProgrammer()`. That call exists to
sync the badge when a programmer is yanked mid-op, but it unconditionally
writes the `programmer` store — which trips the App.svelte
device/programmer-change `$effect` that clears `pinTestResult`, wiping
the bad-pin highlighting the gate just emitted. A gate abort means the
session is provably alive (the gate command itself succeeded), so the
refresh is both harmful and pointless there.

**`runOp` contract:** returns the op's result (a truthy sentinel for
void invokes) or `null` on error — errors are logged inside `runOp`,
not rethrown. Any post-op log/UI that asserts success MUST gate on the
return value (`if (await doErase(...))`), never on the await resolving
— an aborted op resolves `null`, so unconditional post-await messages
lie. Do not log success lines the backend can't verify (the former
`logChipIdCheck` printed "Chip ID check passed" purely from the option
checkbox + `has_chip_id` flag — including after gate aborts; the backend
`emit_log` at the real gate is the only honest source). Also note the
ordering quirk: `runOp`'s own lines are `deferLog` (rAF-deferred) while
backend `app-log` events and direct `logs.*` calls write immediately —
an immediate line can land between an op's start and end bracket.

**Model support:** TL866II+ and T48. The backend returns
`UnsupportedOperation` on other models and the button is disabled with
a tooltip.

`PinTestResult.untestable_pins` carries the `<gnd>` table (device-pin
numbering): ground pins are held low by the die so contact can't be
distinguished — they're excluded by design, not "passed". The diagram
renders them neutral gray with a `GND — not testable` legend entry;
the same set drives the TUI's white cells. Note coverage is still implicit —
upstream's T48 pin-test MR (!315) makes the same point: a floating GND
fails every other pin anyway.

The TL866II+ path (`pin_test_tl866` in `tl866iiplus.rs`) ports upstream's
bit-bang sequence (commands `0x2D`–`0x36`: drive the chip's GND pins
HIGH, then per half of the socket pull the opposite half against the
measured one and read per-pin levels — a connected pin overrides its
pull through the unpowered chip's substrate diode network). Like the
T48, the measurement is only valid with pin drivers idle: inside a
transaction the chip is powered and its GND pins are hard-routed through
the power mux, so every pin reads open — this produced mass false
bad-pin reports on real hardware until the path was fixed to end the
transaction, settle 20 ms, measure, and re-begin (see KNOWN-BUGS.md —
the fix mirrors the T48 dance below, including the error-captured
measurement so the caller's transaction is always restored).

The T48 path (`pin_test_t48` in `tl866iiplus.rs`) uses XGPro's own
single-command protocol — `0x3E` carrying the device `variant` as chip
ID (u16 LE — the field is ignored by firmware; the response carries
constant fields, not an echo), returning a contact bitmap (ZIF1-40 in
`resp[8..13]` LSB-first + ISP1-16 in `resp[13..15]`), documented with
USB captures at https://proghq.org/wiki/XGecu_Protocol. Upstream never
implemented it; this is a reverse-engineered port — bit set = contact,
compared against the device's `pin_map` mask. Hardware-validated on a
fully seated DIP-8: bitmap `0F 00 00 00 F0` = ZIF 1-4 + 37-40.

**The bitmap is only valid with the pin drivers idle** — inside a
transaction, configured/driven pins read as open (the same seated DIP-8
read `01 00 00 00 C0` in-transaction, reporting half its pins bad).
XGPro runs pin detect before beginning the transaction, so
`pin_test_t48` ends the transaction, measures, then re-begins — callers
stay inside a transaction transparently. See KNOWN-BUGS.md.

The T76 path (`pin_test_t76` in `t76.rs`) uses `0x3E` too but with a
different protocol: 16-byte bare request → 32-byte reply with the
contact bitmap at `resp[16..21]` (LE, bit n = ZIF pin n+1 — the T76 ZIF
has **48** positions, not 40). A DIP pin d of an N-pin part is ZIF pin
`d + 24 − N/2` (bottom-seated). Format from XGPro_T76 V13.21 USB
captures documented in upstream MR !304 (unmerged as of writing —
implemented from its capture tables; reply verified on firmware
00.1.18, other firmware prints a note). DIP-only: `@DIPn`/`@PDIPn`,
n even ≤ 40, non-ICSP — enforced by `t76_pin_test_supported` in
`protocol/mod.rs` (mirrored frontend-side in DiagnosticsPanel) and
inside `pin_test_t76` itself. "Non-ICSP" tests
`flags.prog_support != MP_ICSP_ONLY` — NOT `package_details.icsp`,
which is a wiring-class index (e.g. ATMEGA328P@DIP28 carries class 7
yet is fully ZIF-programmable); the DTO exposes it as `icsp_only`.

History: we previously believed T76 `0x3E` was adapter-init only —
Matt Brown's t76-improvements branch found it configures socket pin
drivers (true — our own `t76_adapter_init`/`t76_emmc_adapter_init` use
it that way), upstream's stub never parsed the reply so every pin
reported bad, and xgecu-pro saw it "corrupt every read". The MR's
captures resolve the contradiction: the reply *does* carry measured
contact state, and the read corruption was the undrained 32-byte reply
desyncing the next response — `pin_test_t76` drains it.
The T56 also defines `0x3E`, labelled pin detect on proghq like the
T48's — but whether it is the pin-detect variant or an adapter-init is
still unverified on hardware.

**Result semantics:** the backend's `PinTestResult` carries both
`bad_pins` and `expected_pins` (every device pin the `pin_map` mask
actually tested — the GND pin on SPI flashes is excluded and never
measured). The ZIF diagram renders three states: tested-bad (red +
label), tested-good (green), and untested/unoccupied (neutral gray) —
so untested pins are never implied "good". When every expected pin is
open (`bad == expected`), the surfaces treat it as an empty socket:
the log/card say "is a chip seated?" instead of implying N bad
contacts. The CLI `-z` prints the same hint. A device with no contact
data yields an all-empty `PinTestResult` — `PinTestResult::ran()`
(`!expected_pins.is_empty()`) is the single predicate distinguishing
"tested and passed" from "nothing measured"; grading
`bad_pins.is_empty()` alone once reported "All pins OK" on an empty
socket for devices like generic `628512` (see KNOWN-BUGS).

**Button disabled when:** no programmer connected, no device selected,
device has `(pin_map & 0xFF) == 0` (no contact-test data in database —
mirrored by `hasPinMap()` in `lib/pinTest.ts`; the raw field can be
nonzero flag-only like `0x8800` while the low-byte index is 0), ICSP mode
active, unsupported programmer model, a non-DIP package on T76
(`t76PinTestOk` mirrors the core check), or a test is already running.

**Checkbox disabled when:** no programmer connected, no device selected,
ICSP mode active, unsupported programmer model, a non-DIP package on
T76, or device has `(pin_map & 0xFF) == 0`. Model/package eligibility for both
the standalone button and this checkbox comes from `lib/pinTest.ts`
(`PIN_TEST_SUPPORTED`, `t76PinTestOk`, `pinCheckModelOk`, `hasPinMap`) — a single
frontend mirror of the core checks, after the two sites drifted apart. The checkbox is located right of "Chip ID check" for
read/write/verify/erase, replaces "No options for this operation." for
blank check and chip ID, and appears in a thin options row above the
collapsible fuse editor for config. Logic test has no checkbox (uses
test vectors, not pin-contact mechanism).

**Backend:** `do_pin_test` Tauri command in `commands.rs` follows the
existing `try_acquire` / `spawn_blocking` / `take_handle` pattern with
a 10s timeout. Returns `PinTestResultDto { supported, pass, bad_pins,
message }`. Core `Protocol::pin_test()` returns `Result<PinTestResult>`
with `bad_pins: Vec<u16>` (device pin numbers, 1-based, empty = all
good). The CLI `-z` handler prints from the returned struct, preserving
the existing "Bad contact on pin: N" output format. The pre-operation
gate uses `run_pin_check_if_enabled` helper which silently skips on
unsupported models/ICSP/no-pin-map, and emits bad-pin data via
`pin-test-result` event for diagram highlighting on failure.

**`OperationOptions.pin_check`:** Added `pin_check: bool` field (serde
default `true`) to `OperationOptions` in `commands.rs`. Operations that
take `OperationOptions` (`do_read`, `read_chip_to_bytes`, `do_write`,
`do_write_bytes`, `do_batch_write_chip`, `do_verify`) pass it to the
helper. Operations that take `icspMode` directly (`do_erase`,
`do_blank_check`, `do_chip_id`, `read_fuses`, `write_fuses`) now also
take `pinCheck: bool` and `window: Window` parameters.

**`do_spi_autodetect`:** Now takes `window: Window`. On TL866II+/T48 in
ZIF mode, constructs a temporary `Device` with `pin_map` based on
`idType` (8-pin=0x01, 16-pin=0x03), sets `handle.device`, runs
`pin_contact_check`, then clears `handle.device` before proceeding with
autodetect. Matches upstream minipro's `auto_detect` function.

**Frontend stores:** `pinTestResult` and `pinTestRunning` in
`operations.ts`. `doPinTest()` invokes the Tauri command and logs
results. `clearPinTestResult()` is called in an `$effect` in App.svelte
when `$programmer` or `$selectedDevice` changes, preventing stale
bad-pin highlights from a previous device. `initPinTestListener()`
listens for `pin-test-result` events emitted by the backend during
pre-operation pin checks, updating the store for diagram highlighting.

**ZIF diagram highlighting:** `ZifSocketDiagram.svelte` accepts a
`badPins` prop (device pin numbers). Device pins are mapped to ZIF
socket positions using the same logic as `occupiedPins`. Bad ZIF slots
render red with "PIN N" labels. Good occupied slots keep their default
styling (no green). The "ZIF PIN 1" label is hidden when pin 1 is bad to
avoid overlap with the red "PIN 1" label. Chip pin stubs always use the
chip color (never change for bad/good — only the socket slots change).

**Per-model socket rules:** `minipro_core::zif` encodes three
model-specific facts observed from XGPro's own diagrams: socket size
(40-pin on TL866A/CS/II+/T48, 48-pin on T56/T76), lever position
(top-left on every model except T48, which is bottom-right), and
insertion rule (most models top-justify — chip pin 1 at ZIF pin 1;
T56/T76 bottom-justify — the chip's lower-left pin N/2 sits at ZIF pin
24, so a DIP-8 occupies ZIF 21–24 + 25–28). The GUI fetches the resolved
layout via `get_zif_layout(pinCount)` — a `zif_pins[]` map of device
pin → ZIF pin that `occupiedPins`, `badZifPins`, and the "PIN N" labels
all consume — so the drawing and highlighting can never diverge from
the CLI's placement hints (`-d` output, `-z` bad-pin annotation).

**Result panel:** Below the ZIF diagram, a compact panel shows
"✓ All pins OK" (green) or "✗ Bad contact on N pin(s)" (red) with the
pin list and a "Clear" button to dismiss results.

## Chip health check (GUI)

Diagnostics → "Chip Health Check" invokes `run_health_check` (enabled
whenever a device is selected — it needs `-p`-equivalent context for the
transaction). Params: `icspMode`, `pinCheck: true` (pre-op pin gate like
other operations), `passes: 5`, and optional `referencePath` — enabled via the "Compare
against file" checkbox under the button (opt-in modifier, matching the
app's checkbox convention; reveals the file picker only when checked and
disables the run button while a file is unchosen); the backend loads it through
`operations::read_file` (auto format, padded to device size) and compares
the effective image against it (`referenceMismatches` renders in the
card — amber when >0). The backend runs `operations::health_check`
(20 chip-ID reads + N full reads), emits progress on the standard
`"progress"` channel under the "Health check" operation name, and logs a
verdict line + notes via `app-log`.

The returned `HealthCheckResultDto` renders as a result card inside the
Diagnostics disclosure: colored verdict (`Stable` green, `Transport error`
red, others amber), pass/ID-run counts, unique chip IDs seen, unstable-byte
count with `0→1`/`1→0` flip split and dominant periodic spacing, top
instability regions (4 KiB buckets), analysis notes, and — when
`consensusB64` is present — a "Save consensus dump" button routing through
`pickSaveFile` + `save_bytes_to_file` (absent when passes all agree —
nothing to reconstruct). A "Clear" button in the card header dismisses
the result. Only the verdict header and pass-count line render by default —
everything below them sits in a collapsed `<details>` disclosure (see the
sidebar layout contract under "SRAM test" for why cards must stay short);
the full detail is always duplicated in the terminal log regardless.
Read-only: the command never writes
to the chip. See `docs/CLI-INTERNALS.md` "Health check" for the analysis
semantics and transport limitations.

**Read-panel "Stability check"** (`OperationOptions.stability_check`,
serde default `false`): a checkbox in the read operation's options row
applies the same analysis inline — `do_read` and `read_chip_to_bytes`
route through `read_chip_stable_logged` → `operations::read_chip_stable`
(5 passes, cumulative progress across all passes). Stable → the consistent
buffer is saved/loaded as usual; unstable → the majority-vote consensus
is used and a warn log reports unstable-byte count, pass errors, and
notes. Core op functions no longer take a `check_device_id` parameter
(the single top-level `check_chip_id` handles it); the GUI's
`check_device_id` *option* remains, gating the explicit pre-operation
ID check — `read_chip_to_bytes` previously relied on the parameter and
now runs the same explicit pre-check as `do_read`.

## SRAM test (GUI)

Diagnostics → "SRAM Test" invokes `run_sram_test` — enabled only for
volatile-SRAM ("(TEST)" protocol-class) devices because the test
overwrites the whole chip with fill patterns while keeping it powered
(the point: SRAM contents don't survive power-off, so the patterns must
be written and verified in a single powered session). Params:
`icspMode`, `pinCheck: true` (pre-op pin gate). The backend runs
`operations::sram_test` and emits progress on the standard `"progress"`
channel as bytes written+verified across all patterns
(`2 × size × pattern count` total), so the default "bytes" unit label in
ProgressPanel is correct as-is.

**Store wiring matters here:** the command holds the global backend op
lock, so `runSramTest` mirrors `runOp`'s store protocol — sets
`isRunning`/`currentOperation` (`"SRAM test"`)/`progress` at the start
and clears all three in `finally`. This is what renders ProgressPanel
(its events were always emitted; nothing watched them before) *and* what
disables the operations-panel controls honestly for the duration. Do not
revert to a bare local running-flag — that combination (lock held
backend-side, controls looking clickable frontend-side) produced raw
"Another operation is already running" errors. `sramTestEnabled` also
includes `!$isRunning` for the same reason in the other direction.

The result card renders a one-line color-coded verdict (`n/total patterns
passed` — green when all pass, amber otherwise) plus bytes-per-pattern,
with the per-pattern rows (name, first mismatch address/expected/actual)
in a collapsed `<details>` disclosure — every row is already in the
terminal log verbatim, so the card's job is a persistent glanceable
verdict, not detail. Keep it collapsed-by-default: it must survive the
retest-compare workflow (test → reseat/swap chip → retest → compare)
without monopolizing the sidebar.

**Sidebar layout contract (App.svelte):** the left sidebar is a flex
column in which DeviceSelector takes `flex-1 min-h-0` (absorbs all
compression) and the DiagnosticsPanel wrapper is `shrink-0` (demands its
natural height). Uncapped, any sufficiently tall diagnostics content
compresses the selector toward zero and its incompressible rows overlap
illegibly — this is a layout-constraint defect, not a content problem,
and it bites *any* tall card, not just these two. The wrapper therefore
carries `max-h-[50%] overflow-y-auto`: the panel can never take more
than half the sidebar, which incidentally guarantees the selector the
other half as its floor. The percentage resolves because the whole chain
(`h-screen` root → `main flex-1` → stretched `aside`) is definite-height.
Any future diagnostics card must respect the same discipline: short
always-visible summary, detail behind disclosure or in the log.

## ICSP wiring diagrams (IcspConnectorDiagram.svelte)

The `package_details` field in `infoic.xml` encodes a *wiring-class*
index in bits 8–15 (`PackageDetails.icsp` in `device.rs`). It is a
per-device/per-family diagram selector — upstream C minipro prints it
as `ICP%03d.JPG`, the filename of a canned Xgpro image. We instead map
each verified `(ProgrammerModel, class)` pair to an explicit connection
list in `crates/minipro-core/src/icsp.rs` and render our own SVG.

**Important:** the class byte is *family-relative* — the same value can
mean different chip pinouts in different `<database>` sections (e.g.
class 0x05 is AT45DB DataFlash in the legacy INFOIC section but SPI
NAND in INFOIC2PLUS/INFOICT76). The legacy INFOIC section (TL866A/CS)
also has no class 0x09 at all — SPI NOR ICSP was never offered on that
hardware, so `icsp == 0` on a TL866A is correct vendor behavior, not a
missing table.

**Architecture:**

- `icsp::icsp_wiring(model, class)` → `Option<&'static IcspWiring>`;
  `None` means unverified — callers must not guess.
- `IcspWiring` = `{ title, numbered, chip_labels, wires, notes }`.
  `chip_labels` is indexed by chip pin − 1 so unconnected pins still
  render (dimmed). When `numbered` is false the target is a generic MCU
  whose pin positions vary by package — labels are signal names and the
  row index is not a pin number (GUI hides it; CLI omits "chip pin N").
- `DeviceInfoDto.icsp` carries the raw class byte; the stateless
  `get_icsp_wiring(model, icspClass)` command resolves the table. The
  component fetches in an `$effect` keyed on `$programmer.model` +
  `$selectedDevice.icsp` — no AppState timing issues.
- CLI `minipro -d NAME` prints `ICSP: ICP%03d.JPG` (upstream parity)
  plus an ASCII wiring table when `--programmer MODEL` is given.

**Rendering:** header pin-number groups on the left (right-aligned at a
fixed x), chip pin rows on the right in pin order, horizontal wires —
no crossings. Unconnected chip pins render dimmed. `notes` render as
bullet warnings under the SVG.

**Panel behavior:** the header is a collapse toggle (state persisted in
`localStorage["minipro_icsp_collapsed"]`); expanded content is capped at
420 px and scrolls in both axes so tall tables (T76 eMMC) can't starve
the terminal log. SVGs render at natural pixel size (no `w-full`
scaling — that made labels unreadable) inside an `align-items:
safe center` flex container, so wide diagrams scroll from the left edge
instead of clipping both sides. Zigzag headers (T48/T76) use compact
geometry (18 px pads) to fit the default sidebar width. The pin-1 dot
sits above pin 1 on linear headers and below pin 1 on zigzag headers
(odd pins are the bottom row); it is suppressed on `numbered: false`
targets where it would imply a nonexistent physical pin 1. Pin numbers
render in the same indigo on both diagrams (`LABEL_FILL`); numbered chip
labels get a bold indigo pin number + `dx="7"` gap before the signal
name. Text opacity convention: notes and actionable fallbacks at 80%,
pure placeholders at 50–60%.

**Testing without hardware:** `MINIPRO_SIMULATE_PROGRAMMER=<MODEL>`
(deprecated alias `MINIPRO_FAKE_PROGRAMMER`; see "Development
workflows" above) makes
`get_programmer_info`/`force_reconnect` return a synthetic programmer —
device search, device info, and both diagram panels work with no USB
device attached. The same mode is exposed in-app via Settings →
Simulation (persists `simulatedModel`, calls
`set_simulated_programmer`, and marks the status badge "simulated";
`ProgrammerInfoDto.simulated` distinguishes it from a real connect).
Op paths that find no USB handle emit "simulated programmer — operations
need real hardware" (via `state::no_programmer_error`) instead of
"No programmer connected", and both the settings toggle and the
badge-reconnect path log the transition so the log can't end on a
simulated-model line while the badge shows real hardware.

**Adding a new class:** verify against official docs or hardware, then
add a `static` table in `icsp.rs` and a match arm. Never ship a
pinout from a class-number guess — a wrong VCC/VPP line can damage
hardware.

**Verified tables so far**, per programmer header:

- TL866A + TL866II+ (1×6, identical pinout): 0x01 Atmel SPI, 0x02 PIC
  (ICD2), 0x06/0x07/0x08 AVR variants, 0x09 SPI NOR; plus TL866A-only
  0x05 AT45DB, and II+-only 0x05 SPI NAND, 0x0a Microwire, 0x0b I²C,
  0x0c KB90xx.
- T48 (2×8 zigzag): 0x01/0x02/0x06–0x09, 0x0a, 0x0b, 0x0c (VCC = pin 13,
  GND = pin 16; 0x40 eMMC uses an external driver board — stays on
  fallback).
- T56 (1×8): all of the above plus 0x0e AT17LV and 0x40 eMMC (direct
  8-pin wiring).
- T76 (2×14 zigzag): all of the above plus 0x0e and full 8-bit 0x40
  eMMC (VCC = pins 20/22/24, GND = 11/21/26/28, SGND = 1/15/27).

Sources: legacy MiniPro `ICP001`–`ICP008` (TL866A) and the Xgpro V13.17
`img/` set (`ICPnnn` = TL866II+, `T48ICPnnn`/`T56ICPnnn`/`T76ICPnnn` per
model). The MCU classes are `numbered: false` generic-signal targets.
Still unverified (fallback): 0x03/0x04 SyncMos (no DB devices reference
them) and T48 0x0e/0x40 (adapter-board based, not a direct pinout).

### Logic IC tab gating (GUI)

When a logic IC is selected (`chip_type === "Logic"`), the Read, Write,
Verify, Erase, Blank Check, and Chip ID tabs are disabled and dimmed
with a "Not applicable for logic ICs" tooltip. Only Logic Test and
Config (self-gates via `!config`) remain enabled.

Conversely, when a non-Logic device is selected, the Logic Test tab is
disabled with a "Not applicable for this device type" tooltip. With no
device selected, Logic Test remains enabled (shows the identify panel).

A dedicated `$effect` auto-switches tabs when the device type changes
to an incompatible operation: switches to Logic Test when a logic IC is
selected with a non-applicable tab active, and switches to Read when a
non-Logic device is selected with Logic Test active. The effect is
separate from the results-clearing effect to avoid making
`$activeOperation` a dependency of it.

### Logic IC identify (GUI)

The Logic Test tab is always enabled. When no Logic device is selected,
a "Select a logic IC" panel shows pin count buttons (8/14/16/20/24/28/40),
a VCC selector, and an Identify button. Clicking Identify tests the
inserted chip against all `logicic.xml` entries with the matching pin
count via `logic_auto_find()` in `operations.rs`. The `do_logic_identify`
Tauri command emits `"progress"` events per candidate and returns sorted
`LogicIdentifyResultDto` entries (passing first, then by fewest errors,
then alphabetically).

**Results table** (`IdentifyResults.svelte`): shows only passing matches.
Each row has a favorite star (shared `favorites` store in `device.ts`),
device name, manufacturer, and a Select button. Selecting a result calls
`selectDevice(name)`, which syncs the DeviceSelector via an `$effect`
that searches for the device name and highlights it. The "✓ Selected"
indicator is clickable to deselect. A Clear button empties the results
contents (`clearIdentifyResultsContents()` sets `[]`) without hiding the
table. The full clear (`clearIdentifyResults()` sets `null`) is called
only on programmer disconnect.

**Identify results clearing**: Two separate functions —
`clearIdentifyResults()` (sets to `null`, used on programmer change) and
`clearIdentifyResultsContents()` (sets to `[]`, used by the Clear button).
The `$effect` that clears identify results fires on `$programmer` change
only, NOT on `$selectedDevice` change, so selecting a device from the
results list doesn't clear the results.

**With a Logic device selected**: The operations panel shows the normal
VCC selector, help button, and an "Identify unknown logic IC" link that
calls `deselectDevice()` to return to identify mode.

**DeviceSelector sync**: An `$effect` in `DeviceSelector.svelte` watches
`$selectedDevice`. A `lastSyncedDevice` guard distinguishes external
selections (e.g. IdentifyResults → `selectDevice()`): for those, the
effect syncs local state and sets `searchQuery` to the device name,
triggering the debounced search so the device appears in the list with
highlight and favorite controls. Selections made inside the component via
`onSelect` set `lastSyncedDevice` before publishing to the store, so the
effect skips the `searchQuery` rewrite — otherwise the full device name
would re-run the search and collapse the results list to just the
selection.

### Logic test grid (GUI)

`LogicTestGrid.svelte` renders the logic test result as a color-coded
grid instead of raw ANSI text. The backend returns a structured
`LogicTestResult` DTO (`pinCount`, `vectorCount`, `vectors`, `step1`,
`step2`, `errors`, `pass`). Cell classification in `cellInfo()` maps
each cell to input (blue), output-pass (green), output-fail (red with
`-` suffix), or ignore (gray). Two-pass test data (pull-up/pull-down)
is checked for output validation.

**Zoom**: Ctrl+Scroll adjusts cell size (20–44px), persisted via
`settings.logicTestZoom`. Non-passive wheel listener with
`preventDefault`.

**Copy**: A Copy button exports the full grid as TSV (tab-separated
values) using `plugin:clipboard-manager|write_text`. Header row has
`Vec` + `Pin1..PinN`, one row per vector with symbols and `-` suffix
for mismatches. Pastes directly into spreadsheet cells.

**Layout**: Header is outside the scroll container in a `shrink-0` div
to prevent sticky-header overlap. Both header and body tables use
matching `<colgroup>` with `table-fixed` for column alignment.

### Shared favorites store

Device favorites were extracted from `DeviceSelector.svelte` to a shared
`favorites` writable store in `device.ts`. Both `DeviceSelector` and
`IdentifyResults` import `favorites`, `isFavorite`, and `toggleFavorite`.
The store auto-persists to `localStorage` via a `subscribe()` call.
Templates use a reactive `$derived` Set (`favNames`) for O(1) lookups
instead of calling `isFavorite()` directly (which uses `get()` and isn't
reactive). The TUI keeps a separate `favorites.txt` file store —
unifying the two is deferred pending demand; see ROADMAP ("Unify
GUI/TUI favorites") for the shared-file cost analysis and the
import/export interim candidate.

### Favorites vs. programmer-model device lists

Favorite names are not portable across `infoic.xml` database sections: the
TL866A section has bare names (`PIC16F628A`) while the T76 section only has
package-qualified names (`PIC16F628A@DIP18`). A favorite saved under one
model can therefore fail `select_device` under another.

`DeviceSelector` calls `check_favorite_devices` whenever `$favorites` or
`$programmer` changes. The command does a single-pass
`list_devices_by_model()` scan of the database and reports whether each
favorite's exact name resolves for the connected model (or any model when
none is connected). `favoriteItems` then filters out unavailable names —
hidden favorites still exist in the store and reappear when a compatible
programmer is connected. While the check is in flight, unknown entries are
shown (`available !== false`).

### Config panel provenance state machine (Phase 1a)

The config panel is built on two orthogonal layers whose logic lives in
`gui/src/lib/configState.ts` as pure, vitest-covered functions — the design
source is ROADMAP.md "Config panel provenance rework", and the reasoning
there is load-bearing for any change here:

- **Baseline** (`configBaseline`, type `BaselineState`) — the app's last
  verified knowledge of chip truth: `none` (never read), `chip` (a
  successful read established these bytes), or `invalidated` (a failed or
  interrupted write destroyed confidence — data discarded, since distrusted
  bytes must never influence anything, but distinct from never-read because
  the user's situation differs).
- **Working image** (`configData`, `ConfigData | null`) — user intent,
  editable. `null` in reference mode: no provenance-backed values exist, so
  the panel renders schema-only and Write does not exist.

Baseline provenance and working seed are independent dimensions — the
factory-reset flow (load defaults, then read, keep the draft) leaves
baseline=chip while the working image stays defaults-seeded, so neither can
represent the other. Never represent them as a linear state list; "modified"
is not a state, it is chip-baseline plus divergence.

**Reference vs edit mode.** Device selection resets both layers via
`$effect.pre` (before DOM re-render, so no stale-device flash) — the effect
must read `void $selectedDevice` to actually track the store; an effect that
only writes state has no reactive dependencies and runs once at mount. In
reference mode the schema (bit names, positions, grouping, dangerous-bit
documentation) renders at full contrast with the `--`/dash vocabulary in
value positions and no input elements anywhere — muting was the old,
failed mitigation: it conflated defaults with chip data and trained users to
ignore the panel. Factory defaults are documentation and appear in tooltips
(the `defaultValue` prop on `FuseBitDecoder`), never in value positions.

**Initialization paths** are the only way into edit mode, both explicit:
Read Config from Chip (primary CTA, adopts the read as both working image
and chip baseline) and Load factory defaults (secondary; seeds the template
as working values with baseline still `none` — the factory-reset workflow).
Load-defaults confirms first when the working image diverges from the
template, because replacing it would silently destroy user edits — the
never-silently-destroy-work rule applies to every initialization path, not
just reads. Tab entry has no hardware side effects and does not
reinitialize the panel.

**Read-arrival resolution** (`resolveReadArrival`): a read completing while
a divergent working image exists prompts replace / keep / cancel instead of
silently clobbering user work. The rule is data-derived, not event-derived —
if the incoming read is identical to the working image it adopts without
prompting regardless of how the working image got there. "Keep" updates the
baseline to chip truth while the working image stays user intent, which is
the correct factory-reset verification: the (Phase 1b) diff then shows
chip-truth → user-intent.

**Write gating** (`writeGate`) is a friction gradient, not a block:
`absent` in reference mode (no working image — the Write button does not
exist, disabled by construction), `disabled-clean` when working equals the
chip baseline (nothing to write), `normal-confirm` for an edit against known
chip truth, and `strong-confirm` with no valid baseline — the unconditional
overwrite of unknown state, whose confirmation copy says exactly that,
offers the chip-erase escape hatch for locked chips (erase clears lock
bits), and labels the commit button "Overwrite Everything" because the label
is the last thing read. Locked chips prove the no-read write path must
exist; the gradient teaches the safe workflow instead of forbidding the
legitimate one.

**Baseline truth discipline:** the post-write baseline is built only from
verified read-back bytes (Phase 2 compound write below) — never intended
bytes, never optimistic mid-write updates.

**Operational lifecycle** (write-in-progress, write-failure) is not part of
this state machine — it belongs to the global operation stores. The panel
reacts to it: a failed config write invalidates the baseline (working image
survives — user intent must not vaporize when hardware hiccups), a
successful read re-establishes it.

**Layout: the config editor lives in the lower operation-scoped surface**,
not the operations strip — the same pattern as the logic-test grid. The
operations strip keeps only the tab row and the Pin Contact Check gate —
there is no strip Start button for config at all, because config is an
interactive surface rather than a one-shot operation (the one-shot Start
model could only misrepresent Read as THE operation with Write hidden
elsewhere, and every state already has its own fixed action: the reference
CTA read, the edit-mode footer pair, or the SPI-NOR panel buttons);
everything value-bearing renders below in a fixed/scroll/fixed
composition inside one card: the provenance banner or reference-mode CTA
card is pinned in a non-scrolling header (provenance state must never
scroll out of view), the collapsible editor — hex summary or decoder cards,
plus user-fuse and calibration readouts — scrolls in the middle region, and
in edit mode a non-scrolling footer carries Read Config from Chip beside
Write Config to Chip (the quiet truth-refresh next to the consequential
act — re-reading mid-edit is how the read-arrival resolution prompt is
reached, so it must be as reachable as Write).

The calibration readout is **not** chip memory content: for baseline
osccal_save PICs it is the backup copy of the factory oscillator
calibration recovered from configuration memory (the copy that survives
bulk erase), decoded by the pure helpers in `gui/src/lib/calibration.ts`
(MOVLW form / erased / unrecognized) with honest provenance labeling —
including the explicit note that writing the main calibration word back
is not currently possible. Devices without a recoverable backup
(non-osccal_save, or the midrange pic_11 family) render no card at all.
The full investigation behind this is in `docs/KNOWN-BUGS.md`. Action controls are chrome,
not content: they never scroll. Reference mode has no footer because Write
does not exist there and Read is already in the fixed CTA card. The lower
surface's decoder region has no `max-h` cap of its own — the scroll region
handles overflow, replacing the old `max-h-[50vh]` nested scrollbox. The
SPI-NOR status-register panel and the no-config empty state share the same
lower surface; the hex viewer only renders for buffer-oriented operations
(read/write/verify/erase/blank-check/chip-id).

### Phase 1b: dirty tracking, diff review, bit popover, reselection guard

**The dirty mask is data-derived, never event-derived** — `configDiff` in
`App.svelte` is `diffConfigImages(baseline, working)` recomputed
reactively, so reverting a bit (by hand or via Revert Changes) un-dirties
it with no history tracking anywhere. It exists only against a chip-read
baseline: with no baseline there is nothing to diverge from, and the write
gate's strong form already carries that meaning. The mask serves display
(decoder cell rings, amber bit-name labels, amber hex inputs — the hex
viewer's `#fef3c7`/`#92400e` pending-edit language, in the shared
`.cfg-dirty-hex` utility in `app.css`), the revert action (enabled exactly
when dirty), the diff review, and danger warnings — **never byte
composition**: fuse writes are byte-atomic, the complete working image is
always written wholesale regardless of how few bits are dirty, and any
bit-merging/RMW write path would silently break the defaults workflow.

**The diff-view write confirmation** (`buildWriteReview` in
`configState.ts`, pure and vitest-covered) replaces the legacy
presence-based dangerous-fuse warning — the cry-wolf regression test is
load-bearing: a dangerous bit may produce a warning only when its value
actually differs from baseline, never because a dangerous-capable field
exists in the device definition. Only changed bits render, as named
`field: old → new` lines (semantic Programmed/Unprogrammed labels for
inverted-bit families), dangerous changes grouped at the top with per-bit
recovery implications (`dangerRecoveryText`). Bit-field names and
descriptions join positionally with `fuseBitDefs` — the same positional
join the decoder cards use; bytes without bit definitions degrade to
`bit N` labeling rather than failing.

**The per-bit documentation popover** (`FuseBitPopover.svelte`) is the
interactive-datasheet surface: name/index, programmed meaning, factory
default, hardware effect, risk and recovery implications, and the
three-value on-chip/working/default display once those values exist —
each row renders only when the value actually exists (the
documentation-vs-value positional discipline applies inside the popover
too). Two entries open the same popover: clicking a reference-mode cell
(those cells are real buttons — focusable information triggers, never
edit controls, per the spec's keyboard rule) and the universal (?)
affordance on every bit-name label, subtle at rest so it is discoverable
without hover-hunting. In edit mode the cells keep their full hover
tooltips (identity documentation: name, description, factory default,
danger) — native tooltips are dwell-gated, so burst editing never
triggers them and a lingering hover is the uncertainty they serve; the
popover remains the canonical complete-documentation entry, the two
being complements because the three-value display and recovery prose
cannot fit in a tooltip at all. In reference mode the popover ends in the executable hint with
inline Read/Load-defaults buttons: initialization is always an explicit
act, never a side effect of seeking documentation. Positioning is fixed
at the trigger coordinates with viewport clamping and a transparent
full-viewport backdrop for outside-click dismissal — semi-modal by
design; it does not track panel scrolling.

**The device-reselection dirty-loss guard** intercepts every selection
path (DeviceSelector list/arrows/siblings/deselect, IdentifyResults
select/deselect, the panel's own identify-unknown-IC deselect) through a
`guardSelectionChange` prop chain into `requestDeviceChange` in
`App.svelte`. The prompt is warranted exactly when the working image is
non-re-derivable user work: divergent from the chip baseline
(`configDiff.count > 0`), or — with no chip baseline — divergent from
the factory template (edited draft; an unedited template is one-click
re-derivable and not user work). Clean images and unedited drafts pass
without prompting. Arrow-key list navigation routes through the same
gate, so browsing away while dirty prompts once — canceling vetoes the
selection change entirely. `reloadDatabase` deliberately bypasses the
guard: a database swap reinitializes everything regardless. The reset
itself still happens in the post-change `$effect.pre`; the guard works
by vetoing the change before it happens, not by intercepting the reset.

### Phase 2: pre-write verification — the compound write operation

**A config write is a compound hardware operation, not a write call.** The
backend `write_fuses_verified` (core `operations.rs`, Tauri command of the
same name) performs — inside ONE transaction, one programming-mode entry,
one pin-check gate: fresh pre-write read → drift comparison against the
panel baseline → write → post-write read → verification over implemented
bits. The plain unverified `write_fuses` Tauri command was deleted when
this landed: a verification bypass must not exist in the GUI binary (the
CLI keeps the core `write_fuses` — scripting is a different contract).

**Drift detection aborts before anything is written.** The pre-write read
is compared name-keyed and exactly against the baseline the frontend
passes (null baseline — the strong-form no-baseline write — skips the
check by construction; verification never skips). Drift means the chip
was swapped, erased, or written outside the panel: the write aborts, the
fresh read returns to the frontend, and the resolution modal offers
replace/keep/discard. Discard cannot resurrect the old baseline — drift
is *proof* those bytes are no longer chip truth — so it invalidates
instead (`resolveDriftChoice`, vitest-pinned). Escape and backdrop-click
map to discard: uncertain dismissal degrades to the strongest protection.
Keep is not a compromise but the correct workflow: baseline becomes
current chip truth, working stays user intent, and the write can be
retried with the diff showing exactly what it would change.

**Verification compares implemented bits only.** `fuse_verify_diff` masks
the written/readback XOR with the database element mask: out-of-mask bits
are not user intent and reserved bits legitimately don't round-trip — but
an implemented bit that doesn't read back as written is a true failure
(one-way lock bits, protected bits, worn cells) and must surface. Byte
mechanics are pure functions cargo-tested in `operations.rs`
(`merge_fuse_write_value`, `fuse_baseline_match`, `fuse_verify_diff`).

**Baseline transitions consume verified bytes only.** `written` → the
post-write readback becomes the baseline. `mismatch` — the write completed
mechanically but implemented bits didn't take — the readback STILL
becomes the baseline: it is exact verified chip truth, the failure being
unrealized intent rather than unknown state, and the surviving working
image's diff then shows precisely what didn't take (the modal lists the
bits as `byte · field: written X, reads Y` lines via
`buildMismatchReport`, with the chip-erase hint when lock bits are
involved — or when a PIC code-protection bit (CP/CPD/CPn, name-keyed)
refused the unprogramming direction: those bits share the lock-bit
one-way-until-erase semantics validated in the extended PIC pass, so
the same erase-then-rewrite advice applies. The keying is
direction-gated (written 1, reads 0) because only the unprogramming
failure is erase-recoverable — a protection bit that never programmed
is worn-cell/contact territory the generic copy covers. The AVR
lock-bit keying is deliberately not direction-gated: it is keyed on
lock-section membership exactly as hardware-validated, and programming
never fails on healthy silicon). Invalidation is reserved for mechanical failure where no
trustworthy bytes exist. Errors that provably predate the write — the
pin-contact gate's `aborted (` marker and the backend's `pre-write:`
message prefix — spare the baseline: the write never started, the chip
is whatever it was. This is a refinement of the spec's blanket
"failure invalidates": the principle (baseline = verified knowledge of
chip truth) is served better by classifying failures than by uniformly
destroying confidence.

**RMW sourcing is about out-of-mask bits, not user intent — a distinction
the spec's bit-merging ban requires.** Database masks are sometimes
narrower than hardware reality (avr_6's lock mask 0x0003 excludes the BLB
bits the silicon implements; fill-1s writes would clobber bootloader
protection the user never saw). `merge_fuse_write_value` therefore always
takes implemented-mask bits from the working image wholesale — the
spec's rejection of bit-merging writes stands untouched — and sources
OUT-OF-MASK bits from the fresh pre-write read when the family is
validated (`rmw_sourcing_enabled`), falling back to upstream fill-1s
otherwise.

**Enablement status: AVR and PIC enabled, other families gated.** The enablement
criterion is empirical read stability — out-of-mask bits must read
deterministically, or RMW would write noise into unknown territory.
Validated on real hardware (T48 + ATtiny85V, avr_6 config): repeated raw
section reads were bit-identical across independent transactions, the
same-transaction post-write readback reflected newly written fuse values
(answering the open design question affirmatively for the T48), reserved
extended-fuse bits read as 1, and lock-bit one-wayness behaved exactly as
documented — a programmed LB0 verified clean on the way in, refused the
unprogramming write (producing the write-incomplete report), and cleared
only via chip erase. The AVR fuse read/write protocol path is
byte-identical across all `avr_*` configs (element counts/sizes only
differ), so the validation covers the family; PIC and at89 remain on
fill-1s pending their own hardware passes. The validation was extended
(2026-12) to a second AVR config (ATMEGA328P / avr_11 — including an
organic two-bit one-way mismatch from the chip's pre-programmed BLB bits
and a correct 10-bit drift report after a behind-the-panel erase, which
also established that the T48 erase sequence rewrites AVR fuse bytes to
factory values) and to PIC (PIC12F508 / pic_6 — deterministic reads,
bidirectionally rewritable config bits with no reachable one-way
semantics, config writes proven surgical: program memory byte-identical
across config writes in either direction; CP activation does not disturb
config readback; drift detection correct through the hex-only fallback
panel), and `pic_*` enabled family-wide on the same shared-protocol
grounds.

**Extended PIC validation (2026-12)** covered three more families on
factory-fresh chips — pic_21 (PIC16F628A), pic_13 (PIC12F1822), pic_32
(PIC18F1220) — each through the full matrix: raw probe empirics plus
GUI write-verify both directions, the one-way-bit mismatch path, and
drift detection after a behind-the-back erase. Per-family empirics:

- **pic_21** (one config word, mask 0x21ff): out-of-mask bits 9–12 read
  fixed 1 and are not writable; regular bits are bidirectional and
  config writes are surgical (flash byte-identical across writes either
  direction); the protection bits CP (bit 13) and CPD (bit 8) are
  one-way without bulk erase — the mismatch modal reported
  `word1 · CPD: written 1, reads 0` exactly.
- **pic_13** (two config words): word1's out-of-mask bits 10–12 are
  **actually writable** — real flash cells the database mask does not
  cover. This is the concrete silicon proof of the RMW design premise:
  fill-1s writes would silently clobber out-of-band-programmed state in
  those bits, while RMW sourcing preserves it. word2's out-of-mask bits
  read fixed 1 and are not writable. word1 bits 7–8 (7 = CP) are
  one-way without erase; the mismatch modal reported
  `· CP: written 1, reads 0` exactly.
- **pic_32** (seven config words, PIC18 byte-oriented config):
  out-of-mask bits read fixed **0** — the opposite polarity from
  midrange PICs — and are not writable (wrote 0xff into byte 1, reads
  0xcf); deterministic either way, so RMW-safe. Regular bits are
  bidirectional and surgical. Protection bits (e.g. word5 bit0, CP0)
  are one-way without bulk erase — mismatch modal reported
  `· CP0: written 1, reads 0` exactly. Two cross-domain findings:
  erased config is **not** the factory config (byte 1 erases to 0xcf,
  the factory state was 0x04), and — because a flash write begins with
  a bulk erase — **writing program memory resets config to the erased
  state**, so config must be written after flash (or re-written) when
  the two are programmed separately. The erase-behind-the-back drift
  test reported the correct bit count on all three chips.

The validation tool is
`crates/minipro-core/examples/fuse_probe.rs` — raw section reads/writes
with no normalization — and the validation matrix lives in the ROADMAP
Phase 2 verification spec: write-then-verify, drift (erase behind the
baseline), mismatch + erase recovery.

**Erase is a config-affecting operation the panel does not track — by
design, with the drift check as the safety net.** Chip erase clears lock
bits (and wipes flash) but never touches fuses, so a panel baseline with
programmed lock bits goes silently stale across an erase. The pre-write
drift comparison catches this at the next write attempt (validated: the
write aborted with the correct one-bit count before anything was
written). Proactive invalidation on erase was considered and deferred —
the reactive net is exact, and erase is outside the config operation
lifecycle.

**Raw vs normalized bytes.** The display read path normalizes
(`value | !mask` — out-of-mask bits forced to 1), so baseline bytes carry
no out-of-mask information; RMW sourcing therefore uses raw section bytes
captured inside the transaction (`read_fuse_raw_sections`, shared by both
the plain read and the compound operation), never the normalized rows.
Verification-critical reads are length-checked — an empty cfg section is
an error, not a silent all-1s fiction — unlike the lenient display read.

### Fuse bit decoder

The config panel shows a bit-level fuse decoder (`FuseBitDecoder.svelte`) when
the `fuseBitDefs` store is non-null. The store is loaded via
`loadFuseBitDefs()` in the same `$effect` that loads voltage options, and
cleared on device deselect. The backend `get_fuse_bit_defs` command looks up
static bit definitions in `fuse_defs.rs` by config name + chip name prefix.
When no definitions exist (e.g., PIC devices, unknown configs), the config
panel falls back to hex-only input. The `DeviceInfoDto` includes a
`config_name` field (the XML `<config name="...">` attribute) that the
frontend uses for the lookup. Bit definitions are sourced from avr-libc
device headers and Microchip datasheets — see `fuse_defs.rs` for the
config-name keying analysis and chip-prefix override logic.

### User-id bytes in the config DTO

`read_fuses` (the core op) returns fuses, then `user_idN` entries, then
locks — upstream's fuses-file order. The `read_fuses` command splits the
flat list by `fuse_len` plus a `user_id`-name count: `cfg_fuses` /
`lock_bits` keep their `FuseValueDto` shape while `user_fuses` carries
the raw user-id bytes (LE at the `data_org` element width) that the
frontend shows as a hex list. The GUI's `write_fuses` sends only
cfg+lock values — the core write keeps the whole user-id section
optional for exactly this reason. TL866A/CS carry no user-id rows at
all (their firmware hangs on `MP_FUSE_USER` — see KNOWN-BUGS).

### SPI status register panel (25-series NOR)

For devices with `protocol_id === 0x03` (exposed as `protocol_id` on
`DeviceInfoDto`) and no MCU config, the Config operation shows a status
register panel instead of the fuse editor — the Config button stays
enabled via the `isSpiNor` derived flag, and the "Read Config from Chip"
Start button routes to `readSpiStatus()` rather than `readFuses()`.

- Backend: `spi_status_read`/`spi_status_write` commands
  (`commands.rs`), thin wrappers over `minipro_core::spi_status_*`
  inside the usual take_handle → begin_transaction → end_transaction →
  store_handle flow via the shared `spi_status_op` helper.
  `UnsupportedOperation` maps to `{ supported: false }` so the frontend
  can warn instead of failing — the ops layer itself gates on
  `protocol_id`.
- Frontend: `spiStatus` state (`number | null`, reset on device change),
  a hex input synced with eight bit-toggle checkboxes in MSB-first order
  (`SR_BITS` in `App.svelte` — the common SR1 layout; WEL/WIP are
  disabled read-only), and Read/Write buttons. `writeSpiStatus` logs a
  non-volatile warning when BP bits are being set. The `showSpiSrHelp`
  modal documents bit semantics, layout variance (MX25L8006E BP0–BP3),
  and the protect-off recovery path.
- The SR byte read/written here is the real on-chip status register —
  verified T76/TL866A/T48, see `docs/T76-SUPPORT-STATUS.md`. BP/SRP
  bits are non-volatile; a `0x00` write or protect-off recovers
  (protect-off verified T76/TL866A/T48).

## Terminal Rendering (TerminalLog.svelte)

The GUI terminal simulates a real terminal using HTML. Column alignment
depends on monospace fonts and preserved whitespace.

### Rules

1. **Use `white-space: pre` on per-entry elements** — HTML collapses
   whitespace by default. Without `pre`, leading spaces and column alignment
   are destroyed.

2. **Render each log entry as its own DOM node via `{#each}`** — Use a
   regular `<div>` (no `white-space: pre`) as the scroll container, and
   render each entry as `<div style="white-space:pre;">{@html renderEntry(entry)}</div>`
   inside `{#each}`. This satisfies two constraints simultaneously:
   - **Whitespace safety**: The outer container has normal HTML whitespace
     collapsing, so newlines/indentation in Svelte template source between
     `{#each}` blocks are collapsed (not preserved). Each inner div has
     `white-space:pre` which only applies to the entry's content, preserving
     column alignment within the log text.
   - **WebKitGTK repaint**: Replacing the entire `innerHTML` of a scrolled
     container via a single `{@html}` string causes content to become
     invisible after horizontal scrolling on Linux (WebKitGTK doesn't
     repaint the scrolled region). Individual DOM nodes created by `{#each}`
     repaint correctly.

   **Do NOT** use `{@html}` to replace the entire log as a single string
   inside a `<pre>` — this causes the WebKitGTK repaint bug.

   **Do NOT** put `{#each}` inside a `<pre white-space:pre>` container —
   template whitespace between elements leaks into the output and breaks
   alignment.

3. **Flush `{@html}` against the entry div tag** — No newlines or comments
   between `>` and `{@html}`:
   ```svelte
   <!-- BAD — whitespace leaks into output -->
   <div style="white-space:pre;">
     {@html content}
   </div>

   <!-- GOOD — no whitespace -->
   <div style="white-space:pre;">{@html content}</div>
   ```

4. **Use inline styles for ANSI colors** — Convert `\x1b[0;91m` (red) to
   `<span style="color:#ef4444;">` and `\x1b[0m` to `</span>`. Tailwind
   classes may not apply inside `white-space:pre` elements due to CSS
   scoping.

5. **Don't use `.trim()` on multi-line strings** — `String.trim()` strips
   leading spaces from the first line, breaking alignment. Use
   `.split('\n').map(l => l.trimEnd()).filter(l => l.length > 0)` instead.

6. **Force repaint on WebKitGTK** — After log entries change, toggle
   `opacity` via `requestAnimationFrame` to force the compositor to redraw.
   WebKitGTK has a bug where content in scrolled containers doesn't repaint
   after DOM changes — the content is in the DOM but invisible until an
   unrelated event (hover, scroll, resize) triggers a repaint.

## Algorithm Downloader (Settings → Database)

The "Download algorithm.xml + firmware…" button in SettingsPanel invokes
`download_algorithms`, which wraps `minipro_core::xgpro_fetch::fetch` in
`spawn_blocking` behind the shared `try_acquire` gate — it cannot run
concurrently with chip operations.

- **Output dir:** the command takes an optional `outputDir`. The frontend
  passes `$settings.customDbDir` so generated files land next to a custom
  database when one is configured; `None` → the per-user data dir that
  `resolve_one()` already searches (see CLI-INTERNALS.md).
- **Progress:** core `Progress` events are mapped onto the standard
  `"progress"` channel (`{done, total, operation}` — `operation` is
  `"download"` or `"extract"`) and stage/file lines go through
  `emit_log` → `"app-log"`, so ProgressPanel and the terminal show them
  with no new plumbing.
- **Cancel:** `AppState.download_cancel` is an `AtomicBool` flipped by the
  `cancel_algo_download` command; the core progress callback returns
  `false` when set, and `fetch` aborts with `MiniproError::Cancelled`
  (displayed as `"Operation cancelled"` — the command matches on that
  string, so keep them in sync). The flag is reset at the start of each
  download; cancelling is fire-and-forget.
- **Post-download refresh:** the cached `DatabasePaths.algorithms` is
  re-resolved only when absent or stale — an existing still-present path
  wins, so an explicit/custom `algorithm.xml` is never shadowed by the
  downloaded one. `DatabasePaths::resolve` semantics mean this also picks
  up the per-user dir automatically.
- **Connected handle caveat:** an open `MiniproHandle` snapshots its db
  paths at connect time; the refresh only updates `state.db_paths`. The
  command logs "reconnect to use the new algorithm.xml" on success.
- **Open folder:** the adjacent "Open folder" button calls
  `open_download_dir(dir)` — resolves the same output dir (custom db dir
  or per-user data dir), `create_dir_all`s it so it works before any
  download, and opens it in the OS file manager. `open_folder` gained an
  `is_dir()` branch via the shared `open_dir_in_manager` helper, so it
  accepts directory paths too (previously it opened the *parent*).

## Firmware update — downloaded-image resolution

Diagnostics → Firmware Update first calls `find_downloaded_firmware`
(`commands.rs`), which scans `customDir` then `user_data_dir()` for
`firmware-<model>-*.dat`, parses `a.b.c` versions out of filenames,
sorts newest-first and dedups by version. Match by exact
`firmware-<model>-` prefix — model-safe by construction, which matters
because flashing a wrong-model image is the brick path. TL866CS maps
to the TL866A prefix: one `update.dat` covers both models and the
bundled file is named for the A (the flasher selects the CS image
internally).

Exactly one match is used directly. **Multiple matches open a chooser
modal** — never a silent newest-first pick, because for TL866A/CS the
newest downloaded image is the clone-bricking one (see below). Each
row shows version, filename, and a per-version safety label
(`FW_VERSION_LABELS`); clone-risk models preselect the *oldest* image
(the reported clone-tolerant one), other models preselect newest. The
modal also offers "Choose different file…" (the native picker) and
Cancel. Zero matches falls through to the same picker — the manual
path always remains reachable.

The confirm dialog appends a version note comparing installed vs
candidate. Comparison is on `{major}.{minor}` — the low u16 of the file
version, which is what the device actually reports. The
hardware-revision warning (first-component mismatch) only applies when
the installed side reports a real hw byte — `installed[0] !== 0`, i.e.
TL866A/II+; T48/T56/T76 hardcode hw to 0 so their `00` display prefix is
a constant and file prefixes like `01.1.35` are product-line labels, not
revisions (see `docs/FIRMWARE-FORMATS.md`). Warn only, never a hard
block — upstream posture; strictly-lower = explicit DOWNGRADE note;
equal = "reflash only to recover".

**TL866A/CS clone warning:** `CLONE_RISK_MODELS` in DiagnosticsPanel
adds a version-aware paragraph for those models on *every* path
(auto-found, chooser, or manual pick) via `cloneNoteFor(model,
fileVersion)`. The generic counterfeit-existence warning always shows;
the hard "reported brick vector" line keys on the *selected file's*
version — ≥03.2.86 (MiniPro 6.85) gets the brick warning, 03.2.85
(MiniPro 6.82) gets "widely reported clone-tolerant, but not
certified", and unknown/no-version files get a neutral caution. A
brick is recoverable only by forcing boot mode with a resistor on the
PCB test points.

Both images download via Settings → Download (vendored `rar4`
reads the MiniPro installers' RAR4 layers — see
`docs/CLI-INTERNALS.md` and `docs/RAR4-INTERNALS.md`), so the
chooser modal is the normal TL866A/CS path once a download has run.

`do_firmware_update` runs the synchronous `operations::firmware_update`
inside `tokio::task::spawn_blocking` — the update blocks for a minute
or more (erase + ~1900 block writes + two re-enumeration waits) and
would otherwise starve a tokio worker thread for its whole duration.
Progress still rides `window.emit("progress")` from inside the
callback; the captured `out` log is emitted only after the call
returns, so a stall shows as 0% progress until the (bounded) timeout
fires — a live-streaming log would need the op's output pumped through
a channel rather than captured.

**TL866A/CS ≥03.2.84 caveat:** the software-entered boot session is
unreliable (see CLI-INTERNALS "Firmware update" and KNOWN-BUGS); the
core now warns, probes the session before erase, bounds the erase
wait, and appends unplug/replug recovery instructions to failures —
all of which surface in the GUI's log panel and error dialog
verbatim. Because the core's warning text only reaches the log *after*
the op returns, the confirm dialog additionally shows
`unstableSessionNote` up front on TL866A/CS units running ≥03.2.84 —
the user needs the "replug and retry" instruction *before* clicking
yes, not post-mortem (all replug advisories carry a ~20 s wait — see
KNOWN-BUGS for why). A boot-mode unit still can't be *connected* in
the GUI (strict open), so the recovery path there is replug → CLI `-F`.

### Rust format specifiers

- `{:<3}` = left-align in 3-char field (`"1  "`)
- `{:-3}` = fill with `-`, right-aligned (NOT left-align!) (`"  1"`)
- Always use `<` for left-align, `>` for right-align in Rust format strings.
