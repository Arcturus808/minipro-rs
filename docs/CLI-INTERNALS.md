# CLI Internals — Feature Documentation

CLI-specific behavior specs for `crates/minipro-cli`. Extracted from
AGENTS.md. For flag-semantics history (`-x`/`-y`, `--vcc`/`--vdd`/`--vpp`
override tables, VCC override warning, `can_erase` handling) see
`docs/KNOWN-BUGS.md` — those fixes encode behavior that must be preserved.

## Read output durability & the streaming read engine

All read paths in `minipro-core` run through `read_pass_streaming`, a
block-sink engine that never materializes the image itself — where bytes
land is the sink's choice. Consequences visible at the CLI surface:

- **Binary reads to a file stream through a temp sibling** — data is
  written to `<target>.minipro-partial` as it arrives and the temp file is
  renamed over the target only after the read fully succeeds. A failed or
  interrupted read therefore never leaves a partial image masquerading as a
  complete one, and never truncates a pre-existing target file (the temp
  file is cleaned up on error; a killed process may orphan it — the
  `.minipro-partial` suffix makes those recognizable). One edge flip
  versus the legacy write-at-end path: the target *directory* must be
  writable even when the target file itself already is, because the temp
  sibling is created alongside it.
- **`-r -` (stdout) streams directly** with no rename semantics — a
  mid-read failure can mean partial stdout output, inherent to streams.
  Informational output stays on stderr, so the piped byte stream is clean.
- **Text formats (ihex/srec/jedec) still buffer the whole image** — the
  encoders need it; they are small-device formats in practice.
- **Multi-pass stability reads hold one image, not five** — the first
  completed pass is the output image; later passes byte-compare each block
  against it as data streams past and retain only divergent blocks, so
  memory is O(capacity + divergent volume) instead of O(passes × capacity).
  Majority-vote, flip-direction, and health-report semantics are unchanged
  bit-for-bit (the dense→sparse equivalence is pinned by the health test
  suite plus sparse-machinery unit tests in `health.rs`). Pathological
  worst case — every block diverging in every pass — converges back to the
  old passes×capacity cost by construction; it is never worse.
- **Divergence retention is capped** — the pathological case above is bounded
  by a budget (`MINIPRO_DIVERGENCE_CAP_MB`, default 256 MiB; zero or negative
  disables the cap for the pre-guardrail behavior). When retaining one more
  divergent block would exceed the cap, the pass in progress is aborted and
  no further passes start; the report and image are built from the completed
  passes with a note that the chip is unreadably unstable and should be
  reseated or replaced rather than trusted — exact majority voting has no
  signal left to extract at that point anyway. Accounting is per-pass:
  retention is validated against the cap as it accumulates but committed
  only when the pass completes, so a pass failing partway (which drops its
  retained blocks) never consumes budget for memory it no longer holds.

## Operation cost warnings

Reads, writes (including the auto-verify pass as a second pass), verifies,
and multi-pass health checks print an informational stderr note when the
projected transfer time exceeds two minutes. The projection uses a
conservative measured throughput constant — 0.7 MB/s from a T48 reading
SPI flash (`ESTIMATED_TRANSFER_BYTES_PER_SEC` in core); protocol
transaction overhead dominates USB2 bulk bandwidth on every programmer
family, so the constant is deliberately universal and
order-of-magnitude, not per-device. The CLI never blocks scripting: the
note is advisory only, printed before the operation's slow phase begins.
The GUI uses the same projection for its launch-confirmation dialog
(thresholds and UX differ — see GUI-INTERNALS).

## Partial-device ranges (`--offset` / `--length`)

Read, verify, and write accept byte ranges instead of always spanning the
whole device. Sizes parse as decimal by default, hex with a `0x` prefix, and
accept `K`/`M`/`G` suffixes (1024-based). Semantics contract:

- **Range resolution** — `--offset` alone reads/verifies to the end of the
  device, `--length` alone starts at zero, both together give exactly
  `[offset, offset+length)`. Zero length, an offset at or beyond the device
  end, and a range extending past the end are hard errors before any
  hardware access.
- **Verify coverage is file-shaped** — file byte zero compares against the
  device byte at the range start; coverage is the file length (capped by
  the range), and mismatch addresses are reported device-absolute. This is
  what makes round-tripping natural: read a range to a file, verify the
  same file with the same flags.
- **Write placement is `--offset` only** — the file length determines the
  write, so `--length` is rejected as meaningless there. With an offset,
  the size-mismatch policy relaxes: only overflowing the device end counts
  as a mismatch (being smaller than the remaining space is the normal case
  for a deliberately placed partial write). The automatic verify-after-write
  covers the same placement the write used.
- **Write sizes round up to the device block size with blank padding** —
  the same `effective_transfer_size` rule full-device writes always had.
  On flash the padding is electrically harmless (programming blank bytes is
  a no-op); on byte-programmable parts it is really written — placing a
  file so its padded tail lands on live data is a real overwrite.
- **Auto-erase is still whole-chip** — erase granularity is the device, so
  a partial write with erase enabled blank-slate-erases everything first.
  The incremental-update workflow is erase once, then write regions with
  `-e`/`--skip-erase` (alias `--no-erase`), valid while the target
  regions are blank or the bits only transition one way.
- **Word-organised devices require word-aligned ranges** — PICs and AVR
  flash are addressed by word, so odd offsets or lengths are rejected
  outright; the hardware cannot start a transfer mid-word and honouring
  them would silently shift every byte. Byte-organised pages (AVR EEPROM,
  SPI flash, parallel NOR) accept arbitrary byte ranges.
- **Ranges are binary-only** — ihex/srec/jedec carry their own zero-based
  addresses that do not compose with device ranges; the combination is
  refused with an explanation rather than silently misplacing data. The
  write-side check lives in the CLI itself because the CLI parses files and
  passes raw bytes to `write_chip_bytes` — the core never sees the format
  there (the read/verify paths are core-enforced since they receive the
  format argument).
- **Sink and analysis addressing** — inside the engine, block-sink offsets
  are device-absolute (consumers subtract the range start for relative
  indexing), which is what the word-organised compare-mask parity in
  verify depends on: `first_verify_mismatch` keys low/high mask phase off
  the absolute byte position. Stability-report positions are range-relative
  (they index the output image, which is the range content).
- GUI/TUI/batch surfaces are unchanged: they pass `None`/`0` and operate
  full-device.

## Verbosity & logging

The default `env_logger` filter is `warn`; `--verbose` raises it to `info`
(the `info!`-level narrative in `minipro-core` — "Writing N bytes…", chip-ID
results, per-pattern SRAM-test progress). It is long-form only: **`-v` is
`--skip-verify`**, matching upstream minipro's `-v`/`--skip_verify` — a
`-v`-for-verbose habit silently disables post-write verification. Operation
results and errors always reach the terminal via `eprintln!`/stdout
regardless of verbosity; nothing is written to a log file.

## Logic IC identify

`--logic-identify --pin-count N` tests an unknown logic IC against all
`logicic.xml` entries with the matching pin count. Calls `logic_auto_find()`
in `operations.rs` with a progress callback that prints `Testing candidates... N/M`
to stderr. Passing matches are printed as `name  manufacturer` to stdout
(same format as SPI autodetect). Optional `--vcc` overrides the test voltage.
Supported pin counts: 8, 14, 16, 20, 24, 28, 40. No `-p` device required —
the flag iterates candidates itself. Standalone action, exits after completion.

## Pin-contact test (`-z` / `--pin-check`)

The `-z` / `--pin-check` flag doubles as both a standalone test and a
pre-operation gate, matching upstream minipro. When combined with
`-w`/`-r`/`-E`/`-m`/`-b`/`-D`/`-a`, the pin test runs first and the
operation only proceeds if all pins are good. If `-z` is the only flag,
the test runs standalone and exits.

Model support and hardware caveats are documented in
`docs/GUI-INTERNALS.md` under "Pin-contact test" (TL866II+, T48, and
T76 — the T48 and T76 each have their own single-command `0x3E`
pin-detect protocol; the T76 form returns a 48-pin ZIF bitmap and
requires a bitstream re-upload afterward to restore chip driving —
see `docs/T76-SUPPORT-STATUS.md` and `KNOWN-BUGS.md`). The `-z`
handler prints from the returned
`PinTestResult` struct, preserving the upstream "Bad contact on pin: N"
output format — annotated with the corresponding ZIF socket pin
(`Bad contact on pin: 4 (ZIF pin 24)`), resolved through
`minipro_core::zif::device_to_zif` so the position honors the connected
model's insertion rule.

**Verification:** T48 path verified on real hardware (seated DIP-8
passes; lifted pins 2 and 2+5 report "Bad contact on pin: 2 (ZIF pin
2)" and "5 (ZIF pin 37)" — the annotation lands on the physical lifted
slots). The TL866II+ annotation path shares `device_to_zif` but its
bit-banging measurement remains to be spot-checked when an II+ is
available.

## Health check (`--health-check [N]`)

`--health-check [N]` runs a read-only stability diagnostic on the selected
device (`-p` required): ~20 `get_chip_id` reads plus N full-memory reads
(default 5, clamped 2–64), then analyzes how the results disagree. It is
a standalone action — it exits after printing the report and never
reaches the read/write/erase dispatch or the chip-ID pre-gate (a marginal
chip's drifting ID must not block the check that would flag it).

Analysis lives in `minipro_core::health` (pure buffer math, unit-tested);
the orchestrator `operations::health_check` reuses `read_chip_buffer`
(the read loop extracted from `read_chip`). Report contents: per-pass
CRC-32s, unique chip IDs seen, per-byte disagreement → unstable-byte
total, worst 4 KiB regions, `0→1`/`1→0` flip counts, dominant periodic
spacing, plus a consensus (majority-vote) buffer when instability was
found — save it with `--consensus-out FILE`. Chip-ID characterization
distinguishes drift (multiple plausible IDs) from no-response: when
every observed ID is a stuck-bus value (`0x0` or any-width all-ones —
MISO held low / floating high), the report says the chip isn't
answering the ID command rather than calling the ID unstable.

Verdicts: `Stable` / `Marginal-ID` / `Marginal-Data` /
`Reference-Mismatch` / `Incomplete` (some passes erred) /
`Transport-Error` (no pass completed — programmer fault, not a chip
verdict). Exit codes: 0 / 2 / 3 / 5 / 4 / 1 respectively — deliberately
non-1 for chip-side findings so scripts can distinguish "bad chip" from
"broken setup". Blank/uniform reads are *not* treated as failure — a
blank chip and a dead chip are indistinguishable from reads alone, so
the report only notes uniformity.

`--reference FILE` (with `--health-check`) compares the effective read
image — consensus when unstable, else the single consistent image —
against a known-good file (bin/ihex/srec auto-detected). This catches
what repeated reads can't: deterministic corruption where every pass
agrees on the *wrong* data, e.g. a decode fault or a chip that wasn't
actually programmed with what you think. Mismatch count is reported
(`reference_mismatches`); nonzero → `Reference-Mismatch` (exit 5),
zero → confirming note. Size mismatches compare the common prefix with
a note.

Transport limitations (by design): the XGecu protocols don't expose
opcode-level SPI control, SPI mode switching, clock sweeps, direct power
cycling, or raw status-register reads — those belong to a dedicated
bus-level tester and are out of scope.

## ICSP wiring diagram (`-d` / `--get-info` + `-q` / `--programmer`)

`-d <DEVICE>` prints the database record including the upstream
`ICP<NNN>.JPG` wiring-class reference. Adding `-q <MODEL>` also prints a
human-readable wiring table resolved from the verified static tables in
`minipro_core::icsp` — header pin → signal → chip pin (or signal name for
non-numbered targets like eMMC/PIC/AVR). Without `-q` only the class
reference is shown, with a hint to pass `--programmer`. Unknown classes or
models without a verified table print a fallback note rather than guessing.

## ZIF placement hint (`-d` / `--get-info` + `-q` / `--programmer`)

`-d` also prints a one-line insertion hint for direct-DIP devices,
resolved from the per-model socket rules in `minipro_core::zif` — e.g.
`ZIF placement (T76): bottom of socket — occupies ZIF 21-24 + 25-28
(chip pin 1 at ZIF pin 21)`. Socket size, lever position, and top- vs
bottom-justified insertion are per-model facts (the same table the GUI's
`ZifSocketDiagram` consumes via `get_zif_layout`). ICSP-only devices skip
the line entirely; adapter packages print a "requires an adapter" note
instead — the DIP/non-DIP decision uses the same name-suffix rule as the
GUI (`@DIP*` or bare-name non-PLCC), since `package_details.adapter` is
0 for some adapter packages. Without `-q` a `--programmer` hint is
printed instead, since placement is model-specific.

## XGPro/MiniPro algorithm/firmware downloader (`--download-algorithms`)

`--download-algorithms` is an early-exit action handled before
`MiniproHandle::open()` — no programmer required. It replaces upstream's
`dump-alg-minipro.bash` entirely in Rust (`minipro_core::xgpro_fetch`):
download (`ureq`, env-proxy honored, platform TLS roots) → pinned
SHA-256 verify → in-memory nested RAR unwrap → `algorithm.xml`
generation → full re-decode + CRC verify of every emitted bitstream →
atomic writes.

Four payloads are pinned: the two XGPro setup archives (RAR5, decoded
via `rar-codec`) and the two MiniPro installers — 6.82 and 6.85 —
(RAR4, decoded via the vendored `rar4` crate; see
`docs/RAR4-INTERNALS.md`). Each `ArchiveSpec` carries its own URL
base (`Xgpro/13` vs `minipro/6` on the Kreeblah mirror), pinned SHA-256,
inner algorithm directory, and firmware member list
`(member, model, version)` → output name `firmware-<model>-<ver>.dat`.
MiniPro payloads carry `update.dat` only (TL866A/CS have no FPGA); both
versions are always downloaded so the user picks at `-F` time —
`firmware-TL866A-03.2.85.dat` (6.82, last clone-tolerant release) vs
`firmware-TL866A-03.2.86.dat` (6.85, reported to brick counterfeits —
a warning is emitted when it is extracted).

- `--output DIR` — destination for `algorithm.xml` + `firmware-*.dat`;
  default is the per-user data dir (the one `DatabasePaths::resolve`
  searches), so a default run needs no elevation. Errors out with a
  hint when no per-user dir can be determined and no `--output` given.
- `--from-file FILE` — offline/mirror input; repeatable, up to four
  (one per role). Archive format is sniffed from the RAR mark version
  byte (`Rar!\x1a\x07\x00` = RAR4, `\x01` = RAR5); outer `.rar`, SFX
  `.exe`, and bare inner RAR are all accepted. Role assignment: XGPro
  by inner-archive layout (`algorithm/` vs `algoT76/`), MiniPro by the
  `update.dat` firmware-version byte (`03.2.85` → 6.82, `03.2.86` →
  6.85; other versions error with a pointer to `-F`). SHA-256 is
  computed and a mismatch is a *warning* (local files may be a
  different release); for downloads the pinned checksum is a hard
  error.
- `--xgpro-url BASE` — mirror URL base (`<base>/<filename>`); applies
  to every spec, so a mirror must host both the XGPro and MiniPro
  files. Pinned checksums still enforced.
- Downloaded archives are cached under `<per-user-dir>/cache/` keyed by
  filename; a cached file that fails the checksum is re-downloaded.
- Progress (indicatif) and all status go to stderr; the result summary
  goes to stdout. After completion, if a programmer happens to be
  connected, the bundled `firmware-<MODEL>-<VER>.dat` matching its model
  is printed **informationally only** — no version comparison, no update
  suggestion (cross-revision flashing is a brick risk). TL866A/CS match
  both bundled images.
- Expected counts (354 T56 / 370 T76 for the pinned versions) are
  warn-only, so a future XGPro repack doesn't hard-fail.
- `.gitignore` covers `algorithm.xml`, `firmware-*.dat`, `*.rar` — the
  outputs are XGecu-proprietary and must never be committed.

## Firmware update (`-F` / `--update`)

`-F <file>` flashes a vendor firmware image (`update.dat` TL866A/CS,
`UpdateII.dat`, `updateT48/T56/T76`). The CLI opens the programmer via
`MiniproHandle::open_allowing_bootloader` so the same command is also
the recovery path for a unit already in boot mode — a normal `open()`
rejects boot-mode devices. Sequence for TL866A/CS (see
`tl866a.rs::firmware_update_tl866a`): decrypt+CRC → `CMD_RESET` switch
→ wait disappear/reappear → open + `GET_INFO` → erase → 1936×80-byte
write blocks → `CMD_RESET` → re-enumerate normal mode.

**Wrong-family file rejection:** before any of that,
`operations::firmware_update` runs `detect_update_family(firmware_data)`
and compares the result against `UpdateFamily::of_model(connected)` —
mismatch errors with "this file is X firmware, connected programmer is Y —
use Z instead" *before* the bootloader switch. Detection order matters:
the XGecu formats are sniffed by the 4-byte version tag at offset 0
(`& 0xffff_0000` → `0xf8cc` II+, `0xf048` T48, `0x5600` T56, `0xf076` T76)
*first*, and the magic-less A/CS `update.dat` is identified last by its
fixed 312,348-byte size — a version tag always wins over the size match.
Matching is family-level: `Tl866a`/`Tl866cs` share the `UpdateFamily::Tl866a`
file. Unrecognized files return `None` and fall through to the per-model
validators as before. The GUI's `do_firmware_update` routes through the
same gate.

**Firmware ≥03.2.84 fragility (hardware-verified on 03.2.85):** the
software-entered boot session is unreliable — the switch reports OK
but the session can die on the first real command or the device can
fail to re-enumerate at all (Windows marks it Code 10). There is no
other practical boot-mode entry on TL866A/CS, so the update still
attempts it, but on installed firmware ≥03.2.84 it first prints a
warning, and the session is probed with a bounded `GET_INFO` before
the erase commits the app image. The erase ACK wait is bounded to
60 s (the generic read timeout is 360 s and a wedged session never
answers), and post-switch failures append unplug/replug recovery
instructions (with a ~20 s wait so residual charge fully discharges
and Windows finishes the devnode teardown). `MiniproHandle::reconnect`
releases the old USB handle before waiting for re-enumeration and
settles ~1 s after the device reappears — see KNOWN-BUGS for the full
analysis. Recovery: unplug, wait ~20 s, replug, re-run `-F`; a unit
left in boot mode flashes cleanly from a power-cycle session.

## SPI status register (`--spi-status` / `--spi-status-write`)

25-series SPI NOR (`protocol_id 0x03`) only — bails with a protocol-id
message on anything else. Both flags run inside the normal transaction
(they're ordinary action blocks in `do_operations`).

- `--spi-status` reads the SR via `spi_status_read` — the fuse `0x01`
  (CFG) path, which on T76 is the real on-chip register (verified on
  W25X20CL; see `docs/T76-SUPPORT-STATUS.md`). Prints the raw byte plus a
  best-effort decode of the common SR1 layout (`SPI_SR1_BIT_NAMES`,
  WIP/WEL marked read-only via `SPI_SR1_READ_ONLY`), a warning when any
  BP bits are set, and any extra bytes the firmware returned.
- `--spi-status-write <BYTE>` writes one byte via `spi_status_write`
  (fuse `0x01` write then a read-back) and prints the post-write state.
  Accepts `0xNN` or decimal. The BP/SRP bits are non-volatile on most
  parts — the flag's help text warns, and `-u`/protect-off clears BP
  bits if the chip ends up protected (verified T76/TL866A/T48).

## Fuse/config files (`-c config`, `--read-fuses`, `--write-fuses`)

Config files are `NAME=VALUE` lines (`#` comments ok), one per field, in
**upstream's fuses-file order**: config fuses, `user_id0..N` entries
(when the device's `<config num_uids>` is nonzero — read via
`MP_FUSE_USER`), then lock bytes. Values are `0xNN` or `0xNNNN` —
`user_id` rows follow the chip's data organization
(`uid_element_size`, upstream's `data_org ? 2 : 1`), which can be wider
than the fuse rows (AVR: 1-byte fuses, 2-byte user ids).

On write, fields resolve **by name** (upstream `get_fuse_value`
semantic) — order doesn't matter, unknown names are ignored, expected
fuse/lock names are required. The user-id section is optional *as a
whole*: no `user_id` names → skipped; a partial section → error.

**TL866A/CS caveat:** that firmware hangs on `MP_FUSE_USER`, so those
models omit user-id rows on read and skip them on write (with a
warning if a file carries them). The binary `-c user` page
(`MP_USER`, page `0x02`) is a different feature — raw user-row data,
not the fuse-file entries.

## Overrides (`-o KEY=VALUE`)

`-o` merges into the `Device` before `begin_transaction` (see
`apply_overrides` in `main.rs`). Keys: `vpp`/`vdd`/`vcc` (validated
against the per-model firmware voltage tables; logic ICs take `vcc`
only), `pulse` (µs), `spi_clock` (raw index), `address` (I²C slave,
`0xNN` ok), `ovc_level`.

- `ovc_level=N` (0–9) sets the VCC over-current trip level sent as LE16
  at offset `0x34` of BEGIN_TRANS. `0` = firmware default; 1–9 ≈
  120–400 mA nominal. Encoding differs per model: T48/T56/TL866II+ get
  the raw calibrated trip code (`OVC_IMAX` in `protocol/mod.rs` — T48
  and TL866II+ share `tl866iiplus.rs`, upstream wires t48.c only but the
  vendor TL866II build sends the same field); the T76 sends the level
  enum itself and additionally honors the `T76_OVC_LEVEL` env var when
  no `-o` override was given. Purpose: ICSP/in-circuit work, where the
  target board loads the VCC rail and trips the default limit — the
  hardware OVC protection stays active, just at the higher trip point.
