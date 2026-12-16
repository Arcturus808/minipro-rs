# Custom Chip Overlay Internals

Implementation notes for user-defined chip entries (`custom-infoic.xml` /
`custom-logicic.xml`). The product/design rationale and UI rollout live in
`ROADMAP.md`; this file records the invariants the implementation depends on.

## Load-time model

- Both overlay files live in the per-user data dir (Windows:
  `%LOCALAPPDATA%\minipro-rs\`, Linux: XDG data dir `minipro-rs/`, macOS:
  `~/Library/Application Support/minipro-rs/`).
- `DatabasePaths::resolve` wraps every resolved `infoic`/`logicic` source in
  `DbSource::WithOverlay`, even when the overlay file does not exist yet. The
  overlay is re-read on every database load, so an editor write is visible to
  the next lookup without rebuilding `DatabasePaths`.
- The Settings custom-database directory still selects the **base** database.
  The per-user overlay is intentionally independent of that choice and merges
  over whichever base is active.
- `overlay::merge_overlay` inserts each overlay `<ic>` immediately after the
  matching base `<database type>` open tag, wrapped in `<custom name="...">`.
  First match wins in the existing scanners, so overlay entries shadow base
  entries with the same alias. Merged entries receive `x-user="1"`; parsers
  translate that into `Device.custom` / `DeviceListItem.custom` provenance.
- A missing/unreadable/empty overlay is just the base database. A malformed
  overlay contributes only what the tolerant extractor can parse before the
  corruption; never fail the whole database load because of a hand-edit.
- The overlay file itself remains schema-compatible XML and hand-editable.
  Unknown `<ic>` attributes and vector children must survive round trips.

## Write-plan layer (`minipro_core::overlay`)

The editor never performs string surgery itself. `prepare_clone`,
`prepare_update`, and `prepare_delete` produce an `OverlayWritePlan` entirely
in memory; the caller then writes `plan.text` with `write_overlay_atomic`.

- Clone copies the donor `<ic>` span verbatim for each requested memory
  section (`INFOIC`, `INFOIC2PLUS`, `INFOICT76`), then edits only identity and
  whitelisted numeric parameter/geometry attributes. Protocol, pin routing,
  package, flags, and unknown donor attributes are not editable.
- Clone chip IDs default to `0x00000000`. Inheriting the donor ID would let an
  unedited clone pass an ID check against the wrong silicon.
- `x-donor` records the donor alias. Donor validation compares the entry's
  `pin_map` numerically against the donor in the **same section**; formatting
  differences such as `0x09` vs `0x00000009` are not drift. Missing donors and
  real pin-map drift are warnings, not merge blockers.
- `name` may contain comma-separated aliases. Overlay-internal alias
  collisions are errors; base-name collisions are warnings because deliberate
  overrides are supported. Updates ignore the spans belonging to the logical
  entry being renamed.
- A logical multi-section entry is keyed by primary alias. Update removes and
  reinserts all section entries so group moves cannot strand XML in an old
  `<custom>` block. Unknown sections are an edit error rather than silently
  dropped. Adding a section requires consistent `x-donor` metadata across the
  existing sections — never guess electrical parameters.
- Write deletes/updates use exact captured spans. If a span cannot be found,
  the plan fails rather than partially applying.
- Overlay writes are tmp-file + rename in the target directory. Before writing
  to a malformed existing file, copy it aside as
  `custom-infoic.xml.malformed-<timestamp>-<pid>`.

## XML pitfalls already accounted for

- quick-xml's `Attribute::value` is the **raw encoded** representation. Any
  attribute decoded for rebuilding must go through XML attribute
  normalization/unescaping first, then be escaped exactly once on output;
  otherwise `&amp;` round-trips as `&amp;amp;` and escaped manufacturer group
  names stop matching.
- Do not inject a second `x-user` if a hand-authored/pasted overlay span
  already has one.
- Byte spans captured from quick-xml can include leading whitespace because
  whitespace-only text events are trimmed; trim only the leading whitespace,
  never the element body.
- Do not test insertion success by string replacement side effects alone —
  use the checked write-plan path so malformed XML cannot silently produce an
  unchanged file reported as success.
- Removal may swallow indentation/newline only when the victim element owns
  the whole line. Hand-authored XML can pack several entries or groups onto
  one line; deleting the whole line in that case silently destroys unrelated
  entries.
- Inserting into a hand-authored empty `<database .../>` or `<custom .../>`
  container must expand it into open/close form. Inserting after the
  self-closing tag leaves the entry outside the schema hierarchy.
- Never locate an opening tag's end with `str::find('>')`: `>` is legal
  inside a quoted attribute value. Use the parser-reported event position.

## Logic vector validation (M7)

`parse_vector_rows` + `validate_logic_vectors` in `overlay.rs` validate the
vector rows of a logic `<ic>` span against its `pins` attribute, and
`preview_import` runs them on every imported logic entry. The rules are
evidence-derived — each was checked against all 261 vendor `logicic.xml`
entries before adoption, and the unit suite includes a corpus regression
test (`vendor_logic_entries_pass_vector_validation`) that decompresses the
embedded vendor database and asserts every entry passes with zero errors.
If a proposed rule ever fails that test, the rule is wrong, not the corpus.

Error-level (zero vendor violations each):

- at least one vector row;
- every row exactly `pins` symbols wide;
- symbols drawn from `0 1 L H C X Z G V` only;
- power-pin column purity — a column carrying `G` or `V` never also carries
  signal symbols, and never mixes `G` with `V`.

Warning-level: no pure-`G` or pure-`V` column — correct only for unpowered
parts; the vendor corpus proves the case exists (the `PC827`/`LTV827`
optocoupler has neither).

Deliberately NOT a rule: input-class (`0`/`1`/`C`) and output-class
(`L`/`H`/`Z`) symbols mixing within one column. The vendor `4026`/`4034`
entries do this legitimately — pins driven as stimulus in some rows and
measured in others — because every vector row applies fresh pin directions;
there is no static per-pin input/output type to be consistent with.

## Logic write plans (M7)

`prepare_create_logic` / `prepare_clone_logic` / `prepare_update_logic` in
`overlay.rs` mirror the memory write-plan trio but are shaped by the field
evidence that scratch creation is the primary logic workflow:

- **Create** needs no donor at all — the span is built from scratch via
  `build_logic_span`, with `type="5"` hardcoded (uniform across all 261
  vendor entries), zero-padded vector ids matching vendor formatting, and
  lowercase symbols/voltages normalized (`5v` → `5V`). Pin count is
  sanity-bounded to 4–64 (vendor corpus spans 8–40). Voltage is also
  checked against the firmware logic-test table — only 1.8V, 2.5V, 3.3V,
  and 5V may be persisted; a syntactically valid but unsupported value
  such as 4V would otherwise write an entry the parser later rejects.
- **Clone** copies the donor span verbatim by default — vectors included —
  changing only identity attributes and adding `x-donor` provenance. M8's
  edit-in-place clone UI may additionally supply voltage, pin-count, and
  replacement vector rows; omitted fields still preserve the donor exactly,
  while supplied rows canonicalize vector id/formatting and are validated
  before writing. It exists for the variant-relaxation workflow (clone a
  strict test, mask implementation-specific outputs with `X` for
  second-source silicon).
- **Update** rebuilds the span wholesale — per-cell vector editing is
  purely a UI concern, the backend replaces vectors atomically — and
  carries `x-donor` forward automatically. Note semantics match memory
  updates: `None` untouched, `Some("")` clears (the empty string is
  exempt from text-field validation precisely because it is the clear
  signal).
- **Delete** needs nothing new: `prepare_delete` is already kind-agnostic
  span removal, and the command layer picks which overlay file it applies
  to.

Vendor corpus shape worth knowing: combinational tests are SHORT — the
`7400` test is 4 rows (one per input combination, all gates in parallel).
Only sequential clocked tests run long.

## Logic donor scoring (M7)

`logic_donor_score` / `rank_logic_donors` are deliberately SEPARATE from
the memory scorer — empirical evaluation showed the memory heuristics
misfire on logic names: `74HC00` could not find its correct donor `7400`
at all (score ~2, below the noise floor) while wrong-function parts like
`74LS54` scored 32. Logic naming structure differs fundamentally: the
function number is a SUFFIX after silicon-family letters (`74`+`LS`+`00`),
so digit-run containment never fires across family insertion.

The logic scorer parses names as series/family/function via
`split_logic_name` — series prefixes are two digits (`74`, `40`, `82`),
which familyless names require (`7400` must parse as 74//00). Scoring:
same series + same function = 55 regardless of family letters (pinout and
truth table are identical across silicon families — exactly what
clone-and-relax handles), +20 more when family letters also agree, exact
string match = 100, function-prefix relationships (`7416`/`74161`) = 22,
everything else capped near the noise floor. Unstructured names
(optocouplers, PLAs) cannot function-match — correct, since cross-family
donor matching is meaningless for them, and unknown parts like `82S100`
honestly return no donors rather than misleading junk.

Results self-tag: `RankedDonor.sections` carries `LOGIC` membership, so
the merged unified picker needs no schema change to discriminate memory
from logic donors.

Logic write plans reached the GUI command surface in M7:
`create_logic_chip_entry`, `clone_logic_chip_entry`,
`update_logic_chip_entry`, `rank_logic_chip_donors`, and
`rank_unified_donors` (merged memory+logic list, self-tagging through
section membership). Vectors cross IPC as rows of space-separated symbol
strings — the format the grid editor naturally produces.
`delete_custom_chip_entry` gained an optional `database` parameter
(`infoic`/`logicic`); omitted means `infoic`, so existing memory-only call
sites are unchanged. M8 added `get_logic_chip_donor_details` (read-only
metadata + decoded rows for clone editing) and corrected write-result DTOs
to report `logicic` for logic writes rather than hardcoding `infoic`.

## Unified editor and in-editor testing (M8)

`CustomChipEditor.svelte` is now the unified "Custom Device Entries" modal.
`entryKind` is purely client-side UI state (`memory`/`logic`); the overlay
schema and write plans remain kind-specific. The donor picker always calls
`rank_unified_donors`: picking a memory donor selects the memory form and
picking a logic donor fetches `get_logic_chip_donor_details`, then surfaces
`LogicVectorEditor.svelte`. A clone-mode memory/logic segment control also
supports scratch logic creation with no donor, the primary retro-repair
workflow. Existing custom logic entries are editable, deletable, and
duplicable. Duplication intentionally goes through scratch create with the
loaded rows rather than inventing provenance — an exact copy of a custom
entry is not a clone of its original donor.

Unsaved-change protection is snapshot-based rather than undo-depth-based.
The editor serializes the persistable memory or logic form state into a
canonical JSON snapshot (logic rows through the same spaced uppercase wire
shape used for saves), stores that snapshot when an entry/blank form is
loaded and after each successful save, and compares the current snapshot on
close. Exact manual reverts and undoing every vector edit therefore make the
form clean again, while view-only state — selection, zoom, measured results,
Expected/Measured mode, and editor-only pin roles — never contributes. All
modal close paths (backdrop, header close, footer Close, Escape) funnel
through the same confirmation path; switching sidebar entries and starting a
new entry use it too. Logic donor replacement has a separate voltage/pins/
vector-matrix baseline so donor-search typing itself does not trigger a
replacement warning, while genuine edits lost by loading donor vectors do.
Selecting a memory entry resets the hidden logic form; otherwise supposedly
discarded logic edits could survive invisibly and reappear later.

Guarded actions use the reusable `ConfirmDialog.svelte` rather than the native
Tauri Yes/No prompt. `CustomChipEditor.svelte` keeps at most one
promise-mediated confirmation request active; resolving the dialog resolves
the awaiting close/switch/new/donor/delete operation. The dialog is a
controlled Skeleton/Zag `alertdialog` with title/description ids, focus
trapping, focus restoration, initial focus on Cancel, explicit destructive
action labels, no backdrop dismissal, and Escape-as-cancel. Zag handles Escape
in the document capture phase and marks it prevented; the parent modal's
bubble-phase Escape handler must ignore already-prevented events so one keypress
cannot both cancel the confirmation and close the editor. Programmatic focus
does not reliably match WebView2's `:focus-visible` heuristics, so the dialog
uses an explicit `:focus` outline. The same in-app component also confirms
entry deletion. Save/Discard/Cancel remains deliberately unimplemented until
save-failure recovery is designed.

Vector-table focus mode is coordinated modal/editor layout state rather than
a separate nested editor. `CustomChipEditor.svelte` owns the boolean for the
current entry-editing context and binds it into `LogicVectorEditor.svelte`; the
vector toolbar toggle flips that binding. While active the parent hides the
entry sidebar plus donor/metadata controls, the vector editor hides its
pin-definition panel, `.editor-main` stops being an independent scroller,
and the vector panel/grid flex to the remaining modal height. The component
instance is intentionally preserved so rows, pin roles, undo history,
selection, zoom, hardware results, and Expected/Measured state survive
layout toggles. Focus state is ephemeral view state: it does not participate
in dirty snapshots, resets when the entry context/kind changes, and Escape
first leaves focus mode before the normal guarded-close path runs.

The modal shell is user-resizable independently of entry data. Dragging the
bottom-right grip persists width/height through the settings store (`null`
means the adaptive 1280×880-capped default); arrow keys provide keyboard
resizing and Enter/Space/double-click resets. Dimensions are clamped to the
current application window at render time rather than rewritten, so shrinking
the main window does not discard a larger stored preference. This sizing is
shared by memory, logic, import-preview, normal, and focus layouts and never
participates in dirty snapshots.

The fixed-width entry sidebar handles long primary names by wrapping them to
at most two lines and exposing the full name in the row tooltip; the tooltip
also carries the complete manufacturer/section metadata line, which the
sidebar width truncates. Arrow keys in the sidebar move DOM focus between
entry rows (Home/End jump to the ends, reusing the `deviceNav` movement
helpers) without activating anything — loading an entry passes through the
unsaved-changes guard, so activation stays a deliberate Enter/click rather
than following the cursor the way device-selector selection does. Horizontal
scrolling and a continuously draggable sidebar splitter are deliberate
non-goals for now: the former is poor navigation ergonomics, while focus mode
and whole-modal resizing already cover the workspace-pressure use cases.

Pin roles in the vector editor (input/output/clock/GND/VCC/mixed/ignore)
are editing affordances only and are deliberately NOT persisted in XML —
the vector symbols themselves carry directions row-by-row, and vendor data
legitimately mixes input/output classes in one column. Roles guide cell
validation and keyboard entry; `mixed` is the escape hatch for those
vendor-shaped columns. Power roles are stricter in the editor than the
backend corpus rule: once a pin is marked GND/VCC its cells must be G/V in
every row (the vendor corpus has zero power-column X cells, and power
cannot disappear mid-sequence without resetting state).

Bulk-entry behavior is part of the data model boundary, not incidental UI:
rows cross the frontend/backend boundary as one space-separated symbol
string per vector. The paste parser accepts TSV/CSV/whitespace data,
expands contiguous symbol runs, preserves empty delimited cells as `X`,
and strips the `Vec`/`PinN` header plus leading row-number column emitted
by the editor's own Copy table button. Row insert/duplicate/delete/reorder,
set-column operations, paste expansion, keyboard cell entry, and editor-only
pin-role changes mutate only the frontend document; backend write plans
still replace vector XML atomically. Rows created by add/insert or paste
expansion seed strict power-pin constants (`G`/`V`) instead of producing
spurious power-role conflicts. Those mutations are transactioned
through `logicVectorEditing.ts` so each user-level action undo/redoes as
one unit (Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z). History includes pin roles,
clears on donor/entry reloads and pin-count dimension changes, and does
not make external document loads themselves undoable.

Vector selection is a single contiguous rectangle rather than a multi-range
spreadsheet model. Row and column selections are represented as full-width or
full-height rectangles, keeping hit-testing and clipping uniform. Ctrl+C
copies only the selected rectangle as a bare symbol matrix, while Copy table
is the explicit whole-table export with headers/vector numbers. Multi-cell
selections constrain paste: one copied cell fills the selection, exact-size
multiples tile without partial repetition, and other sources paste once from
the top-left clipped to the selection. With only one active cell, the legacy
permissive anchor behavior remains: full-width rows align to pin 1 and pasted
matrices may append rows. Ragged paste rows leave holes unchanged rather than
inventing symbols. Delete/Backspace clears the selected rectangle, and Ctrl+X
copies before clearing; because strict power pins have no blank state, clearing
uses role-safe neutral symbols (`G`/`V` for power, `X` elsewhere). If the
clipboard write fails, cut must not clear anything.

The vector context menu provides the explicit structural clipboard actions.
It opens from data cells and row/column headers (or Shift+F10/the keyboard
Menu key at the active cell), preserving an existing rectangle when the click
is inside it and otherwise preselecting the clicked target. Paste overwrite
uses the normal range-aware paste path. Paste as new rows below inserts the
parsed matrix below the selected rectangle, aligned to pin 1; inserted rows
are complete neutral rows before matrix cells are written, so narrow data
leaves strict power pins at `G`/`V` and other trailing cells at `X`, while
excess columns clip with a warning. Row insert/duplicate/delete actions use
the rows geometrically intersected by the visible selection, independent of
how that selection was created; multi-row menu labels disclose the count,
duplicated blocks land immediately below the source rows, and deletion is
disabled when it would leave no vector rows. Fill selection with X is
literal rather than role-safe, so it can intentionally produce visibly
invalid strict-power cells. Keyboard menu navigation keeps focus inside the
menu, and Escape stops at the menu rather than closing the surrounding
custom-entry modal.

The lower-right fill handle expands the selected rectangle to the bounding
rectangle formed with the drag endpoint. Unlike spreadsheet autofill, diagonal
drags are not constrained to one axis: vector fill only repeats discrete
symbols, never extrapolates series, so the source pattern tiles periodically
in both dimensions across that bounding rectangle. Source cells remain
unchanged, partial repetitions are allowed, pure horizontal/vertical drags
are one-dimensional cases of the same operation, cross-role results rely on
normal validation marking rather than coercion, and each release commits one
undo transaction before selecting the complete bounding rectangle.

`test_logic_vectors` is the test-before-save command. It validates the
rows and voltage, builds a rootless in-memory LOGIC fragment named
`EditorVectors`, parses it through `parse_logic_device_xml` (the same
parser path as real database entries), begins a transaction with that
ephemeral device, and runs `logic_ic_test`. Nothing is written to either
overlay and no device selection is required. This is why the parser was
factored out of `search_file`: do not replace it with a hand-built partial
`Device` — vector decoding, voltage lookup, and package details must stay
identical to production entries. Failure reporting is projected directly
onto the editable vector matrix rather than a duplicate embedded grid:
Expected remains editable while Measured is read-only and displays measured
`0`/`1`/`Z`/`!` output states. Copied results follow the active view and
use a trailing `-` suffix to mark mismatched output cells.

## Tauri command surface (M2)

Registered commands in `gui/src-tauri/src/lib.rs`:

- `list_custom_chip_entries` — entries from both overlay files, overlay paths,
  malformed-file warnings, and donor/pin-map validation warnings for memory
  entries (logic-vector entries do not use the memory `pin_map` donor guard).
  The overlay paths are display-only: `abbreviate_home_path` substitutes the
  home prefix with `~` before they cross to the frontend, so editor captures
  don't leak the machine username. The folder button beside the path calls
  `open_custom_overlay_dir`, which resolves the directory in the backend —
  the raw path never enters the JS layer.
- `list_manufacturer_suggestions` — union of database `<manufacturer>` group
  names and overlay `<custom>` groups for the group field's `<datalist>`.
  Advisory only: the field stays free-text; suggestions exist so groups don't
  fragment across spelling variants in what is literally the XML grouping key.
- `rank_custom_chip_donors(query, limit)` — ranked base-database donors with
  per-section structural details. Donors are deliberately read through
  `DbSource::base_source()`, never the merged view, so custom entries cannot
  become their own donors. Scoring (`donor_score` in `overlay.rs`) combines
  memory-family tokens, capacity digit-runs, package suffixes, and a
  prefix bonus that scales with matched length — the scaling matters
  because letter-only MCU family names (ATTINY, ATMEGA) carry no digits
  and no family token, so a flat prefix bonus can never clear the 20-point
  noise threshold for family-level queries. A separate tiered bonus covers
  long shared leading prefixes (8+ chars) that diverge mid-string:
  capacity variants of long vendor part numbers (eMMC names like
  MTFC8GACAAAM-4M vs -1M) neither prefix-match nor carry 2+-digit capacity
  runs, so the 6-cap on the shared-prefix arm alone can never surface them.
- `validate_custom_chip_entry(input)` — dry-run clone/update validation for
  reactive form state. Ordinary form errors come back in
  `CustomChipValidationDto.errors` with `valid=false`; they are not IPC errors.
- `clone_custom_chip_entry`, `update_custom_chip_entry`,
  `delete_custom_chip_entry` — prepare + backup + atomic write under
  `AppState.custom_overlay_lock` (so concurrent edits cannot lose each
  other's entries), then reload the cached device list and clear the
  selected device (the write may shadow or remove it).

Command inputs use camelCase inside the nested input objects. `chip_id` and
`note` tri-state semantics are: omitted/null = preserve on update, empty
string = clear (zero ID / remove note). Clone defaults a missing ID to zero.
`chip_id` editor input parses as hex always, `0x` prefix optional — chip IDs
are an inherently hex semantic, and hex-always removes the silent trap of
bare digits like `2000` parsing as decimal. (Generic `attrs` numeric
overrides keep the decimal-or-0x XML convention instead.) `attrs` is a list
of `{key,value}` numeric overrides restricted by core.

`DeviceInfoDto`, `DeviceSearchResultDto`, and `SpiAutodetectMatchDto` carry
`custom` provenance. Search/autodetect DTOs also carry `custom_override`.
That flag is not stored in core: `AppState` maintains a lowercase alias set
for the unmerged base database in the same model scope as the cached device
list (`base_device_names`). A custom alias present in that set is an override
(amber GUI treatment); otherwise it is an addition (green/emerald treatment).
The base set is recomputed whenever the cached device list is loaded or
re-filtered by model, including after overlay writes.

## CLI/TUI verification surface

CLI and TUI need no overlay-specific branching: both already resolve databases
through `DatabasePaths` and scan `DbSource`. The regression test
`overlay_source_lists_and_resolves_custom_entry_end_to_end` mirrors the exact
public path — `list_devices_for_model` (the TUI/CLI list path) followed by
`find_device` (selection). Manual CLI verification can isolate the per-user
overlay by overriding the platform data-dir environment variable for the child
process; do not edit the developer's real overlay for testing.

## GUI editor and badge surface (M3/M4)

`gui/src/lib/components/CustomChipEditor.svelte` is the only frontend editor.
It deliberately performs no XML surgery; every mutation goes through the
Tauri commands above. `gui/src/lib/customChips.ts` is the typed invoke
boundary — keep nested input keys camelCase there (`donorName`, `chipId`,
`originalName`) because serde uses `rename_all = "camelCase"`.

Frontend behavior worth preserving:

- The editor opens as a modal from `DeviceSelector` (`+ Custom`, empty-search
  action, SPI-autodetect no-match action, selected custom entry Edit, and the
  chip-ID-mismatch prompt). It is not a permanent tab.
- Clone mode ranks donors reactively from the donor query; update mode keeps
  the donor fixed because electrical parameters must not be silently swapped.
- Update prepopulates numeric overrides by reading attributes out of the
  returned raw spans. Empty override fields preserve existing values in an
  update; the backend currently has no “reset this attribute to donor”
  operation.
- Update sends empty `chipId`/`note` strings when the fields are blank —
  null would mean preserve. Clone sends null and core then defaults the ID
  to zero.
- NAND-only geometry inputs are hidden unless the donor section chip type is
  NAND/eMMC or an existing hand-authored value is present.
- Voltage display is decoded for the donor summary, but the editor exposes
  packed `voltages` only as an expert raw override. Do not present that field
  as a normal user control without implementing per-section, model-correct
  voltage encoding.
- The chip-ID button first selects the donor (clone mode) or existing entry
  (update mode), then reuses the normal selected-device Chip ID operation.
  The selection change is intentional: chip-ID reads require a real
  transaction template, and there is no temporary unsaved-device transaction
  path.
- `customChipIdPrompt` in `stores/operations.ts` is the cross-component
  reactive entry point: App sets it when a hard chip-ID mismatch has no
  database match, and DeviceSelector renders the custom-entry action.

GUI search rows use color plus tooltip rather than width-consuming badges.
The TUI reserves one column for a single-width `*` suffix on custom entries
and repeats “user-defined entry” in the selected panel.

## Import/export sharing (M6)

Export and import are overlay-fragment operations — the wire format *is* the
overlay schema, so sharing, importing, and hand-editing round-trip through
one parser with no second format.

- `export_entries(overlay, names, is_logic)` rebuilds a standalone overlay
  document from scratch: it starts from `skeleton()` and re-inserts the
  selected entries through `insert_entry` rather than copying file text,
  so ordering and group placement are always canonical. Export never fails
  on overlay warnings — sharing a drifted entry is legitimate.
- A mixed memory+logic selection is split by the command layer into two
  sibling files (`name.xml` for infoic entries, `name-logicic.xml` for
  logicic entries) because every overlay document is single-root-kind; the
  GUI reports both paths in its status line.
- `import_root_kind` identifies the file before any validation — the command
  layer cannot pick which overlay/base to validate against until it knows
  the root element. File-level failures (malformed XML, wrong root, no `<ic>`
  elements) abort here with a single error; there is no partial preview.
- `preview_import(base, existing_overlay, import_text)` validates every
  entry against **both** databases. Hard errors (entry unimportable):
  missing/invalid device names, invalid manufacturer text, sections invalid
  for the root kind, duplicate aliases *within the import file itself*
  (exactly one of the duplicates carries the error), and alias collisions
  with existing custom entries — two custom entries with the same alias
  would be ambiguous. Warnings (importable, pre-ticked): aliases that would
  **override a built-in device** — intentional and legitimate — and missing
  `x-donor` sources. Collision detection compares every comma-separated
  alias case-insensitively, not just primary names — matching the
  merge-time first-match-wins semantics.
- `apply_import` re-runs the full preview validation at confirm time rather
  than trusting the earlier preview — the overlay may have changed while
  the confirm dialog sat open. It is all-or-nothing: any hard error on any
  selected entry aborts before the first insertion, and the merged result
  is well-formedness-checked before returning. The actual write goes through
  the same tmp+rename atomic path as all overlay writes.
- Imported spans are inserted verbatim (minus nothing, plus nothing) —
  `x-user="1"` provenance is injected at merge-load time, not stored in the
  file, so shared files stay byte-identical to hand-authored ones.
- In the GUI, picking a new import file clears the previous preview before
  the pick — file-level errors must never render under a stale preview.

## Deferred / out of scope here

- `.ULI`/`.lgc` format compatibility, ONFI identification, embedded pin maps
- friendly per-section VPP/VDD/VCC editing (requires model-correct encoding;
  raw packed voltage override is expert-only)
