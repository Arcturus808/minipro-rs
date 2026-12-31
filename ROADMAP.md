# Roadmap

This is a living list of features and improvements planned for minipro-rs.

## Completed

- [x] GUI front-end (Tauri + Svelte)
- [x] Dynamic window sizing based on monitor
- [x] Persistent window size and panel widths
- [x] Percentage-based draggable panel splitters
- [x] Force reconnect for stale USB handles
- [x] Improved programmer error diagnostics
- [x] Colorblind-friendly programmer status badge
- [x] Logic test for logic ICs
- [x] ICSP mode toggle (ZIF / ICSP / ICSP no VCC)
- [x] Operation duration in terminal output
- [x] CRC-32 display in hex viewer
- [x] Expanded device info panel (package, memory, flags)
- [x] Fuse/lock-bit editor for MCUs (read + write)
- [x] Dangerous fuse warnings (RSTDISBL, SPIEN, etc.)
- [x] Hex input fields for direct fuse/lock byte editing
- [x] Chip ID comparison with expected value from database
- [x] Package variant detection and chip ID mismatch handling
- [x] Warning when package variant selected for flash operations
- [x] Blank check result messages (blank vs not-blank with address)
- [x] Lock-bit protection safeguards (pre-read / pre-write warnings)
- [x] Auto-verify after write (with file-size padding support)
- [x] "Size diff" option for handling file/device size mismatches (Error / Warn / Ignore)
- [x] **Write chip directly from hex viewer buffer** — when hex viewer has data, Write operation shows "Write from Hex Buffer" + "Write from File" buttons
- [x] Hex viewer: keyboard arrow key navigation (Left/Right/Up/Down)
- [x] Hex viewer: auto-scroll to keep selected byte visible during navigation
- [x] Hex viewer: go-to-offset navigation (Ctrl+G)
- [x] File format support: Intel HEX, SREC, JEDEC — backend parsers, CLI, and GUI all supported. Hex viewer Save dialog with auto-detection from extension.
- [x] **Skip blank pages** — CLI `--skip-blank` / `-B` flag and GUI checkbox. Skips writing pages that are all blank (0xFF), reducing flash wear and write time.
- [x] **GUI voltage overrides** — collapsible Advanced section in Write panel with VPP, VCC, VDD dropdowns. Shows chip defaults from infoic.xml. Includes "Reset voltages" button.
- [x] **Version badge in app header** — shows `v{x.y.z}` next to MINIPRO-RS title, reading from package.json at build time.
- [x] **Chip ID verification before operations** — automatic chip ID read and comparison before read/write/erase/verify. Fails with clear mismatch message. `-x` / `--skip-id` CLI flag to skip in read mode (rejected for write/erase, matching upstream); `-y` / `--continue-id` to warn but continue on mismatch; GUI "Chip ID check" checkbox to bypass.
- [x] **No-chip-ID warning** — yellow banner in Read/Write/Verify panels when selected device lacks chip ID support, reminding user to verify correct chip insertion.
- [x] **OSCCAL calibration preservation** — ~~for PIC microcontrollers with `osccal_save=1` (e.g., PIC12F509, PIC12F683), the factory RC oscillator calibration word is automatically saved before erase and restored afterward.~~ **CORRECTION (2026-12): this never worked.** The implementation reads memory word 0, not the OSCCAL word — proven by controlled experiment on a factory PIC12F508 (see KNOWN-BUGS). Nothing real is preserved; the save/restore round-trip is a no-op at best. Resolution shipped 2026-12: machinery removed, honest backup-recovery implemented — see the completed Near-term item below.
- [x] **Calibration page read** — ~~CLI `-c calibration` now reads the chip's calibration bytes instead of erroring.~~ **CORRECTION (2026-12):** it reads memory word 0 and presents it as calibration data — same defect as the entry above (see KNOWN-BUGS).
- [x] **Persistent Config panel** — auto-populates fuse/lock fields from database defaults when a device is selected. Fields are editable immediately without requiring a chip read first. "Read Config from Chip" merges actual chip values into the panel.
- [x] **Side-by-side fuse/lock layout** — Fuses and Lock Bits cards displayed horizontally next to each other in the Config panel.
- [x] **Manufacturer column in search results** — each device search result shows the manufacturer name parsed from `infoic.xml`, making it easy to distinguish similar part numbers from different vendors.
- [x] **Chip ID byte-order normalization** — fixes false mismatch errors on devices (e.g., SPI flash like PM25LV010) where different programmer protocols pack JEDEC ID bytes at different positions in the response word.
- [x] **Smart firmware diff** — byte-aligned comparison with three-way tail classification (padding vs anomalous). CLI `--diff fileA fileB`, GUI "Compare" button with four-state cell highlighting, next/prev navigation (F3), and anomalous-tail warning banner. Configurable erase value. See detailed spec below in Backlog.
- [x] **Batch / queue operations** — CLI `--batch [N]` and GUI "Batch Mode" toggle for programming multiple identical chips. Same device, same file, repeated writes with verify. Architecture includes buffer patching hook for serial number injection. See detailed spec below in Backlog.
- [x] **Auto-incrementing serial number injection** — CLI `--serial-*` flags and GUI "Serial Number" section for patching unique serials during batch programming. Supports bin/ascii/bcd formats, little/big endian, optional XOR/CRC-8 checksum, configurable step. Verify checks against patched buffer. See detailed spec below in Backlog.
- [x] **Serial overflow detection** — `patch_serial()` checks if the value exceeds the width's max and returns an error instead of silently truncating. CLI checks before batch start. GUI shows live warning and blocks start.
- [x] **Manual trim/pad to size** — "Trim/Pad" button in hex viewer toolbar. Trim removes trailing fill bytes; Pad extends to a target size. Fill byte dropdown supports 0xFF (NOR flash) and 0x00 (EEPROM/NAND).
- [x] **USB transfer timeout** — 5-second timeout on USB transfers in `usb.rs` prevents indefinite hangs when the programmer is unresponsive. Applies to both CLI and GUI.
- [x] **Hex editor standard hotkeys** — Ctrl+S (save), Ctrl+C/V (copy/paste bytes), Ctrl+A (select all), Ctrl+Z/Shift+Z/Y (undo/redo), Ctrl+Home/End (jump to start/end), Tab (switch hex/ASCII panes). Copy uses Tauri clipboard plugin to avoid WebView2 permission prompts.
- [x] **Hex editor find/search** — Ctrl+F opens find dialog with hex and ASCII search modes. Match highlighting (light blue for all matches, dark blue for current). F3/Shift+F3 navigates matches. Context-sensitive F3: navigates whichever mode (find or diff) was most recently activated.
- [x] **Pending edits overwrite protection** — Read and Open operations prompt before replacing the hex buffer if pending edits or unsaved applied changes exist. Svelte-based confirm modal (not native dialog) to avoid WebView2 JS event loop freeze. `bufferDirty` flag tracks applied-but-unsaved changes (set by Apply/Trim/Pad, cleared by Save/load).
- [x] **Entropy indicator in hex viewer** — per-row Shannon entropy bar in the gutter between offset and hex columns. Green=uniform, red=high entropy. Toggle in Settings (off by default).
- [x] **Hex viewer help overlay** — ?/F1 key or "i" toolbar icon opens a modal with keyboard shortcuts and feature descriptions. Same pattern reusable for other panels.
- [x] **Config/fuses help overlay** — "i" icon in config panel opens a modal explaining fuse basics, dangerous fuses (RSTDISBL, SPIEN, JTAGEN, DWEN), and lock bits. Global Escape listener closes the modal.
- [x] **Config panel stale fuses fix** — switching devices no longer shows the previous device's fuse names. Changed `$effect` to `$effect.pre` so configData refreshes before DOM re-render.
- [x] **Favorites show manufacturer** — device favorites in the search panel now display the manufacturer alongside the device name. Old favorites auto-migrate to the new format.
- [x] **Hex edit blur fix** — clicking outside the hex viewer (e.g., the device search field) now properly commits the active edit and releases keyboard focus.
- [x] **ICSP wiring diagrams** — scratch-built SVG wiring diagrams: per-model connector layouts (TL866A/II+ 1×6, T56 1×8, T48 2×8, T76 2×14 zigzag) plus per-class signal-labeled tables for all verified ICSP classes; CLI `-d` prints an ASCII table with `-q <model>`. Collapsible scrollable GUI panel. Unverified classes show a safe fallback — see Phase 4 spec in Backlog.
- [x] **Model-filtered favorites** — favorites whose exact name doesn't exist in the connected programmer's database section are hidden (names differ per family, e.g. `PIC16F628A` vs `PIC16F628A@DIP18`). Stored favorites are untouched and reappear on a compatible model. Backend: `check_favorite_devices` → `list_devices_by_model()`.
- [x] **Hardware-free testing** — `MINIPRO_SIMULATE_PROGRAMMER=<MODEL>` env var, GUI Settings → Simulation dropdown, or `minipro-tui --simulate <MODEL>` fakes programmer presence so device search/selection and the ICSP/ZIF diagrams can be exercised with no USB attached. (`MINIPRO_FAKE_PROGRAMMER` still works, deprecated.)
- [x] **ZIF socket placement diagram** — per-model SVG placement panel driven by `minipro_core::zif` rules (socket size, lever position, top- vs bottom-justified insertion — T48 is 40-pin/bottom-lever; T56/T76 bottom-justify at ZIF 24). Pin-test bad pins highlight at mapped ZIF positions; CLI `-d` prints insertion hints and `-z` annotates bad pins with ZIF positions. Adapter-based packages pending (Phase 3).
- [x] **SPI status register access for 25-series NOR** — CLI `--spi-status` / `--spi-status-write <BYTE>` and a GUI Config-panel editor (hex field + 8 bit toggles, WEL/WIP read-only, help modal, non-volatile-BP warning). Uses the fuse `0x01` path (READ_CFG/WRITE_CFG), which is the physical on-chip SR — verified read/write/persist on T76, TL866A, T48; each model's `protect_off` clears BP bits (`0x18` T76/T48, `0x44` TL866A). Refused cleanly on non-SPI protocols. Upstream issue 389.
- [x] **Pin contact test** — verify chip seating before operations: CLI `-z`/`--pin-check` pre-operation gate and standalone check, GUI Diagnostics button highlighting bad pins on the ZIF diagram, TUI pin-test strip. Implemented per model — TL866II+/T48 via the `0x3E` contact query; T76 via its DIP-only bitmap format decoded from XGPro captures. Devices with no contact map report "not available" rather than a phantom pass. See detailed spec below in Backlog.
- [x] **SPI flash autodetect** — CLI `-a`/`--spi-autodetect` and GUI "Auto Detect" button read the JEDEC ID from an inserted 25-series flash and list matching database devices. See detailed spec below in Backlog.
- [x] **Logic IC identify** — identifies an unknown logic IC by running candidate test vectors and ranking matches; CLI `--logic-identify`, GUI Identify tab with Select/favorite/deselect. See detailed spec below in Backlog.
- [x] **GUI custom database directory** — Settings → Database directory picker lets users point at their own `infoic.xml`/`logicic.xml` (e.g. newer XGPro exports); invalid dirs warn without breaking the bundled database. See detailed spec below in Backlog.
- [x] **Chip health check** — repeated reads detect marginal/degrading chips: CLI `--health-check [N]` + `--consensus-out FILE` with verdict exit codes, GUI Diagnostics card (verdict, unstable-byte count, worst regions, save-consensus-dump button). Phase 1 (read-only) shipped. See detailed spec below in Backlog.
- [x] **Ratatui TUI frontend** — `minipro-tui`: three-pane device browser + operation dashboard, config/fuse + SPI-SR editor, pin-test and logic views, favorites — shares `minipro-core` ops with the CLI and GUI. Design: `docs/TUI-PLAN.md`; internals: `docs/TUI-INTERNALS.md`.
- [x] **Self-contained CLI/TUI downloads** — release archives bundle `infoic.xml`/`logicic.xml` beside the binaries (new Windows CLI+TUI zip; XMLs added to Unix tarballs), and the missing-database error lists searched paths + remediation. Windows GUI installers also stage `minipro`/`minipro-tui` exes. See detailed spec below in Backlog.
- [x] **Native XGPro downloader** — `--download-algorithms`/`--download-resources` (`--from-file`/`--output`) and Settings → Database button generate `algorithm.xml` + `firmware-<model>-*.dat` locally: pure-Rust two-layer RAR extraction (RAR5 via `rar-codec`, RAR4 MiniPro installers via vendored `rar4`) replaces upstream's `dump-alg-minipro.bash` and works on Windows. Includes both pinned TL866A/CS firmware versions (03.2.85 + 03.2.86 with clone-risk warning). See detailed spec below in Backlog.
- [x] **Volatile-SRAM awareness + powered SRAM test** — "(TEST)"-class devices (`VOLATILE_SRAM_PROTOCOL_IDS`: `0x27`–`0x29` on INFOIC2PLUS/INFOICT76, `0xd0`–`0xd2` on INFOIC/TL866A/CS) lose contents on power-off: standalone Read/Verify warns in the GUI (banner, plus Write-panel "keep verify enabled" note), CLI (`-r`/`-m`), and TUI (Read/Verify). Diagnostics → SRAM Test and CLI `--sram-test` run a powered diagnostic — five patterns (`0x00`/`0xFF`/`0x55`/`0xAA`/address-as-data) written + verified within one transaction — distinguishing healthy cells from stuck bits/shorted data lines/address-decode faults. CLI write+verify skips the upstream write→verify repower for volatile-SRAM devices (it would drop the data being verified; GUI/TUI already verify powered).

## Near-term

- [~] **Config panel provenance rework** — structural state separation replacing informational indication (Phase 1), then pre-write verification (Phase 2)
  - **Status: Phases 1a+1b implemented** (GUI) — reference/edit mode separation with `--` vocabulary and zero input elements in reference mode, explicit initialization paths (Read primary, Load-defaults secondary with divergent-edit confirmation), friction-gradient write gating including the strong "Overwrite Everything" form, dirty-draft-read resolution prompt, baseline invalidation on write failure with working-image survival, state machine as pure vitest-covered functions in `gui/src/lib/configState.ts`. The editor additionally relocated from the operations strip into the lower operation-scoped surface (the logic-test grid pattern): fixed/scroll/fixed composition with the provenance banner pinned top, decoder cards scrolling without an artificial height cap, and a pinned edit-mode footer carrying Read beside Write — also the panel's first in-place re-read action. Interim within 1a as specified: write success still sets the baseline from written bytes without read-back verification (pre-rework behavior — strict write+verify is Phase 2, gated on per-family reserved-bit readback validation). Phase 1b adds the data-derived dirty mask (working XOR baseline — reverting a bit un-dirties it, never event history), amber dirty highlighting in the decoder cells and every hex input (the hex viewer's pending-edit visual language), the revert-changes action enabled exactly when dirty, the diff-view write confirmation (only changed bits as named field: old → new lines, dangerous changes grouped at the top with per-bit recovery implications — precision replacing the legacy presence-based cry-wolf warning), the per-bit documentation popover (reference-mode cell click and the universal (?) affordance open the same popover; name/index, programmed meaning, factory default, hardware effect, risk and recovery, plus the three-value on-chip/working/default display once a baseline exists, ending in reference mode with the executable-hint initialization buttons), and the device-reselection dirty-loss prompt (fires only when the working image is non-re-derivable user work: divergent from the chip baseline, or divergent from the factory template when no baseline exists). Phase 2 implemented (GUI): the write is a compound backend operation — fresh pre-write read, drift comparison with pre-write abort, write, post-write read, verification over implemented bits — inside one transaction; baseline transitions consume verified read-back bytes only (mismatch readback included: unrealized intent is not unknown state); pre-write-gate failures spare the baseline; the drift-absorption resolution invalidates rather than resurrects proven-stale bytes on discard; the unverified write command is deleted from the GUI binary. RMW sourcing of out-of-mask bits ships gated per-family behind empirical readback validation — **enabled for the AVR family** following hardware validation (T48 + ATtiny85V / avr_6: repeated raw reads of out-of-mask bits fully deterministic, same-transaction readback reflecting newly written fuse state, lock bits confirmed one-way, the mismatch path exercised end-to-end by programming LB0 and the recovery erase validated; the drift-abort path validated by erasing behind the panel's baseline and confirming the write aborts with the correct bit count before anything is written); fill-1s fallback elsewhere pending per-family validation. Validation then extended (2026-12, same T48): **AVR second-config confirmation** on ATMEGA328P / avr_11 — write-verify both directions clean, an organic two-bit one-way mismatch (the chip's pre-programmed BLB bits refusing unprogramming) reported exactly, and drift detection reporting a correct 10-bit count after a behind-the-panel erase — which also established that the T48 erase sequence rewrites AVR fuse bytes to factory values (firmware behavior, documented in KNOWN-BUGS); **PIC validated** on PIC12F508 / pic_6 — deterministic reads, config bits freely rewritable both directions, config writes surgical (program memory untouched across config writes either direction), CP activation not disturbing config readback, drift detection correct through the hex-only fallback panel — and **RMW sourcing enabled family-wide for pic_\*** alongside avr_\*. PIC validation also exposed the invented-and-misaimed OSCCAL calibration machinery (documented in KNOWN-BUGS — the panel's calibration-bytes display presents memory word 0 content as calibration data). Extended PIC validation (2026-12) then covered three more families end-to-end on factory-fresh silicon — pic_21 (PIC16F628A), pic_13 (PIC12F1822), pic_32 (PIC18F1220) — each passing the full GUI matrix (write-verify both directions, the one-way protection-bit mismatch report with exact per-bit detail, correct-count drift abort after a behind-the-back erase) plus raw probe empirics: out-of-mask bits deterministic everywhere (fixed-1 unwritable on pic_21/pic_13-word2, fixed-0 unwritable on pic_32, and — decisive for the RMW premise — genuinely *writable* in pic_13 word1 bits 10-12, real flash cells the database mask undercounts, which fill-1s writes would silently clobber), config writes surgical on flash, protection bits one-way without bulk erase on all three. Two behavioral findings documented in KNOWN-BUGS: PIC config words alias into the program-memory read map (read-side only, CRC-shifting), and PIC18 flash writes reset config to the erased state (which differs from factory state) — config must be written after flash. Validation tooling: `crates/minipro-core/examples/fuse_probe.rs` reads/writes raw config sections without normalization, and `config_recon.rs` dumps per-device config family/masks/flags without hardware.
  - **Motivation:** the shipped unread-state indication (banner + muted values + write-dialog warning) closed the acute hazard informationally, but the underlying problem is structural: database defaults still populate the write path for any user who clicks through warnings, muted-but-editable inputs violate standard UX grammar (visually disabled, functionally active), and the absence of dirty tracking means the write confirmation cannot answer the only question that matters — *what am I actually changing?* The rework makes the safe path the only path rather than the documented one. This spec consolidates a multi-round design review (2026-12) and is the single source of truth for implementation.
  - **Core model — three layers, two orthogonal state dimensions.** The layers: *chip truth* (physically exists, knowable only by reading), *baseline* (the app's last verified knowledge of chip truth — may be absent), *working image* (user intent, the editable bytes), and *database defaults* (a static template). State is two independent dimensions, never a linear state list: **baseline provenance** ∈ {none, chip-read, invalidated} and **working seed** ∈ {baseline, defaults}, plus the dirty mask (working XOR baseline, derived from data — never event history — so reverting a bit un-dirties it) when a baseline exists. "Modified" is not a state — it is chip-read+dirty; "Draft" is not a state — it is a defaults-seeded working image. The dimensions are independent because the factory-reset flow proves they must be: load defaults, then read — baseline becomes chip truth while the working image stays defaults-seeded, and no single provenance axis can represent that truthfully. Display: a baseline-provenance badge plus a separate pending-changes counter — e.g. "Baseline: chip · Draft: factory defaults +2".
  - **Reference mode vs edit mode — the structural replacement for muting.** The panel has two modes, not a muted state and a live state. In *reference mode* (no working image — device just selected) there are literally no input elements: hex positions render `--` as display text (the SPI status register's existing null vocabulary — consistency within the same panel), bit cells are documentation affordances, Write does not exist. You cannot violate input grammar when there are no inputs. The schema always renders in both modes — bit names, descriptions, grouping, the AVR invert-convention banner — because the interactive-datasheet quality is worth preserving and the provenance hazard lives in values, never in schema. Defaults appear only in *documentation positions* (descriptions, tooltips, popovers) — never in value positions: "factory chips ship with CKDIV8 programmed" is datasheet truth and harmless as documentation; it is hazardous only when it sits where a value sits.
  - **Interaction in reference mode.** Hover on any cell or hex position: passive documentation tooltip — the bit's function plus its factory default. Click on a cell: a documentation popover ending in the *executable hint* — "To edit these values: [Read from chip] · [Load factory defaults]" with the buttons inline (Read absent or disabled when no programmer is connected). The click never edits and never silently initializes: choosing a baseline is a declaration of intent with destructive potential and must remain an explicit act — click-to-edit that implicitly loads defaults recreates the original trap in a trench coat, converting an edit intent into an unmade provenance decision. In edit mode the cells are live controls and hover tooltips carry the identity documentation (name, description, factory default, danger) exactly as in reference mode — native tooltips are dwell-gated, so burst editing never triggers them and a lingering hover *is* the uncertainty they serve. The `(?)` affordance exists in *every* mode as the canonical complete-documentation entry; tooltip and popover are complements rather than substitutes, because the popover's unique value — the three-value display and recovery prose — cannot fit in a tooltip at all. Both entries open the same popover. Keyboard: reference-mode cells are focusable as information triggers (Enter opens documentation), never as edit controls.
  - **The reference popover** — per bit: name and index, programmed/unprogrammed meaning, factory default and reset behavior, hardware effect, risk level and recovery implications, and — once a baseline exists — the *three-value display*: on-chip / working / default per bit with differ-markers. This is where the interactive-datasheet concept earns its name; no fuse calculator does it.
  - **Initialization paths.** *Read from chip* (primary): baseline becomes verified chip truth, working image seeded from it, edit mode. *Load factory defaults* (explicit secondary): working image seeded from the template, no baseline, persistent badge declaring defaults provenance — the conversion of a silent trap into a declared intent, and the load-bearing escape for two real workflows: intentional factory reset, and locked chips (which cannot be meaningfully read, so erase-then-rewrite is exactly what they need). The load is loud — a visible state transition, not a silent population.
  - **The dirty-draft-read resolution.** A read completing while the working image is dirty must not silently replace user work. Prompt: *replace draft* / *keep draft and update baseline* / *cancel* (discard the read result). Keep-and-update is not a compromise — it is the correct factory-reset workflow: baseline becomes chip truth, working stays user intent, and the write diff then shows chip-truth → user-intent, precisely what a factory-resetter should verify.
  - **Dirty-bit highlighting** in the bit decoder and hex fields (amber, same provenance language as the hex viewer's pending edits) plus a revert-changes action enabled when dirty.
  - **Write gating — the friction gradient.** The gradient itself teaches the safe workflow: writes with a baseline are easy and informative, writes without one are possible but ceremony-laden.
    1. *Reference mode* (no working image): Write does not exist — disabled by construction, not by warning.
    2. *Baseline-backed write:* the confirmation is a **diff review** — only changed bits as named `field: old → new` lines with plain-language effect and recovery path ("disables serial ISP — recovery requires high-voltage programming"), dangerous changes grouped at the top, a single explicit acknowledgement control per write. Never per-bit confirmation dialogs — modal fatigue trains click-through. Dangerous-fuse warnings become precise for the first time: they currently fire on mere *presence* of dangerous fuse fields in the device definition (AVR users see the warning on every write, edits or not, a cry-wolf dilution), and must instead fire only when a dangerous bit's value actually differs from baseline. Write disabled when clean. This is the largest single safety win: the user verifies exactly what they intended, catching mistakes unrelated to defaults entirely.
    3. *No-baseline write* (defaults-seeded, never read): allowed — locked chips prove read-first cannot be universal, and when the intent is total overwrite a read changes nothing about what gets written — but the strong form of confirmation: the consequence (every fuse and lock bit will be overwritten unconditionally), the information gap (the chip's current configuration is unknown — no comparison is possible), the erase hint (chip erase clears lock bits — unconditionally true and always safe to state, since erase is executable regardless of lock bits), and a button label that carries weight ("Overwrite Everything", not "Write Config"). Cancel re-arms the gate; the write is never left primed.
  - **Post-write provenance.** *Verified* bytes become the baseline — never the intended bytes; optimistic baseline update is the one thing this design must never do, because it reintroduces disguised fiction at the exact moment the user most trusts the panel. On success: provenance chip-read (no distinct post-write variant — the badge answers "where did these values come from" and the answer is unambiguously the chip), dirty resets to clean because working and baseline coincide. On failure or interruption: baseline is *invalidated* — rendering returns to indeterminate with a distinct label ("write incomplete — state unknown"; never-read and lost-after-failure are semantically different), the **working image survives** (user intent must not vaporize when hardware hiccups — retry is one click, not a re-derivation), and re-read is the primary action. Write-in-progress and write-failed are not panel states: they belong to the global operation lifecycle, and the panel reacts to it.
  - **Write composition — there is no write-mode decision.** Fuse writes are byte-atomic at the hardware level for every family; bit-level write granularity does not exist, so "changed-only write mode" is a fiction and must not survive into implementation as a concept. The complete working image is always written wholesale — the working image *is* the answer to "what should the chip end up as". The dirty mask serves display, diff, and danger-warning only, never byte composition. Byte-level skip-unchanged (skipping whole fuse bytes bit-identical to the target) is a permissible invisible optimization, not a design decision. Implementation caution: a naive RMW write path that merges dirty bits onto a fresh read would silently break the defaults workflow (template bits the user never toggled would never be written) — do not implement bit-merging writes.
  - **Hardware reality constraints.** Byte-atomicity means RMW-style reconciliation improves bit *provenance* (untouched bits sourced from a verified read rather than stale state or defaults), not write granularity. Per-family quirks are where implementation cost lives: one-way lock bits clearable only by chip erase, config bits unreadable when locked, reserved bits that don't read back cleanly (post-write verification false-failures — the avrdude world knows this pain). The device database carries fuse bit names/descriptions but no writability masks, and authoring them for hundreds of devices is infeasible — untouched-bit preservation covers the need instead. Generic fallback for unfamiliar families must be conservative. There is no blank-detection semantics for config bytes: all-`0xFF` is a perfectly ordinary real fuse configuration, blankness is a flash property — value plausibility checks on fuse reads are rejected.
  - **Panel / operation-lifecycle contract.** Provenance and dirty state are orthogonal to the operation lifecycle. The lifecycle constrains interaction but mutates provenance in exactly one case: a failed or interrupted config write invalidates the baseline. Editing the working image during unrelated operations (a long flash write) remains possible — the draft is data, not hardware. Config-affecting operations (config read/write) block editing for their duration — results arriving into a moving target is how the dirty-draft conflict becomes a race instead of a prompt. Failure surfaces through the existing operation error paths plus baseline invalidation; progress and control disabling flow from the operation stores the app already has.
  - **Button hierarchy and cues.** Read Config is the primary action whenever no baseline exists; Write is never presented above Read; Write is absent or disabled until a working image exists. "Reset defaults" becomes the explicit load-defaults-into-draft action. State cues are text badges and icons, never color or muting alone. Device reselection re-initializes the panel (baseline and working discarded) — a small prompt is warranted only when a dirty working image would be lost.
  - **Phase decomposition.** *Phase 1a (small, shippable independently):* the gate itself — reference/edit mode separation, schema rendering with `--` vocabulary, initialization paths, write gating, button hierarchy, dirty-draft-read resolution. Mostly conditional rendering and state logic; no new hardware interaction; captures most of the safety. *Phase 1b:* dirty tracking, highlighting, revert, the diff-view write confirmation, the three-value reference popover. *Phase 2:* pre-write verification below. Nothing in 1a is redone by later phases — each extends the same state machine.
  - **Phase 2 scope (pre-write verification — hardware orchestration):** config write becomes a compound operation — fresh pre-write read, compare against baseline, then: match → write + verify + baseline update from verified bytes; drift → **abort with a clear explanation and require reload**, never auto-merge. Explicitly no 3-way merge conflict-resolution UI — the scenario (chip swapped mid-edit) is rare, the merge machinery is a complexity explosion, and abort-and-redo captures the safety at a fraction of the cost. RMW sourcing of untouched bits per mainstream families (AVR, PIC) after per-family readback semantics are verified; conservative fallback elsewhere. Cost of the pre-write read is trivial (config bytes are few); the complexity is operation-queue orchestration of a compound read+compare+write op.
  - **Explicitly rejected scope — do not re-propose:** undo/redo for config edits (revert-to-baseline covers the need in a panel where sessions flip a few bits); dirty-navigation prompts (disproportionate for a few bytes of state); dependency-constraint engines for cross-bit rules (unmaintainable across the device database — documentation warns, write failures are honest feedback); typed confirmation for lock bits (disproportionate — chip erase reverses the common case); per-bit confirmation dialogs; value plausibility checks on fuse bytes; a distinct post-write provenance variant; chip-lock write-ordering games beyond what family semantics require.
  - **Deferred design fork — auto-read on entry:** reading config automatically when the panel opens is *not* free — entering programming mode drives VPP/reset sequences on many targets, and tab switches should be cheap. No piggybacking fuse reads onto chip-ID or any other operation: all chip transactions are independent, explicit user actions. Defensible variant: auto-read only when no valid baseline exists for the current device selection (one read per selection session, not per tab click). Decide with usage evidence; the uninitialized state with a prominent Read action is an honest state, not a failure.
  - **Verification:** vitest coverage of the state machine (provenance × seed dimensions, dirty derivation, revert-un-dirties, dirty-draft-read resolution, baseline invalidation on write failure, working-image survival); reference/edit mode rendering in both themes; documentation-vs-value positional discipline (defaults never in value positions); confirm-diff accuracy against hand-computed cases; strong-confirmation copy for the no-baseline path; write disabled in reference mode and when clean. Phase 2 hardware validation per family — drift detection (intentionally modify config between read and write), write-then-verify baseline update, locked-chip behavior including the erase path.
  - **Priority: high for the next cycle** — the headline feature replacing the interim informational mitigation; Phase 1a lands independently of 1b and Phase 2.

- [x] **OSCCAL calibration truth: invented machinery removed, honest backup-recovery implemented** — the investigation is complete; restoration of the main OSCCAL word is capture-gated future work
  - **Resolution (2026-12):** the full hardware investigation is recorded in KNOWN-BUGS. Summary of what is now proven:
    1. **The memory-transfer path cannot reach the OSCCAL word** — inflated-transaction reads are non-deterministic firmware noise (identical consecutive sweeps disagree), writes splatter across memory in shifting 64-word alias patterns. The ordinary block-transfer path is empirically dead for this purpose on the T48.
    2. **The backup OSCCAL copy in configuration memory is real, survives bulk erase, and is readable through stock machinery.** The fuse-read firmware command walks backward through config space when `items_count` exceeds 1: word[0] is the config word (write-tracking proven), word[1] is the backup OSCCAL — recovered `MOVLW 0x66` from the test PIC12F508 after many erases, exactly as the programming spec promises. Silicon-vs-noise proven three ways (write tracking, no-chip collapse, reinsertion). Deeper positions leak uninitialized XGecu firmware RAM (build-date and RTEMS-string fragments) — an incidental firmware information-disclosure quirk; the recovery read uses exactly `items_count=2`.
    3. **Upstream intent confirmed but never implemented** — `osccal_save` parses into dead data upstream; its `READ_CALIBRATION` wiring serves only the AVR signature-row byte (`num_calibytes` exists only on AVR schemas). The raw command is serviced on T48 but returns chip-invariant bytes — not a PIC OSCCAL path.
  - **What shipped:** the invented `read_osccal`/`write_osccal` and the erase-time save/restore round-trip are **removed**; the CLI `-c calibration` page and the GUI config-panel calibration display are repointed to the backup-recovery read with honest provenance, gated to the eleven baseline config families sharing the validated topology (pic_1-pic_8, pic_15, pic_18, pic_27) — pic_11 (midrange 12F629/675, different architecture) excluded pending validation. Round 2 added erase-time automatic recovery logging (the backup constant is recovered and printed/logged before every erase of these devices — zero-friction insurance), a save-to-file affordance on the GUI calibration card, and help-modal documentation of erase irreversibility and the backup-vs-main distinction. Validation probes committed as `crates/minipro-core/examples/osccal_*.rs` / `cfg_*.rs` / `erase_kill_probe.rs` / `backup_write_probe.rs` for re-validation on other models/families.
  - **Round 2 hardware findings (2026-12, full record in KNOWN-BUGS):** the erase command on these PICs is **position-dependent** — it acts on config memory at the walk position the last config access left behind. An extended (`items_count=2`) config read ends at the backup position itself, and an erase then destroys the backup the read was protecting — caught in validation before it shipped. The recovery read now carries an `items_count=1` re-read chaser that walks back to the config word (validated: five consecutive production erase cycles with the backup intact throughout; write flow byte-perfect). A second discovery: **the backup copy is rewritable** through the stock fuse-write machinery (`items_count=2` write lands bytes 2-3 at 0x3FE exactly) — proven capability, not currently exposed as a feature since writing beyond the config word needs its own validation design.
  - **Honest scope of the feature:** recovery is *informational* — it retrieves the factory constant even from an erase-damaged chip, but minipro-rs cannot write the main OSCCAL word back (the write path is the unsolved half), so this is not round-trip preservation. The display says so.
  - **Remaining future work — restoration, capture-gated:** whether any firmware write path to the OSCCAL word exists can only be settled by USB captures of XGPro erasing+programming an osccal_save PIC. XGecu claims Microchip forbids writing the word through normal operations, and XGecu's own forum carries casualty reports of chips detuned by erases in XGPro itself — a negative capture result is likely and would close the question permanently (making the recovery display the final form of this feature). If captures reveal a write path, implement from them: NSDSP semantics (read before, restore after, hex file wins) plus midrange band-gap trim preservation. The fuse-write `code_memory_size - 0x38` positioning quirk noted in KNOWN-BUGS is the fallback lead if captures are inconclusive.
  - **Validation status:** T48 + PIC12F508 hardware-validated end-to-end. Other baseline families share Microchip's documented config topology but are not individually validated; TL866A/II+/T56/T76 unvalidated for the extended read (probes are the validation tooling). A 12F629/675 midrange acquisition remains worthwhile alongside the eMMC order.
  - **On any future completion of restoration:** correct the public record — a November 2026 XGecu forum post claims minipro-rs's osccal_save correctly reads/restores the calibration word. The maintainer will post a correction when the story is complete (decision recorded 2026-12); the removal-plus-honest-recovery shipped here already makes the substance of that correction safe to post at the maintainer's discretion.

- [x] **Config panel unread-state indication** — distinguish database defaults from live-read fuse values
  - **Motivation:** the GUI Config panel pre-populates fuse/lock fields with database `default_value`s when a device is selected or the Config operation is activated, and nothing visually distinguishes those defaults from live-read values. A user who opens Config, trusts the displayed values, edits one bit, and writes — writes the *defaults* for every other fuse, not the chip's actual state. This is the classic read-modify-write bricking vector — RSTDISBL, SPIEN, and DWEN are exactly the fuse bits that soft-brick AVRs for ISP access. Surfaced in the v0.16.0 screenshot session: a capture showed factory defaults while the TUI read the same chip's true state within the hour, initially suspected as a cross-frontend decode bug before the defaults-population path was found.
  - **Scope:** make the pre-read state unmistakable — greyed or placeholder rendering, a "not yet read" hint, or empty fields until the first live read — or auto-read when the Config operation is entered (costs a USB transaction per op-switch; consider caching per device selection). Either way, the user must never be able to mistake database defaults for chip state. Also consider whether the write path should warn or require a preceding read when the panel was never read.
  - **Status (2026-12):** implemented with the greyed-provisional approach rather than auto-read — auto-read costs a USB transaction per op-switch and interacts with the pin-check gate, while provenance indication eliminates the confusion at zero hardware cost. `configIsLive` tracks provenance: false on defaults population (device select, Config-op entry, Reset defaults), true after a successful read or write. While unread, an amber banner tops the panel and the value editors render muted but editable; the write-confirmation dialog — already mandatory for every config write — prepends a red warning that all fuses/locks will be overwritten with defaults, so intentional factory-default writes keep their existing one-click cost. Design details in `docs/GUI-INTERNALS.md` "Config panel state".
  - **Verification:** visual distinction in both themes before and after reading; write-path behavior with an unread panel; if auto-read is chosen, op-switch responsiveness and pin-check gating unaffected.
  - **Priority: medium-high** — a wrong-fuse-write bricking vector hiding behind plausible-looking data, but a small surface area with no regression risk to existing reads.


- [x] **Spreadsheet-style vector-grid editing** — selective spreadsheet ergonomics for the M8 logic-vector editor, without turning it into a general spreadsheet application
  - **Motivation:** vector tables are often authored or revised in Excel/Google Sheets because block selection, reliable copy/paste, fill operations, and undo are expected editing affordances. The current editor already has keyboard-first cell entry, TSV/CSV paste, row operations, and column fill; selective spreadsheet interactions would reduce the need to round-trip through an external spreadsheet for small corrections.
  - **Domain constraint:** this is a constrained vector table, not a spreadsheet. Pin count fixes the column set; valid cells use only `0 1 L H C X Z G V`; pin roles constrain interpretation; formulas, formatting, merged cells, multiple sheets, arbitrary user-defined columns, and numeric series autofill are explicit non-goals. Multi-range Ctrl-selection is also deferred unless a concrete need appears.
  - **Planned scope:** one contiguous rectangular selection with anchor/focus semantics; mouse-drag and Shift+click/Shift+arrow selection; clickable vector-row and pin-column headers; range-aware Ctrl+C/Ctrl+X/Ctrl+V; undo/redo with Ctrl+Z/Ctrl+Y (and Ctrl+Shift+Z); a lower-right fill handle that repeats the selected rectangular pattern across horizontal, vertical, or diagonal bounding expansions; and a compact context menu limited to domain actions such as copy/cut/paste overwrite, paste as new rows, insert/duplicate/delete row, fill with `X`, and select row/column.
  - **Implementation order:** (1) route every mutation through a transaction-aware edit helper and implement batched undo/redo first — paste, fill, row deletion, and column operations must each undo as one action; include `pinTypes` in history and clear history on entry switches or dimension-breaking pin-count changes; (2) add rectangular selection and row/column selection; (3) make clipboard operations range-aware while preserving the existing permissive TSV/CSV/contiguous-symbol parser; (4) add the fill handle with dashed bounding-rectangle preview, two-dimensional rectangular-pattern repetition including diagonal expansion and partial repetitions, and one undo entry per fill; (5) add the context menu and explicit paste overwrite/as-new-rows actions. Extract matrix, selection, fill, clipboard-shape, and history logic into pure TypeScript helpers rather than embedding it in event handlers; consider adding Vitest for those helpers because the GUI currently has no frontend unit-test runner.
  - **Status (2026-12):** transactioned undo/redo, rectangular row/column selection with header dragging, range-aware clipboard/cut/clear, rectangular fill-handle expansion, and the compact context menu with explicit paste overwrite/as-new-rows actions are implemented. Row insert/duplicate/delete operations follow the geometrically selected row span, including partial rectangular selections. The custom-entry screenshot was retaken after the interaction model stabilized.
  - **Library decision gate:** prefer a small domain-specific implementation over a general spreadsheet dependency. If selection/fill complexity becomes disproportionate, timebox a scratch-branch Tabulator prototype before committing either way. As of the 2026-12 evaluation, Tabulator is the best candidate: MIT-licensed and GPL-compatible, framework-agnostic with documented Svelte integration, and open-tier support for range selection, fill handle, clipboard, undo/redo, row headers, and context menus. Evaluate fixed-column fit, pin-role validation interception, Svelte 5 integration, Skeleton light/dark theme adaptation, bundle increase, and how much general spreadsheet behavior must be disabled. jspreadsheet-ce is MIT and lighter but carries more spreadsheet machinery and has less reassuring npm release cadence; RevoGrid and AG Grid gate key required interactions behind commercial tiers; Handsontable's licensing is inappropriate for unrestricted GPLv3 distribution; full spreadsheet suites such as Univer are far too heavy for this modal.
  - **Verification:** unit-test rectangle normalization, paste clipping/expansion, fill repetition, cut/paste behavior, undo transaction boundaries, and pin-count resizing. Manually verify keyboard-only editing, mouse selection, 14/28/64-pin layouts, horizontal scrolling, light/dark themes, spreadsheet round-trips, and preservation of the existing unsaved-hardware test loop. Retake the custom-entry screenshot only after the visual interaction model is stable.
  - **Priority: low-medium** — real authoring convenience for the retro-repair/PLA workflows that motivated M8, but not required for correctness; external spreadsheet round-trips remain available.

- [x] **In-app unsaved-change confirmation dialog** — replace the custom-entry editor's native Yes/No prompts with an accessible Svelte/Skeleton confirmation dialog
  - **Motivation:** the native Tauri prompt uses generic Yes/No labels, plays a jarring Windows warning sound on repeated editing workflows, contributes to the WebView2 native-dialog event-loop-freeze problem class, and cannot grow into a clearer three-way Save/Discard/Cancel flow.
  - **Scope:** start with the custom-entry editor's close/entry-switch/new-entry/donor-replacement prompts. Use the already-present Skeleton/Zag modal primitives rather than hand-rolling focus management. Labels must name the destructive action explicitly (for example Cancel versus Discard changes); initial focus belongs on the safe cancel action; backdrop/Escape behavior must compose predictably with the already-open custom-entry modal and vector context menus.
  - **Design constraint:** do not implement implicit save-and-close until validation failure handling is designed. A silent failure or an unexpected return to the form would be worse than the simpler Cancel/Discard dialog.
  - **Status (2026-12):** implemented through the reusable `ConfirmDialog.svelte` Skeleton/Zag alert dialog. Close, entry-switch, new-entry, donor-replacement, and delete-entry confirmations use explicit action labels, safe Cancel initial focus with a programmatic-focus-compatible outline, focus containment/restoration, inert backdrop clicks, and Escape-as-cancel layered ahead of the parent editor. Manual keyboard, focus-mode, donor-replacement, delete-cancel, light/dark, and no-system-sound verification passed. Save/Discard/Cancel remains deliberately unimplemented pending validation-failure design.
  - **Verification:** keyboard-only operation, focus containment and restoration, repeated prompt attempts, light/dark themes, no audible system alert, all guarded close/navigation paths, and no regression in exact-undo-to-clean dirty detection.
  - **Priority: medium** — small surface area, but it protects user work and removes a recurring audible/UX annoyance.

## Backlog

- [x] **Node LTS alignment for frontend tooling** — standardize local development and CI expectations on a supported Node LTS rather than the incidental local Node 23 installation
  - **Motivation:** the project has no intentional Node 23 dependency, but Vitest 4 declares support for Node `^20`, `^22`, or `>=24`; Node 23 therefore produces an `EBADENGINE` warning even though tests currently run. Node 23 was a short-lived non-LTS line and is a reproducibility hazard for future frontend tooling.
  - **Chosen direction:** Node 24 LTS, a mature supported line satisfying Vitest 4/Vite 6 without chasing the newest active LTS. The repository uses a root `.nvmrc` rather than a strict `package.json` `engines` range; pinning the major line avoids freezing contributors to a stale patch release while still preventing unintended drift to the next LTS family.
  - **Status (2026-12):** implemented. Root `.nvmrc` pins the Node version, the GitHub release workflow reads that file instead of floating `lts/*`, and dependency installation uses `npm ci --ignore-scripts` for lockfile-based installs without install-time lifecycle scripts. Local validation used a portable Node 24.24.0/npm 11.21.3 distribution downloaded from `nodejs.org`, verified through the signed release checksum manifest, SHA-256, and the OpenJS Foundation Authenticode signature; `svelte-check`, Vitest, and the production Vite build passed without the Node 23 `EBADENGINE` warning. *Refined by the release-toolchain hardening branch:* `.nvmrc` moved from the major-line pin (`24`) to an exact patch pin (`24.24.0`) — CI hash-verification requires an exact version, and the bump procedure in `docs/RELEASE.md` keeps patch updates deliberate rather than stale.
  - **Verification:** clean `npm ci`, `npm run check`, `npm test`, production Vite build, `npm run tauri -- build --no-bundle`, and release-workflow compatibility. Regenerate or validate lockfile metadata if the npm major version changes.
  - **Priority: low-medium** — not urgent because Vitest currently runs locally, but worth resolving before frontend tests become part of routine CI or contributor workflows.

- [x] **Release toolchain supply-chain hardening** — pin and verify the executables used to produce release artifacts
  - **Motivation:** Node LTS alignment removes the unsupported-runtime and install-script hazards, but the release workflow still trusts additional mutable/toolchain boundaries. `actions/setup-node` does not perform project-controlled signed-checksum verification of Node downloads, GitHub Actions are referenced by floating major tags rather than commit hashes, and `tauri-action` can install an unpinned global `@tauri-apps/cli` when no local CLI dependency is present. These are conventional CI risks, but release jobs publish artifacts and hold a GitHub token.
  - **Scope:** inventory every downloaded executable in the release workflow; pin third-party actions by commit SHA with a documented update process; decide whether Node should be patch-pinned and verified against signed release checksums in CI; make the Tauri CLI version explicit and local rather than implicitly resolved; evaluate npm install-script allowlisting when the installed npm line supports it. Keep this separate from routine dependency updates so each trust-boundary change is reviewable.
  - **Status (2026-12):** implemented on the hardening branch. All four GitHub Actions are pinned by commit SHA (checkout upgraded to v7.0.1; rust-toolchain carries an explicit `toolchain: stable` because a SHA pin defeats its ref-name inference). `@tauri-apps/cli` 2.13.1 is an exact-pinned devDependency — tauri-action now uses the lockfile-verified local copy instead of its fallback `npm install -g @tauri-apps/cli@v2`, and contributor docs invoke the CLI as `npm run tauri -- …` so local and CI builds share one version. `.nvmrc` became an exact patch pin (24.24.0); setup-node is replaced by a manual nodejs.org download whose SHA-256 is checked against hashes committed in the workflow (themselves verified against the signed release manifest at bump time — procedure in `docs/RELEASE.md`), because setup-node performs no integrity verification at all. The fallback AppImage-repair path's appimagetool download is SHA-256-pinned likewise. `workflow_dispatch` was added so pipeline changes can be validated end-to-end before a real tag. npm `allowScripts` was evaluated and rejected: enforcement is advisory-only in npm 11, and the documented `--ignore-scripts` posture is already stricter. Known residual boundaries, accepted: tauri-bundler's linuxdeploy/AppRun downloads (URL-pinned but not hash-verified — reproducible once the CLI is pinned), the `gh` CLI preinstalled on runners, and rustup's TLS-protected toolchain downloads.
  - **Verification:** validated end-to-end (2026-12-15) by a `workflow_dispatch` run of the full release matrix before any real tag: all three platforms logged the exact pinned runtime (`node v24.24.0, npm 11.21.3`) with `SHA-256 verified` lines matching the committed hashes, tauri-action logged `running npm [ 'run', 'tauri', 'build' ]` — the lockfile-verified local CLI — and no `npm install -g` occurred anywhere. All 12 release artifacts (MSI/NSIS, dmg/app.tar.gz, AppImage/deb/rpm, CLI+TUI archives) built successfully; the disposable draft release was inspected and deleted. Local validation (YAML parse, clean `npm ci --ignore-scripts`, `svelte-check`, Vitest, production build via the npm-pinned CLI) also passed.
  - **Priority: medium** — not a correctness bug, but directly relevant to release-artifact trust and most valuable before broader frontend dependency churn.

- [x] **GitLab CI supply-chain hardening** — pin the mutable downloads in `.gitlab-ci.yml` release jobs
  - **Motivation:** the GitHub workflow is hardened, but GitLab CI builds the Linux/Windows CLI+TUI binaries and the deb/rpm/msi packages linked from GitLab releases. Its release job downloads `release-cli` at `latest` with no checksum, the rpm job pipes `https://sh.rustup.rs` into a shell unpinned, and Docker images (`rust:1.93`, `fedora:latest`, `node:20-alpine`) are mutable tags.
  - **Scope:** pin `release-cli` by version and SHA-256; pin the rustup installer version/hash or switch those jobs to rust base images; evaluate digest-pinning the Docker images against the maintenance cost. Lower urgency than the GitHub workflow was: the primary GUI artifacts users install come from GitHub.
  - **Status (2026-12):** implemented. `release-cli` is pinned to v0.24.0 + SHA-256 via `scripts/fetch-release-cli.sh` (fixity-only — GitLab publishes no signed checksums; pin-time verification was a double independent download with identical hashes plus the binary self-reporting 0.24.0). The rustup pipe-to-shell was **eliminated rather than pinned**: the rpm job was rebuilding from scratch inside Fedora despite already receiving the `build:linux-x86_64` artifacts through `needs` — it now uses those binaries exactly like the deb job (also the more portable payload: Debian's older glibc floor beats fedora:latest's newest), dropping the rustup/curl/gcc/python3 installs entirely. All five Docker images are pinned `name:tag@sha256:` (GitLab's documented form — rust 1.93/1.85/1.88, `fedora:45` replacing `fedora:latest`); the `node:20-alpine` release/pages images were replaced by `alpine:3.24` digest-pinned since those jobs need only wget/sh — busybox wget validated for HTTPS, `--header`, and exit-code behavior in a local container. Update procedures and the digest-staleness tradeoff are documented in `docs/RELEASE.md`.
  - **Latent bug caught by the pinning work:** the rpm spec's `%{_udevrulesdir}` macro was never explicitly provided — the v0.15.0 pipeline passed only because Fedora 45's transitive dependency closure of the old `curl gcc python3` toolchain install happened to pull in `systemd-udev`. On Fedora 44 the macro is undefined even with the original package set, failing the build with `File must begin with "/"`. The job now installs `systemd-rpm-macros` explicitly, making the dependency deliberate rather than accidental — the kind of fragility mutable images had been hiding.
  - **Verification:** the fetch script validated end-to-end inside an `alpine:3.24` container (hash `OK`, version assert passed); the restructured rpm job script validated end-to-end in the pinned `fedora:45` container with stand-in artifacts producing a real `.rpm`; full-pipeline validation via manual web trigger on `main` after merge.
  - **Priority: low-medium** — same threat class as the completed GitHub hardening, smaller blast radius.

- [ ] **Skeleton v5 migration evaluation** — move the GUI from the v3-era Skeleton packages to the current supported design-system line on a dedicated branch
  - **Current state:** the GUI uses `@skeletonlabs/skeleton` 3.x and `@skeletonlabs/skeleton-svelte` 1.x. Framework-component usage is deliberately small (`Segment` for custom-entry type and Expected/Measured result view, plus `Modal` inside the reusable confirmation dialog), but visual exposure is broad through Skeleton/Tailwind table globals, buttons, tonal/filled presets, spacing, theme variables, and dense custom layouts.
  - **Migration path:** handle v3→v4 and then v4→v5 sequentially rather than treating this as a simple dependency bump. Use the upstream migration CLI where applicable, but review the diff manually. v4 renames/restructures framework components (`Segment` → `SegmentedControl`-style APIs); v5 substantially changes design tokens, utility classes, sizing, and theme internals.
  - **Branch discipline:** do not interleave this with feature work. Start only after the custom-entry/vector-editor branch is merged and screenshots are stable. The stock `cerberus` theme avoids a custom-theme conversion, and the installed Svelte version is already new enough, but dense screens still require visual parity review.
  - **Verification:** clean `npm ci`, `npm run check`, `npm test`, production Vite build, `npm run tauri -- build --no-bundle`, light/dark comparison of the main window, hex viewer, settings, diagnostics, custom-entry editor, logic editor, and modal surfaces; retake affected committed screenshots only after visual differences are intentionally accepted.
  - **Priority: low-medium** — worthwhile for upstream bug fixes and long-term maintainability, but not urgent; v3 currently works and the migration carries broad visual-regression risk.

- [ ] **Skeleton Tabs operation selector** — replace the main-screen operation button strip with a semantic tab interface
  - **Motivation:** Read/Write/Verify/Erase/Blank Check/Chip ID/Logic Test/Config are mutually exclusive operation modes whose selection changes the options surface. That is closer to tab semantics than independent buttons, and Skeleton/Zag tabs provide established keyboard interaction, active-state semantics, and disabled-trigger behavior.
  - **Semantics first:** component structure must not be dictated by responsive presentation. Establish correct `tablist`/`tab`/`tabpanel` relationships first, including keyboard behavior; wrapping, scrolling, or density changes are visual adaptations and must not alter the interaction model.
  - **Load File exclusion:** Load File is an immediate action, not an operation mode with panel content. Keep it outside the tab list as a visually separate action rather than forcing it into tab semantics.
  - **Structural refactor required:** do not use Tabs merely as a styled button strip. Operation-specific content must be associated with real `Tabs.Panel` content without duplicating the large shared form DOM; preserve the existing single-operation `$activeOperation` model and the Logic/non-Logic auto-switch invariant.
  - **Responsive measurement:** measure the actual operation-header container, not the window width. Sidebars, draggable splitters, padding, scrollbars, and toolbars mean window width is unrelated to available tab width. Prefer `ResizeObserver` plus `clientWidth`/`scrollWidth` overflow detection for structural overflow decisions; container queries may adjust spacing/density but cannot by themselves know whether intrinsic tab labels overflow.
  - **Responsive strategy:** compact density first, then wrap so all core operations remain discoverable; use horizontal scrolling only as a final narrow-width fallback, because hidden core operations are worse than a second row. Validate at narrow and wide splitter positions rather than relying on full-window width.
  - **Verification:** keyboard navigation and automatic activation, disabled-tab explanations, Logic/non-Logic device switching, narrow center-panel widths, light/dark themes, and unchanged operation execution behavior.
  - **Sequencing notes (2026-12):** spreadsheet-style vector editing has shipped, so the original deferral rationale no longer applies. The installed `@skeletonlabs/skeleton-svelte` 1.5.3 already ships a Tabs component — the Skeleton v5 migration is not a hard prerequisite, though implementing before v5 means the control gets migrated again later; either order is defensible since both items carry full-screenshot-retake cost regardless. Until then the button strip carries an interim manual selection state (tonal-primary fill + primary-500 border with mutually exclusive conditional classes — see the cascade-collision trap in `docs/GUI-INTERNALS.md`), which adopting tabs deletes entirely. Do not pull this into an unrelated release; it is a structural refactor of the main screen's primary control surface.
  - **Priority: low** — useful accessibility/design-system cleanup, but not required for correctness; candidate for the next main-screen layout attention or the Skeleton v5 migration cycle, whichever comes first.

- [ ] **eMMC hardware validation matrix (T76, protocol 0x31)** — first silicon contact for the capture-derived implementation
  - **Current state:** the eMMC implementation in `protocol/t76.rs` (adapter-init power sequence, 0x27 command tunnel, EXT_CSD capacity detection, 64 KiB block streaming, per-group erase) is byte-exact reverse-engineered from XGPro USB captures but has never touched hardware. `docs/T76-IMPROVEMENTS-PLAN.md` marks every row "Pending hardware validation", and two known-blind spots wait on silicon: the io_init hardcoded constants (parameterized from one capture — may not generalize past KLM8G1GEAC) and the bring-up query response lengths. The `--partition` CLI flag (USER/BOOT1/BOOT2/RPMB) is deliberately deferred until after this validation — currently only the USER partition is switched and accessed.
  - **Database shape that validation must account for:** 644 type-7 entries, all carrying the placeholder `code_memory_size=0x200` — real capacity is detected at runtime from EXT_CSD (`emmc_capacity`, overridable via `T76_EMMC_SIZE_MB`). Every entry ships as three bus-width variants (`_1Bit`/`_4Bit`/`_8Bit`, keyed off `variant >> 8` into the timing command) — each width is a separate validation surface. Package coverage in the DB: BGA153 dominant (480 distinct names), BGA169 (253, same land-pattern family — the combo adapter covers both), BGA100 (171, older eMMC 4.x-era parts), BGA221 (17 — exclusively eMCP combo chips), and BGA162 with **zero named entries** — AUTOEMMC autodetect-only validation there.
  - **Validation staging (dependency order):** (1) smoke — adapter init + pin contact on the smallest chip; (2) capacity detection vs datasheet value, cross-checked against the `T76_EMMC_SIZE_MB` override; (3) write→readback roundtrip with CRC comparison and erase-recovery — same discipline as the PIC config validation, using `fuse_probe`-style independent verification where applicable; (4) bus-width matrix — the same chip selected as `_1Bit`/`_4Bit`/`_8Bit` must read identical data; (5) large-chip scale stress (32+ GB) — validates capacity detection scaling and exposes the host-memory wall that the large-device streaming entry below addresses; (6) honest documentation of the USER-partition-only scope.
  - **Chip acquisition guidance:** small capacities first — write/readback/erase cycles iterate in minutes on a 2–8 GB part, hours on 64 GB. Suggested: Samsung KLM8G1GEAC-B001 (8 GB BGA153 — the implementation plan's own reference chip) plus one 32+ GB salvage part for scale stress; Micron MTFC2GDKDQ (2 GB) or ISSI IS21ES04G for BGA100; any cheap BGA162 phone-salvage for the autodetect path; Hynix H9TQ17ABJTMCUR or Samsung KMFN60012B-B214 eMCP for BGA221 completeness only. Salvage parts are entirely adequate.
  - **Prerequisite interaction:** full-chip operations on anything beyond small parts are impractical until the streaming entry below lands — a 32 GB single-pass GUI read needs ~5–7× capacity in transient host memory. Validation of stages 1–4 is possible on small parts regardless; stage 5 effectively co-validates the streaming work.
  - **Verification:** per-stage pass criteria recorded in `docs/T76-IMPROVEMENTS-PLAN.md` as each cell of the matrix is validated; the two known-blind-spot items get resolved or confirmed on real silicon.
  - **Priority: medium-high** — the implementation exists and is exercised by users today with zero validation evidence; adapters (BGA221/100/162/153+169) are in hand as of 2026-12.

- [ ] **Large-device streaming architecture** — memory guardrails for multi-GB devices (eMMC above all)
  - **Motivation — measured pipeline analysis (2026-12):** every read/write path materializes the full device capacity in host memory, several times over. For capacity C: `read_chip_buffer` allocates `vec![blank; C]` before byte one; the GUI base64-encodes the result for the Tauri IPC boundary (+1.3×C transient Rust-side); the webview holds JSON string → JS string → Uint8Array (~3.6×C transient, 1×C persistent). Sum ≈ **5–7×C transient system-wide** for a single-pass read. The stability-checked read (`read_chip_stable`) is worse: it holds **all 5 pass buffers simultaneously** for majority voting plus clones — 6–7×C resident in Rust before transfer even begins. Concrete consequences: a 2 GB eMMC single-pass GUI read peaks ~10–14 GB; 8 GB peaks ~40–56 GB; 32 GB is impossible under any configuration. Write and verify paths mirror the same pattern (whole-file load, full-size compare buffer). The hex viewer itself is *not* the bottleneck — it is already row-virtualized. Time is the secondary axis: at realistic USB2 throughput (~20–30 MB/s) a full 32 GB read is ~20 minutes per pass, making 5-pass stability reads approach two hours. eMMC validation (entry above) crashes into this wall the moment a real chip meets the GUI.
  - **Design directions (in dependency order):**
    1. ~~**Streaming reads — CLI/core first.**~~ **LANDED 2026-12** — `read_pass_streaming` is the shared block-sink engine; binary `read_chip` output streams through a temp sibling file renamed into place only on success (a failed read never leaves a partial image masquerading as complete, and never truncates the pre-existing target). Text formats (ihex/srec/jedec) deliberately remain on the buffered path — small-device formats in practice.
    2. ~~**Streaming stability comparison.**~~ **LANDED 2026-12** — implemented as sparse byte-level divergence retention rather than per-block hashing (hashes cannot represent multiple-distinct-minority-value votes): the first completed pass streams into the output image — the consumer's inherent floor — and comparison passes byte-compare each block against it as data streams past, retaining only divergent blocks. Majority-vote/flip-direction/report semantics are bit-exact versus the dense design (the original health test suite passes unmodified through a dense→sparse conversion shim, plus 11 sparse-machinery unit tests). Hardware-validated on W25Q64BV (8 MB): simple reads and health-check reports byte-identical before/after, peak working set −8.6 MB on single reads (exactly 1× capacity) and −75.6 MB on 5-pass health checks.
    3. **Large-device GUI policy.** Above a threshold (order of 128 MB), reads target a user-chosen file directly; the hex viewer becomes a file-backed paged window rather than a memory-resident buffer. The biggest design piece — the viewer's edit/pending/diff model is currently memory-buffer-oriented, so read-only paging for large devices is the honest first step, with editing either forbidden or range-scoped.
    4. ~~**Partial read/write ranges.**~~ **LANDED 2026-12 (CLI)** — `--offset`/`--length` on read/verify, `--offset` placement on write, byte-granular with decimal/hex/`K`/`M`/`G` parsing. Verify compares file byte zero at the range start with device-absolute mismatch addresses; write-after-verify covers the write's own placement; the size-mismatch policy relaxes to overflow-only when an offset is given. Ranges are binary-only (hex formats' zero-based addresses don't compose — refused, not silently misplaced); word-organised devices require word-aligned ranges since the hardware cannot start mid-word. Hardware-validated on three families: ATtiny85V (word-org AVR flash + byte-org EEPROM page, incl. odd-range rejection on flash and acceptance on EEPROM), PIC18F1220 (write-offset placement, multi-write composition, exact-fit/overflow boundaries, stdout streaming), W25Q64BV (1 MB unaligned reads spanning sixteen 64 KB blocks byte-exact, SPI write-offset with surrounding-region preservation). GUI range exposure and the natural complement to file-backed reads remain open.
    5. ~~**Size-aware guardrails.**~~ **LANDED 2026-12** — projected-cost surfacing before large operations plus the sparse-stability divergence cap. The cost model is a conservative measured throughput constant (0.7 MB/s, T48 reading SPI flash — protocol overhead dominates USB bandwidth on every family) shared by all surfaces. **CLI**: reads, writes (auto-verify counted as a second pass), verifies, and multi-pass health checks print an advisory stderr note when projected time exceeds two minutes — scripting never blocks. **GUI**: the same projection gates launch behind a confirmation dialog — reads confirm at 128 MB+ capacity with the projected hex-viewer memory cost (3–5× capacity system-wide), any operation projected past five minutes confirms with the time estimate, and the dialog points at CLI `--offset`/`--length` partial ranges as the practical large-device tool until direction 3 lands; decision logic is pure and unit-tested (`opCost.ts`/`opCost.test.ts`). **Divergence cap**: sparse retention is bounded by `MINIPRO_DIVERGENCE_CAP_MB` (default 256 MiB, zero disables) — when one more divergent block would exceed the cap, the pass stops and remaining passes are skipped; the report/image still produce from completed passes with a note that the chip is unreadably unstable. Accounting is per-pass: incomplete-pass retention is dropped memory and never consumes budget. Hardware-validated on W25Q64BV: negative path (8 MB operations correctly silent), positive path (15-pass health check warned with exact arithmetic — 120 MB, ~3 minutes — then completed STABLE 15/15). Deliberately uncovered: batch-write launch (a committed production workflow) and TUI (interactive progress already visible). eMMC runtime-capacity note: the CLI numeric estimate is exact (warnings run post-`begin_transaction`, after EXT_CSD detection); the GUI cannot know capacity pre-launch and gates eMMC unconditionally with an explanation instead.

  - **Deliberately out of scope initially:** write-path file streaming (multi-GB writes are rarer than reads; the read side validates the architecture first). RPMB/partition semantics are orthogonal and tracked under eMMC validation.
  - **Verification:** memory profile measured with a large sparse image (or the `T76_EMMC_SIZE_MB` override simulating capacity) — peak RSS roughly constant regardless of device size for streaming reads; GUI responsive with a multi-GB file-backed image; unit tests for block-streaming consensus logic mirroring the existing `build_report` coverage.
  - **Priority: medium-high** — prerequisite for honest eMMC validation beyond small parts, and the only thing standing between a user with a 32 GB eMMC and a frozen machine today.

- [ ] **Protocol parity with original minipro + Matt Brown's t76 branch**

  The README states "Full feature parity with the C minipro 0.7.x" as a goal.
  This section tracks every known gap against that goal. Gaps are organized
  by priority — critical (blocks core functionality) first.

  ### Execution Plan

  **Branch strategy:** Work on a `protocol-parity` feature branch. GitLab CI
  only runs on `main`, tags, and manual web triggers — feature branch pushes
  are free. GitHub only triggers on tags. Push freely to the feature branch
  with zero compute cost on either side.

  **Workflow:**
  1. Create `protocol-parity` from `main`
  2. Work through gaps in priority order, one commit per gap
  3. Push to the feature branch freely (no CI cost)
  4. Run `cargo fmt`, `cargo clippy`, `cargo test` locally before merging
  5. Merge to `main` with `[skip ci]` to avoid a CI run, OR let CI run once
     if validation is needed
  6. Tag a release only when everything is stable

  **Order of attack:**

  | # | Item | Complexity | Status |
  |---|------|------------|--------|
  | 1 | Algorithm XML parser | High | Done — see detail below |
  | 2 | T56 firmware update (port from C) | Low | Done — see detail below |
  | 3 | T56/T76 ZIF pin control + voltage | Medium | Not applicable — investigated: C minipro never implemented these for T56/T76; the FPGA handles pin/voltage control internally |
  | 4 | eMMC partition selection | Medium | Done — `T76_EMMC_PARTITION` env var |
  | 5 | T76 adapter ID validation | Medium | Deferred — requires reverse-engineering the adapter-ID response format from XGPro captures; even upstream discards the response |
  | 6 | T76 OVC for NAND/eMMC | Low-Medium | Done — repacked chip-parameter header |
  | 7 | Database refresh (V12.91 → V13.19) | Low | Done — `caa67ce` (+2,036 devices) |
  | 8 | Parallel NOR programming | Unknown | Partial — READ/ERASE work, PROGRAM broken (see detail) |
  | 9 | VGA/HDMI investigation | Low | Not applicable — zero type="8" entries exist in either database |

  **Rationale (original order of attack — items 1–4 and 6 are now done):**
  the software-side gaps have largely closed; what remains open is mostly
  hardware-validation work tracked in the eMMC matrix and the per-item
  detail sections below.

  **Deferred (require hardware):**
  - Hardware validation of all T56/T76 chip classes — **shopping list**
    (2026-11, parts confirmed present in `infoic.xml`):
    - **SPI NOR 16-pin** (autodetect `SPI25F21` path): Winbond
      `W25Q128FVSIG`/`W25Q128JVSIQ` SOIC-16 (JEDEC ID `0xEF4018`,
      `W25Q128JV@SOIC16` DB entries) + SOIC-16→DIP adapter. *On order.*
    - **SPI NAND** (NAND-class path, cheapest validation): `W25N01GV(x4)
      @SOP16` or `GD5F1GQ5RExxG(x4)@SOP16` — same SOIC-16→DIP adapter as
      the W25Q128; 114 protocol-`0x21` devices exist in the DB.
    - **Parallel NOR**: `S29GL064N*@TSOP48` (or any AM29DL640/M29W640
      TSOP48 part) + standard TSOP48→DIP adapter.
    - **Parallel NAND**: `K9F1G08U0M@TSOP48` or `HY27US08561@TSOP48` +
      the same TSOP48→DIP adapter (different adapter-ID handling than
      SPI parts — also exercises the adapter-ID query paths).
    - **eMMC**: adapters for BGA221/100/162/153+169 are in hand
      (2026-12) — the full validation matrix, chip acquisition list,
      and staging are now their own backlog entry ("eMMC hardware
      validation matrix"), with the large-device streaming architecture
      as the scale prerequisite. The `AUTOEMMC(ISP)` in-circuit entries
      remain a zero-cost smoke-test option needing no BGA socket.
    - **T56**: scarce on the market; T56 autodetect is being implemented
      blind against upstream `t56_spi_autodetect` (read-only, fails
      safe) and marked unverified pending hardware.
  - eMMC io_init hardcoded constants (need hardware to test fixes)
  - eMMC bring-up query response lengths (need hardware to validate)
  - **Volatile-SRAM test kit + protocol-matrix validation** — exercise all
    six TEST-class encodings on real parts (one chip per package tier ×
    three programmers; the class splits by pin count, not capacity):
    - `AS6C4008-55PCN` (DIP32) → `628512`: `0x29` on T48/T76, `0xd2` on
      TL866A — **on order**, and T48 reproduces the MarkS AS6C4008
      report that motivated the feature
    - `6116` or any 2K×8 DIP24: `0x27`/`0xd0` — fastest run, smallest chip
    - `6264` or `62256` (DIP28 — 8K and 32K share the tier): `0x28`/`0xd1`
    - Per cell: SRAM Test should pass 5/5 patterns; standalone read/verify
      warnings should fire on every model (TL866A got these only after
      the `0xd0`–`0xd2` fix); GUI picker `(RW)`↔`(TEST)` hint sanity-check
      on a `DS1245(RW)`/`(TEST)` pair needs no chip.
    - Empty-socket behavior verified 2026-11: honest `WriteFailed
      (programmer status 0x10)` on TL866A instead of the old fabricated
      `expected 0xff, got 0xff`.

  **Compute cost conservation:**
  - Feature branch pushes: free on both GitLab and GitHub
  - Local builds/tests: free
  - Merge to main with `[skip ci]`: free
  - Only cost: final release tag (one pipeline + one Actions run)

  ### Critical — blocks T56/T76 operations

  - [x] **Algorithm XML parser** — DONE (protocol-parity branch). The
    `algorithm.rs` module parses `algorithm.xml`, computes algorithm names
    from `protocol_id` + `variant` (with special cases for ATmega ICSP,
    AT89C ICSP, eMMC voltage, reversed packages, and logic chips),
    base64-decodes and gunzips the bitstream, verifies CRC32, and performs
    T76 level-2 zero-run decompression. Integrated into
    `MiniproHandle::begin_transaction` — automatically looks up the
    algorithm when a T56/T76 device needs one.
    **Impact:** T56/T76 FPGA-based chip operations now work when
    `algorithm.xml` is present.

  - [x] **T56/T76 ZIF pin control and voltage control** — NOT APPLICABLE.
    Investigation confirmed the C minipro itself does NOT implement
    `set_zif_direction`, `set_zif_state`, `get_zif_state`, `set_pin_drivers`,
    or `set_voltages` for T56/T76. These function pointers are NULL in the
    C handle setup. The T56/T76 use FPGA bitstream algorithms that handle
    pin control and voltage internally through the FPGA, not through direct
    ZIF pin manipulation commands. This is an architectural difference, not
    a gap.

  ### High — known gaps vs Matt Brown's t76 branch

  - [x] **eMMC partition selection** — DONE (protocol-parity branch).
    Implemented via `T76_EMMC_PARTITION` env var (user|boot1|boot2|rpmb).
    Uses CMD6 SWITCH to set EXT_CSD[179] PARTITION_CONFIG. Capacity
    detection now uses the correct EXT_CSD field per partition:
    USER: SEC_COUNT[212], BOOT: BOOT_SIZE_MULT[226], RPMB:
    RPMB_SIZE_MULT[168].

  - [ ] **T76 adapter ID validation** — DEFERRED. The mainline C minipro
    does NOT implement adapter ID validation for T76. The `t76_adapter_init`
    sends a READ_ID command (0x24, 0xe4) but discards the response. Matt
    Brown's merged MR #292 (https://gitlab.com/DavidGriffith/minipro/-/merge_requests/292)
    also does not implement adapter ID validation. Implementing this would
    require reverse-engineering the adapter ID response format from XGPro
    captures with different adapters.
    **Impact:** User can select a chip that requires an adapter they haven't
    connected, leading to confusing protocol errors instead of a clear
    "wrong adapter" message.

  - [x] **T76 OVC status for NAND/eMMC** — DONE (protocol-parity branch).
    The `get_ovc_status` trait method now takes `&Device`. For NAND/eMMC
    (protocol_id 0x2d/0x31), the T76 implementation repacks the chip-
    parameter header (protocol_id, variant, voltages, chip_info, pin_map)
    into `msg[1..7]` of the 0x39 status request, mirroring the vendor
    behavior. A zeroed 0x39 deselects the NAND; the repacked header keeps
    it selected. OVC checks are now enabled for NAND/eMMC in
    `begin_transaction`, per-block write, and `check_ovc`.

  ### Medium — missing features from original minipro

  - [ ] **SPI flash autodetect (`-a` / `--auto_detect`)** — PARTIAL.
    Upstream's `-a` reads a JEDEC ID from SPI flash (25xx devices) via
    firmware command 0x37, then searches `infoic.xml` for devices with
    matching `chip_id` and pin count, printing all matching device names.

    **What we have:**
    - CLI flag `-a` / `--spi-autodetect` (with `auto_detect` alias)
    - Protocol implementations for TL866A/CS, TL866II+, and T48
      (firmware command 0x37, 3-byte big-endian JEDEC ID parse). The
      T48 shares the II+ implementation and reads the correct 32-byte
      response as of `fix/t48-read-path` (f41ce87) — hardware
      validation still pending.
    - Operations layer `spi_autodetect()` and
      `spi_autodetect_and_lookup()` in `operations.rs`
    - Database lookup by JEDEC ID: `find_devices_by_chip_id()` in
      `database.rs` — DONE. Searches the model-appropriate `infoic.xml`
      section, matches on `chip_id` equality and optional pin-count
      filter, splits comma-separated names, skips degenerate chip_id=0
      entries. CLI output now matches upstream format:
      `Autodetecting device (ID:0xXXXX)` + device names + count.

    **Also implemented:**
    - **T76 autodetect** — DONE (`feat/t76-spi-autodetect`), matching
      upstream `t76_spi_autodetect()`. `operations::spi_autodetect()`
      builds a synthetic device (`protocol_id=0x03`, variant `0x1100`/
      `0x2100`), resolves `SPI25F11`/`SPI25F21` via `get_algorithm()`,
      uploads it through a new `Protocol::upload_bitstream()` method,
      then `T76Protocol::spi_autodetect()` sends the T76-specific
      **12-byte** `0x37` request (upstream commit 3e2f491 — not the
      10-byte packet the other models use) and parses the 3-byte
      big-endian JEDEC ID. `bitstream_uploaded` is reset afterward so
      the next `begin_transaction` re-uploads the selected device's own
      algorithm. GUI buttons ungated for T76; 8-pin path hardware-
      validated (W25X20CL → `0xef3012`, LE25FS406M@SOP8 → `0x621613`).
      16-pin path implemented but unvalidated pending a 16-pin SPI
      chip (e.g. W25Q128 SOIC-16).

    **What we're missing (1 remaining gap):**

    1. **T56 autodetect** — IMPLEMENTED (`feat/t56-spi-autodetect`),
       **unverified on hardware**. Mirrors the T76 path: synthetic
       device (`protocol_id=0x03`, variant `0x1100`/`0x2100`) →
       `SPI25F11`/`SPI25F21` via `get_algorithm()` → trait
       `upload_bitstream()` → 10-byte `0x37` request (`type` at
       `msg[8]`, 16-byte response, 3-byte big-endian ID at
       `resp[2..5]`) → `bitstream_uploaded` reset so the next
       `begin_transaction` re-uploads the real algorithm.
       **Decision (2026-11): implemented blind** — the command is
       read-only (returns a JEDEC ID or a clean error; no corruption
       risk) and T56 units are near-unobtainable, so "wait for
       hardware" may mean never. The T56 GUI stays gated until
       someone validates on real hardware; CLI `-a` reaches it on
       any connected T56.

    **Also missing (minor):**
    - Pin-contact pre-check before autodetect (upstream optionally runs
      `minipro_pin_test` on TL866II+ before autodetect). We have pin
      test support; wiring it in is trivial but low-value.

    **Overall difficulty: Medium.** The database lookup is done and
    T76 is implemented. T56 is a near-mechanical copy of the T76
    pattern with the 10-byte request packet.

  - [x] **T56 firmware update** — DONE (protocol-parity branch). Ported
    from C `t56_firmware_update()`. Implemented as `firmware_update_t56()`
    standalone function (needs `&mut MiniproHandle` for USB reconnect).
    Handles: file version/CRC validation, bootloader magic switch (0x3D),
    erase (0x3C), block-by-block reflash (0x814-byte blocks via 0x3B),
    and reset back to normal mode. Routed through `operations::firmware_update()`.

  - [x] **Database refresh** — DONE. Updated `infoic.xml` from Griffith's upstream
    (XGPro V13.19). Device count went from 28,772 to 30,808 (+2,036 new T76 chips).
    Same GPL v3 license, no IP issues. `logicic.xml` was unchanged.

  - [ ] **Parallel NOR programming (T76)** — READ and ERASE work, PROGRAM is
    non-functional. The vendor uses a per-command descriptor that hasn't been
    reverse-engineered. Confirmed as a shared limitation: Matt Brown's merged
    MR #292 implements parallel NOR program (protocol 0x12/0x14) in the C
    minipro, but our Rust port has not yet incorporated this. Requires porting
    Matt Brown's parallel NOR write implementation from the upstream C code.
    **Impact:** Parallel NOR flash chips can be read and erased but not
    written. Niche use case (parallel NOR is uncommon).

  - [x] **`-o ovc_level` — OVC trip-level override** — DONE 2026-11-10.
    Raises the Vcc current-limit trip point for in-circuit work where
    the target board loads the VCC rail and trips the default limit.
    `Device.ovc_level` (0–9) set by `-o ovc_level=N`; sent as LE16 at
    `msg[0x34]` of BEGIN_TRANS — T48/T56/TL866II+ get the raw calibrated
    trip code (`OVC_IMAX` table in `protocol/mod.rs`, identical encoding
    per the vendor builds — upstream wires t48.c only, we cover the
    TL866II+ field too since its vendor build sends it), T76 sends the
    level enum and honors the `T76_OVC_LEVEL` env fallback. Unit-tested
    (`build_begin_msg` encoding + clamp, CLI parse/reject). No GUI
    override row (upstream is CLI-only here too). Hardware validation
    pending — needs an in-circuit target that trips the default limit.

  - [x] **`user_idN` entries in fuse/config files** — DONE
    (`feat/user-id-fuses`). Upstream `read_fuses_file` writes
    `user_id0..N=0xNN` lines (MP_FUSE_USER) between fuses and locks when
    the device's `<config num_uids>` is nonzero — the MCU "OTP Secu.R"
    region XGPro's save dialog offers. Our `read_fuses`/`write_fuses`
    previously ignored `num_uids` entirely. Now: reads emit the section
    in upstream's order (fuses → user_id → locks), writes resolve
    fields by name (upstream `get_fuse_value` semantics — fuses/locks
    required, the uid section optional so the GUI's fuse-only write
    still works, partial sections error). Element width follows
    `data_org` not `fuse_element_size` (AVR: 1-byte fuses, 2-byte user
    ids). **TL866A/CS gate:** that firmware hangs on MP_FUSE_USER —
    those models skip the section on read *and* write (warns if a file
    carries user_id lines). TUI Config view gained a USER ID section
    with its own width; the GUI panel shows the raw bytes. The binary
    `-c user` page (`MP_USER`, page 0x02) is a different feature and
    unchanged. Unit-tested (ordering, compare_mask-only masking, both
    widths, optional/partial-section rules); hardware read/write
    validation pending.

  ### Low — niche or deferred

  - [x] **VGA/HDMI chip support** — NOT APPLICABLE. Investigated: the
    database (both ours and Matt Brown's) contains zero type="8" (VGA/HDMI)
    entries. The type is defined in the XML comment but unused. `ChipType::Vga`
    exists as an enum variant for completeness but no device can ever be
    selected with this type. No filtering or protocol implementation needed.

  - [ ] **T76 eMMC io_init hardcoded constants** — the 40-byte region init
    uses hardcoded geometry constants from a KLM8G1GEAC capture. These may
    not generalize to other eMMC chips. Needs parameterization from device
    database or EXT_CSD fields.
    **Impact:** eMMC operations may fail on non-KLM8G1GEAC chips.

  - [ ] **T76 eMMC bring-up query response lengths** — response lengths
    (32B, 32B, 24B) are from a single chip capture and may not generalize.
    **Impact:** eMMC init may desync on other chips.

  - [ ] **SPI NOR security registers / OTP pages ("OTP Secu.R")** —
    XGPro's save dialog offers a Secu.R buffer for 25-series parts
    (Winbond-style 3×256-byte security registers). Neither we nor
    upstream C minipro have a command path to them — the fuse-type
    commands reach only the status register (`--spi-status`), and
    security-region I/O needs reverse engineering from XGPro USB
    captures plus a chip that has real secregs (the W25Q128 on the
    16-pin shopping list qualifies). **Impact:** none today — the
    region is small OTP storage, distinct from both the MCU user-id
    rows now in fuse files and the `-c user` binary page.

  - [ ] **`--partition` CLI flag for eMMC** — upstream exposes
    `--partition user|boot1|boot2|rpmb`; we currently gate partition
    selection behind the `T76_EMMC_PARTITION` env var. Promote to a
    real flag alongside eMMC hardware validation rather than shipping
    an untested switch.

  - [ ] **XGPro-style "Select Buffer" save dialog** — XGPro keeps
    Flash/data/security buffers resident simultaneously and picks one
    at save time; our model is one region per operation
    (`-c code`/`data`/`user`/`config`), which is equivalent in
    capability but simpler. Only worth revisiting if a genuine need
    for simultaneous multi-region buffers appears — not planned.

  - [ ] **Multiple programmers connected simultaneously** — today
    `open_programmer()` errors with `MultipleProgrammersFound` when
    two or more supported programmers are plugged in (upstream parity;
    all frontends share the single `MiniproHandle::open()` path).
    Supporting selection would need a discriminator (enumeration index
    or serial — open question whether T56/T76 units expose a stable
    serial via `DeviceInfo::serial_number()` or the system-info
    response), a `-d/--device` CLI flag, and a GUI/TUI picker.
    **Impact:** niche — mainly matters for running two models side by
    side or batch-programming.

  - [ ] **T76 pin-contact test: widen the `@DIPn` name gate** —
    `t76_pin_test_supported` only accepts names literally tagged
    `@DIPn`/`@PDIPn`, but large parts of the DB name plain DIP parts
    differently (`S-93C66B(DP)`, bare DIP names, vendor package codes)
    — the entire 93-series EEPROM family, for example, has zero
    `@DIP`-tagged entries, so the contact test is silently
    unavailable for them. Extend the check to accept non-`@` DIP-style
    names where `package_details` confirms an even ≤40-pin DIP and the
    device isn't ICSP-only — same underlying safety invariant (bitmap
    semantics verified only for plain-DIP ZIF seating), wider
    coverage. Care needed: `(DP)`-style codes aren't uniformly DIP
    across all vendors — gate on package_details, not the suffix
    alone.

  ### Gaps vs Matt Brown's merged MR #292

  Matt Brown's MR #292 (https://gitlab.com/DavidGriffith/minipro/-/merge_requests/292)
  was merged to upstream C minipro master on 2026-06-01. A detailed comparison
  identified 3 items we are missing. These may be partially addressed by
  Agnius's pending MR (GitLab work item #3).

  - [x] **SPI-NAND geometry fix-up (database layer)** — DONE
    (`fix/spi-nand-geometry`). ~1900 SPI-NAND chips in the database have
    `code_memory_size == 0` because XGecu packs geometry into other
    fields: `page_size` holds block count, `pages_per_block` has vendor
    flags in the top byte, `write_buffer_size` is page + spare. Ported
    Matt Brown's `database.c` fix-up verbatim (NAND `0x2d` + zero size +
    top-byte flag signature; `code_memory_size = blocks × ppb ×
    (page+spare)`; `pages_per_block` masked to 24 bits; packed
    `data_memory2_size` leftover cleared; INFOIC section excluded).
    Verified on real data: `GD5F1GQ5UExxG(x4)@WSON8` now reports
    `0x8800000` (136 MB) and `Pages/block: 64` — was `0` / `2147483712`.

  - [x] **pages_per_block masking** — DONE (`fix/spi-nand-geometry`,
    same change). The DB fix-up masks the top flag byte at parse for
    packed entries; t76.rs use sites now mask to `& 0xffff`, mirroring
    upstream's `uint16_t ppb` truncation (the program command writes ppb
    as a 4-byte LE field — raw flags would leak onto the wire; the
    `(ppb * page_or_blocks)` size check could also overflow u32 with the
    packed value).

  - [x] **NAND per-block commit status** — ALREADY SATISFIED (audited
    2026-11-10). The ROADMAP item assumed EP83 status reads were the commit
    mechanism; upstream's evolved implementation shows they are *not* —
    the vendor posts EP83 reads that complete with 0 bytes (overlapped,
    aborted telemetry), and `status_recv()` exists in upstream `usb_*.c`
    but has **zero call sites**. The real commit mechanism is a plain
    `0x39 REQUEST_STATUS` (8B send + 32B recv) after each block's page
    stream — already implemented at `t76.rs` write_block NAND path
    (`st[0] = CMD_REQUEST_STATUS`), which waits for the last page's
    program to finish (upstream: "without the 0x39, page 63 of every
    block reads back erased — observed"). Our per-page loop also
    diverges favorably: it iterates only pages present in `ds.data` and
    pads a short last page with `0xFF`, vs upstream's unconditional
    `ppb` pages with a potential out-of-bounds `memcpy` on partial
    blocks. No `status_recv` port — dead-code parity isn't a goal.

  ### Bugs — correctness gaps vs upstream

  - [x] **PIC config word truncation to 8 bits** — all PIC config words
    (12/14/16-bit) were silently truncated to 8 bits throughout the fuse
    read/write stack. AVR fuses are unaffected (they are genuinely 1 byte).

    **Root cause:** `FuseValue.value` was `u8` in `minipro-core`, and all
    fuse I/O used a 1-byte stride regardless of device family. The upstream
    C minipro uses `handle->device->flags.word_size` as the fuse stride,
    which is 2 for PIC (correct) and also 2 for AVR (incorrect — that's
    upstream bug #382). Our code avoided #382 by always using 1 byte, but
    introduced the inverse bug for PIC.

    **Fix applied:**
    - `FuseValue.value` widened to `u16`
    - `fuse_element_size(config_name)` helper: 2 for `pic_` prefix, 1 otherwise
    - Read/write paths use `element_size`-byte little-endian stride
    - `items_count` for locks uses `element_size` (matching upstream)
    - Write-side normalization: `value |= ~mask`, `value &= compare_mask`,
      `value &= 0xff` for 1-byte (matching upstream C `minipro`)
    - TL866A `write_fuses` packet: sets `[4..6] = code_memory_size - 0x38`
      (upstream firmware bug workaround)
    - TL866A `read_fuses` packet: sets `[4..6] = code_memory_size`
    - GUI `FuseBitDecoder.maxValue`: `0xFF` for 8-bit, `0xFFFF` for wider
      (was `(1 << width) - 1`, which rejected valid PIC values with
      unused upper bits set to 1s)
    - GUI collapsed/fallback fuse inputs: `maxlength={fuseHexDigits()}`
      and dynamic width (was hardcoded `maxlength="2"`, truncating
      4-digit PIC hex values)
    - CLI format: width-aware (`{:#04x}` for 1-byte, `{:#06x}` for 2-byte)
    - Tauri DTOs: `FuseValueDto.value` → `u16`, `ConfigDataDto.element_size`

    **Hardware validated** on TL866A with PIC16F628A (pic_21, 14-bit,
    mask 0x21FF, DIP18):
    - Read config: `0xFFFF` (erased state, correctly normalized)
    - Write `0xFFFE` (bit 0 = FOSC0, safe to change): persisted ✓
    - Unchanged writeback: persisted ✓
    - Read back: `0xFFFE` ✓

    **Multi-word validation note:** PIC12F1822 (pic_13, 2 config words)
    was attempted but the chip is not in the TL866A/CS database section
    (INFOIC) — it only appears in INFOIC2PLUS (TL866II+/T48/T56) and
    INFOICT76 (T76). The TL866A firmware silently accepts the write
    packet but does not program config for variant 0xa233. Multi-word
    PIC config validation on TL866A requires a chip that is actually
    supported by the TL866A firmware (e.g. PIC16F87, variant 0x54,
    pic_14, 2 config words; or PIC16F886, pic_20, 2 config words).

    **12-bit validation** on TL866A with PIC12F508 (pic_6, 12-bit,
    mask 0x001F, DIP8):
    - Read config: `0xFFFF` (erased state, correctly normalized)
    - Write `0xFFFE` (bit 0 = FOSC0, safe to change): persisted ✓
    - Read back: `0xFFFE` ✓

    Branch: `fix/pic-config-word-width`

  - [x] **Device list showed chips unsupported by connected programmer** —
    the GUI loaded device names from all database sections (INFOIC,
    INFOIC2PLUS, INFOICT76) instead of filtering by the connected
    programmer's model. This allowed selecting chips the firmware cannot
    program (e.g. PIC12F1822 on TL866A), causing silent write failures.

    **Fix applied:**
    - `AppState::load_device_names` uses `list_devices_for_model` when
      programmer model is known, `list_devices` (all) when no programmer
      connected
    - `AppState::reload_device_names_for_model` added — called after
      programmer (re)connect in `get_programmer_info` and `force_reconnect`
    - `select_device` no longer falls back to `find_device_any` when
      model-specific `find_device` fails — prevents selecting unsupported
      chips
    - `get_device_info` also uses model-specific lookup when model is known

    Branch: `fix/pic12f1822-config-write`

  - [x] **FuseBitDecoder hex input limited to 3 digits for 12-bit PIC** —
    the expanded fuse bit decoder used `width <= 12 ? 3` for maxlength,
    preventing entry of 4-digit values like `0xFFFE` for 12-bit PIC
    config words. PIC config values are stored as 2-byte values with
    unused upper bits filled to 1s, so they always need 4 hex digits.
    Now uses 4 for any width > 8.

    **Hardware validated** on TL866A with PIC12F508 (pic_6, 12-bit,
    mask 0x001F, DIP8): write `0xFFFE` persisted, readback `0xFFFE` ✓

    Branch: `fix/fuse-hex-digits-12bit-pic`

  ### Hardware validation (separate from code parity)

  These items are not code gaps — the code is written to match the C source
  but has never been tested on real hardware. Validation requires physical
  T56/T76 devices and chips.

  - [x] T76 SPI NOR — read/erase/program — 8-pin VALIDATED on W25X20CL
    (fw 00.1.18): read, `-u` write with erase+verify, chip ID, and
    status-register access all working. 16-pin path implemented, pending
    a SOIC-16 chip (W25Q128 on order).
  - [x] T76 SPI-NAND — read/erase/program — VALIDATED by Agnius (GitLab work
    item #3) on GD5F1GQ5UExxG(x4)@WSON8, T76 firmware 00.1.18, XGPro v13.21.
    Full read (142MB, SHA-256 verified across two reads), erase, write, and
    verify all working with local patches. MR pending.
  - [ ] T76 parallel NAND — read/erase/program
  - [ ] T76 eMMC USER partition — read/erase/program
  - [ ] T76 parallel NOR — read/erase (program known broken)
  - [ ] T56 all chip classes — read/erase/program
  - [ ] T76 firmware update
  - [x] T76 logic IC test (two-pass with bitstream reload — 7408 verified)

  Matt Brown's MR #292 was validated on: ZB25VQ64A, MX25L12845E (SPI NOR),
  S29GL512N (parallel NOR), W29N02GZ and GD5F1GM7UEYIG (NAND), KLM8G1GEAC-B001
  (eMMC).

- [x] **T48 pin contact detection (`0x3E`)** — implement XGPro's "Pin
  Detect" for the T48. **Status: implemented, hardware-validated.**
  `pin_test_t48` in `tl866iiplus.rs` ends the active transaction (the
  bitmap reads driven-pin state, not contact, inside one), sends `0x3E`
  + `device.variant` (u16 LE — field ignored by firmware), diffs the
  returned bitmap (bit-set = contact, `resp[8..13]` = ZIF1-40
  LSB-first) against `pin_map.mask`, then re-begins the transaction so
  callers stay transparent. Seated DIP-8 verifies:
  `0F 00 00 00 F0` = ZIF 1-4 + 37-40. CLI `-z` and the GUI button/
  pre-op gate now allow T48. Upstream C minipro only implements pin
  test for the TL866II+ (per-pin bit-banging via 0x2D–0x36), so our pin
  test is gated to that model — but the T48 has its own, simpler
  protocol.
  - **Protocol** (documented with USB captures at
    https://proghq.org/wiki/XGecu_Protocol):
    `send 3E 00 <chip_id_lo> <chip_id_hi> 00 00 00 00` →
    `recv 3E 00 <id_lo> <id_hi> 00 00 00 00 b0 b1 b2 b3 b4 b5 b6 00`
    where b0–b4 are the ZIF1–ZIF40 contact bitmap (LSB-first) and
    b5–b6 the ISP1–ISP16 bitmap. Single command — no bit-banging.
  - **Evidence it works in XGPro:** the official T48/T76 user manual
    documents Pin Detect, and XGecu forum tid=802 shows a real T48
    "PIN 3 and 5 are not connected" error plus an admin noting
    per-device pin sets ship in software updates — i.e. the
    expected-pin data lives in the database, so comparing the bitmap
    against our `pin_map` mask is the right model.
  - **Implementation sketch:** T48 arm of `pin_test` in
    `tl866iiplus.rs` — send chip ID, parse the 7-byte bitmap, flag as
    bad any pin whose bit is clear but is expected by the device's
    `pin_map` mask (bit semantics per proghq captures; sanity-check on
    hardware). Reuse the existing `PinTestResult`/bad-pin/ZIF-
    annotation plumbing, then un-gate the CLI `-z` and GUI surfaces.
  - **Caution:** do NOT port this to T76 — the same opcode there is an
    unrelated adapter-init command ("measured nothing and corrupted
    every read" per xgecu-pro). T56 also lists `0x3E` on proghq but
    which variant it is remains hardware-unverified.
  - **Validation:** needs a T48 — seated chip reports all-good;
    lifting a pin reports that pin.
  - **Difficulty: Low** — one new protocol method plus gate changes.

- [x] **Smart firmware diff** — compare firmware files or chip dumps with intelligent trailing-padding handling
  - **Problem:** Minipro read-back is always full chip size (e.g., 8192 bytes), but source files are often smaller (e.g., 1936 bytes). Simple byte-wise comparison fails even when executable code is identical. Naive "strip trailing 0xFF and compare" is insufficient because it silently ignores cases where the reference has real data beyond the dump length (truncated read, wrong chip selected) or where the dump has non-erased data beyond the reference (leftover from previous programming — forensically interesting).
  - **Algorithm: byte-aligned, three-way tail classification (not LCS)**
    - Firmware images are fixed-size, offset-stable binaries — insertions/deletions are rare. Byte-by-byte comparison at matching offsets is the correct default. LCS/Myers diff adds complexity for a scenario that doesn't occur in chip programming.
    - Erase value is configurable per device (from `blank_value` in the database), not hardcoded to `0xFF`. NOR flash erases to `0xFF`, some EEPROM/NAND erase to `0x00`.
    - **Three-way tail classification** instead of simple trim-and-compare:
      - **Compared region** (offsets where both files have data): normal byte diff applies
      - **Padding-tail region** (offsets beyond shorter file where longer file is all erase-value): benign, shown in neutral/gray — not a real diff
      - **Anomalous-tail region** (offsets beyond shorter file where longer file has non-erase-value data): real problem — likely truncated read, wrong chip selected, or leftover data from previous programming. Flag prominently in red/amber.
    - Do NOT silently truncate or pad the shorter file before diffing — this loses the ability to distinguish "padding" from "actual diff." Keep classification metadata separate from the raw comparison.
  - **Implementation plan:**
    1. **Core algorithm in `minipro-core` Rust** — `smart_diff(a, b, erase_value)` returns:
       - `Vec<DiffEntry>` — list of differing bytes with offset, expected, actual
       - `Vec<TailRegion>` — classified tail regions (padding vs anomalous) with offset range and classification
       - `is_equal: bool` — true if no real differences (ignoring benign padding)
       - `summary: DiffSummary` — counts: N bytes differ across M contiguous regions, tail classification breakdown
    2. **CLI:** `minipro diff file1 file2 [-f format] [--erase-value 0xFF]` — outputs human-readable table with diff entries, tail classification, and summary. Exit code 0 on match, 1 on mismatch.
    3. **GUI: Hex viewer "Compare" button** — uses loaded buffer as one side, pick reference file, backend runs `smart_diff` and returns structured result. Hex viewer switches to diff mode:
       - **Single-pane view** (not side-by-side) — shows the chip buffer with color highlighting. Lets user edit mismatches in-place without switching panes. No architectural change to add a second hex viewer pane.
       - **Four-state cell highlighting:**
         - Unchanged bytes: no highlight
         - Differing bytes: red background (`#fee2e2`), red text (`#991b1b`), bold
         - Beyond-reference bytes (in dump, not in file): amber background (`#fef3c7`) — "present in chip but not in file"
         - Beyond-dump bytes (in file, not in dump): blue background (`#dbeafe`) — "present in file but not in chip"
       - **Toolbar summary:** "3 differences across 2 regions" or "Files match (ignoring trailing padding)" + "[Clear Compare]"
       - **Next/Prev diff navigation** — buttons + keyboard shortcuts (F3 / Shift+F3) to jump between differing bytes. Diff counter: "Diff 2 of 3"
       - **Tail warning banner** if anomalous-tail detected: "Reference has 47 bytes of non-padding data beyond dump length — possible truncated read or wrong chip selected"
    4. **Single source of truth** — algorithm in Rust (`minipro-core`), GUI sends both buffers via base64 for comparison. CLI calls the same function directly.
    5. **CRC-32 shortcut** — if CRC-32 of both files match (already shown in hex viewer toolbar), skip the full diff and report "Files are identical." Fast path for the common case.
  - **Possible extensions (not in initial implementation):**
    - "File vs Chip" comparison without requiring an intermediate save — read chip to buffer, then compare against file
    - Minimap / diff density strip for large files (1MB+ NOR flash) — defer until we regularly deal with 16MB+ NAND dumps
    - Structure-aware overlays (template/struct definitions for known memory layouts) — separate project, too ambitious for initial implementation
  - **Design decisions and rationale:**
    - Byte-aligned over LCS: firmware is offset-stable, LCS adds complexity for a non-issue
    - Single-pane over side-by-side: enables in-place editing, no architectural change, familiar to hexdump+diff users
    - Eager diff computation over lazy: even 1MB takes <10ms in Rust; virtual scrolling already handles rendering
    - Three-way tail classification over simple trim: catches real errors (truncated reads) instead of silently ignoring them; surfaces forensically interesting leftover data
    - Configurable erase value over hardcoded 0xFF: NOR erases to 0xFF, some EEPROM/NAND erase to 0x00; device database already has `blank_value`
  - Status: implemented.

- [x] Auto SN_NUM — production programming with auto-incrementing serial numbers
  - Implemented as `--serial-*` CLI flags and GUI "Serial Number" section in batch mode
  - Supports: start value, step, target address, width (1-8 bytes), format (bin/ascii/bcd), endian (little/big), optional checksum (XOR/CRC-8)
  - See completed entry above and detailed spec in Backlog

- [x] **Manual trim/pad to size** — let advanced users resize firmware files before saving
  - Trim trailing fill bytes to reduce a read-back (8192 bytes) to actual code size (1936 bytes)
  - Pad with fill byte to a specific size (e.g., exact device memory size) for tools that require full-size files
  - Useful when exporting to other tools, version control, or creating "canonical" firmware files
  - Implemented as a "Trim/Pad" button in the hex viewer toolbar with inline panel:
    - **Trim trailing** — removes trailing bytes equal to the fill byte (0xFF or 0x00)
    - **Pad to: [size]** — enter target size, pads with fill byte to that size
    - Fill byte dropdown: 0xFF (NOR flash) / 0x00 (EEPROM/NAND)
  - Core functions in `hex.ts`: `trimTrailing()` and `padToSize()`

- [~] **ASCII insert mode in hex editor** — **Won't fix.** Overtype is the correct model for chip memory.
  - Chip memory is address-indexed. Inserting bytes in the middle shifts all subsequent data to wrong offsets — when written to a chip, the data lands at wrong addresses. That's not editing, that's corruption.
  - Overtype mode (current behavior) respects the address-space model: byte at offset 0x1FF0 stays at 0x1FF0. This is what embedded developers actually need.
  - Users who need to insert bytes in a firmware file should use a dedicated binary editor (HxD, hexcurse) before loading the file into the programmer.
  - A PR for this would need to address the fundamental address-shift problem before being considered.

- [x] **Logic Test GUI panel** — replace raw text output with a visual grid for testing logic ICs
  - Implemented as `LogicTestGrid.svelte` — zoomable color-coded grid (Ctrl+Scroll) with input/output/mismatch/ignore cell colors matching the vector symbols (0, 1, L, H, C, Z, X, G, V). Header is outside the scroll container to prevent sticky-header overlap. Copy button exports TSV for spreadsheets/forums. Backend returns structured `LogicTestResult` DTO (vectors, step1, step2, errors, pass) instead of ANSI text.
  - Design challenges resolved:
    - Backend now returns structured DTO (`LogicTestResult` with per-cell data) instead of ANSI text
    - Grid scales with pin count and vector count using CSS grid with `table-fixed` layout
    - Visual encoding: blue=input, green=output-pass, red=output-fail, gray=ignore; mismatched cells show `-` suffix
    - Two-pass test data (pull-up vs pull-down) handled in `cellInfo()` — both passes checked for output validation
    - Error highlighting: red cells with `-` suffix, summary banner with PASS/FAIL badge and error count
  - Requires: new backend DTO, dedicated `LogicTestGrid.svelte` component, device support check (must be from `logicic.xml` with `vector_count > 0`)
  - Priority: medium — useful for debugging logic ICs, but most users program MCUs and memory chips

- [x] **Logic IC auto-find ("Identify")** — automatically identify an unknown logic IC by iterating test vectors
  - **Problem:** When a user has an unmarked or unknown logic IC, they must manually guess the part number and select it before running a logic test. XGPro's "Auto Find" feature iterates through all logic ICs in the database, runs each one's test vectors, and reports which ones pass — no manual selection needed.
  - **Upstream parity note:** The C minipro does NOT implement this. Upstream's `-a` / `--auto_detect` is SPI flash only (JEDEC ID read via firmware command 0x37). The `compare_device()` function in `database.c` explicitly skips logic ICs (`if (sm->db_version == LOGIC_DATABASE) return EXIT_SUCCESS;`). Logic ICs have no chip ID — they only have test vectors. XGPro's Auto Find is a software-level loop, not a firmware command.
  - **Implementation:** GUI-only (no CLI flag). `logic_auto_find()` in `operations.rs` iterates `list_logic_ics_by_pin_count()` results, runs `logic_ic_test` per candidate with `begin_transaction`/`end_transaction`, reports progress via callback. `do_logic_identify` Tauri command emits progress events. `IdentifyResults.svelte` shows passing matches only, with Select and favorite-star buttons. Selecting a result syncs the DeviceSelector. User-facing label is "Identify" (not "Auto Find") to describe purpose rather than mechanism.
  - **Design considerations addressed:**
    - Pin count filter: user selects pin count (8/14/16/20/24/28/40) before clicking Identify
    - Multiple candidates: results show all passing matches, not just the first
    - Per-candidate transaction: `begin_transaction`/`end_transaction` for each, with cleanup on error
    - Progress reporting: `"progress"` events emitted per candidate with operation label
    - Results persist after selection; Clear button empties contents without hiding table
  - **Scope:**
    - Phase 1: CLI `--logic-identify --pin-count N` with pin-count filter, prints passing candidates — implemented
    - Phase 2: GUI "Identify" button with progress and clickable results — implemented
    - Phase 3: Pin-count auto-detection (ask user to enter pin count, or detect from chip insertion) — user selects pin count manually
  - **Priority: low-medium** — useful feature not available in upstream minipro, but niche (most users program MCUs/memory, not logic ICs). XGPro has this, so it's a parity gap vs XGPro but not vs upstream minipro.

- [x] **GUI SPI flash autodetect button** — "Auto Detect" button in the device selector area that reads the JEDEC ID from an inserted SPI flash and shows matching devices from the database
  - **Core logic already implemented:** `spi_autodetect_and_lookup()` in `operations.rs` combines the firmware JEDEC ID read with `find_devices_by_chip_id()` database lookup. Works for TL866A/CS and TL866II+ today; T56/T76 pending protocol implementation (gaps 2/3 in the parity section above).
  - **GUI workflow:** user inserts unknown SPI flash → clicks "Auto Detect" → backend reads JEDEC ID and searches `infoic.xml` → frontend shows list of matching device names (with manufacturer) → user clicks one to select it in the DeviceSelector
  - **Implementation plan:**
    1. **Backend:** new `do_spi_autodetect` Tauri command — takes `id_type` (0 = 8-pin, 1 = 16-pin), calls `spi_autodetect_and_lookup()`, returns `SpiAutodetectResultDto { jedec_id: u32, matches: Vec<DeviceListItemDto> }`
    2. **Frontend:** "Auto Detect" button in DeviceSelector (or a small toolbar above the search box). On click, calls the command, shows results in a dropdown or inline list. Each result is clickable and sets `$selectedDevice`. If no matches, shows "No device found (JEDEC ID: 0xXXXX)" with a hint to try the other pin-count option.
    3. **Pin-count selector:** a small toggle (8-pin / 16-pin) next to the button, defaulting to 8-pin (most common). Or two buttons: "Auto Detect 8-pin" / "Auto Detect 16-pin".
  - **Design considerations:**
    - Button should be disabled when no programmer is connected
    - Button should be disabled for T56/T76 until protocol support is implemented (gaps 2/3) — or show a "not yet supported for this programmer" tooltip
    - Results list should show manufacturer alongside name (same as search results)
    - If multiple matches, show all — user picks the correct one (e.g., W25Q128 vs W25Q128JV may have the same JEDEC ID)
    - If JEDEC ID is 0x000000, show "No SPI chip detected" (chip not inserted or not SPI flash)
  - **Priority: medium** — XGPro has this feature, core logic is done, GUI work is small (~1 Tauri command + ~1 button + results list). Most useful for users with unmarked SPI flash or salvaged chips.

- [x] **Contextual help overlay for batch/serial panel** — "i" icon next to the Serial Number Injection label opens a modal explaining serial injection, all fields (address, start, step, format, width, endian, checksum), and validation (live preview, overflow detection, blocking errors). Escape listener shared with config help modal.

- [~] **Fuse bit decoder for config panel** — decode raw fuse bytes into individual named bits with checkboxes
  - **AVR phase: DONE.** All 18 AVR config variants (`avr_1` through `avr_18`) have bit-level definitions sourced from avr-libc device headers and Microchip datasheets.
  - **PIC phase: DONE.** All database-referenced PIC config variants now have bit-level definitions:
    - PIC10F/PIC12F5 baseline 12-bit: `pic_1`–`pic_8`
    - PIC12F/PIC16F mid-range 14-bit: `pic_9`–`pic_13`, `pic_21`, `pic_23`–`pic_25`
    - PIC16F baseline 12-bit: `pic_15`–`pic_18`, `pic_27`
    - PIC18F 16-bit: `pic_28`–`pic_33`, `pic_34`–`pic_43`, `pic_49` (including aliases `pic_38`→`pic_34`, `pic_39`→`pic_35`, `pic_40`→`pic_36`, `pic_41`→`pic_37`)
    - 5 configs remain skipped due to database/datasheet mask discrepancies: `pic_14`, `pic_19`, `pic_20`, `pic_22`, `pic_26` (see `docs/XGPRO-DATABASE-DISCREPANCIES.md`)
    - Bit definitions verified against gputils configuration documentation and Microchip datasheets
    - Fixed pre-existing CPB/CPD and WRTC/WRTD bit position swap in shared PIC18F protection word definitions
  - **Implementation:**
    - Backend: `gui/src-tauri/src/fuse_defs.rs` — static bit definitions keyed by infoic.xml `<config name="...">` attribute, with chip-prefix overrides for configs that span multiple architectures.
    - Frontend: `FuseBitDecoder.svelte` component renders an 8-bit grid (MSB→LSB) with clickable bit cells, field names, descriptions, and dangerous-bit warnings. Raw hex input remains visible and stays in sync (editing hex updates bits, clicking bits updates hex).
    - Fallback: when no bit definitions exist for a config name (e.g., the 5 skipped PIC configs, or unknown), the config panel falls back to hex-only input.
  - **Config-name keying analysis (verified):**
    - 13 of 18 AVR configs map to a single chip family with consistent fuse bit meanings — one definition per config name.
    - 5 AVR configs span multiple architectures and require chip-prefix overrides:
      - `avr_4`: ATmega48 vs ATtiny24/44 (different hfuse bit assignments)
      - `avr_6`: ATtiny25/45/85 vs ATtiny2313/4313 (completely different hfuse bit order)
      - `avr_13`: ATmega128A (legacy BODEN lfuse) vs ATmega164/324/644/1284 family (modern CKDIV8 lfuse)
      - `avr_15`: ATmega8 (RSTDISBL in hfuse bit 7) vs ATmega8535 (S8535C in hfuse bit 7)
      - `avr_17`: U2 chips (DWEN/RSTDISBL in hfuse) vs U4 chips (OCDEN/JTAGEN in hfuse) vs ATmega328PB (BODLEVEL in hfuse, BOOTRST/BOOTSZ in efuse)
    - Several PIC configs share layouts via aliases: `pic_16`/`pic_17`, `pic_30`/`pic_31` (separate defs), `pic_37`/`pic_41`
    - Prefix match order matters: longer prefixes (e.g., `ATMEGA1284`) must be checked before shorter ones (e.g., `ATMEGA128`) to avoid false matches.
  - **Dangerous bit highlighting:** RSTDISBL, DWEN, SPIEN, OCDEN, JTAGEN are flagged with red styling and a ⚠ indicator in the field description list.
  - **AVR fuse convention:** bit = 0 means programmed (active). The decoder shows "Programmed"/"Unprogrammed" labels for AVR devices and raw "1"/"0" for non-AVR.
  - Priority: medium — hex input works but is error-prone for users unfamiliar with bit manipulation

- [~] **ZIF socket placement diagram** — visual panel showing the selected device correctly oriented and positioned in the programmer's ZIF socket — **Phases 1, 2, 4 shipped in v0.9.0; Phase 3 (adapter-based packages) open**
  - **Goal:** prevent the most common user error — inserting a chip in the wrong position or wrong orientation in the ZIF socket
  - **Programmer model differences (VERIFIED against XGPro diagrams):**
    - **Top-justified insertion** (chip pin 1 → ZIF pin 1) on TL866A/CS, TL866II+, and T48
    - **Bottom-justified insertion** on T56/T76 — the chip's lower-left pin (N/2) sits at ZIF pin 24 of the 48-pin socket, so a DIP-8 occupies ZIF 21–24 + 25–28
    - Lever is at the **top** on every model except T48, where it is at the **bottom**
    - Pin numbering is the same standard U-shaped arrangement on all models
    - The `pin_map` mask data works uniformly — ZIF pin 1 is always ZIF pin 1 regardless of model

    | Model | ZIF Socket | Chip Insertion | Lever Position |
    |-------|-----------|----------------|----------------|
    | TL866A/CS | 40-pin | Top (pin 1 → ZIF 1) | Top |
    | TL866II+ | 40-pin | Top (pin 1 → ZIF 1) | Top |
    | T48 | 40-pin | Top (pin 1 → ZIF 1) | Bottom |
    | T56 | 48-pin | Bottom (pin N/2 → ZIF 24) | Top |
    | T76 | 48-pin | Bottom (pin N/2 → ZIF 24) | Top |

  - **Data available from database:**
    - `pin_count` — number of pins on the device
    - `package_type` — DIP{N} or PLCC{N} (derived from `package_details`)
    - `adapter` — adapter type index (TSOP48, SOP44, etc.) — for adapter-based devices
    - `pin_map` — index into infoic.xml `<maps>` section; the `mask` array tells which ZIF pins are occupied, implicitly encoding placement position
    - `icsp` — ICSP **wiring-class index** from `package_details` bits 8–15 (selects the per-class ICSP wiring diagram; also sent to firmware inside `package_details` at begin_transaction bytes 40–43)
  - **Data NOT available (must be derived or static):**
    - No explicit "insert at position X" field — derive from `pin_map` mask data, or fallback to pin_count-based placement per the model's insertion rule (top- or bottom-justified)
    - Per-class ICSP pin mappings are not in the database — `icsp` gives only the class index. Each class's header-pin↔chip-pin table must be authored and verified manually (see Phase 4 below). ~13 classes cover all ICSP-capable devices.
  - **Design decisions (RESOLVED):**
    - **Chip placement:** per-model `zif_spec()`/`ZifSpec` in `minipro_core::zif` — `{pins, lever_top, insertion}`; top-justified on most models, bottom-justified on T56/T76 (see table above). Shared by the GUI (`get_zif_layout`) and CLI (`-d` hints, `-z` annotation). Use `pin_map` mask when available (pin_map != 0), fallback to pin_count-based placement otherwise
    - **Diagram rendering:** render the socket with pin 1 at top. Draw the lever at top (all models) or bottom (T48) per the spec. Two SVG templates: 40-pin and 48-pin
    - **UI placement:** ZIF diagram immediately below DeviceSelector (semantic continuity: "which chip" → "how to place it"). DiagnosticsPanel drops to bottom with collapsible buttons. Right sidebar stays focused on log
    - **Socket size:** 40-pin (TL866A/CS/II+/T48) or 48-pin (T56/T76), determined by `programmer.model`
  - **Implementation plan:**
    - **Layout (left sidebar):**
      ```
      DeviceSelector (flex-1)
        ├── search box
        ├── device list
        └── selected device info
      ZifSocketDiagram (fixed height, ~200px)
        ├── ZIF socket SVG (40 or 48 pin, based on programmer model)
        ├── Chip overlay positioned on occupied pins
        ├── Lever indicator (top or bottom, based on model)
        └── Chip name + pin count label
      DiagnosticsPanel (shrink-0, natural height)
        ├── Programmer info (Model, FW, SN) — always visible
        └── Collapsible buttons (collapsed by default)
      ```
    - **Component: `ZifSocketDiagram.svelte`**
      - Reads `$selectedDevice` and `$programmer` stores directly (no props)
      - `$derived`: socketSize (40/48), leverAtTop (bool), occupiedPins (from pin_map mask or pin_count fallback), chipName
      - SVG: socket body (rounded rect, theme-aware fill), pin slots (currentColor + opacity), pin number labels (U-shape), chip overlay (semi-transparent primary accent), pin 1 notch/dot, lever icon
      - Uses `currentColor` and Skeleton theme classes for automatic dark mode support
    - **Fallback placement (pin_map == 0):** use `pin_count` — left side pins 1 to N/2, right side pins N/2+1 to N, justified per the model's insertion rule (top for most, bottom of socket for T56/T76)
    - **Backend:** add `get_pin_map` Tauri command wrapping existing `database::get_pin_map()`, returns mask array for selected device
    - **DiagnosticsPanel:** wrap 4 diagnostic buttons in `<details>` collapsed by default, keep programmer info always visible
    - **Files to create/modify:**
      | File | Action |
      |------|--------|
      | `gui/src/lib/components/ZifSocketDiagram.svelte` | Create — SVG diagram component |
      | `gui/src/lib/components/DiagnosticsPanel.svelte` | Modify — collapsible buttons |
      | `gui/src/App.svelte` | Modify — import, reorder left sidebar |
      | `gui/src-tauri/src/commands.rs` | Modify — add `get_pin_map` command |
      | `gui/src-tauri/src/lib.rs` | Modify — register `get_pin_map` command |
    - **Verification:** `npm run tauri -- build`, test DIP8/14/28/40 placement, verify lever position per model, verify dark mode, verify pin_map==0 fallback
  - **Remaining design questions:**
    - How to handle non-DIP packages (PLCC, TSOP, SOP) — these use adapters; should the diagram show the adapter + chip, or just indicate "requires adapter X"?
    - Should the diagram update in real-time when the user toggles ICSP mode, or only when a device is selected?
  - **Scope:**
    - Phase 1: DIP packages only (most common), derive placement from pin_map mask (fallback to pin_count), render SVG ZIF socket with chip overlay and lever indicator — **DONE**
    - Phase 2: ICSP connector pin-numbering diagram (see details below) — **DONE**
    - Phase 3: Adapter-based packages (TSOP, SOP, PLCC) — more complex, lower priority
    - Phase 4: Per-class ICSP signal-labeled wiring diagrams, scratch-built SVG (see details below) — **DONE**
  - **ICSP wiring diagrams — revived (previously dropped):**
    The earlier conclusion ("not derivable from the XML database") was wrong in one important way. `package_details.icsp` is a **wiring-class index**, not a flag: upstream `main.c` prints it verbatim as `ICSP: ICP%03d.JPG` — it selects which canned `ICP%03d.JPG` image Xgpro's "[View ICSP Connection]" displays. The same byte reaches the firmware inside `package_details` (begin_transaction bytes 40–43), where it acts as the ICSP routing-class selector; on T56/T76 the user's ICSP flag additionally switches the FPGA bitstream name (e.g. ATmega → `11S`, AT89C → `2S`, per `get_algorithm()` in upstream `database.c`).
    Because it is a class index, ~30k devices collapse into ~13 wiring classes — no per-chip empirical mapping and no Xgpro binary reverse-engineering needed. Observed distribution in `data/infoic.xml`:

    | `icsp` | Devices | Wiring class |
    |--------|---------|--------------|
    | 0x00 | 19,876 | none (ZIF only) |
    | 0x09 | 4,298 | 25-series SPI NOR, 8-pin |
    | 0x02 | 1,480 | PIC ICSP (VPP/PGD/PGC) |
    | 0x05 | 1,459 | SPI NAND / wide SPI (proto 0x2d/0x03) |
    | 0x0b | 1,242 | 24xx I²C EEPROM |
    | 0x0a | 1,023 | 93xx Microwire |
    | 0x40 | 188 | eMMC ISP (CLK/CMD/D0) |
    | 0x01 | 109 | AT89S/8051 ISP |
    | 0x06–0x08 | 104 | AVR ISP, per-package variants |
    | 0x03/0x04 | 88 | SyncMOS SM39/SM59 ICP |
    | 0x0e | 22 | AT17 FPGA config EEPROM |
    | 0x0c | 2 | KB90xx EC |

    **Class bytes are family-relative (verified).** The same index can mean a different chip pinout in a different `<database>` section: class 0x05 is AT45DB DataFlash (pinout: 1=SI 2=SCK 4=/CS 6=VCC 7=GND 8=SO) in the legacy INFOIC section but SPI NAND (standard 25-series pinout) in INFOIC2PLUS/INFOICT76. The legacy INFOIC section also has **no class 0x09** — SPI NOR ICSP was never offered on TL866A/CS by the vendor, so `icsp=0` for W25Q32 on a TL866A is correct, not a missing table. INFOIC's only nonzero classes are 0x01–0x08 (~320 devices); its ICSP-capable SPI parts are separate `AT45DBxxx@ICSP` entries (class 0x05).
  - **Phase 2: ICSP connector pin-numbering diagram (fallback for unmapped classes):**
    When ICSP mode is selected, show a physical diagram of the ICSP connector with pin numbers only (no signal labels). This helps users identify pin 1 (for ribbon cable red-stripe alignment) and cross-reference pin numbers with Xgpro's chip-specific "[View ICSP Connection]" diagram.
    A note will direct users to Xgpro for chip-specific signal assignment: "ICSP mode active. Pin numbering shown for reference. For chip-specific signal assignment (VCC, GND, MISO, MOSI, SCK, RST), use Xgpro's [View ICSP Connection] button."
    **ICSP header physical layouts:**
    | Model | Header | Pins | Numbering |
    |-------|--------|------|-----------|
    | TL866A | 1×6 | 6 | Linear, pin 1 = leftmost |
    | TL866CS | None | — | No ICSP support (show "not supported") |
    | TL866II+ | 1×6 | 6 | Linear, pin 1 = leftmost |
    | T48 | 2×8 | 16 | Zigzag: pin 1 = bottom-left, pin 2 = above pin 1, pin 3 = right of pin 1, etc. |
    | T56 | 1×8 | 8 | Linear, pin 1 = leftmost |
    | T76 | 2×14 | 28 | Zigzag: pin 1 = bottom-left, pin 2 = above pin 1, pin 3 = right of pin 1, etc. |
    **Implementation:**
    - New component `IcspConnectorDiagram.svelte` (or extend `ZifSocketDiagram.svelte` with a mode toggle)
    - Renders when `icspMode` store is not `"zif"` (i.e. `"icsp"` or `"icsp_no_vcc"`)
    - Layout selected by `$programmer.model`
    - SVG: connector body, pin slots, pin number labels, pin-1 indicator (notch/dot)
    - No signal labels — just pin numbers
    - Note text below diagram directing to Xgpro for signal assignment
    - No backend changes needed (layouts are hardcoded constants)
    - TL866CS: show "ICSP not supported on this model" instead of a diagram
  - **Phase 4 plan: per-class signal-labeled wiring diagrams (scratch-built SVG):**
    - **Data model:** wiring tables live in `minipro-core` (`crates/minipro-core/src/icsp.rs`), not the GUI — single source of truth shared by CLI text output, GUI SVG rendering, and any future TUI. Static table keyed by `(programmer family, icsp class)` → `{ title, chip_package, connections: [{ header_pin, signal, chip_pin, chip_pin_label }] }`. Per-family keying is required — the class index is only guaranteed consistent within each source DB family (infoic / infoic2plus / infoic76); the same index may wire differently on a 6-pin TL866II+ header vs a 28-pin T76 header.
    - **Diagram:** extend `IcspConnectorDiagram.svelte` — reuse the existing per-model header geometry, add per-pin signal labels, draw a chip package outline with labeled pins, connect header pins to chip pins. Mapped class → full wiring diagram; unmapped class → existing pin-numbering fallback with a "wiring diagram not yet available for this device class" note (retain the Xgpro pointer until coverage is complete).
    - **Backend:** add `icsp` (u8 from `device.package_details.icsp`) to `DeviceInfoDto` in `commands.rs`, plus a `get_icsp_wiring` command returning the resolved connection list for the selected device + connected programmer. CLI parity: print `ICSP: ICP%03d.JPG` in `minipro -d` device info output, matching upstream `main.c` — and exceed it by also printing the resolved wiring as an ASCII table/box-drawing diagram (no TUI framework needed; plain stdout keeps it scriptable and SSH-friendly).
    - **Ground truth per class:** chip datasheets (standard interfaces — SPI, I²C, Microwire, PIC ICSP, AVR ISP, eMMC 1-bit) + `radiomanV/TL866` schematics (`docs/TL866.pdf`) for TL866A/CS header wiring + community-documented header pinouts for T48/T56/T76. Xgpro's ICP images may be *viewed* as reference while authoring original SVGs (wiring facts are not copyrightable expression); the JPEGs themselves are never shipped or bundled.
    - **Verification:** each class table must be verified on real hardware (one representative chip + continuity check between header pin and target pad) before being marked shipped — a wrong VPP/VCC mapping can damage the target chip. ~13 verifications total, not thousands. Unverified classes fall back to pin-numbering only.
    - **Rollout:**
      - Phase 4a: plumbing + one pilot class end-to-end (0x09 SPI NOR — most common, well-documented interface) — **DONE**: `icsp.rs` tables (0x09 for TL866A/II+ 1×6 and T76 2×14; 0x05 AT45DB for TL866A; 0x05 SPI NAND for TL866II+), `DeviceInfoDto.icsp`, `get_icsp_wiring` command, signal-labeled SVG in `IcspConnectorDiagram.svelte`, CLI `-d` prints `ICP%03d.JPG` + ASCII table with `--programmer`
      - Phase 4b: top five classes (0x09, 0x05, 0x02, 0x0b, 0x0a) — ~95% of ICSP-capable devices — **DONE**: all five shipped for TL866A/II+ (1×6), T48 (2×8), T56 (1×8), T76 (2×14)
      - Phase 4c: AVR variants (0x01, 0x06–0x08) + eMMC (0x40) — **DONE**: AVR variants shipped for all four headers as generic signal-name targets (`numbered: false`); eMMC shipped for T56 (direct 1×8) and T76 (full 8-bit 2×14); T48 eMMC stays on fallback (external EMMC_ISP driver board, not a direct pinout)
      - Phase 4d: long tail (0x03, 0x04, 0x0c, 0x0e — ~110 devices combined) — **DONE except SyncMos**: 0x0c KB90xx shipped for II+/T48/T56/T76 (LQFP128 pins 59–62 + 42, external power); 0x0e AT17LV shipped for T56/T76; 0x03/0x04 (SyncMos) have reference images but no current DB devices reference them — permanent fallback
    - **Open questions:** whether the same class index implies identical header wiring across programmer families (verify 0x09 on TL866II+ vs T48 vs T76 — answered in part: class *chip-side* semantics are family-relative, see note above); whether in-class package variants need sub-variants (AVR's three indices suggest the index already encodes package); eMMC VCC/VCCQ handling on the diagram.
  - **Priority: medium-high** — prevents the most common user error; the original XGECU software has this feature and users rely on it
  - **Status:** Phase 1 complete, Phase 2 complete (pin-numbering fallback), Phase 3 not started, Phase 4a complete, Phase 4b–4d complete (Xgpro V13.17 img set verified all classes on TL866A/II+/T48/T56/T76 — only SyncMos 0x03/0x04 and T48 eMMC/AT17 remain on fallback)

- [x] **GUI voltage override dropdowns** — replace hardcoded voltage option lists with model-specific dropdowns
  - **Problem:** The GUI Advanced section used hardcoded VPP/VCC option lists that only matched the XG (T48/T56) tables. TL866A and TL866II+ users saw invalid options, logic ICs showed VPP/VDD dropdowns that shouldn't exist, and T56/T76 custom-protocol devices showed options when overrides aren't supported.
  - **Solution:** Added `get_voltage_options` Tauri command that returns valid VCC/VPP values from the per-model voltage tables (`vcc_voltage_table()`, `vpp_voltage_table()` in `device.rs`). The frontend dropdowns are now populated from the backend, with inapplicable dropdowns hidden.
  - **Backend changes:**
    - `get_voltage_options` command — returns `VoltageOptionsDto { vcc, vpp, is_logic }` based on connected programmer model and selected device's chip_type/custom_protocol. Falls back to TL866II+ tables when no programmer is connected. Returns all `None` when no device is selected.
    - ~~Update `VoltagesDto` to use the correct per-model table for display strings~~ — DONE (earlier release)
    - ~~Fix `apply_voltage_overrides` to use per-model tables~~ — DONE (earlier release)
  - **Frontend changes:**
    - `voltageOptions` store and `loadVoltageOptions()` in `device.ts`
    - `$effect` in `App.svelte` reloads voltage options when `$programmer` or `$selectedDevice` changes; resets override values to empty
    - Dropdowns populated from `$voltageOptions.vcc` / `$voltageOptions.vpp`
    - VPP hidden when `vpp` is null (logic ICs, custom protocol)
    - VDD hidden for logic ICs; uses VCC table (matching backend behavior)
    - "Voltage overrides not supported for this device" shown when both vcc and vpp are null
  - **Edge cases handled:**
    - No device selected: all options null, "not supported" message shown
    - No programmer connected: falls back to TL866II+ tables
    - Custom protocol on T56/T76: both vcc and vpp null, "not supported" message
    - Logic IC: VCC shows 4-entry logic table (1.8, 2.5, 3.3, 5V), VPP/VDD hidden
    - T76 PLD: VPP uses the PLD table (capped at 18V)
    - Device switch: override values reset, options reload
  - **Priority: medium** — prevents invalid voltage selections that would fail at the backend
  - **Status:** implemented

- [x] **Remove `check_device_id` parameter from core API** — the per-operation `check_device_id: bool` parameter in `read_chip`, `write_chip`, `verify_chip`, `erase_chip`, `write_chip_bytes`, `verify_chip_bytes`, and `BatchConfig` is now dead weight from the CLI's perspective (the CLI does a single top-level `check_chip_id` call and passes `false` to all per-operation checks). The GUI still uses the parameter for its own pre-operation checks, but also has the same redundancy (calls `check_chip_id` separately AND passes `check_device_id: true` to the operation). Removing the parameter would eliminate the redundancy and simplify the API, but requires updating all GUI command calls in `commands.rs`.
  - **Status:** implemented — parameter removed from all core op functions, `read_chip_buffer`, and `BatchConfig`. Kept the `OperationOptions.check_device_id` field (contrary to the original note): it is load-bearing — it gates the GUI's explicit pre-operation `check_chip_id` calls, the user's skip-ID-check escape hatch (analogous to CLI `-x`). `read_chip_to_bytes` previously relied on the removed parameter for its ID check and now runs the same explicit pre-check as the other commands.

- [x] **GUI custom database directory** — allow users to select a custom directory containing `infoic.xml` / `logicic.xml` from the GUI settings
  - **Problem:** The CLI supports custom database files via `--infoic` / `--logicic` flags and the `MINIPRO_HOME` env var, but the GUI had no in-app way to specify custom database files. Users who want custom device definitions (especially custom logic IC test vectors) had to set `MINIPRO_HOME` before launching the GUI or place files in the current directory — neither was discoverable.
  - **Context:** Custom logic IC test vectors are an established workflow in the XGecu ecosystem. Xgpro supports importing `.lgc` files (since v10.70), and community tools like [xgpro-logic](https://github.com/evolutional/xgpro-logic) convert `.lgc` to minipro's `logicic.xml` format. Parastream distributes expanded logic IC vector packs. The C minipro CLI supports `--infoic` / `--logicic` overrides. Our CLI has parity (including `--algorithms` for T56/T76). The GUI was the gap — no GUI in the ecosystem offered in-app custom database selection.
  - **Solution:** Added a directory picker to SettingsPanel. The selected directory overrides the standard search path for `infoic.xml` and `logicic.xml`. Persists across restarts via the settings store.
  - **Backend changes:**
    - `set_custom_db_dir(dir: Option<String>)` Tauri command — validates that both `infoic.xml` and `logicic.xml` exist in the directory, updates `AppState.db_paths` cache, reloads device names, clears selected device
    - `get_db_status` Tauri command — returns whether the saved custom directory is actively in use or fell back to default (for the Settings warning)
    - `db_dir_invalid` AtomicBool on AppState — set during startup if the saved directory is missing, so the GUI can show a warning
    - On startup, reads saved custom dir from settings and passes to `DatabasePaths::resolve()` as file-level overrides; falls back to standard search if invalid
  - **Frontend changes:**
    - `customDbDir` field in settings store (persisted)
    - SettingsPanel Database section: current path display, "Browse..." button (directory picker via Tauri dialog), "Reset to default" button, inline warning when saved dir is invalid
    - `reloadDatabase()` in device store — clears selected device and device list after a directory change
    - `pickDirectory()` helper in file-dialog.ts
  - **Startup fallback behavior:** If the saved custom directory is missing or lacks `infoic.xml`/`logicic.xml`, the app silently falls back to standard search paths. A warning is shown in Settings → Database prompting the user to browse for a new directory or reset to default.
  - **Limitation:** If a programmer is connected when the database directory is changed, the connected handle's algorithm lookup path is not updated until reconnection. Chip definitions and logic IC vectors take effect immediately.
  - **Out of scope:**
    - Individual file overrides (directory only — covers `infoic.xml`, `logicic.xml`, and `algorithm.xml` if present)
    - `.lgc` file import (use xgpro-logic to convert to `logicic.xml` first)
  - **Priority: medium-high** — established ecosystem workflow, real user demand, CLI already has parity
  - **Status:** implemented

- [ ] **Code signing and notarization** — the macOS `.dmg` is currently unsigned, which triggers macOS Gatekeeper's "'MINIPRO-RS-GUI' is damaged and can't be opened" alert when downloaded via a browser (the app is not actually damaged — Gatekeeper rejects unsigned apps with a quarantine attribute). The workaround is `xattr -cr` to strip the quarantine attribute (documented in README and release notes). The proper fix requires an Apple Developer Program membership ($99/year) to obtain a Developer ID certificate and notarize the app. Windows code signing is a separate but related issue (antivirus false positives on unsigned/cross-compiled binaries). Neither is currently feasible without funding or sponsorship.
  - **Priority: medium** — poor first-run experience for macOS users, but workaround is documented and build-from-source is available

- [x] **User-defined chip entries — overlay database + reactive editor** — let users add chip *variants* the programmer already knows how to talk to, without hand-editing a 19 MB `infoic.xml` copy. Design finalized 2026-12 after studying the XGPro manuals (§10 "Add customized chips", T48/T76 + T56/II+ guides).
  - **Vendor-validated workflow:** XGPro's own documented path is clone-compatibility — "chips not in the support list may have programming algorithms fully compatible with one of the chips in the list" (§10). Their flow: select a compatible chip → uncheck [check ID] → program-test → read the real chip's ID → [ADD] captures identity (Model/Manufacture/Device ID/UserName/Note) with Reference/Package/MemorySize read-only. The parameter set edited in the common flow is exactly four: VPP, VCC-verify, VDD-write, pulse delay. NAND is the parameterized exception ("theoretically you can customize all NAND chips" — geometry fields). `.ULI` export/import exists but is proprietary — we export plain `<ic>` XML instead.
  - **Architecture: overlay merge, not whole-file replacement.** A small schema-identical `custom-infoic.xml` in the per-user data dir holds only user entries (`<database type>` sections + `<manufacturer>` groups, same as the base). It merges into the active base database at load time — the Settings custom-directory picker still chooses the *base*; the overlay carries *additions* regardless. CLI/TUI inherit custom entries for free since resolution lives in core. Overlay wins name collisions; entries get provenance tags for UI badges.
  - **Round-trip fidelity is a hard constraint:** clone copies the donor `<ic>` verbatim; the editor edits only known attributes; unknown attributes (`opts`, variant encodings, `package_details` bitfields) survive untouched. User metadata (`note`) rides as extra attributes — ignored by the parser, harmless if pasted into a full `infoic.xml`.
  - **pin_map index-drift guard:** overlay entries reference `<maps>` indices in the base DB — a database refresh could renumber them, silently pointing an entry at the wrong routing table (wrong voltages on wrong pins — the exact failure cloning exists to prevent). Store donor name + cloned pin_map; validate at load; mismatch → "database updated — re-clone" warning in the editor panel. (Self-contained embedded maps: deferred.)
  - **Clone-centric editor, progressive disclosure:** users never pick protocol_id/pin_map numerically — the donor picker ranks candidates by structural similarity (package/pin count first, name-family/capacity tokens second, voltage class). Default-visible form: name, manufacturer, device ID (+ "read ID from inserted chip" button), note. Parameters collapse to a summary line ("Same as donor: VPP 12.5V, VDD 6.25V — adjust"), expanding only for datasheet-driven deviation; NAND geometry fields appear only for NAND donors. Warnings materialize on state change (voltage deviation, name collision) — no preemptive caveat wall. Computed config-summary line ("16 KB, DIP28, INFOIC2PLUS → II+/T48/T56") before save. Multi-section entries via "supported programmers" checkboxes (one `<ic>` per section).
  - **Reactive entry points (no permanent tab):** (1) empty-search-state button — zero results → "Try adding `'<query>'` as a custom entry" → editor opens with name pre-filled AND donor picker pre-ranked by tokens parsed from the query (`25QH32` → SPI-NOR 32Mbit candidates — mechanizing the expert inference the manual describes); (2) chip-ID-mismatch-with-no-matches path — the exact moment of need; (3) small labeled "+ Custom" button in the device panel with tooltip + standard hover grammar. No "User-defined" group beside Favorites (object-type confusion — favorites are bookmarks, custom entries are database extensions; star a custom chip like any other instead).
  - **Badges:** theme-aware accent color on the device name in search results (zero width cost, survives ellipsizing) + tooltip; amber variant for overrides; "User-defined" line in the selected-device card; single-width suffix marker in the TUI list. `DeviceListItem`/`Device` carry provenance from the merge.
  - **Help modal** (existing `?`/`i` pattern): what the feature is, why arbitrary chips are impossible (algorithms + pin routing live in firmware/FPGA bitstreams; the database entry is only parameters for an algorithm that must already exist), the test-first workflow (donor → ID-check off → verify → read real ID → save), donor-selection rules (package + capacity must match), safety. Empty-donor-search is the in-context teaching moment: "no structurally similar chip exists — the firmware probably doesn't support this class."
  - **File integrity:** tmp+rename atomic writes (prefs invariant); tolerant parser — malformed entries skipped with a warning, never nukes the file; backup-before-rewrite on corruption detection. Alias collisions validated across every comma-separated alias.
  - **Import/export sharing (M6):** XGPro ships this for both entry types — logic-vector customs (§9.1 NEW/COPY + "imported or exported for sharing") and device customs (§10.4 multi-select → `.ULI` file → send to third party → import). `.ULI` is proprietary; we export the overlay's own schema instead — an export is a valid `custom-infoic.xml`/`custom-logicic.xml` fragment, so export, import, and hand-editing all round-trip through one parser with no second format. Design: (1) export = select entries in the editor → write a standalone overlay document containing just those entries; (2) import = pick file → validate-before-write → preview → confirm merge. Validation reuses the existing machinery atomically: XML must parse, unknown sections rejected, attributes confined to the whitelist; `validate_overlay` + write-plan checks run against base DB *and* current overlay (alias collisions shown as per-entry warnings, missing `x-donor` sources flagged, override intent made explicit in the preview); nothing is written until confirm; merge is all-or-nothing per file through the tmp+rename path. Blast radius is small by design — entries carry a complete copied device record with only whitelisted overrides, so a bad import can only shadow a name or point at a missing source, both surfaced pre-commit. Covers `custom-logicic.xml` from the start (same overlay machinery); the vector-table editor UI remains a separate backlog item.
  - **Milestones:** M1 core overlay parse/merge + write path + validation (unit-tested, no hardware) — **done** → M2 Tauri commands + CLI/TUI verification — **done** → M3 GUI editor + entry points + help modal — **done** → M4 badges — **done** → M5 docs — **done** → M6 import/export sharing — **done** → M7 ✅ DONE (backend complete, no UI — M8 consumes) unified donor lookup + full LOGIC-section write plans — widened from "cloning backend" after field evidence showed scratch creation is the primary logic workflow (the retro-repair use case targets devices with no donor anywhere): create-from-scratch, clone, update, delete. **Design pass findings (2026-12):** the delta is smaller than the milestone implies — `insert_entry` is already section/group-generic (logic insertion is proven by M6 import), `skeleton`/merge/provenance are logic-aware, and import/export already exercise logic entries end-to-end. New work: (1) vector validation — row count ≥ 1, every row exactly `pins` symbols, symbols ∈ `01LHCXZGV`, per-column class consistency (input class `01C` never mixes with output class `LHZ` in one column; `X`/`G`/`V` neutral), at least one `G` and one `V` column; (2) `prepare_create_logic` — scratch insert, the simplest plan since no donor copying is involved; (3) `prepare_clone_logic` — copies donor `<ic>` with vectors verbatim, identity-only edits (logic entries have no chip ID); (4) update/delete — remove+reinsert span machinery is kind-agnostic, but memory-only chip-ID/attrs handling must not leak in; (5) donor ranking spans both databases with a type tag per result — logic names are short and digit-heavy (`7400`, `74LS00`), so scoring may need a logic-aware profile rather than reusing memory-centric digit-run heuristics; verify with tests. Implementation order: vector validation first (pure functions, no architectural dependencies), then write plans, then ranking, then Tauri surface → M8 ✅ DONE unified editor UI — the modal is now "Custom Device Entries": selecting a logic IC in the copy picker surfaces the vector-grid editor, selecting a memory chip surfaces the existing copy fields; modal/`+ Custom` copy shifts from "chip" to "device" language. The vector-grid design exploration lives in the folded-in backlog item below. Deferred: `.ULI`/`.lgc` interop (proprietary formats, need reverse-engineering), ONFI auto-identify, embedded pin maps, custom pinouts for PROM bit-bang.
  - **Rationale for unification (2026-12):** the infoic/logicic split is an implementation detail — users think in part numbers, and the main device search already unified both databases. Cloning is meaningful for logic ICs too (copy `7400`'s vectors to make a pin-compatible second-source part — a purer clone than memory chips since the vector table *is* the whole entry). Verified end-to-end 2026-12: hand-authored `custom-logicic.xml` entries resolve in GUI device search, logic-test selection, and the editor's existing-entries list.
  - **Priority: low-medium** — niche but real (obscure/second-source parts), parity gap vs XGPro, enhancement over upstream.

- [x] **GUI logic test vector editor** — **folded into the custom-chip feature as M7/M8** (see "User-defined chip entries" above): the unified "Custom Device Entries" modal surfaces this editor when a logic IC is selected in the copy picker. Content below is the M8 design exploration, preserved verbatim except where the overlay architecture superseded it. `.lgc` import/export remains deferred — but note the corrected cost assessment in the evidence subsection below (the format is already reverse-engineered by the open-source `xgpro-logic`). **M8 status (2026-12): Phases 1–2 implemented** — scratch/clone/edit/duplicate/delete, pin-role-guided grid editing, bulk paste, column/row operations, spreadsheet-style selection/fill/clipboard interactions, an expanded vector-table focus mode, adaptive persisted modal resizing, two-line long-name sidebar rows, inline sequential semantics, and unsaved-hardware test loop. Phase 3 `.lgc` interop remains deliberately deferred as a separable format-interop item.
  - **Problem:** Upstream minipro supports custom logic test vectors by manual XML editing of `logicic.xml`. Community tools exist (`pld2vect`, `xgpro-logic`, `iclu`) but require external workflows. XGPro's Logic Test dialog has built-in create/edit/delete/copy buttons for device entries and `.lgc` import/export — all within the GUI. Hand-authored `custom-logicic.xml` overlay entries already resolve end-to-end (verified 2026-12), but there's no in-app vector editor.
  - **Upstream parity:** Upstream C minipro has no GUI and no vector editor. XGPro has a full GUI vector editor with `.lgc` import/export. This feature would be an enhancement over upstream and parity with XGPro.
  - **UI design required:** This feature needs a design exploration pass before implementation. The vector table editor is a mini-spreadsheet with cell-type constraints — significantly more complex than the custom chip metadata form.
  - **Evidence base (2026-12, from field reports):** two real-world sources shape the design — a [repair-log article](https://www.breakintoprogram.co.uk/computers/fixing-a-poorly-commodore-64-part-3) documenting a C64 82S100 PLA test built in XGPro on a TL866II+ (applies to all models — nothing hardware-specific), and a reddit report of a user failing to test a 74LS173 counter's count sequence. Findings:
    - **Scratch creation is the primary workflow, not the fallback.** The killer application is retro-repair testing of devices *no database contains* — the 82S100 PLA has no pin-compatible donor anywhere. Cloning serves second-source parts and implementation variants; the vector editor must stand alone as a from-scratch authoring tool. This inverts the memory-chip clone-first emphasis.
    - **Bulk data entry is the central UX problem.** 26 rows × 28 pins of manual cell clicking drove the article author to call XGPro "a faff" — and a user in the wild then wrote `xgpro-logic` (Go) solely to escape GUI entry into text files. Users build tooling to avoid tedious editors. Design requirements: **keyboard-first cell entry** (press `0`/`1`/`L`/`H`/`X`/`Z`/`C` to set-and-advance) and **paste-from-clipboard** (TSV/CSV rows — source data is always a spreadsheet or datasheet table; nobody ships this). Column-level operations too: the author's first failure was forgetting OE low, fixed by setting pin 19 to `0` *in all rows* — a column operation, not 26 cell edits.
    - **XGPro's pin-definition UX is validated:** a DIP package outline with numbered per-pin dropdowns answers the pin-layout question — adopt it (we have prior art in `ZifSocketDiagram`).
    - **Implementation-variant cloning is a real need:** GAL-based replacement PLAs fail strict original tests on implementation-specific outputs — the community workflow is clone-then-relax (X-out differing outputs). X on outputs is a necessity, not a luxury (floating outputs exist — the article's pin-18 anomaly).
    - **Sequential-logic semantics are the hidden frontier.** The reddit user theorized "the test function resets power for each successive test line" — *factually wrong*: protocol analysis shows no reset between vector rows (each row is one USB command, power continuous), and the vendor database ships working sequential tests — 86 of 261 entries use the `C` clock symbol, including counters (40161–40163, 4017, 74173 itself, whose vectors demonstrably depend on state persisting across rows). The real problem is that **temporal semantics are documented nowhere**: a row means "apply inputs, pulse `C` pins, measure outputs; state persists into the next row" — and the full sequence runs *twice* (pull-up then pull-down pass for Z detection), so stateful tests must tolerate pass-2 starting from pass-1's end state. The editor must *teach* this (inline semantics help, maybe templates for count/shift sequences) — users cannot infer it from a grid of letters. Empirical verification against real silicon (counter IC on T48/T76) is warranted during M7/M8 development.
    - **`.lgc` interop is mispriced, not impossible.** The sharing ecosystem circulates `.lgc` files (the article's PLA test is a public download), but `xgpro-logic` is open source — the format is already reverse-engineered. Re-evaluate import-only `.lgc` support as cheaper than "proprietary, needs reverse-engineering" implies; still separable from M7/M8 scope.
    - **Test-in-editor is the core loop**, not a phase-2 nicety: the author's workflow *was* edit-test-edit-debug. Failure reporting must be per-vector-per-pin ("Lines 4 & 5: Pin 11 (L)" is how the community discusses failures).
  - **UI design challenges:**
    - **Pin definition table** — assign each pin a type (input, output, GND, VCC, clock, ignore) and position. How does the user define the pin layout? Dropdown per pin? Visual pin diagram click-to-assign?
    - **Vector table grid** — each row is a test vector, each column is a pin. Cells hold state symbols (0, 1, L, H, C, Z, X, G, V). How does the user enter values? Click to cycle through valid states for that pin type? Dropdown per cell? Type-ahead?
    - **Scaling** — 8-pin ICs have 8 columns (manageable), 40-pin ICs have 40 columns (needs horizontal scroll, sticky pin-number column). Reuse `LogicTestGrid.svelte` zoom/layout patterns?
    - **Cell-type validation** — vectors must be consistent with pin types. Input pins accept 0/1/C/X. Output pins accept L/H/Z/X. GND pins accept G. VCC pins accept V. How are invalid entries prevented or highlighted?
    - **Vector ordering** — vectors are executed in order. Does the user need to reorder? Drag rows? Insert/delete at arbitrary positions?
    - **Two-pass test awareness** — some output states (Z) require both pull-up and pull-down measurements. Should the editor surface this, or is it transparent?
    - **Test execution** — run the test against an inserted chip to verify vectors work before saving. Reuse existing `do_logic_test` / `do_logic_identify` infrastructure?
    - **Metadata fields** — chip name, manufacturer, voltage (1.8/2.5/3.3/5V), pin count, chip type (the `type` attribute in `logicic.xml`)
  - **Implementation approach:**
    1. **Backend (M7):** LOGIC-section write plans in the existing overlay machinery — clone copies the donor's `<vector>` rows verbatim; update/delete work on `custom-logicic.xml` exactly as memory entries do on `custom-infoic.xml`. Donor ranking extended to logicic names with a type tag. Validate vector count > 0, pin types consistent, GND/VCC pins present.
    2. **Frontend (M8):** vector-grid editor surfaced inside the unified Custom Device Entries modal when the selected copy-source is a logic IC. Reuse `LogicTestGrid.svelte` zoom/scroll/sticky-column patterns.
    3. **Integration (already working):** custom logic ICs already resolve in device search, logic-test selection, and the editor's read-only existing-entries list via the overlay merge — M7/M8 only add the write path and editor UI. "User-defined" badge distinguishes them (already shipped in M4).
  - **Design considerations (updated for the overlay architecture):**
    - Must not modify the bundled `logicic.xml` — writes go to per-user `custom-logicic.xml` only. **No custom database directory or Settings prerequisite** (supersedes the original assumption — the overlay merge makes hand-authored and editor-created entries behave identically regardless of which base database is active).
    - Should support editing/deleting/copying previously added custom logic ICs — the modal's existing-entries list currently shows them read-only; M8 enables edit for logic entries.
    - `.lgc` import/export for sharing with XGPro users
    - Validation: chip name uniqueness, pin count matches vectors, at least one GND and one VCC pin, vector states consistent with pin types
    - Reuse `LogicTestGrid.svelte` zoom/scroll/sticky-column patterns for the vector grid
  - **Scope:**
    - Phase 1: GUI form for adding custom logic ICs with pin definitions and vector table, save to custom `logicic.xml`
    - Phase 2: Edit/delete/copy existing custom entries, test-before-save
    - Phase 3: `.lgc` import/export
  - **Priority: low-medium** — useful for users creating custom test vectors (especially GAL/PLD developers), but niche. XGPro has this, so it's a parity gap vs XGPro but not vs upstream minipro. The UI design complexity (vector grid editor) is the main effort.

- [x] **GUI pin-contact test with ZIF diagram highlighting** — run the pin-contact test from the GUI and visually indicate bad pins on the ZIF socket diagram, matching XGPro's behavior
  - **Problem:** The core pin-contact test exists (`pin_contact_check()` in `operations.rs`, `pin_test_tl866()` in `tl866iiplus.rs`) and the CLI exposes it via `-z` / `--pin_check`. But the GUI's DiagnosticsPanel has a disabled "Pin Test (unsupported)" button, and even if enabled, the test results go to `eprintln!` (stderr) — the GUI can't capture them. XGPro shows specific bad pins (e.g., "Bad Pin: ZIF1 - PIN#1") and the user can see exactly which socket positions have poor contact.
  - **Current state:**
    - `pin_test_tl866()` prints "Bad contact on pin: {d_pin}" to stderr and returns `Err(PinContactFailed)` — no structured result
    - `Protocol::pin_test()` trait method returns `Result<()>` — no bad-pin list
    - `pin_contact_check()` in `operations.rs` is a thin wrapper, also returns `Result<()>`
    - DiagnosticsPanel.svelte line 95: disabled button with title "Not yet implemented"
    - ZifSocketDiagram.svelte: shows occupied/unoccupied pins but has no concept of pass/fail state
  - **Implementation plan:**
    1. **Core: change `pin_test` to return structured results**
       - Change `Protocol::pin_test()` trait signature from `Result<()>` to `Result<PinTestResult>` where `PinTestResult { bad_pins: Vec<u16> }` (empty = all good)
       - Update `pin_test_tl866()` to collect bad pins into a `Vec` instead of `eprintln!`-ing them
       - Update `pin_contact_check()` in `operations.rs` to return `Result<PinTestResult>` instead of `Result<()>`
       - Update CLI `-z` handler to print bad pins from the returned struct (preserve existing output format)
       - T48 and T76 inherit/delegate to `pin_test_tl866` — no change needed beyond the shared function's return type
       - TL866A/CS, T56: `pin_test` returns `UnsupportedOperation` (no change — hardware doesn't support direct ZIF pin testing)
    2. **Backend: new `do_pin_test` Tauri command**
       - In `commands.rs`: `do_pin_test(icspMode: String, state: State<'_, Arc<AppState>>)` → returns `PinTestResultDto { bad_pins: Vec<u16> }`
       - Follows existing `try_acquire` / `spawn_blocking` / `take_handle` pattern
       - Calls `begin_transaction` → `pin_contact_check` → returns bad pins
       - No transaction needed beyond begin/end (pin test is read-only)
       - Register in `lib.rs`
    3. **Frontend: enable Pin Test button in DiagnosticsPanel**
       - Replace disabled button with active button
       - Disable when: no programmer connected, no device selected, device has `pin_map == 0` (no contact-test data), or an operation is running
       - On click: call `do_pin_test`, store result in a new `pinTestResult` store (transient, not persisted)
       - Show toast/log with summary: "Pin test passed" or "Pin test failed: N bad pin(s)"
    4. **Frontend: highlight bad pins on ZifSocketDiagram**
       - Add optional `badPins` prop to `ZifSocketDiagram.svelte` (defaults to empty array)
       - When `badPins` is non-empty, render those pin slots in red (or amber) with a warning indicator
       - Good pins in the occupied set render in green (or keep default color)
       - Show pin number labels on bad pins so user knows which physical pin to check
       - Clear highlighting when a new test is run or when the device/programmer changes
       - Wire `pinTestResult` store to the diagram via App.svelte
    5. **Frontend: pin test result panel**
       - Below the ZIF diagram (or in DiagnosticsPanel), show a compact result list:
         - "✓ All pins OK" (green) when `bad_pins` is empty
         - "✗ Bad contact on pins: 1, 10, 11" (red) when bad pins exist
       - "Clear" button to dismiss results and reset diagram to normal
  - **Design considerations:**
    - Pin test requires a selected device (needs `pin_map` from database) — button disabled when no device selected
    - Pin test is only meaningful in ZIF mode (not ICSP) — button disabled when `icspMode != "zif"`
    - **Model support:**
      - TL866II+: supported (`tl866iiplus_pin_test`)
      - T48: supported — our Rust code aliases `T48Protocol` to `Tl866iiPlusProtocol`, so T48 inherits `pin_test` automatically. The T48 hardware has the same bit-banging commands (0x2D-0x36) as the TL866II+. XGPro supports pin detect on T48. Note: upstream C minipro does NOT set `minipro_pin_test` for T48 (it's a gap — upstream warns "T48 support is not yet complete"), but this is a software gap, not a hardware limitation. Our code is more correct than upstream here.
      - T76: **not supported** — the T76 is FPGA-based and lacks the direct ZIF pin bit-banging hardware (commands 0x2D-0x36) that the TL866II+/T48 use. Matt Brown's t76-improvements branch discovered that the T76's `0x3E` command (T76_PIN_DETECTION) is an adapter-init pin-driver configuration step, not a standalone contact test — his `t76_adapter_init()` uses it to configure socket pin drivers before bitstream upload. Running it standalone returns meaningless data and can corrupt subsequent reads by disrupting FPGA state. The upstream C minipro's `t76_pin_test` receives the response but never parses it (`value` is initialized to 0 and never updated from the response buffer, so every pin reports as bad). The [xgecu-pro](https://github.com/jfabienke/xgecu-pro) project confirmed on real hardware that it "measured nothing and corrupted every read." A true T76 contact test would require a dedicated FPGA bitstream that XGecu has never written.
      - TL866A/CS: **not supported** — upstream does not implement pin test for TL866A/CS. Our Rust code returns `UnsupportedOperation` (default trait impl). The C `minipro` source does not define the bit-banging commands (0x2D-0x36) for TL866A/CS.
      - T56: **not supported** — upstream does not implement pin test for T56. Our Rust code returns `UnsupportedOperation` (default trait impl). The C `minipro` source does not define the bit-banging commands (0x2D-0x36) for T56, and the T56 defines the same `0x3E` command as the T76 but has no `t56_pin_test` function. It may share the T76's situation where `0x3E` is an adapter-init step rather than a standalone contact test — this has not been verified on T56 hardware. Anyone with a T56 could investigate.
    - Button disabled for TL866A/CS and T56 with tooltip "Pin test not supported on this programmer model"
    - The test briefly drives ZIF pins — should we warn the user before running? XGPro runs it automatically before operations when "Pin Detect" is checked. We could add an optional "auto pin check before operations" setting later.
    - Bad pins are reported as device pin numbers (1-based), not ZIF socket positions — the diagram maps device pins to ZIF positions using the same logic as `occupiedPins`
  - **Future extension (not in this task):**
    - ~~Optional auto pin-check before read/write/erase operations (XGPro's "Pin Detect" checkbox)~~ — **implemented** in 0.7.1 (unreleased). CLI `-z` now gates subsequent operations. GUI has "Pin Contact Check" checkbox (default on).
    - ~~Pin-contact pre-check before SPI autodetect (upstream optionally runs `minipro_pin_test` on TL866II+ before autodetect — noted in the SPI autodetect roadmap item above)~~ — **implemented** in 0.7.1 (unreleased). Automatic pin check runs on TL866II+/T48 in ZIF mode before autodetect.
  - **Priority: medium** — core logic exists, XGPro has this feature, prevents the most common cause of failed programming (poor contact / misaligned chip). The structured-result refactor is the main effort; the GUI work is straightforward once the backend returns a bad-pin list.
  - **Status:** implemented


- [x] **Chip read-stability health check** — repeated reads to detect marginal/degrading chips *(Phase 1 read-only shipped; extensions below remain open)*
  - **Motivation (real case, 2026-11):** a PM25LV010 read cleanly on a TL866A in June but produced non-deterministic corruption on *both* a TL866A and a T76 months later — scattered `0→1` bit flips, different garbage every run, ~34% of bytes wrong. The chip's output driver had degraded (flash contents likely still intact — the stored bits aren't what's failing, the MISO drive is). Diagnosis took cross-comparing four dumps; a built-in check would have surfaced "chip is marginal" in seconds and prevented "is the programmer broken?" confusion.
  - **What it detects:** *read-path* instability — weak/floating DO drivers, marginal contacts, intermittent HOLD#/WP# faults. Signature: bytes that differ between repeated reads. What it does NOT detect: stored-cell charge loss (a uniformly-rotten cell reads consistently — needs a known-good reference) or deterministic decode bugs (also consistent).
  - **Design sketch:**
    - Core: `health_check(handle, device, passes) -> HealthReport` in `minipro-core::operations` — reads the full chip N times (default 5; user-configurable), keeping all N buffers.
    - Analysis: per-byte disagree-count across buffers; report total unstable bytes, per-region instability map (e.g. 4 KiB buckets like the diff-map above), and a verdict: `Stable` (all N identical) / `Marginal` (few unstable bytes) / `Unstable` (widespread disagreement).
    - Also run `get_chip_id` M times (cheap, ~0.1 s each) — a drifting JEDEC ID (e.g. `0x9d7c` → `0xdf7e`/`0x9f7e`) is itself diagnostic.
    - Output (CLI `--health-check [N]`): `5/5 reads consistent — chip stable` or per-region table of disagree counts + worst offsets. Exit code reflects verdict for scripting.
    - Output (GUI): "Health Check" button in Diagnostics panel; result panel with verdict badge + mini instability map (reuses diff/density styling).
    - **GUI surfaces decided (2026-11):** standalone diagnostic button in the Diagnostics panel is the primary surface. Read panel gets an opt-in "Stability check" checkbox (default off) wrapping Read in N passes + consistency report — mirrors the existing "Pin Contact Check"/"Chip ID check" pre-op checkbox pattern. **No Write-panel checkbox:** auto-verify-after-write already detects marginal reads, and a pre-write check adds 5 reads of latency for a rare case (the chip is being overwritten anyway).
    - Bonus diagnostic value: a *consensus* buffer (per-byte majority vote across N reads) could be offered as a "best-effort recovery dump" — three reads + majority vote already reconstructs most marginal chips.
    - Compare-with-reference mode: optionally diff each pass against a supplied file (extends `smart_diff` machinery) to also catch consistently-corrupt reads.
  - **Edge cases:** N reads of large chips (16 MB NAND/eMMC) take time — cap default passes or read a sampled subset of regions; chips with volatile regions (status registers mirrored in the address space) need a mask mechanism; `--continue-on-error` behavior when a pass fails mid-read.
  - **Difficulty: Low-Medium** — reuses existing `read_block`/`read_chip` plumbing; analysis is pure buffer math; no protocol work. GUI surface is the larger half.
  - **Priority: medium** — genuinely unique diagnostic (neither XGPro nor upstream minipro has it); salvaging old/suspect chips is a common workflow for this tool's audience.
  - **Status:** **Phase 1 shipped** (read-only) — `health.rs` analysis module + `operations::health_check(handle, passes, id_runs, cb)`; CLI `--health-check [N]` + `--consensus-out FILE` (verdict exit codes: 0 stable / 2 marginal-ID / 3 marginal-data / 4 incomplete / 1 transport error); GUI "Chip Health Check" button in Diagnostics with a result card (verdict, IDs seen, unstable-byte count, worst regions, flip direction, periodicity) and a Save-consensus-dump button when instability is found. Verdicts shipped as `Stable` / `Marginal-ID` / `Marginal-Data` / `Incomplete` / `Transport-Error` (finer-grained than the sketch's three-way). Consensus majority-vote buffer implemented; transport errors are distinguished from diagnostic failures, and blank/uniform reads are *not* treated as a dead-chip verdict. **Hardware-verified (2026-11):** W25X20CL → STABLE on T48; PM25LV010 → MARGINAL-DATA on T76 (44,762 unstable positions, 34.15% — matching the earlier manual cross-dump finding) and MARGINAL-ID on T48 (all 20 ID reads returned stuck-bus `0x000000`/`0x00FFFF` while data stayed stable). A `-x` recovery read of the PM25LV010 on T48 came back byte-identical to the known-good June dump — stored cells intact, only the readout path is dying, confirming the diagnostic thesis end-to-end.
  - **Also shipped:** compare-with-reference mode — `--reference FILE` / GUI "Compare reads against file" opt-in compares the effective image (consensus or consistent read) against a known-good file; catches deterministic corruption that stability analysis can't. New `Reference-Mismatch` verdict, CLI exit code 5.
  - **Also shipped:** Read-panel "Stability check" checkbox — opt-in multi-pass read backed by `operations::read_chip_stable` (5 passes, same `health.rs` analysis). Applies to both read paths (file + hex viewer). Stable → saved/loaded normally; unstable → majority-vote consensus is used with a warning logged (unstable-byte count, pass errors, analysis notes).
  - **Still open:** large-chip pass caps/sampling; destructive Phase-2 tests (pattern programming, erase verification, endurance/retention screening) — explicitly out of the XGecu transport's reach are opcode-level tests, SPI mode switching, clock sweeps, direct power cycling, and raw status-register access.

- [x] **Ratatui TUI frontend** — interactive terminal UI (device browser, operation dashboard) as a third frontend alongside CLI and GUI. **Full design: `docs/TUI-PLAN.md`; internals: `docs/TUI-INTERNALS.md`.**
  - **Rationale:** headless/SSH/bench-Pi workflows where the WebView GUI is unavailable or heavy; device fuzzy-search across ~30k entries is the CLI's weakest UX point vs the GUI. Precedent exists in the ecosystem — `jfabienke/xgecu-pro` ships a TUI mode for the same hardware.
  - **Decisions:** separate `minipro-tui` binary in `crates/minipro-tui` (workspace member, `rust-version = "1.88"`); ratatui + crossterm; orchestration glue (pin-check gate, ICSP auto-activation, `MINIPRO_FAKE_PROGRAMMER`, chip-ID normalization) extracted into `minipro-core` so frontends share upstream-parity behavior; voltage overrides + `fuse_defs` deferred until the options land.
  - **Phasing:** P0 foundation → P1 core ops (read/write/verify/erase/blank/chip-id — MVP ship point) → P2 hex buffer pane + ZIF/ICSP diagrams → P3 fuses/logic-test/identify/diagnostics → P4 batch/serial/polish.
  - **Status:** **P0+P1 shipped as MVP** — connect/reconnect (incl. fake-programmer dev mode), six core ops on a serialized worker thread, progress + log forwarding, path prompts, destructive-op confirms, pin-contact ZIF rendering, responsive three-pane layout. Ships in release artifacts next to `minipro`. **Hardware-validated on T76** (W25X20CL): chip-ID, blank-check, read/erase/write/verify round-trips byte-verified against a TL866A ground-truth dump; validation surfaced and fixed a T76 streamed-read misalignment (see KNOWN-BUGS). P2+ phases open.

- [x] **TUI long-name rendering: smarter ellipsizing + adaptive devices-pane width** — follow-up to the middle-ellipsize shipped in `d74be79`. **Tail-weighted split + quarter-width pane (clamp 26–44) shipped; token-boundary-aware splitting deferred** — reopen if rendering still reads awkwardly.
  - **Observed (v0.9.0, 26-col pane):** the even split (head gets +1) can amputate the trailing discriminator mid-token — `AUTOEMMC(ISP)_…(recommend)` rows render as `AUTOEMMC(IS…(recommend`, showing a fragment of `(recommended)` rather than the complete qualifier.
  - **Finding:** device names front-load family (`AUTOEMMC`, `W25Q`, `ACE24C02`) and back-load what actually distinguishes siblings — `@<package>` suffixes and `(<note>)` qualifiers like `(recommend)`/`(OTP)`. The tail is the higher-value side; the +1 head bias in `ellipsize()` is the wrong default at narrow widths.
  - **Data:** longest names in `infoic.xml` are exactly 39 chars (Micron `MT35X…(RWxxx-OPI)@BGA24` parts); typical `@PACKAGE` names run 18–28.
  - **Candidate fixes, in order of effort:**
    1. **Tail-weighted split** — give the tail ~2/3 of the keep budget instead of ~1/2, e.g. `AUTOEMMC…(recommend)`. One-line change to `ellipsize()`; unit tests already exist (`mod tests`, `main.rs`).
    2. **Token-boundary-aware split** — prefer cutting at `_`, `@`, `(`, or space so the ellipsis lands between tokens (`AUTOEMMC(ISP)_…(recommend)`). Still contained to `ellipsize()`; only worth it if plain tail-weighting still reads poorly on the real device list.
  - **Complementary: adaptive devices-pane width.** `main.rs` hardcodes `Length(26)` for DEVICES and `Length(34)` for LOG+ZIF; `Min(0)` hands all spare width to the center pane, so a maximized terminal leaves the results list exactly as starved as an 80-col one. Cheap fix: `dev_w = (area.width / 4).clamp(26, 44)` — 44 covers the 39-char max name + star + breathing room, and the cap keeps the center pane dominant. (Optional: modest bump to the right pane too, though the ZIF art is fixed-width so it benefits less.)
  - **Plan:** tune the split and widen the pane together on one `fix/` branch — they attack the same complaint from both sides. Revisit token-aware splitting only if the result still reads awkwardly.
  - **Status:** partially shipped — tail-weighted split + quarter-width adaptive pane (clamp 26–44) landed; token-boundary-aware splitting deferred. Baseline was `ellipsize()` + tests in `crates/minipro-tui/src/main.rs` (`d74be79`).

- [ ] **Design-system evaluation: Skeleton presets vs hand-rolled flat button styling** — the `preset-*` classes used across six components have been dead CSS since the GUI's first commit: Skeleton v3 ships presets in `optional/presets.css`, which requires an opt-in import this project never had, so `preset-filled-primary-500`/`preset-tonal` render nothing. The app's de facto button language evolved accidentally around their absence: invisible flat text at rest, a tinted pill (`hover:bg-primary-500/20`) on hover. It works and is uniform, but buttons have zero resting-state affordance and the hover classes have drifted across components. **Evaluate:** import `presets.css` and adopt the vocabulary properly — `preset-outlined`/`preset-tonal` preserve the flat aesthetic while adding a quiet resting state, and the handful of `preset-filled-primary-500` spots get reclassified (they were written intending solid fills) — versus formally keeping hand-rolled flat and stripping the dead classes so markup stops lying. The preset system's real advantages: one-token consistency (can't drift), theme-correct `light-dark()` mixing and contrast pairings for free, restyleable in one place. **Sequence before M8 of the custom-chip feature** — the vector-grid editor adds substantial new UI and should be built on the settled vocabulary. Includes retaking `docs/screenshots/` if resting appearance changes (see the screenshot-pipeline backlog item). Also decide then whether `import "presets.css"` stays — do not import it as a drive-by.
  - **Evaluation outcome (2026-12, experiment branch `experiment/presets-eval`):** DECIDED — adopt presets properly. A one-line import experiment (`@skeletonlabs/skeleton/optional/presets` — no `.css` suffix, wildcard export mapping) brought the dead classes alive unmodified, and side-by-side captures in both themes showed tonal resting states add clear affordance without clutter even in the dense panels. The audit found 32 dead preset usages across 6 components (27 `preset-tonal` dominant) plus 6 drifted hand-rolled hover variants — drift caused BY hand-rolling, which is the structural argument for the one-token vocabulary. The adoption pass: (1) keep the import; (2) reclassify deliberately by hierarchy — tonal for standard actions, filled-primary reserved for the one forward action per surface (e.g. `Create entry`), ghost for true tertiary spots — the naive experiment showed hierarchy is currently accidental (flat `Close` beside tonal siblings) because dead classes were sprinkled without rendering; (3) strip drifted `hover:bg-primary-500/20`-style classes in favor of the preset vocabulary; (4) retake affected screenshots. (5) apply the settled hierarchy conventions as acceptance criteria, inherited by M8 rather than re-litigated per component: tonal = standard actions; filled-primary = the ONE forward action per surface; ghost = true tertiary spots; dialog dismiss buttons live bottom-right, separated from commit actions (clustering discard beside commit invites the worst misclick — manager-style modals are not transactional dialogs); label dismissals `Close` for persistent surfaces, reserving `Cancel` for true pending transactions — mislabeled Cancel makes thoughtful users hesitate, wondering what gets rolled back. Note: the evaluation captures showed `Close` in the custom-chip modal already renders tonal once presets are live — its conspicuousness was a dead-CSS artifact, not a position problem.

- [ ] **Unify GUI/TUI favorites — shared file vs import/export** — the two frontends keep separate stores: GUI in `localStorage` (opaque to the TUI process), TUI in `favorites.txt` (`name<TAB>mfr` lines, per-user data dir, via `minipro_core::prefs`).
  - **Shared-file analysis (recorded 2026-12, decision deferred):** merging onto one file has real costs —
    1. *Concurrent writes / staleness* — the GUI holds favorites in a live store; a TUI edit while the GUI is open gets silently overwritten on the GUI's next toggle (last-writer-wins). Mitigations exist (mtime-check-before-write, file watching) but add machinery to both apps.
    2. *Schema ownership + version skew* — one file consumed by two apps that ship independently; every format change must stay back/forward compatible (tolerant parser, ignore unknown fields).
    3. *GUI migration* — moving off `localStorage` needs a one-time import on first launch plus new `invoke` commands; reads/writes should go through `minipro_core::prefs` so both apps share identical logic.
    4. *Atomic writes* — tmp+rename is already the invariant in `prefs::save_favorites`; keep it mandatory on both sides.
    5. *Corruption tolerance* — the parser already skips bad lines and must never fail hard on a hand-edited file.
  - **Interim candidate: favorites import/export.** Cheaper than a shared store and independently useful — backup/restore, moving favorites between machines, seeding a standard set on a bench or classroom of programmers. Export format = the existing `name<TAB>mfr` text so the file doubles as the future shared format; if a shared file ever ships, import/export becomes the GUI→file migration path anyway. Asymmetry worth noting: TUI favorites are *already* a plain file — copying `favorites.txt` into the per-user dir works today with zero code; the GUI's `localStorage` store is the side that's actually trapped.
  - **Scope if built:** Tauri `export_favorites`/`import_favorites` commands (JS sends the store contents; Rust reads/writes the text format via `prefs`); TUI import/export via path prompt or CLI-side flags. Merge semantics = union by name — never clobber existing entries silently. Availability rule unchanged (unresolvable favorites stay stored but hidden).
  - **Status:** deferred pending community demand — revisit when dual-UI users actually ask for it.

- [x] **Self-contained CLI/TUI downloads + friendlier missing-database error** — first-run UX for the standalone binaries
  - **Problem (real case, 2026-12):** a user who downloads `minipro-tui-windows-x86_64.exe` and runs it gets `Error: DeviceNotFound("cannot find database file 'infoic.xml'")` and is stuck — the message names no searched path, gives no remediation, and doesn't point at the README. Every standalone-binary first run is guaranteed to fail this way: no release artifact ships `infoic.xml`/`logicic.xml` (only `.deb`/`.rpm` and the GUI installer bundle them). The TUI is dead-on-arrival — it can't even draw without the device database.
  - **Two fixes, independently shippable:**
    1. **Error message reports the search** — `resolve_one()` (`database.rs`) should list the locations it tried plus remediation: place `infoic.xml`/`logicic.xml` next to the exe or in the per-user dir, pass `--infoic`, or set `MINIPRO_HOME`. One core fix covers CLI, TUI startup, and any GUI-invoked resolution path.
    2. **Bundle the database into the archives** — zero resolver code needed: the exe-dir search path already covers it, so XMLs at the archive root next to the binaries make unzip-and-run just work. Windows: replace the two loose `.exe` assets with a single `minipro-windows-x86_64.zip` containing both exes + `infoic.xml`/`logicic.xml` (keeping loose exes alongside the zip is the alternative, but two near-identical asset names is its own confusion). Unix: add the two XMLs to the existing tarballs — also fixes macOS, which has no packaged-db fallback. `.deb`/`.rpm` already install the DB to `/usr/share/minipro-rs/` — no change there.
  - **Constraints:**
    - `algorithm.xml` must **never** be bundled — XGecu-proprietary bitstreams, same IP posture as upstream (it's why `--download-algorithms` exists). T56/T76 users still run it once post-unzip; release notes should keep saying so.
    - `infoic.xml` is ~19 MB uncompressed — compressed it adds a few MB per artifact; acceptable.
    - Asset-name churn (dropping the loose Windows exes) must update `release.yml`, `.gitlab-ci.yml` link names, README download wording, and the release-notes footer in lockstep.
    - The README documents the zero-setup trick: CLI/TUI exes dropped into the GUI install dir reuse the installer's bundled DB via the exe-dir lookup (macOS via `Contents/MacOS` → `../Resources`). A hardcoded "is the GUI installed?" resolver fallback was considered and deferred — it bakes the product name into core and silently breaks if the user installs elsewhere.
  - ~~**Stretch (separate decision):** bundle CLI+TUI inside the GUI installer~~ — **shipped 2026-12, Windows installers only.** `build.rs` stages `target/release/minipro{,-tui}.exe` into `resources/bin/` (created unconditionally so the resources map never errors; missing exes skip silently — local builds without a prior root-workspace build still succeed), gated on `TARGET` containing `windows` so Unix bundles stay lean (`.deb`/`.rpm` CLI packages are the proper Linux delivery; an AppImage path would be a transient FUSE mount anyway). `tauri.conf.json` adds `"resources/bin/": ""` (dir-source → install root — verified via real NSIS silent-install: exes land beside `infoic.xml` at install root and `-l` resolves the DB via the exe-dir search from a foreign cwd). No `PATH` registration — users launch via full path; NSIS env-extension PATH edits were again judged not worth it.
  - **Priority: medium-high** — the first impression of every standalone-binary download is a cryptic crash; docs narrow the gap but can't rescue users who never reach the README.
  - **Status:** partially shipped. README "CLI and TUI setup" section shipped 2026-12 (cross-platform search-path table, exact error string for searchability, `--download-algorithms` pointer for T56/T76). Fix 1 (searched-paths error) shipped 2026-12: `resolve_one()` now emits a `searched:` listing via `outln!` (multi-line survives — the CLI's `{:?}` error print escapes newlines, so the listing rides stderr and the error stays single-line) plus a remediation hint naming the per-user dir and `--infoic`/`MINIPRO_HOME`. Optional-file lookups (`algorithm.xml`) stay quiet — `resolve_optional` got its own silent find so expected misses don't spam the listing. Fix 2 (archive bundling) shipped 2026-12, takes effect at the next tagged release: Unix tarballs get `infoic.xml`/`logicic.xml` at the package root, and Windows gains `minipro-cli-tui-windows-x86_64.zip` (both exes + both XMLs in one dir). Decision: the loose `.exe` assets were **kept** alongside the zip (the roadmap's "replace" option was rejected — existing asset-name links stay valid, and the new searched-paths error covers bare-exe downloaders). GitLab release gains links to the zip + Linux tarball (it builds no archives of its own — same GitHub-deferral pattern as the existing Windows/macOS links). Release-notes footer and README updated in lockstep. **Fix 3 (binary-embedded DB) shipped 2026-11:** gzipped `data/*.xml` snapshots are compiled into the binary behind `minipro-core`'s default-on `bundled-db` feature (~0.6 MB total) and used as the last-resort source in `DatabasePaths::resolve` — closing the residual hole archive-bundling couldn't cover: an exe separated from its files (`curl | run`, PATH drops, archive half-extraction). `DatabasePaths.infoic`/`.logicic` became the `DbSource::{Path,Embedded}` enum; `pin_contact_check`/`get_pin_map` take `&DbSource`; all ~40 call sites compile unchanged. Distro packaging opts out via `--no-default-features` (missing-file error + `/usr/share` search preserved). Drift guard: a unit test gunzips the committed `crates/minipro-core/embedded/*.gz` and byte-compares against `data/*.xml`.

- [x] **Firmware update: reject files whose family doesn't match the connected programmer** — **shipped 2026-11.** `detect_update_family(&[u8]) -> Option<UpdateFamily>` in `minipro-core::operations` sniffs the file before hardware is touched: the XGecu-family formats (II+/T48/T56/T76) are identified by the version-word tag at offset 0, and the magic-less TL866A/CS `update.dat` by its fixed 312,348-byte size. `firmware_update()` compares the detected family against `UpdateFamily::of_model(connected)` (TL866A+CS share one family — matching is family-level, not model-exact) and errors before the bootloader switch: "this file is T56 firmware (updateT56.dat), but the connected programmer is a TL866A — use update.dat instead". One gate covers both the CLI `-F` path and the GUI's `do_firmware_update` (both route through `operations::firmware_update`). Unrecognized files fall through to the per-model format validators as before.
  - **Priority: low-medium** — hardening/UX rather than safety: the failure is already safe (no brick path opens — validation precedes erase), this converts an opaque error into an instructive one and makes model-matching an explicit gate rather than an emergent property of file formats.
  - **Related:** the TUI has no firmware-update surface at all; if one is added it should share the same check.

- [x] **Publish `rar4` and `minipro-core` to crates.io** — **shipped 2026-11:** `rar4 0.1.1` and `minipro-core 0.13.1` are live (names claimed; `minipro`/`minipro-tui` remain unclaimed). First publish ran manually with a 24h env-var-only token, revoked after — procedure in `docs/RELEASE.md`. The decoder first shipped as `libarchive-rs 0.1.0/0.1.1`, then renamed to `rar4` — the `libarchive` name on crates.io implies full-library bindings, which this RAR4-only decoder is not; the yanked `libarchive-rs` name stays owned/dormant (crates.io names can't be released, only transferred). Same for `minipro-core 0.13.0` (yanked; its dep chain stopped resolving).
  - **Follow-on:** per-crate **Trusted Publishing** config on crates.io (GitLab, `arcturus8081/minipro-rs`, workflow `.gitlab-ci.yml`, env `release`) activates the tag-gated `publish:crates` CI job — OIDC exchange, no stored token. Enable crates.io's "trusted publishing only" mode on both crates after the first tag-driven publish verifies end-to-end.
  - **Notes:** `rar4` development lives in a separate private repo (vendored here as a snapshot — see its `AGENTS.md`); the published tarball carries only the package files, so the dev repo stays private. Optional future work: feature-gate `minipro-core`'s heavier deps (`ureq`, `nusb`, archive stack) for narrower consumers — only if asked.

- [x] **Volatile-SRAM awareness: standalone-read warning + powered SRAM test** — devices in XGecu's "(TEST)" SRAM class (`VOLATILE_SRAM_PROTOCOL_IDS` — `0x27`/`0x28`/`0x29` in INFOIC2PLUS/INFOICT76, `0xd0`/`0xd1`/`0xd2` in INFOIC/TL866A/CS — ~105 entries, including generics like `628512`) are volatile: every operation powers the chip fresh, so a standalone Read/Verify returns the power-on die signature, not stored data. This produced recurring false "reads return garbage" reports (AS6C4008 forum thread, 2026-11 — the reporter, on a T48, confirmed the per-op power cycle with a multimeter). Shipped scope:
  - **Warning:** on standalone Read/Verify for TEST-class devices (GUI read/verify panels — plus a Write-panel "keep Skip verify unchecked" note — CLI `-r`/`-m`, TUI Read/Verify). `(TEST)` device names get the "(RW) entry if the backup cell is live" pointer.
  - **SRAM test:** `operations::sram_test` runs five patterns (all-`0x00`, all-`0xFF`, `0x55`/`0xAA` checkerboards, address-as-data) as `write_chip_bytes` + `verify_chip_bytes` inside one powered transaction; GUI Diagnostics → SRAM Test (gated on `volatile_sram` — it overwrites the chip) and CLI `--sram-test` (standalone, exit 0/2). Exceeds a single write+verify: march-style patterns catch stuck cells, shorted data lines, address-decode faults. The CLI/GUI rejection on an `"(RW)"` entry points at the `"(TEST)"` entry for dead-battery testing.
  - **Write→verify repower fix:** the CLI `-w` path skips its upstream `end_transaction`/`begin_transaction` boundary for volatile-SRAM devices (it drops VCC and loses the data verify reads); GUI/TUI already verify powered. Recorded in KNOWN-BUGS.
  - **Detection:** the TEST class is **six** protocol IDs — the same capacity tiers encoded per database section (`0x27`–`0x29` INFOIC2PLUS/INFOICT76; `0xd0`–`0xd2` INFOIC/TL866A/CS). Checking only `0x29` missed every TL866A/CS SRAM and the smaller TEST tiers. `0x0e` (battery-backed "(RW)") and `0x2f` (`RAM36`) must NOT warn.
  - **Mechanics note:** `protocol_id` is forwarded verbatim to the programmer firmware (`pkt[1]` in the II+/T48 transaction setup); TEST-class reads already return real memory data (the die signature IS the readout), so no read-path bug — the (TEST)/(RW) split is XGecu usage bookkeeping at the database level.

- [x] **Batch / queue operations** — program multiple identical chips with the same firmware image
  - **Scope (initial):** same device, same file, repeated writes with verify. Covers 90%+ of batch use cases (classroom sets, bootloader burning, small production runs).
  - **Architecture designed for serial injection:** the batch loop includes a "patch buffer before write" hook where auto-incrementing serial numbers will plug in later, without restructuring the core logic.
  - **Implementation plan:**
    1. **CLI batch mode** — `minipro -p DEVICE -w file.bin --batch [--count N]`
       - Writes firmware, verifies, prints "Chip 1/N: PASS", waits for keypress (Enter to continue, Ctrl+C to abort)
       - If `--count` omitted, runs indefinitely until user aborts
       - Prints summary at end: total programmed, passes, failures
       - Core logic in `minipro-core::operations::batch_write` — reusable by GUI
       - `batch_write` takes a callback for: progress reporting, "ready for next chip" prompt, and buffer patching hook (for serial injection)
    2. **GUI batch mode** — "Batch Mode" toggle in operations panel
       - When enabled, Start button becomes "Start Batch"
       - After each successful write+verify, shows "Next Chip" button and progress counter ("3/50 completed")
       - Batch summary panel: pass/fail count, elapsed time, export log option
       - Reuses `batch_write` from `minipro-core` via Tauri command
    3. **Serial number injection (implemented):**
       - `--serial-start 1 --serial-addr 0x1FF0 --serial-width 4 [--serial-format bin|ascii|bcd]`
       - Patches buffer at target address before each write, increments after each successful write
       - GUI: collapsible "Serial Number" section in batch options
       - Device-specific: user specifies address manually (different chips store serials in different locations)
       - May include checksum byte option
       - Implemented as the "patch buffer before write" hook in `batch_write`
  - **Design decisions:**
    - Batch without serial numbers first: useful on its own, simpler to validate
    - Serial injection as optional layer: adds device-specific complexity (address, format, endianness, checksums) — better as a separate iteration
    - CLI first, then GUI: CLI is a linear loop with no UI paradigm change; GUI needs batch state management and "Next Chip" flow
    - Same device + same file only (initial): different devices/files is a production-line scenario, rare for hobbyist users
  - Status: CLI and GUI batch mode implemented. Serial number injection implemented (see below).

- [x] **Auto-incrementing serial number injection** — patch a unique serial into each chip during batch programming
  - **Problem:** Embedded products need unique serial numbers stored at a known address in flash/EEPROM. Without automation, the user must manually edit the firmware file between each chip — tedious and error-prone.
  - **Use case:** Manufacturer programming 1000 identical boards. Each chip gets the same firmware but a different serial number at a fixed address (e.g., `0x1FF0`).
  - **Architecture:** Plugs into the existing `on_patch_buffer` hook in `batch_write`. The buffer is re-read from the file before each chip, so the patch is always applied to a fresh copy — no need to undo the previous serial.
  - **Configuration:**
    - `--serial-start <VALUE>` — starting serial number (hex or decimal, e.g., `0x0001` or `1`)
    - `--serial-addr <OFFSET>` — target address in the chip's memory (hex, e.g., `0x1FF0`)
    - `--serial-width <N>` — byte width: 1, 2, 4, or 8 (default: 4)
    - `--serial-format <FORMAT>` — `bin` (raw binary), `ascii` (zero-padded decimal string), `bcd` (binary-coded decimal). Default: `bin`
    - `--serial-endian <ENDIAN>` — `little` or `big` (default: `little`). Only applies to `bin` format.
    - `--serial-step <N>` — increment per chip (default: 1). Allows skipping numbers (e.g., step=10 for batch-labeled units).
    - `--serial-checksum <TYPE>` — optional: `crc8`, `xor`, or `none` (default: `none`). Appends a checksum byte after the serial.
  - **CLI usage:**
    ```
    minipro -p AT28C256 -w firmware.bin --batch 50 \
      --serial-start 0x0001 --serial-addr 0x1FF0 --serial-width 4 \
      --serial-format bin --serial-endian little
    ```
    Output per chip: `Chip 1/50: PASS (serial 0x0001)`
  - **GUI usage:**
    - Collapsible "Serial Number" section in the batch options panel (only visible when Batch Mode is on)
    - Fields: Start, Address, Width (dropdown), Format (dropdown), Endian (dropdown), Step
    - Preview: shows "Chip 1: 0x0001 → bytes 01 00 00 00 at 0x1FF0" so user can verify before starting
    - Per-chip log shows the serial that was written
  - **Implementation plan:**
    1. **Core: `SerialConfig` struct and `patch_serial()` function in `minipro-core::batch`**
       - `SerialConfig` holds start, addr, width, format, endian, step, checksum type
       - `patch_serial(buf: &mut [u8], config: &SerialConfig, chip_number: usize)` writes the serial bytes at the configured address
       - Serial value for chip N = `start + (N-1) * step`
       - Format conversions:
         - `bin`: write value as N bytes in selected endianness
         - `ascii`: format as zero-padded decimal string (width = number of digits, not bytes), null-terminated
         - `bcd`: pack each decimal digit as 4-bit nibble
       - Checksum (if enabled): compute over serial bytes, append at `addr + width`
       - Bounds check: error if `addr + width + checksum_len > buf.len()`
    2. **CLI: add `--serial-*` flags, wire into `on_patch_buffer` callback**
       - Validate serial config before starting batch
       - Print serial value in per-chip output
    3. **GUI: add `serialConfig` parameter to `do_batch_write_chip` Tauri command**
       - Takes optional `SerialConfigDto` as additional parameter
       - When present, backend reads file into buffer, patches with `patch_serial()`, then uses `write_chip_bytes` + `verify_chip_bytes` (not file-based versions)
       - Keeps serial logic in Rust, testable, consistent with CLI
    4. **GUI: Serial Number section in batch panel**
       - Collapsible section, only visible when Batch Mode is on
       - 3-column field layout: Address | Start | Step / Format | Width | Endian / Checksum
       - Live preview shows serial range: "Chip 1 of 10: serial 1 → 10, 4 bytes at 0x1FF0" (bounded) or "Chip 1 (unlimited): serial 1, 2, 3, ..." (unlimited)
       - Validation: rejects empty address or invalid start value before starting batch
    5. **Tests: unit tests for `patch_serial()`**
       - Binary little-endian, binary big-endian, ASCII, BCD
       - Checksum types (crc8, xor)
       - Bounds checking (address out of range)
       - Multi-chip sequence (verify increment + step)
  - **Design decisions:**
    - Serial config is optional — batch works without it (already implemented)
    - Address is user-specified, not database-driven: different products store serials at different locations, even on the same chip type. No reliable way to auto-detect.
    - ASCII format uses decimal, not hex: matches typical product labeling (SN00001, not SN0x0001)
    - Checksum is optional and simple: CRC8 or XOR covers most use cases without over-engineering
    - Serial increments on chip number, not on success: if a chip fails and is retried, it gets the same serial (not the next one). This prevents serial gaps from failed chips.
    - GUI defaults: decimal start (1), empty address (required field), to match typical user expectations
  - **Edge cases handled:**
    - Address + width beyond buffer: `patch_serial()` validates and errors before writing
    - ASCII format with width > buffer space at address: caught by bounds validation
    - Verify after write: uses `verify_chip_bytes` against the patched buffer, not the original file
    - Serial overflow: if `start + (N-1) * step` exceeds the width's max value (e.g., 0xFFFF for 2-byte), `patch_serial()` returns an error. CLI checks via `check_overflow()` before starting the batch. GUI shows a red warning in the serial panel and blocks batch start.
  - **Edge cases not yet handled:**
    - None known.
  - Status: Implemented. Core `patch_serial()` with 18 unit tests, CLI `--serial-*` flags, GUI Serial Number section with live preview and validation.

- [x] **Native XGPro downloader — replaces `dump-alg-minipro.bash`** — generate `algorithm.xml` + `firmware-*.dat` in pure Rust, no bash/bsdtar/coreutils/wget
  - **Status (2026-11): COMPLETE.** `minipro-core::xgpro_fetch` + CLI `--download-algorithms`/`--output`/`--from-file`/`--xgpro-url` + Settings → Database "Download algorithm.xml + firmware…" button (progress, cancel, "Open folder" helper) all landed. Verified end-to-end: live download and `--from-file` both produce 354 T56 + 370 T76 CRC-verified algorithms and all 4 firmware images; MSRV 1.85 clean. The GUI firmware-update flow now auto-finds downloaded `firmware-<model>-*.dat` images (custom db dir + per-user dir) with installed-vs-file version notes; TL866A/CS get an explicit clone-brick warning. Per-user resolver dir landed earlier (`de56803`).
  - **Problem:** T56/T76 chip operations need `algorithm.xml` (FPGA bitstreams) and `minipro -F` needs `update*.dat` firmware images. Today both come only from upstream's `dump-alg-minipro.bash`, which requires bash, bsdtar, sha256sum, strings, base64, and wget/curl — so it **cannot run on Windows at all**, needs sudo for system dirs, and has a latent bug (`[ -n $USE_ROOT ]` is always true → always `sudo cp`s when an install dir is given). This is the biggest remaining gap for Windows users wanting full T56/T76 support.
  - **Verified approach (prototyped 2026-11):** the XGPro `.rar` downloads are a two-layer RAR5 matryoshka — outer RAR contains a single `*Setup.exe`, which is a WinRAR SFX (inner RAR5 begins at the `Rar!\x1a\x07\x01\x00` signature, e.g. offset 0x4e600). Only RAR5 decompression is needed, applied twice; no NSIS/zip. `rar-codec` 0.1.2 (pure Rust, zero deps, Apache-2.0, `#![forbid(unsafe_code)]`, oracle-tested vs real UnRAR) extracted **both** real archives end-to-end: V1304 → 33.7 MB exe → 584 entries incl. 354 `algorithm/*.alg` + `updateII.dat`/`UpdateT48.dat`/`updateT56.dat`; T76 V1319 → 69.3 MB exe → 624 entries incl. 370 `algoT76/*.alg` (all extracted, 0 failures) + `UpdateT76.Dat`. Naming confirmed: 356/370 T76 files use the `T7_` prefix (stripped → `SPI25F10`, matching lookup names); `T76_*` vga/uart utils and `Test*` pass through unstripped — strip **only** `T7_`, never `T76_`.
  - **Implementation plan:**
    1. **Core: `minipro-core::xgpro_fetch` module** — constants (URLs, SHA-256s, firmware name/type/version table, `.alg` layout offsets) + pipeline:
       - `download(url) -> Vec<u8>` via `ureq` + rustls, with a `Fn(DownloadProgress)` callback; honor `Proxy::try_from_env()`.
       - `unwrap_sfx_rar(bytes) -> rar members`: `Archive::open`, find `.exe` member, extract, scan for `Rar!\x1a\x07`, `Archive::open` again — all in memory (~65 MB peak; exe never hits disk, which also avoids antivirus scanning of a foreign PE).
       - `build_xml(t56, t76) -> String`: for each `.alg`, name = stem (T76 additionally strips `T7_` prefix); desc = T56 bytes-to-first-NUL / T76 GNU-strings emulation (printable runs ≥4 over `data[16..4096]`, newline-joined); bitstream = gzip+base64 of `data[544..]` (T56, level 9) or `data[4..12] ++ data[4096..]` (T76, level 6); `String::from_utf8_lossy` + XML-escape on desc (upstream emits raw bytes → can produce invalid XML; deliberate improvement, bitstreams byte-identical after decode).
       - `verify_xml()`: re-parse generated XML and run every bitstream through the existing `decode_bitstream` + CRC32 — a self-check the bash script lacks.
       - `write_outputs(dir)`: `algorithm.xml` + `firmware-<type>-<ver>.dat` renames, atomic temp-file-then-rename, sorted deterministic output. Overwrites an existing `algorithm.xml` silently (it's regenerable) and always prints the absolute path written. Firmware name→type→version table + source-archive mapping is version-locked constants (script parity: 3 files from V1304, `UpdateT76.Dat` from V1319); a later iteration could derive the version from inside the `.dat` instead of hardcoding.
    2. **Resolver: per-user data dir in `resolve_one()`** — insert between `MINIPRO_HOME` and the system dirs: `%LOCALAPPDATA%\minipro-rs` (Windows), `${XDG_DATA_HOME:-~/.local/share}/minipro-rs` (Linux/BSD), `~/Library/Application Support/minipro-rs` (macOS). Hand-rolled `#[cfg]` fn matching existing style (no `dirs` dep). User dir outranks system dirs (XDG convention); search order becomes: override → cwd → exe dir → macOS resources → repo `data/` → `MINIPRO_HOME` → **per-user dir** → system dirs → C-minipro fallback. Benefits `infoic.xml`/`logicic.xml` overrides too; zero regression risk (dir never existed before).
    3. **CLI:** `--download-algorithms` flag + `--output DIR` override + `--from-file PATH` (process a local `.rar`, SFX `.exe`, or bare inner RAR — auto-detect by scanning for the `Rar!\x1a\x07` signature — offline use, CI, mirrors) + optional `--xgpro-url` (hidden, for mirror/version bumps). Explicit connect/read timeouts on ureq; progress dots like the script; prints resulting paths. Does NOT connect to a programmer.
    4. **GUI:** Settings → Database "Download algorithm.xml…" button. Tauri command streams progress over the existing `Channel` pattern (download %, extract, verify stages); cancel = drop the channel; `spawn_blocking` for CPU-bound decompression; on success shows path + "reconnect programmer to apply" note (matches documented algorithm-path caching caveat). **Stretch:** also surface a "Download now" action inline where users actually hit the wall — when a T56/T76 connects with `algorithm.xml` missing, or when an op fails on algorithm lookup — rather than only in Settings.
    5. **Tests:** `rar-codec`'s `ArchiveBuilder` writes store-method RARs → build a nested rar→exe→rar fixture in-test for a fully offline integration test of `unwrap_sfx_rar` + `build_xml`; unit tests for strings emulation, offsets, name munging, XML output vs upstream fixture; one `#[ignore]`d live-network test (95 MB download — CI compute conservation). **All fixtures synthetic** — never commit real `.alg`/bitstream/firmware bytes (same IP constraint that keeps `algorithm.xml` out of releases).
    6. **Docs:** README T56/T76 section + custom-database section, `gui/README.md` feature table, `CHANGELOG.md` `[Unreleased]`, man page (`--generate-man` source), AGENTS.md feature-internals pointer if a `docs/ALGO-DOWNLOAD-INTERNALS.md` is warranted.
  - **Cross-platform implications:**
    - **Windows:** the headline win — script can't run there; native binary makes T56/T76 first-class. Per-user dir avoids UAC entirely (`%PROGRAMDATA%` needs admin). Never writing the foreign `.exe` to disk sidesteps SmartScreen/AV heuristics.
    - **Linux:** `XDG_DATA_HOME` respected; no more sudo/`libarchive-tools`/`bsdtar` dependency for package users. **sudo footgun:** users habitually `sudo minipro` when udev rules aren't installed — `sudo --download-algorithms` would write to `/root/.local/share` and be invisible to normal runs. Mitigate: detect `SUDO_UID`/`SUDO_USER` and resolve to the invoking user's data dir, or at minimum warn + print the absolute output path.
    - **macOS:** `~/Library/Application Support` convention; downloaded data files don't get `com.apple.quarantine` (only apps do); no sandbox (not App Store distributed) — and if ever sandboxed, `$HOME` already resolves to the container so the hand-rolled path still lands correctly.
    - **HOME/XDG unset** (systemd units, cron, minimal envs): resolve the per-user dir via `getpwuid` fallback or skip gracefully — `std::env::home_dir()` is only un-deprecated in Rust 1.86 (> MSRV 1.85), so it can't be used; hand-roll env reading or take the `dirs` dep (handles passwd fallback for us).
    - **TLS interception:** corporate MITM proxies need the proxy CA — prefer `rustls-native-certs` (reads OS store) or `rustls-platform-verifier` over bundled `webpki-roots` alone; plain `webpki-roots` breaks on intercepted networks.
    - **TLS:** `ureq` + `rustls` = no OpenSSL anywhere → uniform behavior and easy musl/static builds; env-proxy support via `Proxy::try_from_env()` for corporate networks.
    - **Network reachability:** GitHub raw can be slow/blocked in some regions (XGecu is Chinese; large user base there) — `--from-file` + `--xgpro-url` cover mirrors/offline.
    - **Filenames:** inner-RAR members use `/` separators and mixed case (`UpdateT76.Dat` vs `updateT56.dat`) — match case-insensitively, normalize via `Path`; output names are ASCII-safe.
    - **Encoding:** `.alg` descriptions may contain non-UTF-8 bytes — `from_utf8_lossy` produces *more* valid XML than upstream (documented divergence).
    - **Line endings:** write `\n` only on all platforms for byte-stable output.
    - **MSRV:** root workspace is 1.85 (CI `msrv` job); `rar-codec`/`ureq` must compile there — verify with `rustup run 1.85 cargo check` during implementation; fallback is MSRV bump per `docs/RELEASE.md` (heavier, avoid if possible).
    - **License audit:** all new deps must pass `cargo deny` (deny.toml allow-list) — `rar-codec` Apache-2.0, `ureq` MIT/Apache-2.0, `sha2` MIT/Apache all clean. `unrar-rs` (non-standard license) rejected for this reason.
    - **Lockfiles:** run `cargo generate-lockfile` and commit `Cargo.lock` + `gui/src-tauri/Cargo.lock` (CI uses `--locked`).
  - **Design decisions:**
    - **IP posture (same as upstream script):** `algorithm.xml` + `firmware-*.dat` are XGecu-proprietary — fetched at runtime from the official mirror, never shipped, never committed. `.gitignore` gains `algorithm.xml`, `firmware-*.dat`, `*.rar` (an `--output .` run inside the repo must not leak them into a commit). Test fixtures are fabricated bytes only.
    - **Land as two commits/PRs:** the `resolve_one()` per-user-dir change is independently useful (custom db dirs, future features) — reviewable on its own before the downloader.
    - **Connected-programmer awareness (informational only):** if a programmer is connected, after download report its model's *current* firmware vs the bundled `.dat` version and point at the existing `-F` / Diagnostics flow. **Never auto-nag, never auto-flash:** (a) version strings are `{hw}.{major}.{minor}` where T48/T56/T76 hardcode hw to `00` and filenames carry XGecu product-line labels — so prefix comparisons are misleading and the real cross-model guard is the `0xf0xx`/`0x5600` family magic checked before any USB write (see `docs/FIRMWARE-FORMATS.md`); (b) the bundled image can be *older* than installed firmware (XGecu also pushes firmware OTA); (c) firmware update is our one brick-risk operation — explicit opt-in every time, same-model only.
    - In-memory pipeline: peak RAM ~65 MB (two RARs processed sequentially) — fine for a desktop tool; streaming extraction possible later if needed.
    - `--from-file` exists from day one: needed for testing AND users who can't reach GitHub.
    - Firmware `.dat` extraction kept (script parity) — files already in the archive; skipping means re-downloading 95 MB later for `minipro -F`.
    - Downloaded RARs cached under `<per-user-dir>/cache/` so re-runs skip the network (mirrors the script's "already in workdir" path).
    - Sort `.alg` entries by name — deterministic output (shell glob order is locale-dependent anyway).
    - `rar-codec` caveat: published 2026-11-01 (brand new, pre-1.0). Verified against both real archives today (354 + 370 algs, 100% decode), but: (a) doesn't implement "RAR 7.x" compression v1 — current archives are v0; the SHA-256 gate fails loudly if XGecu repacks; (b) pin the version in Cargo.toml/lockfile against API churn; (c) escape hatch if it rots = `compress-tools` (libarchive binding — a C dep, works everywhere, mirrors bsdtar exactly).
  - **Edge cases:**
    - Outer RAR contains a `QO` archive-comment service record — ignore non-`.exe` members.
    - `tail -c +N` is 1-indexed in the script: offsets are `data[544..]`, `data[16..4096]`, `data[4..12]`, `data[4096..]` — verify against upstream `algorithm.xml` golden.
    - gzip bytes differ from GNU gzip (impl difference, same level) — irrelevant: consumers gunzip + CRC32.
    - Partial/failed downloads: temp file + SHA-256 check before use; delete on mismatch.
    - T76 `strings` step: GNU strings default is ≥4 printable chars; replicate exactly or desc text diverges (bitstreams unaffected either way).
    - T56 `read -d ""` quirks: bash `read` without `-r` eats backslashes and strips leading/trailing IFS whitespace; no-NUL file → desc = entire file. Replicate or document divergence — probably never triggers in practice.
    - `.alg` count is version-locked (354/370 today) — decode-all + ≥1 presence is the gate; count drift is a warning, never a hard fail (XGecu adds algorithms between releases).
    - **TL866A/CS firmware — initially rejected, then shipped:** the only official source is the legacy MiniPro installers; their inner archives are **RAR4**, which `rar-codec` cannot parse. The vendored `rar4` RAR4 decoder removed that blocker: the downloader now also fetches the two pinned MiniPro installers and produces `firmware-TL866A-03.2.85.dat` (MiniPro 6.82) and `firmware-TL866A-03.2.86.dat` (MiniPro 6.85). Both versions are always provided rather than a "latest" — 03.2.86 carries reported anti-clone serial checks that can brick counterfeit units (MiniPro ≥6.82 firmware disables boot mode on detected clones), so 03.2.85 is the safer choice for unknown provenance and the 03.2.86 image warns at extract and at flash time. No vendor payload is certified as clone-safe; one `update.dat` serves TL866A and TL866CS both (dual A/CS payloads inside).
  - Status: **implemented** — shipped scope recorded in the status line at the top of this item; additionally the TL866A/CS RAR4 path via vendored `rar4` (see previous bullet). Prototype-era verification held: 354 T56 + 370 T76 CRC-verified `.alg`s + all firmware images; MSRV 1.85 clean.
- [ ] **Fuzz/property-test the file-input surface** — the app ingests user-supplied
  files at several points (firmware images, reference files, `.dat` updates,
  fetched XGecu archives), and `rar4` is a published decoder crate where fuzz
  coverage is expected practice. Scoped in three tiers:
  1. `cargo-fuzz` coverage-guided harness on `rar4` decompression — the deep
     target: complex bit-manipulation state machine, arbitrary input bytes,
     external consumers.
  2. Cheap no-panic property tests (`arbitrary` bytes → parser must return
     `Result`, never panic) for `ihex`/`srec`/`jedec`, the `update.dat` family
     parsers, and `xgpro_fetch` inner-archive unwrapping. A panic mid-write
     leaves an erased chip — worse than a normal app crash.
  3. Committed fuzz corpus replayed in CI as a regression gate (bounded runs,
     not long fuzz sessions).
  Honest caveat recorded so expectations stay calibrated: fuzzing catches
  crashes/OOB/timeouts — it would not have caught the `.HEX` case-sensitivity
  bug (a logic error, not a crash). Complements tests; doesn't replace them.
- [ ] **Snapshot/prerelease builds for early testers** — releases today are
  tag-triggered only, so forum users and early adopters can only test `main`
  by building from source. A scheduled or manually-triggered CI job
  publishing a marked GitHub *prerelease* (nightly/weekly cadence) would
  give "soak" real coverage — exercised paths instead of elapsed time —
  at small CI cost. Pairs naturally with hardware-risky changes: ship a
  snapshot, ask reporters to validate before tagging.
- [ ] **Bipolar PROM / mask-ROM read path (`custom_protocol`)** — port
  upstream `prom.c` + `bitbang.c`: a 13-entry `prom_table` (plus the
  2-entry `mask_prom_table` for HN43128P/2316) describing GND/VCC/data/
  address/CE pin lists per PROM `variant` type, `prom_init` /
  `prom_read` / `prom_terminate`, and a `flags.custom_protocol` branch
  in `read_chip_buffer`. All 82Sxxx/74Sxxx PROMs and the D2364C mask
  ROM are read-only by design (`write_buffer_size="0x00"` in the DB —
  fuse-blowing needs high-current pulses no programmer in the family
  can source).
  - **Status: code-complete for all supported models** —
    `minipro_core::prom` carries both tables plus the init/read/
    terminate flow, dispatched through the protocol trait on TL866A/CS
    (latch-based `SET_LATCH` drivers + `ZIF_TABLE` remap), TL866II+, and
    T48 (native 56-driver pin control — its pull-resistor / SET_OUT /
    bit-packed protocol is not II+-shaped). PROM entries are
    `MP_READ_ONLY` at parse; T56/T76 and non-PROM `custom_protocol`
    devices fail cleanly at `begin_transaction`. Empty-socket reads
    verified on a real T48. Remaining: real-part validation below.
  - **Scope is model-capped by upstream itself:** the path needs the
    `set_zif_direction`/`set_zif_state`/`set_pin_drivers`/`set_voltages`
    vtable primitives, which upstream wires only for TL866A/CS,
    TL866II+, and T48. T56 routes `custom_protocol` to `bb_*` but
    registers no primitives ("not implemented" if reached); T76 has
    neither primitives nor any `custom_protocol` entries in INFOICT76.
    See `docs/KNOWN-BUGS.md` for the full matrix.
  - **Effective initial scope: TL866II+ and T48** — our `set_zif_*`
    implementations already exist in `tl866iiplus.rs` (shared II+/T48
    protocol) for the pin-contact test, so the lift is the prom.c
    table/port plus the dispatch hook, not protocol RE. TL866A/CS is a
    follow-on: upstream has the primitives but `tl866a.rs` doesn't yet.
  - **Independent of the "T56/T76 ZIF pin control" parity item** — that
    one covers the models PROMs can't support; PROM's models already
    have their primitives.
  - **Validation:** 82S123/82S129 class parts (~$2–5, already in the
    `docs/EPROM-VALIDATION-CHIPS.md` shopping list) on a real T48;
    D2364C read on a socketed C64 KERNAL or equivalent. Negative tests:
    T56 selection should report the model as unsupported, T76 should
    report the device as absent — matching upstream behavior exactly.
  - Rank below the eMMC/NAND parity items: genuine gap but read-only,
    niche vintage use.

- [ ] **Agent-driven screenshot capture pipeline** — semi-automated
  refresh of `docs/screenshots/` PNGs, serving the RELEASE.md step-5
  version sweep and the AGENTS.md per-change retake rule.
  **Partially landed:** the "piloted" mode below is now formalized as
  the capture protocol in `docs/SCREENSHOTS.md` — division of labor,
  staging-dir pipeline, `scripts/process-screenshot.ps1` (chrome crop +
  metadata scrub), and per-shot scene recipes kept in-repo (superseding
  the earlier local-only assumption — nothing in them is sensitive, and
  in-repo is where agents actually find them). Remaining backlog scope
  is the automation upgrade path: preconditioning, settings seeding,
  CDP/PTY driving, pixel-exact capture.
  - **Constraint:** simulation can't substitute —
    `MINIPRO_SIMULATE_PROGRAMMER` reports serial `SIM`/firmware `sim`
    and chip ops fail outright, so a real programmer + a seated chip is
    required. Physically inserting the chip and connecting the
    programmer is the only unavoidable human step.
  - **Automatable pieces:** chip preconditioning via a CLI read
    (verifies seating + CRC against the recipe); GUI state via
    `settings.json` seeding (theme, mask + canonical fake, font size,
    entropy, panel percents); TUI driving via PTY keystrokes (fully
    keyboard-driven); GUI driving via WebView2 CDP
    (`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port`)
    or plain input automation; PowerShell `MoveWindow` + `PrintWindow`
    for exact-dimension capture; agent visually verifies each PNG (the
    serial-check rule) before committing.
  - **Phasing:** "piloted" mode first — agent seeds/launches/positions
    and captures while the user clicks through ops; full auto
    (CDP-driven GUI + PTY-driven TUI) as the upgrade path.
  - **Open unknowns:** DPI scaling vs pixel-exact dims, focus handling
    during capture, CDP attach reliability, waiting on log-line state
    before capture.
  - **Priority: low** — 4 shots per release is ~10–15 min of manual
    work; justified mainly if the per-change retake rule becomes
    routine.

- [x] **Insert file into the hex buffer at an offset** — splice a binary file, or a chosen range of one, into the loaded buffer at a chosen chip address
  - **Motivation:** the recurring pattern in ROM development is small-patch-on-golden-image: a handful of bytes at a fixed address inside a known-good image — NOP-ing a branch in a firmware workaround, patching a checksum, serial, or configuration block, fixing up a driver behavior check — none of which justifies rebuilding the image externally. Embedded production workflows add the multi-region variant: bootloader at one base, application at another, per-unit data at the tail. XGPro's own file-load dialog offers placement controls in this family, so partial-image authoring is vendor parity rather than novelty; our only in-app path today is hand-editing bytes or pre-merging files with external tools.
  - **Design:** GUI-first, through the existing hex buffer — and this is the important architectural point: no new write-path logic is needed. An "Insert file at offset…" action in the hex viewer takes buffer (chip) address, optional start-in-file, and optional length, and lands the splice **as pending edits** — visually distinguished in the viewer, undoable, diffable against the chip, and flowing into the existing write-from-buffer path unchanged. Composition over new machinery. Restrict explicit placement to binary files: Intel HEX/SREC carry embedded addresses, so explicit-offset semantics would be ambiguous for them.
  - **Interactions to pin down during implementation:** placed range exceeding the buffer (error rather than silent extension — the buffer is chip-shaped, and an oversized placement is almost certainly an addressing mistake); collision with existing pending edits in the same range; confirm the write-time size-mismatch policy applies unchanged downstream.
  - **Deferred sub-questions — evaluate on evidence, do not build preemptively:**
    - *One-click read-modify-write* ("keep the chip's contents outside the placed range"): already composable today as read-into-buffer → insert → write; a dedicated merge action is convenience, not capability. If built, verify-scoping and blank-skip interactions need care.
    - *Write-once-media validation:* on UV EPROMs and OTP parts a patch is only physically meaningful when it exclusively clears bits (1→0); validating and refusing otherwise is a nice guardrail but niche.
    - *CLI placement flags* (`--offset`/`--file-offset`/`--length`) for scripted multi-region flashing: an independent decision serving the production-scripting use case — CLI users can assemble images with standard tools today, so the value is guardrails and convenience. Revisit if scripting users ask.
  - **Verification:** unit tests for range arithmetic and overflow/format rejection; GUI verification that a splice renders as pending edits, survives undo, diffs correctly against a chip read, and writes through the buffer path; confirm Intel HEX/SREC inputs are refused with a clear reason.
  - **Status (2026-12):** implemented per the compositional design — the splice lands as pending edits through a new transactioned batch-edit path in the hex store (one Ctrl+Z reverts the whole splice, colliding prior edits restored on undo). Range arithmetic is pure and vitest-covered (`hexSplice.ts`); placement past the buffer end and file ranges past the file end are refused with explanatory text; hex/srec/mot/jed inputs refused at browse time. The dialog validates live with a concrete summary before committing. Design contract in `docs/GUI-INTERNALS.md` "Insert file at offset". The deferred sub-questions (one-click read-modify-write, write-once-media validation, CLI placement flags) remain deferred — revisit on user evidence.
  - **Priority: medium** — vendor-parity gap with an unusually clean compositional implementation path; the buffer/pending-edit architecture does most of the work already.

- [x] **Interpretive diff diagnostics** — analyze mismatch patterns in the hex-viewer diff and report likely causes, not just byte positions
  - **Motivation:** the smart diff shows *where* bytes differ but not *why*, and several recurrent flashing-workflow failure modes have crisp signatures that users currently re-derive by eyeballing red rows: an image built for the wrong base address (the file's content appears in the chip displaced to another offset), a byte-lane mix-up in interleaved ROM pairs (mismatches confined to even or odd addresses), and the trivial-but-common chip that reads back uniformly blank. Diagnosis is mechanical once the mismatch distribution is in hand — so the tool should do it.
  - **Scope:** a post-diff analysis pass over data the diff already computes: (1) shift detection — search the file's content (or a representative sample) at other offsets in the compared data and report the displacement when found; (2) lane detection — report when mismatches are confined to one byte lane; (3) blank detection — report when the chip side is uniform fill value. Surface results as one-line hint banners in the diff view. Pure functions over in-memory data — no hardware interaction, trivially unit-testable, no persistence.
  - **Verification:** synthetic fixtures per pattern plus negative controls — random corruption must *not* produce a shift or lane verdict, and partial matches must not over-report. Guard against pathological cost on large buffers (sampled rather than exhaustive shift search).
  - **Priority: low-medium** — small self-contained analysis layer with outsized diagnostic leverage; the kind of feature that converts a forum support thread into a one-line answer.
  - **Status (2026-12):** implemented in `crates/minipro-core/src/diff.rs` (`analyze_diff`, attached to every `DiffResult`) — analysis lives in core rather than the frontend because both full buffers exist together only inside the diff computation, so the CLI `--diff` report shares the same hint wording as the GUI banners. Shift detection uses unique-occurrence needle voting with strict-majority plus zero-suppression rules; lane requires ≥ 8 diffs at 95% confinement; blank states whole-buffer uniformity as a fact. GUI renders one amber banner per hint below the compare status plus a terminal-log line; all negative controls (random corruption, sparse in-place corruption, repetitive data, mixed lanes, sub-threshold counts) are unit-tested to stay silent. Design details in `docs/GUI-INTERNALS.md` "Interpretive diff diagnostics".

- [ ] **Byte-lane split/join utilities** — deinterleave ROM images into per-chip lane files for wide memory boards, and reassemble them
  - **Motivation:** vintage boards commonly wire byte-wide ROM chips in parallel to form 16- or 32-bit buses, so flashing a replacement set requires splitting the image into per-lane files (HI/LO for 16-bit, four lanes for 32-bit) — and the reverse when reassembling dumps. Repeat-to-fill semantics matter because board upper-address-line strapping varies: a smaller image repeated to fill the chip programs correctly regardless of how the unused lines are tied. Users currently do this with dd one-liners, hex editors, or ad-hoc scripts.
  - **Scope:** pure transformation functions in `minipro-core` (split N-way with a documented lane-order convention, join, repeat-to-fill — unit-testable, no hardware); exposure as a buffer/file utility in the GUI, CLI optional. Document the chosen endianness convention (big-endian lane order is the common case for the 68k-era boards that dominate this workflow); add variants only if users ask.
  - **Verification:** round-trip unit tests (split → join is identity), lane-order fixtures, repeat-to-fill edge cases (non-power-of-two repeats must error, not truncate).
  - **Priority: low** — self-contained and real but niche; candidate for batching with other buffer utilities rather than a dedicated cycle.

- [ ] **Job/workflow presets (device + flags + file bundles)** — **evaluated 2026-12, declined for now** — documented here so the question doesn't get re-litigated without new evidence
  - **What was evaluated:** persisted named bundles binding a device selection, operation flags, voltage overrides, and associated file lists — the "production job" concept offered by some programmer frontends aimed at repetitive flashing of a fixed part set.
  - **Why declined:** (1) *Coverage overlap* — the device-recall half is already served by model-filtered favorites, and the file-recall half is mostly served by a recent-files list, which carries no schema burden and degrades gracefully. (2) *Permanent schema-drift cost* — a persisted bundle references device names (which differ across programmer families and shift with database refreshes), file paths (which move), and flag/voltage fields (which evolve); shipping it means committing to versioned schemas, migrations, and staleness detection indefinitely. Evidence from the field is unambiguous: tools in this space ship staleness machinery — moved-file warnings, modification-time display — almost immediately, because even the simplest file-path schema rots in practice. That is maintenance surface purchased for a convenience feature. (3) *The forgotten-bypass failure mode* — a persisted override flag (skip-ID, ignore-pin-check, voltage override) silently outlives the circumstance that justified it, degrading every later session invisibly; the wrong-flags-remembered hazard is worse than the re-click cost it saves.
  - **Revisit triggers:** multiple independent user requests; evidence that production-flashing workflows aren't adequately served by favorites + recents + batch mode. If ever revisited: versioned schema from day one, per-device scoping, and bypass-class flags either never persisted or surfaced loudly at every session start.
