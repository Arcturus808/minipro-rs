# Screenshot capture protocol

How screenshots in `docs/screenshots/` get retaken: the division of labor,
the pipeline, and the scene recipe for every committed capture. Read this
before retaking or adding any screenshot.

The AGENTS.md doc-sync rule says WHEN to retake (a committed surface changed
visibly). This doc says HOW. RELEASE.md item 5 points here for release-prep
freshness passes.

## Why a human is always in the loop — structurally, not incidentally

Faithful captures require real hardware. Simulation mode is not a substitute:
it shows the amber "simulated" badge and synthetic operation results, so a
simulated capture misrepresents the product. Real hardware means someone must
physically plug in the programmer, seat the correct chip in the ZIF, and —
for failure-state captures — deliberately mis-seat it. The agent can launch
every frontend but cannot click inside the GUI, so scene composition (device
selection, running operations, theme switching, window sizing) is also human
work. If hardware is unavailable, defer the retake; never fake it.

## Division of labor

**The agent orchestrates everything preparatory and downstream:**

- Works out which shots need retaking and reads the scene recipes below
- Checks binary freshness BEFORE any capture session (root CLI/TUI release
  exes are rebuilt rarely and can predate features the shot must show —
  check timestamps, rebuild with `cargo build --release` when stale; the GUI
  exe is rebuilt often enough that this rarely applies to it)
- Reads the real programmer serial via CLI first, unmasked, before any
  masking is enabled — the post-capture verification is a string match
  against this value, not a guess
- Verifies simulation mode is OFF in the profile being captured
- Launches frontends with the correct environment (see Constraints)
- Sequences the session around the exclusive USB claim (see Constraints)
- Creates the staging directory and tells the user exactly where to save
- Hands the user numbered scene recipes, one per shot, in capture order
- Runs `scripts/process-screenshot.ps1` over the staged files, renames the
  outputs into `docs/screenshots/`, and cleans up staging afterward
- Views every final PNG before committing — confirms the mask (string match
  against the real serial read earlier) and correct composition/cropping

**The user executes only what structurally requires a human:**

- Physical hardware: connect the programmer, seat (or deliberately mis-seat)
  the chip
- Driving the UI per the agent's recipes: select devices, enable options,
  run operations, switch themes, size windows
- Capturing the pixels with their own screenshot tool, saving into the
  staging directory

## The pipeline

1. **Staging.** The agent creates a scratch directory OUTSIDE the repo
   (e.g. `%TEMP%\minipro-shots`) and tells the user the path. Raw captures
   never go directly into `docs/screenshots/` — the repo tree only ever
   receives verified, masked, processed finals. Filenames don't matter;
   the capture tool's defaults are fine.

2. **Capture in recipe order.** The agent lists scenes in a numbered order;
   capture in that order. Order is only a correlation hint, though —
   out-of-order or wrongly-named captures are recoverable because the agent
   visually identifies scenes by content (theme, frontend, and screen are
   unambiguous). Duplicate takes of the same scene: newest wins unless the
   agent judges otherwise and asks.

3. **Processing.** Every staged file goes through
   `scripts/process-screenshot.ps1` — ONE entry point for both operations:

   ```
   powershell -NoProfile -ExecutionPolicy Bypass -Command "& '<repo>\scripts\process-screenshot.ps1' '<file>' ..."
   ```

   - Terminal captures (TUI/CLI full-window): pass `-Crop` — strips the
     emulator tab strip / title bar, auto-detected per image. Do NOT pass
     `-Crop` for GUI captures: their window title bar triggers the same
     detector and is part of the intended composition.
   - Every file (cropped or not) is metadata-scrubbed: non-whitelisted PNG
     chunks (tEXt/eXIf/tIME — capture time, tool names, potentially worse)
     are stripped byte-for-byte; image data is provably untouched. Git only
     commits file content, but the embedded chunks ARE content — scrubbing
     is what closes that hole. Scrubbing is unconditional so it can't be
     forgotten.

   Invoke with `-Command "& ..."` exactly as shown — `powershell -File`
   silently misbinds array parameters (the script runs but processes
   nothing). Never hardcode chrome pixel counts: the height varies with
   font/zoom/DPI/terminal version, which is exactly what the auto-detection
   exists to absorb.

4. **Verification — mandatory, per file.** View the processed PNG:
   - the serial shown must be the canonical fake `K7M4Q9X2T6V8P3R5W1Z0HABC`
     wherever a serial is in frame (string-match against the real serial
     read in advance — it must NOT appear)
   - no machine paths or usernames anywhere in frame — the publishing-hygiene
     rule applies to pixels too. GUI surfaces that display file paths are
     the hazard (the custom-chip editor shows its overlay path, though
     home-abbreviated since v0.15.0 dev); a raw `C:\Users\<name>` or
     `/home/<name>` in frame fails verification
   - cropping correct (chrome gone, no content eaten — remember the
     no-crop-on-GUI rule)
   - composition matches the recipe

5. **Rename and install.** Processed outputs are renamed to their target
   names and moved into `docs/screenshots/`, replacing predecessors. Commit
   in the same branch as the change that triggered the retake.

## Constraints and gotchas

- **Exclusive USB claim.** Only one frontend can hold the programmer at a
  time. Sequence sessions GUI-first, then close the GUI fully before
  launching the TUI/CLI (closing also matters because Windows can't
  overwrite or correctly talk to a running process).
- **TUI serial masking needs the env var INSIDE the console process.**
  `Start-Process` with a modified parent environment does NOT reliably
  propagate. What works: write a small batch file that
  `set MINIPRO_SERIAL_OVERRIDE=K7M4Q9X2T6V8P3R5W1Z0HABC` and then launches
  `minipro-tui.exe`, and start that — the variable is then set in the very
  console process hosting the TUI. Verify the title bar before capturing;
  if it shows the real serial, stop.
- **Verify the serial-override actually took effect via CLI first**
  (`minipro --info` with the env var set shows the fake serial) — cheap
  definitive test before investing in scene composition. The same command
  without the override is how you read the real serial for the
  verification string-match.
- **GUI masking is a setting** (Settings → Privacy → Mask serial number) —
  check it's on and set to the canonical fake in the real profile before
  capturing.
- **Light before dark or vice versa doesn't matter — same session does.**
  Theme pairs should be the same composed scene, so capture them back to
  back without rearranging anything.

## Scene recipes

Compositions below describe the current committed shots. Reproduce them as
closely as hardware allows; continuity details (same chip model, same
operation results) keep the docs stable across refreshes. Exact pixel
dimensions are not a requirement — roughly matching is fine.

### `minipro_rs_light.png` / `minipro_rs_dark.png` (1588×938)

GUI main window, light and dark themes. Hardware: programmer connected,
ATtiny85V seated in ZIF. Scene: type `25q` in the device search; select
`ATTINY85V@DIP8` (favorited); enable Chip ID check and Pin Contact Check;
run a Read. Frame shows the completed read — hex viewer populated, log with
pin-contact / chip-ID / read-complete sequence, ZIF panel all pins OK.
Window title bar in frame (do NOT crop). Version badge reads current.

### `minipro_rs_cnf_lt.png` (848×668)

GUI Config panel crop, light theme. Select `ATTINY85V@DIP8`, open Config,
expand the CONFIG section, then click Read Config from Chip and let the
read complete before capturing — since the provenance rework the panel
opens as a pure reference (`--` values, no inputs at all), and the read is
what enters edit mode with live chip values measured against the chip-read
baseline; a capture without it shows the reference state instead of live
chip values. The config editor lives in the lower operation-scoped surface
in a fixed/scroll/fixed composition: provenance banner pinned at top
("Values from the chip." post-read), decoder cards in the scroll region,
and the Revert/Read/Write footer pinned at bottom. The crop spans the whole
config card — banner through footer — no app header, no operations strip
in frame. Fuse values vary with the chip's programming history — the
continuity anchor is the flash CRC, not fuse values. Region capture, no
processing crop.

### `minipro_rs_tui.png` (1115×587)

TUI main screen, full terminal window (crop with `-Crop`). Scene:
`/attiny85v` search results, `ATTINY85V@DIP8` selected, pin-contact check
and chip-ID check both run and passed (log shows them), ZIF diagram
populated with the chip placement, bottom strip shows "Pin test: all
testable pins OK".

### `config_view_tui.png` (1115×587)

TUI Config view (crop with `-Crop`). Same session style: select
`ATTINY85V@DIP8`, press `c` — fuse/lock rows read live off the chip.

### `hex_editor_tui.png` (1067×576)

TUI hex editor, full terminal window (crop with `-Crop`). Buffer populated
by a completed read of the ATtiny85V (CRC continuity note: this chip's
contents read as F4418A7F). Cursor near the top, ASCII column visible.

### `logic_test.png` (852×224)

GUI logic-test vector grid crop, light theme, tight region capture of the
result grid only. Requires a 14-pin logic IC physically seated; run the
logic test to a PASS result. The exact IC in the original capture is
unknown — any passing 14-pin test reproduces the composition (PASS badge,
"N vectors × 14 pins", colored vector grid).

### `diagnostics_panel.png` (372×333)

GUI Programmer Diagnostics panel crop, light theme, region capture. Only
needs the programmer connected — no chip, no operations. Expand the
Diagnostics section. The serial IS in frame — masking is critical.

### `spi_sr_edit.png` (989×140)

GUI SPI status register section crop, light theme, region capture. Select
any SPI flash device (25-series) and open the config panel far enough to
show the SR bits, SR value field, and Read/Write buttons.

### `pin_contact_test.png` (392×505) / `pin_contact_test_tui.png` (326×444)

GUI ZIF-placement panel crop (light) and TUI log+ZIF crop — these are
deliberate FAILURE-state captures: bad contact on pins 2 and 8, read
aborted. Reproduce by genuinely creating bad contact, then run the pin
contact check. The controlled technique used for the originals: extend
the DIP legs with loose single machine-pins (the round precision pins
from machine-tooled sockets/strips, whose receptacle end accepts a DIP
leg). The extenders elevate the whole chip, so any leg left WITHOUT one
can't reach the socket contact at all — while every extended leg is
guaranteed contact. This gives deterministic per-pin control (the
originals omitted the extenders on pins 2 and 8) — far better than
skewed/partial seating, which can't choose which pins fail and risks
intermittent rather than clean failure. Exact failing pins don't need
to match the original; the failure composition is what matters
(highlighted bad pins, warning text, aborted operation in the TUI log).

![DIP-8 with machined-pin extenders on most legs — legs left bare (no extender) can't reach the ZIF contacts](dip_8_pin_contact.jpg)

(Photo assets are JPEG, not PNG — photographic content compresses
badly as PNG. Scrub metadata before committing: image tools embed
bulky non-image segments (EXIF, C2PA provenance chains) that don't
belong in the repo. Strip non-structural JPEG segments byte-wise;
never re-encode, JPEG re-encoding is lossy.)

### `icsp_diagram.png` (387×358)

GUI ICSP connector wiring diagram crop, light theme, region capture. Pure
reference UI — select `ATMEGA328P` (the wiring labels are per-device) and
open the ICSP section. No chip seating or operations involved.

### `custom_chip_entries.png` (1279×878)

GUI Custom Device Entries editor modal, light theme, region capture of the
full modal including the footer. The labeled memory/logic overlay paths
are home-abbreviated (`~\...`) and safe to publish by design; verify that
neither expands to a raw machine path in the capture. The filename retains
the pre-M8 `custom_chip_entries` name for link stability even though the
modal is now device-unified. Scene: a custom logic-vector entry cloned
from the built-in `7400` donor (for example `ZZT7400-RELAXED`), selected
in the sidebar so the vector editor is visible — populated 14-pin vector
rows, inferred pin roles in the DIP pin-definition panel, and the row /
column operation toolbars. Use a small logic-vector edit such as one
output cell relaxed to `X` so the clone-relax workflow is visually
legible. Click `Save changes` before capturing so the update-mode action
row and green save feedback are both visible. No hardware interaction is
needed — the editor and grid are pure database UI — but keep a programmer
connected when convenient so the test-on-inserted-chip button is enabled.
Entries persist in the user profile, so the scene survives across sessions
once created.
