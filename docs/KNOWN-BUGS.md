# Known Bugs & Fixes — History

Historical bug fixes that encode non-obvious protocol and platform
requirements. Extracted from AGENTS.md — check here before touching related
code; several fixes document upstream C minipro behavior that must be
preserved.

## Write size validation happened after auto-erase, not before (fixed)

The CLI write flow used to erase the chip (auto-erase) *before*
`write_chip` / `write_chip_bytes` validated the file size against the
device — so a write that then failed the size-mismatch check (default
`Error` policy: file and device sizes differ, or with `--offset` the file
overflows the remaining space) left the chip erased but unwritten. The
same ordering existed in the GUI and TUI write operations, which sequence
the erase inside the operation. Fixed in 2026-12: the mismatch policy
logic is factored into `check_write_size` in core (shared, so the
evaluation cannot drift), and every write surface validates before
anything destructive — CLI right after reading the input file, GUI/TUI
before the protect-off/erase sequence. Two structural facts make the
frontend pre-checks cheap: hex-format parses produce device-sized images
and therefore can never mismatch (only binary files can, and their buffer
length is the file length, so filesystem metadata suffices — no double
parse), and buffer writes know their length trivially. The pre-checks bail
only on the hard-error case; Warn-policy output is still produced inside
the write operation itself so it is not printed twice. Hardware-verified
on W25Q64BV: overflowing and undersized writes with auto-erase enabled
are rejected with the chip content byte-identical before and after.
Lesson encoded: validation that can fail an operation belongs before the
first destructive step of that operation, and when inserting code above a
function, beware displacing its doc comments and attributes (`#[allow]`,
`#[tauri::command]`) — both happened during this fix and were caught by
clippy and the Tauri macro expansion respectively.

## PIC18 flash writes reset config to the erased state (documented behavior)

On PIC18F1220 (pic_32 — and by extension the byte-oriented PIC18 config
architecture) writing program memory resets the config bytes to their
**erased** state, because the firmware's flash-write sequence begins
with a bulk erase and the erase clears config along with flash. Note
the erased config is *not* the factory config: byte 1 erases to `0xcf`
while the factory-shipped state was `0x04`. Consequence for write
sequencing: since flash writes and config writes are separate
operations (CLI `-w` vs `-c config`, GUI write op vs config panel),
config must be written **after** flash — writing config first and then
flashing silently discards it. (The GUI config panel's pre-write drift
check catches the divergence at the next config write, so the failure
is detected rather than invisible — but the correct order avoids it.)
Midrange PICs (pic_6/pic_13/pic_21) erase config to all-1s on bulk
erase too; the PIC18 case is documented because its erased state
differs from factory state, which makes the reset visible.
Established during extended PIC validation (2026-12) — empirical, with
fuse_probe and CRC comparison.

## PIC config words are aliased into the program-memory read map (documented behavior)

On midrange PICs the program-memory **read** map echoes the config
word(s) at fixed low addresses: PIC16F628A (pic_21) at bytes 2–3,
PIC12F1822 (pic_13) at four positions stride 1024 (bytes 2, 1026,
2050, 3074). This is read-side only — writing those addresses does
not corrupt config, and config writes do not write flash. Consequence:
any CRC or byte comparison of a full-chip flash read shifts when the
config bits change, even though no user data changed. Established
during extended PIC validation (2026-12) with `fuse_probe` +
controlled config writes; verified harmless in both directions.
Firmware behavior, not a minipro-rs bug — but anyone diffing flash
images across config changes will rediscover it the hard way without
this note.

## PIC OSCCAL calibration — invented machinery removed; backup-recovery implemented from validated config-space reads (fixed)

The `read_osccal`/`write_osccal` pair (introduced in a 2026-06 feature
commit as "preserve OSCCAL calibration on PIC erase/write") had **no
upstream counterpart**: upstream C minipro parses the `osccal_save`
config attribute into dead data — nothing in upstream ever reads it.
Proven wrong by controlled experiment (T48 + factory PIC12F508,
2026-12): the bytes returned as "calibration" tracked memory word 0
exactly. The GUI config panel's CALIBRATION BYTES display therefore
presented program memory content as if it were factory calibration
data, and the erase-time save/restore round-trip preserved nothing
real. **The invented machinery is removed**; what replaces it is
described at the end of this entry after the investigation record.

### What the memory-transfer path can and cannot do (hardware-proven, T48 + PIC12F508, 2026-12)

Five rounds of wire-level experiments (probes committed as
`crates/minipro-core/examples/osccal_*.rs` / `cfg_*.rs`) established:

- **Reads beyond the declared memory map are non-deterministic noise.**
  Re-beginning a transaction with `code_memory_size` inflated by one
  word (so the firmware's own bounds include the OSCCAL word 0x1FF)
  initially *appeared* to reach it — but two identical consecutive
  sweeps within one transaction returned different data (`66 0c` at
  word 511 in pass 0, nothing there plus splatter at 4+64k positions
  in pass 1). Not memory content; firmware addressing noise.
- **Writes beyond the declared map splatter.** Both isolated block
  writes and full production-path images targeting word 511 produced
  shifting 64-word-period aliasing patterns across low memory and
  never landed cleanly. Positions 4+64k and 61/62+64k carried
  fragments of the written data — classic address-decoding aliasing,
  not storage.
- **The production read/write/erase path within the declared map is
  unaffected** — byte-perfect throughout every experiment, verified
  blank after a final erase. The instability is strictly
  out-of-design-bounds behavior; nothing validated is in question.
- Whether bulk erase even destroys OSCCAL on this programmer could
  not be settled either way — settling it requires a working write
  primitive, which does not exist. Treat erase as destructive.
- The raw `READ_CALIBRATION` firmware command (`0x16`) **is serviced**
  on the T48 (no timeout) but returns stable bytes invariant to chip
  content (`[16, 01, 30, 00]` on a chip whose OSCCAL word is erased) —
  not evidence of a usable PIC OSCCAL path. Consistent with upstream,
  where the command's only caller reads `num_calibytes` bytes, an
  attribute that exists only on AVR schemas (the AVR signature-row
  RC calibration byte) — for PIC devices upstream reads zero bytes,
  and `T48_READ_CALIBRATION` is defined in `t48.c` yet never wired
  into the T48 handler table.

### The config-space breakthrough — backup OSCCAL is real, survives erase, and is readable

Baseline PICs keep a **backup copy of the factory calibration in
configuration memory** (word 0x3FE on the 12F508, adjacent to the
config word at 0x3FF). Per the programming specs it survives bulk
erase and is destroyed only when user-ID locations are erased. The
fuse-read firmware command takes an `items_count` parameter and always
returns a 64-byte response; the stock read uses count 1 (the config
word) and discards everything past byte 2. Reading with larger counts
walks further through config space. On the PIC12F508 (config schema
pic_6), the walk runs **backward from the config word**:

| Position | Config-space word | Content on the test chip |
|---|---|---|
| word[0] | 0x3FF config word | `ff 0f` (erased) — **write-tracking proven** |
| word[1] | 0x3FE backup OSCCAL | `66 0c` = `MOVLW 0x66` — **the factory constant 0x66** |
| word[2] | 0x3FD (unimplemented) | `26 0c` — silicon-driven but partially decoded |
| word[3]+ | — | **firmware RAM leakage, not silicon** |

Three independent proofs separate silicon from noise:

1. **Write tracking**: writing the config word through the validated
   config-write machinery makes word[0] follow exactly (`fb 0f`
   written, `fb 0f` read back; restored to `ff 0f`).
2. **No-chip collapse**: with the socket empty, words 0-2 collapse to
   `00 00` (floating inputs) while the word[3]+ region persists
   unchanged — it is firmware buffer content regardless of silicon.
3. **Reinsertion**: silicon values return with the chip.

The leakage region decodes as ASCII fragments (a date-like string
`…6-0209:07`, an `RTEM…` fragment consistent with an RTEMS version
string) — i.e. **extended fuse reads disclose uninitialized XGecu
firmware RAM** beyond the third word. Harmless for us, mildly
interesting for XGecu; do not read deeper than needed. The recovery
read uses `items_count=2` — exactly enough for the backup word.

Consequences:

- **Recovery of the factory constant is always possible** for
  baseline osccal_save devices whose user-ID memory was never
  erased — even after the main OSCCAL word is long gone. This is
  implemented as the honest replacement feature: the GUI config
  panel and CLI `-c calibration` now show the backup copy with
  correct provenance.
- **Restoration remains unsolved**: the main OSCCAL word lives in
  user flash (0x1FF on the 12F508), and the memory-transfer write
  path provably cannot reach it (see above). Whether *any* write
  path exists — XGecu forum claims Microchip forbids writing the
  word through normal operations, and XGecu's own forum carries
  casualty reports of chips detuned by erases in XGPro itself,
  suggesting even the vendor software may not restore it — is a
  question only XGPro USB captures can settle. A negative capture
  result closes the question permanently.
- The fuse-write command carries `code_memory_size - 0x38` with an
  upstream comment of "firmware bug?" — the positioning math is
  driven by that field in some hacky way. Untested; noted for the
  capture investigation.

### Catalog facts (unchanged, cross-checked against Microchip programming specs)

- `osccal_save="1"` appears on exactly **12 config schema families**
  covering baseline/early PICs. Eleven are baseline 12-bit families
  sharing one config-space topology (backup OSCCAL immediately below
  the config word): pic_1-pic_8 (10F200-222, 12F508/509/510/519),
  pic_15 (16F506), pic_18 (16F505), pic_27 (16F526). **pic_11 is the
  lone midrange outlier** (12F629/675, 16F630/676 — 14-bit core,
  RETLW-form calibration, config space at 0x2000+ with band-gap trim
  bits in the config word) and is excluded from the recovery feature
  pending validation.
- XGecu deliberately excludes exactly the OSCCAL word from every
  osccal_save family's memory map (sizes 510/1022/2046 bytes = one
  word short of round flash). This protects against accidental
  overwrite by image writes but not against erase.
- Midrange parts add band-gap trim loss on erase; reference correct
  behavior remains NSDSP's: read calibration before erase, restore
  after, never override hex-file-supplied data at that address.

### The position-dependent erase hazard — the recovery read itself can destroy the backup (Round 2)

Round 2 nearly shipped a self-defeating feature: the planned erase-time
insurance read the backup *before* erasing — and hardware validation
caught the insurance destroying the insured. After the first erase
with the pre-read in place, the backup copy was gone (`ff 0f` where
`66 0c` had read minutes earlier). Isolation experiments (probe:
`crates/minipro-core/examples/erase_kill_probe.rs`) produced a clean,
reproducible matrix on the T48 + PIC12F508:

| Sequence (one session) | Backup fate |
|---|---|
| bare erase | survives |
| `items_count=2` cfg read → erase | **destroyed** |
| `items_count=1` cfg read → erase | survives |
| items=2 read → user-memory read → erase | **destroyed** |
| items=2 read → items=1 re-read → erase | **survives** |
| items=2 read → end/begin transaction cycle → erase | **survives** |

Mechanism: the erase command on these baseline PICs is
**position-dependent** — it acts on configuration memory at the ICSP
walk position the last config-space operation left behind. The
fuse-read walk starts at the config word (0x3FF) and steps backward
per item; `items_count=1` leaves the walk at 0x3FF (the config word —
erased by any erase anyway, so harmless), while `items_count=2` ends
at 0x3FE — the backup position itself — and the erase then wipes the
backup. User-memory operations do not re-walk config space and cannot
rescue the state; a stock `items_count=1` fuse read can, because the
walk restarts at 0x3FF. This also explains why production erases were
always safe historically: they ran in sessions whose last config
access (if any) was the stock items=1 read — and why write flows never
killed the backup despite erase coming first.

**The fix**: `read_chip_calibration` ends with an `items_count=1`
re-read chaser, so the hazardous walk position never survives the
function that creates it — every caller is protected structurally,
and the post-erase session state is bit-identical to historical
production. Validated end-to-end: five consecutive production CLI
erase cycles each recovered `MOVLW 0x66` correctly (each cycle's note
proving the previous cycle's erase spared the backup), and a full
write flow (erase with recovery inside, then patterned write)
verified byte-perfect. **Never remove the chaser, and never perform
an `items_count>=2` config read anywhere without one.**

Two further facts fell out of the crisis:

- **The backup copy is rewritable** through the stock fuse-write
  machinery: a write with `items_count=2` lands bytes 2-3 at 0x3FE
  exactly (probe: `backup_write_probe.rs`). This made the experiment
  loop renewable — and means the backup can be restored to silicon,
  not merely read. Not currently exposed as a feature (writing config
  space beyond the config word is exactly as hazard-adjacent as
  reading it; needs its own validation design), but recorded as a
  proven capability.
- The erase-time insurance design lesson generalizes: **any new
  operation sequenced before an erase must be validated against the
  erase itself on hardware** — operations can interact through
  programmer/firmware state invisible to the host.

**Status:** fixed 2026-12 — invented machinery removed, honest
backup-recovery implemented; Round 2 added erase-time automatic recovery logging protected by the position-hazard chaser. Validated on T48 + PIC12F508 only;
other baseline families share Microchip's documented config topology
but are not individually hardware-validated, and other programmer
models (TL866A/II+/T56/T76) are unvalidated for the extended read.
Do not reintroduce OSCCAL save/restore around erase without
capture-derived evidence of a real write path.

## T48/XGPro erase rewrites AVR fuse bytes to factory values (hardware behavior, documented)

Canonical AVR chip erase does not touch fuse bits — but the T48 erase
sequence (firmware command, which takes the fuse count as a parameter)
rewrites the fuse bytes to factory-default values as part of the
operation. Proven on real hardware (ATMEGA328P, 2026-12): pre-erase fuses
`FF/D6/FD` read post-erase as `62/DF/F9`-class factory values, while lock
bits clear as canonically expected. This is upstream-compatible behavior
(the fuse count passed to the erase command exists in upstream's protocol
for this purpose), not a minipro-rs invention. Practical consequences:

- **Erase invalidates chip configuration state beyond flash content** —
  the config panel's pre-write drift detection correctly reports this
  (validated: erase behind the panel's baseline produced a drift abort
  with the exact 10-bit count across all four bytes).
- Restoring a chip after erase requires rewriting fuses and lock bits,
  not only flash/EEPROM — order: flash, EEPROM, fuses, lock bits last
  (lock bits are one-way toward programmed).

## XGecu CRC-32 is not zlib CRC-32 — no final complement (fixed)

Upstream `crc_32()` (in `minipro.c`) is a reflected CRC-32 with a
caller-supplied initial value and **no final XOR-out** — it returns the raw
accumulator, whereas the standard `CRC_32_ISO_HDLC` profile complements the
result with `0xFFFFFFFF`. The port "corrected" it to `CRC_32_ISO_HDLC` in
three places, which made every embedded CRC check fail:

- `algorithm.rs::decode_bitstream` — every `algorithm.xml` bitstream was
  rejected with `AlgorithmCrc`, so T56/T76 chip operations silently ran
  with an unconfigured FPGA and returned zeros.
- `t76.rs::firmware_update_t76` / `t56.rs::firmware_update` — firmware
  images always failed the CRC gate (the comments even said "NOT
  inverted", but `finalize()` on the ISO_HDLC profile applies the
  complement anyway).

Call sites where upstream explicitly complements (`~crc_32(...)`, e.g.
`tl866a` firmware check, `tl866iiplus` file CRC) were already correct
under `CRC_32_ISO_HDLC`.

**Fix:** `util::crc_32(data, init)` ports the upstream function verbatim
(no xor-out); the three call sites use it. Do not replace it with
`CRC_32_ISO_HDLC` — the checks will always mismatch.

## T76 level-2 decompression must tolerate short output (fixed)

The T76 `.alg` payload decompresses zero-run-encoded u16 words into a
buffer whose declared size (`ALGO_SIZE_OFFSET`) can be **odd** — e.g.
`SPI25F11` declares 701,145 bytes but the stream emits 701,144. Upstream C
`calloc`s the declared size, writes words without any output-bound check,
and lets trailing slack stay zero (it even overflows the odd byte by one
word). The port required `out_pos == algo_size` *and* stopped at
`out_pos + 2 <= algo_size`, so it both dropped the final word and then
rejected the stream.

**Fix:** `level2_decompress` rounds the buffer up to even, decodes the
whole stream, then truncates to `algo_size`. Unwritten tail bytes stay
zero exactly like the upstream `calloc` slack. Do not re-add an
exact-length assertion — real `.alg` files legitimately end a few bytes
short.

## Custom database directory startup fallback

If the user sets a custom database directory in Settings and later moves or
deletes that directory, the app cannot find `infoic.xml` / `logicic.xml` at
the saved path on next launch. The startup code in `lib.rs` checks whether
both files exist in the saved `customDbDir`; if not, it sets
`db_dir_invalid` on `AppState`, logs a warning to stderr, and falls back to
the standard search paths (CWD, exe dir, `MINIPRO_HOME`, platform data
dirs, Tauri resources). The GUI reads `get_db_status` when opening Settings
and shows an amber warning if `active` is false, prompting the user to
browse for a new directory or reset to default. No popup or modal is shown —
the warning is inline in the Settings panel only.

## `selectedDevice` store held string instead of object

`DeviceSelector.svelte` was doing `selectedDevice.set(name)` (a string), but
the store is typed as `DeviceInfo | null`. Fixed by storing the full
`DeviceInfo` object: `selectedDevice.set(selectedInfo)`.

## DeviceSelector search results collapsed to just the selection (fixed)

An `$effect` in `DeviceSelector.svelte` watches `$selectedDevice` and sets
`searchQuery = dev.name` so devices selected *externally* (e.g. from
IdentifyResults) appear highlighted in the list. But the effect also fired
for selections made *inside* the component: `onSelect` →
`selectedDevice.set()` → effect overwrote `searchQuery` with the full
device name → the debounced re-search returned only that device,
collapsing the results list.

**Fix:** `onSelect` sets `lastSyncedDevice = name` before calling
`selectedDevice.set()`, marking the selection as already synced so the
effect skips the `searchQuery` rewrite. External selections still sync.
Preserve the `lastSyncedDevice` guard — removing or reordering it
reintroduces the bug.

## T48 rejected at connect — firmware minimum used TL866II+ scale (fixed)

`MiniproHandle::open` applied the TL866II+ minimum firmware (`0x255`,
version 4.2.85) to the T48, but the T48 runs its own firmware line —
latest `0x127` (01.1.39) — so every real T48 was refused with
`FirmwareTooOld`. The original check shared one minimum across
TL866II+/T48/T56/T76; T56 and T76 got their own constants later but T48
was left grouped with TL866II+.

**Fix:** `MIN_FIRMWARE_T48` in `protocol/t48.rs` is `0` (no hard floor),
matching upstream C minipro, which compares firmware against a per-model
*expected* version (`0x127` for T48) and only warns — it never refuses to
connect. Do not reintroduce a nonzero T48 floor without verifying a real
command-set dependency; firmware numbers are not comparable across models.
TL866A/CS likewise has no enforced floor (`MIN_FIRMWARE_A` is unused).

## `minipro -t` panic on T48 — hardware check used TL866II+ pin domain (fixed)

`T48Protocol` was a plain re-export of `Tl866iiPlusProtocol`, so the
hardware self-test ran with TL866II+ assumptions: byte-per-pin state reads
(`read_buffer[7 + pin]` for pins 1..21) and TL866II+ pin tables. The T48
returns ~16 bytes from READ_PINS with pin states **bit-packed** at
`msg[8 + pin/8]`, so every VPP pin reported "Bad" and pin 9 panicked
(`len is 16 but the index is 16`).

**Fix:** `Tl866iiPlusProtocol` now carries an `is_t48` flag
(`T48Protocol::new_t48()`); `hardware_check` branches to a port of
upstream `t48_hardware_check` in `protocol/t48.rs` — T48 pin tables (17
VPP / 34 VCC / 35 GND entries with byte offsets 8–16), `zif_pin_state`
bit-unpacking, `zif_no_io` (unconnected ICSP pins 52/54/56), per-pin
cross-short checks, logic drive tests at both levels, and the OVC tail.
Note the pull-up/pull-down opcodes are **swapped** between models:
T48 `0x31`=pull-ups/`0x32`=pull-downs vs TL866II+ `0x31`=pull-downs/
`0x32`=pull-ups.

**Divergence warning:** upstream still dispatches T48-specific pin-driver
functions that we have not ported (`t48_set_zif_direction/state`,
`t48_get_zif_state`, `t48_set_pin_drivers`, `t48_set_voltages`, the OVC
trip level at `msg[0x34]`). The shared TL866II+ implementation remains in
use for those paths — if ZIF pin state/direction or voltage overrides
misbehave on real T48 hardware, port the corresponding `t48.c` functions
rather than assuming TL866II+ layout. (`t48_begin_transaction` SPI-clock
fields and the read/write payload path have since been ported — see the
next entry.)

## T48 reads/writes > 64 bytes stall — payload must use EP2 only (fixed)

Symptom: `Protocol error: hardware fault or protocol violation` (or
`transfer was cancelled`) on the first "Reading Code" block for any T48
chip whose `read_buffer_size` exceeds 64 bytes (e.g. ATMEGA328P@DIP28 at
`0x100`, BY25Q128@SOIC8 at `0x1000`), while a chip with `read_buffer_size`
`0x40` (ATTINY85) read fine.

**Root cause:** for payloads larger than 64 bytes the TL866II+ firmware
interleaves the transfer across two bulk endpoints (EP2 + EP3), so the
shared code submitted concurrent `bulk_in`/`bulk_out` transfers on both.
The T48 firmware never services the EP3 endpoint during read/write block
operations — upstream `t48_read_block` calls `read_payload2(..., 0)` and
`t48_write_block` calls `write_payload2(..., write_buffer_size, 0)`, where
`limit == 0` means "single endpoint, EP2 only". Pending EP3 transfers on
T48 stall (`Fault`) or sit unsubmitted and get torn down (`Cancelled`).

**Fix:** when `is_t48` is set, `read_block` reads every page type over
EP2-IN only via `read_payload_limit(len, 0)` — including MP_USER, which
the TL866II+ reads over the command endpoint instead — and `write_block`
always sends an 8-byte header on EP1 followed by a `write_buffer_size`
EP2-OUT payload (a short final block is padded; upstream transfers
`write_buffer_size` bytes regardless of `ds->size`). `write_payload_limit`
now treats `limit == 0` as single-EP2-OUT like upstream (`!limit`);
`read_payload_limit` already handled it.

Related fixes in the same area (shared TL866II+/T48 code had drifted
from upstream packet layouts; upstream's `t48.c` and `tl866iiplus.c`
versions of these are byte-identical):

- `read_fuses`/`write_fuses`: `protocol_id` at `msg[1]`, `items_count` at
  `msg[2]`, `code_memory_size` (`- 0x38` on write — upstream notes a
  firmware quirk) at `msg[4..8]`, fuse data at `msg[8]`; the response's
  first 8 bytes are a header, so fuse data is returned starting at
  `resp[8]`. `write_fuses` does not read a response.
- `erase`: `num_fuses` at `msg[2]`, PLD flag at `msg[4]`, 15-byte packet.
- `protect_off`/`protect_on`: command only — the firmware sends no
  response, and reading one could block for the full transfer timeout.
- `get_ovc_status`: `error`=`msg[0]`, `c1`/`c2`=LE16 at `msg[2]`/`msg[4]`,
  `address`=LE32 at `msg[8]`, OVC flag at `msg[12]` (was parsed at wrong
  offsets).
- `read_jedec_row`/`write_jedec_row`: commands are `0x1D`/`0x1E` with
  `protocol_id` at `msg[1]`, row size in bits at `msg[2]`, row at
  `msg[4]`, flags at `msg[5]`; row data at `msg[8]` on write and at
  `resp[0]` on read.
- `read_calibration`: byte count is LE16 at `msg[2..4]` in a 64-byte
  command.
- `unlock_tsop48`: a 48-byte packet — 8 random bytes at `msg[8..16]` with
  a CRC16 packed into `msg[10]`/`msg[12]` and the original bytes echoed to
  `msg[16]`/`msg[17]`; reads an 8-byte status.
- `get_system_info`: the request is a 5-byte command and the response can
  be 80 bytes; T48/T56/T76 use a shifted field layout (`device_code` at
  `resp[24]`, `serial_number` at `resp[32]`, `hardware_version` reported
  as 0) vs TL866II+ (`8`/`16`/`40`).
- `begin_transaction` (T48): `msg[24] = 1` enables the SPI clock override
  at `msg[28]` when `can_adjust_clock` is set — without it `--speed` was
  silently ignored on T48.
- `read_block`/`write_block` command byte for MP_USER is `0x0B`/`0x0A`
  (`READ/WRITE_USER_DATA`), not the fuse `READ/WRITE_USER` (`0x06`/`0x07`).
- `pin_test`, `unlock_tsop48`, and `read_calibration` have no upstream
  T48 handler and now return `UnsupportedOperation` on T48 instead of
  running TL866II+ commands against different hardware — the II+
  pin-test bit-bang commands (0x2D-0x36) target the II+ pin-driver
  domain, which the T48 does not share (the same reason `hardware_check`
  needed its own port). Pin-test surfaces were aligned to TL866II+-only
  accordingly: the `-z` model gate and help text, the GUI Diagnostics
  button, the pre-operation "Pin Contact Check" (default-on — without
  the fix every T48 operation would abort), and the autodetect
  pre-check, which upstream's `auto_detect` also runs on TL866II+ only
  (other models print "not supported" and continue).
  Note this is "unimplemented upstream", not "impossible on T48":
  XGPro's Pin Detect does run on T48 (vendor manual + XGecu forum
  tid=802) via its own single-command protocol — `0x3E` carrying the
  chip ID, returning a per-pin contact bitmap (ZIF1-40 + ISP1-16).
  Documented with USB captures at https://proghq.org/wiki/XGecu_Protocol,
  which is also the best existing reference for the rest of the T48
  pin-control protocol (0x2D-0x36 command maps, 0x29 AUTO_FIND, 0x33
  MEASURE_VOLTAGES, 0x24 adapter DRM). Do NOT conflate T48 `0x3E` with
  T76 `0x3E` — same opcode, different protocol: the T76 form is a bare
  16-byte request whose 32-byte reply carries a real contact bitmap at
  bytes 16-21 (48-pin ZIF; DIP pin d of an N-pin part = ZIF pin
  `d + 24 − N/2`), verified by upstream MR !304's XGPro captures. We
  previously believed it "adapter-init only, corrupts reads standalone"
  (xgecu-pro finding) — the corruption was the undrained reply desyncing
  the next response, and the adapter-init use is real too; both are
  true. `pin_test_t76` is now implemented for plain DIP parts.
  Ordering matters twice over: the detect must run inside the
  transaction (`0x3E` → recv → `end_transaction`, matching upstream),
  AND the T76 keeps its FPGA in pin-sense mode until the algorithm
  bitstream is re-uploaded — `begin_transaction` alone doesn't restore
  chip driving, and `bitstream_uploaded` stays set, so without the
  forced re-upload every subsequent command reads contact-matrix bytes
  (verified: chip ID `0x0000fcff` instead of `0x001e950f`, sticky across
  ops with the check off, and a second detect returned all-bad).
  `pin_test_t76` clears `bitstream_uploaded` before re-beginning —
  mirroring XGPro's order, where `0x3E` always precedes the bitstream
  (the NAND/eMMC adapter inits do the same).
- `write_block` (TL866II+ path): upstream always transfers
  `write_buffer_size` payload bytes even when the final block is short
  (it reads ahead into padded file data). We now pad short blocks to
  `write_buffer_size` with `blank_value` before the EP2/EP3 split so the
  transfer length matches what the firmware drains — same fix as the
  T48 path. A `ds->size < write_buffer_size` block ≥ 57 bytes would
  previously have left the firmware waiting for the remainder.
- `read_jedec_row`/`write_jedec_row` put the row size **in bits** at
  `msg[2]`; we currently derive it as `data.len() * 8`, which overstates
  by up to 7 bits when the JEDEC fuse count isn't byte-aligned (upstream
  passes `js->size` verbatim). Harmless today — no caller constructs
  `JedecSet` yet — but if JEDEC fuse-map write support is wired up
  later, thread the exact fuse count through rather than inferring it
  from the packed byte length.

## `do_write` called `erase_chip` before `begin_transaction`

The handle had no active device, so the firmware returned "Protocol error:
no device selected". Fixed by calling `begin_transaction(device)` before
`erase_chip`.

## Global `select-none` prevented text selection

Adding `select-none` to the root app container blocked selection everywhere
including terminal logs. Fixed by only applying it conditionally during
active drag operations.

## `verify_chip` panic when file smaller than device

`verify_chip` read the reference file but did not pad it to device size.
When auto-verify ran after a write with a smaller file,
`expected[offset..]` panicked at offsets beyond the file length. Fixed by
resizing the expected buffer to `size` with blank_value padding, matching
`write_chip` behavior.

## USB sleep/wake Code 10 (Windows)

When a Windows laptop goes to sleep with the programmer connected, the USB
host controller suspends the port. On wake, the WinUSB driver sometimes
fails to re-initialise the device, leaving it in a Code 10 state ("This
device cannot start"). The device shows a yellow triangle in Device Manager
and cannot be opened by the app until physically replugged.

**Root cause:** Windows USB power management (selective suspend). Not a bug
in our code — the device is broken at the OS driver level.

**Workaround for users:**
1. Unplug the USB cable, wait 20-30 seconds, plug it back in
2. Click the reconnect button in the GUI (it retries for ~15 seconds)
3. To prevent recurrence: disable "USB selective suspend" in Windows Power
   Options, or uncheck "Allow the computer to turn off this device to save
   power" for the USB root hub in Device Manager

**App-side mitigation:** `force_reconnect` retries 8 times over ~15 seconds
with increasing delays. The error message instructs the user to unplug,
wait, and replug. The reconnect button tooltip also mentions the 20-30
second wait.

## Voltage display and overrides used wrong lookup tables (fixed)

`VoltagesDto` and `apply_voltage_overrides` in `commands.rs` converted raw
database voltage values using a single hardcoded 16-entry table that only
matched T48/T56 firmware encoding. TL866A and TL866II+ use different
encodings (e.g. TL866A VPP code `0x00` = 12.5V, not 9V), so the GUI showed
wrong voltages for those programmers.

**Fix:** Both now use `minipro_core::device::{vcc_voltage_table,
vpp_voltage_table, voltage_name, lookup_voltage}` which select the correct
table per `ProgrammerModel`. The model is read from
`AppState::programmer_info`; when no programmer is connected, falls back to
TL866II+ tables.

## GUI voltage dropdowns used hardcoded option lists (fixed)

The Advanced voltage override section in `App.svelte` used hardcoded
`VPP_OPTIONS` and `VCC_OPTIONS` constants that only matched the XG
(T48/T56) tables. TL866A and TL866II+ users saw invalid options, logic ICs
showed VPP/VDD dropdowns that can't be used, and T56/T76 custom-protocol
devices showed options when overrides aren't supported.

**Fix:** Added `get_voltage_options` Tauri command in `commands.rs` that
returns `VoltageOptionsDto { vcc, vpp, is_logic }` from the per-model
voltage tables. The frontend `voltageOptions` store in `device.ts` is
loaded via `$effect` in `App.svelte` whenever `$programmer` or
`$selectedDevice` changes. Dropdowns are populated from the backend
response; VPP is hidden when null (logic ICs, custom protocol), VDD is
hidden for logic ICs, and "Voltage overrides not supported for this device"
is shown when both are null. Override values reset to empty on
device/programmer change.

## CLI `--vcc`/`--vdd`/`--vpp` overrides used wrong voltage tables (fixed)

`apply_overrides` in `minipro-cli/src/main.rs` mapped voltage names to
**sequential indices** of a single hardcoded 16-entry table for all
programmer models. On TL866II+ (and TL866A, T48, T56, T76) the firmware
expects model-specific **encoded** values, so overrides sent the wrong
codes — e.g. a `--vcc` sweep on a logic IC produced 5 V on every run
(verified on a scope). Upstream C minipro rejects `--vcc` entirely for
logic ICs (their `vcc_table` is NULL for logic devices).

**Fix:** `minipro-core/src/device.rs` now has the full upstream table set
(`TL866A_*`, `TL866II_*`, `XG_*`, `XG_PLD_VPP`, `T48_BB_*`,
`LOGIC_VCC_VOLTAGES`) plus `vcc_voltage_table()` / `vpp_voltage_table()`
(per-model selection, mirrors upstream `load_device()`) and
`lookup_voltage()` (case-insensitive, tolerates trailing `V` and `.0`).
`apply_overrides` takes the programmer model and validates against these
tables.

**Logic-IC `--vcc` is now supported** (upstream advertises the voltages in
device info but offers no way to select them): valid values are exactly
`1.8`, `2.5`, `3.3`, `5` (encodings `0x03`/`0x02`/`0x01`/`0x00`, sent in
`msg[1]` of the logic-test command). `--vpp`/`--vdd` on logic ICs are
rejected. Caveats: the programmer drives logic inputs at ~3.3 V regardless
of VCC, and its input thresholds don't scale — sub-3.3 V tests are stress
indicators, not conformance tests.

**Related fix:** `build_logic_device` in `database.rs` matched the
logicic.xml `voltage` attribute against `"5"`/`"3.3"` etc., but the XML
stores `"5V"` — every entry fell through to the 5 V default. Now parsed via
`lookup_voltage(LOGIC_VCC_VOLTAGES, …)`; unknown voltages are a hard error.

**Note:** the "Voltage display uses wrong lookup tables" entry above claims
T48/T56 use sequential-index tables; upstream actually assigns the encoded
`xg_*` tables to T48/T56/T76 as well, so that entry's table breakdown should
be revisited when the GUI display bug is fixed.

## CLI warns when VCC override differs from database default (fixed)

When `--vcc` (or `-o vcc=...`) changes VCC away from the database default,
the CLI prints a warning to stderr:
```
WARNING: VCC overridden from 5V to 3.3V; results may be unreliable for this chip.
  The database default is 5V. Reading or blank-checking at a different VCC may produce false results (e.g. all 0xFF).
```
This prevents silent false positives (e.g. blank-checking a 5V EPROM at
3.3V reports "BLANK" because the chip can't power up). The override is
still applied — the warning is informational, not blocking. Logic ICs get
the first line only (no "false results" explanation, since logic tests at
different VCC are intentional stress tests).

## Chip ID read had wrong type byte, endianness, and length (fixed)

`get_chip_id` in all protocol implementations had three bugs compared to
the upstream C minipro:
1. **Wrong type byte**: TL866II+ read `resp[1]` as the ID type; should be
   `resp[0]` (matching upstream `msg[0]`)
2. **Fixed 4-byte ID read**: Always read 4 bytes little-endian. Should read
   `chip_id_bytes_count` bytes (1-4) with endianness based on ID type (LE
   for type 3/4, BE otherwise)
3. **Overly strict minimum length**: Required 6 bytes minimum. Should only
   require `2 + chip_id_bytes_count`

**Impact:** Write operations failed with "Response too short: expected 6
bytes, got 4" on TL866II+ for chips with 2-byte IDs (e.g. 27512@DIP28).
Blank check was unaffected (doesn't read chip ID).

**Fix:** Changed `get_chip_id` trait signature to take `&Device` so
`chip_id_bytes_count` is available. All four protocol implementations
(TL866A, TL866II+, T56, T76) now use the same logic: read `resp[0]` as
type, read `chip_id_bytes_count` bytes from `resp[2..]` with correct
endianness.

## Duplicate `--skip-id` / `--skip-device-id` flags diverged from upstream (fixed)

The CLI had two separate flags for skipping chip ID verification:
- `-x` / `--skip-id` — controlled the top-level `check_chip_id()` call
  before write/read
- `--skip-device-id` — controlled the per-operation `check_device_id`
  parameter passed to `erase_chip`, `write_chip`, `read_chip`,
  `verify_chip`

These looked identical in `--help` but gated different code paths. Passing
`-x` alone skipped the top-level check but per-operation checks still ran.
Passing `--skip-device-id` alone did the opposite. Neither matched
upstream: the C minipro has a single `-x` / `--skip_id` flag that is
**explicitly rejected** in write/erase mode (enforced at `main.c` lines
1062-1067).

**Fix:** Removed `--skip-device-id` entirely. `-x` / `--skip-id` now
controls both code paths (top-level and per-operation). Write and erase
actions with `-x` are rejected with an error message directing the user to
`-y` / `--continue-id` (which reads the ID but warns instead of aborting on
mismatch — matching upstream `--no_id_error`).

## `-y` / `--continue-id` didn't propagate to per-operation checks (fixed)

After consolidating `-x`/`--skip-device-id`, `-y` printed "WARNING: chip ID
mismatch — continuing" at the top-level check, but the per-operation
`check_chip_id` calls inside `write_chip`, `read_chip`, `verify_chip`, and
`erase_chip` still ran and aborted with a hard error. The `continue_id`
flag only gated the top-level check.

**Fix:** Consolidated to a single check point (matching upstream's
architecture). The top-level `check_chip_id` call now covers write, read,
erase, and verify. All per-operation `check_device_id` parameters are
`false` — the top-level check handles `-x` (skip), `-y` (warn + continue),
and the default (error) in one place. This also fixes batch mode:
previously the ID was re-checked for every chip in a batch; now it's
checked once at the start.

**Cleanup (done):** The `check_device_id: bool` parameter has been removed
from the core API (`read_chip`, `read_chip_buffer`, `write_chip`,
`write_chip_bytes`, `verify_chip`, `verify_chip_bytes`, `erase_chip`) and
from `BatchConfig` — callers had all passed `false` since the
consolidation above. The GUI keeps its `check_device_id` *option*, which
gates the explicit pre-operation `check_chip_id` calls (the user's
"skip ID check" escape hatch, analogous to CLI `-x`).

## `erase_chip` didn't check `can_erase` flag (fixed)

`erase_chip` in `operations.rs` unconditionally called
`handle.protocol.erase()` without checking `device.flags.can_erase`.
Upstream minipro checks this flag in `erase_device()` (main.c line 1738)
and silently skips the erase for chips that don't support electrical erase
(e.g. UV EPROMs like the 27512). Our code was sending erase commands to the
programmer for UV EPROMs, which could apply VPP pulses to pins not meant
for electrical erase — undefined behavior and a potential safety issue.

**Fix:** `erase_chip` now checks `device.flags.can_erase` and returns
`Ok(())` early if false. The CLI also checks `can_erase` before showing the
"Erasing..." spinner. For explicit `-E` on a non-erasable chip, the CLI
prints "This chip does not support electrical erase (use UV light for UV
EPROMs)." instead of silently succeeding. For auto-erase before write on a
non-erasable chip, the erase step is silently skipped (matching upstream —
the write proceeds without a pre-erase).

## Favorited device name failed to resolve under a different programmer (fixed)

A favorite saved while a TL866A was connected (e.g. bare `PIC16F628A`)
silently failed `select_device` under a T76 — the T76 database section only
has package-qualified names (`PIC16F628A@DIP18` etc.), so the invoke
rejected and `selectedDevice` stayed null with no visible error. Device
names are not portable across `infoic.xml` sections: the display name is
the record key and naming conventions differ per programmer family.

**Fix:** `check_favorite_devices` (commands.rs) reports per favorite whether
its exact name resolves for the connected model, using a single-pass
`list_devices_by_model()` in `database.rs` (per-section grouping + `pin_map`
model flags). `DeviceSelector` hides favorites that don't resolve; they
stay in `localStorage` and reappear on a compatible programmer. An earlier
approach that auto-selected a same-base-name variant on click was reverted —
substituting `ATMEGA328P` for `ATMEGA328P@DIP28` silently picked a
potentially different package variant and was too surprising.

## T76 streamed reads misalign after an abandoned stream — silent one-block image shift (fixed)

T76 bulk reads are **firmware-pushed streams**, not per-block
request/response: the first `read_block` call sends one `CMD_READ_CODE`
(`size`, `address`, `total_blocks`) and the firmware then streams all
`total_blocks × size` bytes continuously on EP82; subsequent calls only
`bulk_in` another `size` bytes. Any op that stops consuming mid-stream —
`blank_check` returning `NotBlank` on the first non-blank byte (the most
common trigger: it exits after block 0 on any programmed chip), a
`verify_chip` mismatch, an aborted read — leaves roughly one buffered
chunk undelivered in the EP82 FIFO. The next streamed read consumes that
stale chunk as "block 0", then the fresh stream follows: the returned
image is the true data **shifted up one block** with the real last block
lost. Because every block is still genuine chip data (just displaced),
the corruption is invisible to a casual check — observed in the field as
`[C1, C0, C1, C2, …]` where block 0 was stale, or an all-zeros block 0
on a fresh connect after a previous session's abandoned stream.

Confirmed by block-level comparison against a TL866A dump of the same
chip (ground truth CRC `c56d40d3`): the "corrupted" T76 read was
byte-identical data offset by exactly one 4 KiB block.

**Fix:** `UsbDevice::drain_read_pipe()` (T76-only, ~100 ms no-op on a
clean pipe) discards queued EP82 data, called at the top of
`t76::read_block` when `ds.init` — i.e. before every new stream kickoff.
Do NOT "optimize" by removing it, and be aware that adding a new
early-exit to any streamed-read consumer reintroduces the poisoning; the
drain is what makes early exits safe. Symptom to recognize: a dump whose
blocks are all real-looking data but whose CRC matches a one-block
rotation of the reference, or a first block of all-0x00 on a chip that
isn't blank there.

Related: `minipro.exe` has been observed not exiting after T76 ops
(needs `taskkill` — suspected handle-release issue) and one
`--health-check` run hit a mid-stream `USB transfer timed out` — both
possibly the same wedged-pipe state. If either recurs, investigate
whether `end_transaction`/disconnect should also drain or reset EP82.

## TUI editing-state key swallow — search focus dead-ends navigation

Modal/editing blocks in `app.rs::handle_key` return early and swallow
every key without an explicit arm. The search-editing block handled
text-editing keys only, so while `/` was focused, ↑/↓/PgUp/PgDn did
nothing and Enter merely left edit mode — the results list was
reachable only by discovering Esc first. Fix: the search block maps
arrows to `move_cursor` (results navigate while typing, the fzf
convention), Enter exits + activates the highlighted device, and
Tab/BackTab exit the field + cycle panes; Esc remains the pure cancel.
Three distinct exits — commit, move-on, abandon. When adding new
editing/modal states, either route navigation keys deliberately or
document why they're dead — "input focus eats arrows" reads as a hang
to users.

## TUI resize repaint strategy — atomic frames, no throttling

`run()` in `crates/minipro-tui/src/main.rs` repaints on every resize
burst — deliberately **not** throttled or debounced. Three attempts
established that paint timing was never the real problem:

- **Repainting per step "flickered" — but the flicker was write
  tearing, not paint frequency.** `io::Stdout` is a `LineWriter` with
  an ~8KB buffer; a full repaint is tens of KB of escapes, so each draw
  flushed several times mid-frame and the terminal composited a torn
  half-painted screen — perceived as contents shearing vertically. The
  backend now writes through `io::BufWriter::with_capacity(256 * 1024,
  stdout)` — one write per draw, atomic frames. **Do not** revert to
  raw `Stdout` or shrink the buffer below a frame's escape volume.
- **Debouncing (paint only after a quiet gap) is worse**: the OS
  reflows the last frame at the new size, so the screen shows stale
  misaligned content for the whole drag and reads as frozen (tried and
  reverted in e466b6d).
- **Throttling repaint rate causes a subtler artifact**: during rapid
  *shrinking* drags, skipped paints leave a stale too-wide frame on
  screen; Windows Terminal reflow-wraps the overhanging rows (the
  separator/`┤`/keybar reach the last column) and the bottom line
  scrolls off — contents jump up ~1 row until the next paint. Prompt
  repaints keep the stale window smaller than the reflow interval.

Related: both responsive breakpoints (the <80×24 message screen and the
~100-col right-pane collapse) use a dead band in `App::note_size` —
leaving a regime takes a few more cells than entering it. Without
hysteresis, a drag parked on a boundary alternates between structurally
different layouts every repaint, which reads as violent jumping rather
than flicker. The `]` override is cleared only on a real regime
crossing, so it survives a mid-drag wobble across 100 cols.

Two more mid-drag blanking mechanisms are guarded in `run()`:

- **Drain starvation** — an unbounded event drain lets a continuous
  event flood postpone `term.draw` indefinitely; contents "disappear"
  until the stream slows. The drain is capped at ~8 ms so a paint is
  always imminent. Do not remove the deadline.
- **Transient degenerate sizes** — conpty can report a 0-row/col size
  mid-resize; drawing at it resizes buffers and `clear()`s, producing a
  blank frame until the next good size. `run()` checks
  `terminal::size()` itself and skips the draw when either dim is 0.

`MINIPRO_TUI_DEBUG_PAINT` (any value) overlays draws-per-second and the
painted size on the keybar — distinguishes starved repaints (0 d/s
during a drag) from terminal-side compositing artifacts.

## T48 firmware update silently shared the TL866II+ parser — wrong format, always rejected (fixed)

`t48.rs` re-exports `Tl866iiPlusProtocol` as `T48Protocol`, so
`Protocol::firmware_update` on a T48 ran `firmware_update_tl866` — the
`UpdateII.dat` parser, which gates on family `0xf8cc`. Every genuine T48
image (`0xf048` family, 276-byte blocks, no XOR table) failed the version
check with "Unsupported firmware version". Safe-fail — the check precedes
any USB write — but the feature was a stub: upstream has a dedicated
`t48_firmware_update` that was never ported.

**Fix:** `t48::firmware_update_t48(handle, dat, out, progress)` ports
`t48.c::t48_firmware_update` verbatim (16-byte header, `0x114`-byte
blocks, `0xCDEF89AB45670123` bootloader magic @8, `0x3F` reset +
`handle.reconnect(bool)` following the T56 handle-based pattern), and
`operations::firmware_update` dispatches `ProgrammerModel::T48` to it.
The shared trait impl returns `UnsupportedOperation` when `is_t48`,
mirroring T56. Full format + wire spec: `docs/FIRMWARE-FORMATS.md`.

## "Hardware version" is always 0 on T48/T56/T76 — never compare it (fixed)

Upstream `minipro.c` hardcodes `handle->hw = 0` for T48/T56/T76; only
TL866A/CS/II+ read a real hardware byte (sysinfo `msg[40]`). The firmware
display string is `{hw}.{major}.{minor:02}`, so `00.1.03` on a T48 means
firmware **1.03** — the `00` is a constant, not a revision. Downloader
filenames (`firmware-T48-01.1.35.dat`) carry XGecu's product-line label,
so the file's first component is *always* `01` while the device's is
*always* `00`.

The GUI's update-confirm `firmwareVersionNote` treated first-component
mismatch as a "hardware revision differs" warning — it would have fired
on every T48 update, telling users their image was incompatible when
`1.03 → 1.35` is a routine same-line upgrade.

**Fix:** `firmwareVersionNote` compares `{major}.{minor}` (the low u16 of
the file version, which is what the device reports) and only evaluates
the hw-rev warning when the installed side reports a real hw byte
(`installed[0] !== 0` — TL866A/II+).

## T48 `0x3E` pin-detect only works with pin drivers idle (fixed)

The T48 contact bitmap reads **driven-pin state**, not socket contact,
when a transaction is active: a fully seated DIP-8 returns
`0F 00 00 00 F0` (ZIF 1-4 + 37-40, all contacts good) after
`end_transaction`, but `01 00 00 00 C0` inside one — every driven pin
reads open, so good chips report random bad contacts and operations
abort on the pre-op gate. XGPro runs pin detect *before* beginning the
transaction for the same reason.

**Fix:** `pin_test_t48` sends `end_transaction` (0x04), issues `0x3E`,
then re-issues `begin_transaction` so the caller's transaction state is
restored transparently. Do not hoist the `0x3E` send above the end, and
do not run it "inline" to save the re-begin — in-transaction results are
garbage by design. Also confirmed from the same capture: the request's
`chip_id` field is ignored (all values return identical responses); the
bitmap is `resp[8..13]` LSB-first, bit set = contact.

## TL866II+ pin test read garbage inside a transaction — same idle-driver constraint as T48 (fixed)

The TL866II+ bit-bang pin test (`pin_test_tl866`) has the same
idle-driver requirement as the T48 `0x3E` path, but the port ran the
upstream sequence verbatim wherever the caller invoked it — and every
minipro-rs frontend invokes the pre-op pin check *inside* the live
operation transaction (upstream runs it transactionless in `main`, so
the verbatim port was wrong in context). The failure is structural, not
noise: the test injects current through the *unpowered* chip's substrate
diode network by driving the chip's GND pins HIGH (`SET_DIR` marks them
output, `SET_OUT` raises them) and reading whether each tested pin
overrides its weak pull. Inside a transaction the firmware has applied
the device's voltage routing — VCC is live on the chip and the GND pins
are hard-routed through the power mux, which the `0x2D`–`0x36` bit-bang
domain cannot override — so no substrate current flows, pulls win, and
connected pins read as open. Symptom: most pins reported bad in a
structured chip-geometry-dependent pattern (pins near live rails pass
trivially) while XGpro and upstream C minipro passed the same chip in
the same socket. First external bug report (GitLab work item #16,
tonig1485) — the TL866II+ path had never been validated on real
hardware; only T48/T76 had.

**Fix:** `pin_test_tl866` now mirrors the T48 dance — end the
transaction (`reset_state` for `custom_protocol` bit-bang sessions,
matching `handle::end_transaction`), wait 20 ms for the chip's rail
capacitance to bleed off (upstream never needed this: it never powered
up first), measure, then re-issue `begin_transaction`. The re-begin is
unconditional because `pin_contact_check` is only reachable with an
active transaction (`handle.device` is `Some` only between begin and
end). The measurement runs with error capture so the caller's
transaction is restored even when a USB transfer fails mid-bit-bang.
Do not hoist the measurement above the end-transaction or skip the
re-begin — same rule as the T48. A latent second bug went with the old
code: the bit-bang's trailing `END_TRANS` destroyed the caller's
transaction even when the test passed; it is now harmless because the
protocol re-begins afterward. Note the T76 path (`pin_test_t76`) does
its own bitstream-invalidating re-begin for the same reason — the
constraint is family-wide.

**Validated on real TL866II+ hardware** (the reporter, firmware
04.2.132, M27C512@DIP28): seated chip passes, empty socket reports all
pins bad, and one insulated pin reports exactly that pin bad with all
others passing — spatially resolved proof of genuine measurement, not
a vacuous pass. The TL866II+ pin-test path thereby joins T48/T76 as
hardware-verified.

## T76 all-zeros chip ID / reads on one physical chip can be silicon marginality (environmental)

Observed on a pair of ATTINY85V DIP-8 parts: chip A reads
`0x1e930b` and programs fine on T48, T76, and TL866A; chip B reads
`0x0000` chip ID and all-`0x00` data **on the T76 only**, while the
same chip works on T48 and TL866A. Upstream C minipro on the same T76
reproduces the failure identically (`expected 0x1E930B, got 0x0000` —
same `ATTINY_A2` algorithm, FPGA reset OK), so the port is faithful:
the T76's FPGA-driven timing exposes a marginal die that the
bit-banged paths tolerate.

The observed part was genuine (new from an authorized distributor),
so clone/remark is not required for this failure — parametric
outliers ship in genuine lots. Eliminations performed on chip B:
reseat + lead inspection, per-pin ESD-diode DMM test (all pins
healthy ~0.5-0.6 V), `--pulse` stretch to 500 us, and the ICSP
physical path — all failed identically on the T76. Note the
diagnostic flags that *don't* reach this device: `--spi_clock` is
silently ignored (`can_adjust_clock` only arms for SPI-flash
protocols, not AVR `0x1e`), and `--vcc`/`--vdd`/`--vpp` are rejected
(`chip_info=0x81` is not a voltage-adjustable class). `--pulse`
(`msg[12]`) is the only timing knob that flows to the T76 algorithm
for this entry.

Mechanism: same `ATTINY_A2` bitstream, different execution
substrate. The T48/TL866A drive pins from MCU firmware loops with
microseconds of natural slop; the T76 runs the algorithm as an FPGA
bitstream at hardware-clock precision, likely at minimum legal
setup/hold. A die whose HVSP-entry or input-threshold window is
narrower than nominal gets forgiven by the sloppy path and missed by
the precise one — direction is not inherent, a different marginal
unit could fail on T48 and pass on T76.

**Diagnostic rule before suspecting a port bug:** if one unit fails
but a sibling of the same device entry succeeds on the same
programmer and algorithm, and upstream C minipro reproduces the
failure, treat it as chip marginality — reseat, inspect/clean leads,
DMM-compare ESD diode drops, try `--pulse` and the ICSP path, and
swap the chip. A `0x0000` ID with a successful "FPGA Reset OK" means
transport and bitstream are working; the die simply isn't answering
within the programmer's window.

## T76 logic test ran against the wrong FPGA bitstream (fixed)

`T76Protocol::logic_ic_test` reused the TL866 two-pass path verbatim,
which assumes the pull-up/pull-down direction is a runtime flag on one
engine. On the T76 the pull direction is baked into the FPGA
configuration: upstream `t76_logic_ic_test` uploads `TestLgcPull`
before the pull-up pass and `TestLgcDown` before the pull-down pass
(`protocol_id = IC2_ALG_NONE`, util-algorithm variants `0x0300`/`0x0200`
from `algorithm.xml`).

The visible symptom was diagnostic: a good 7408 (verified on T48 and
TL866A) failed every vector expecting `H`. `begin_transaction` had
loaded `Test_100M` (util index 0 — logic devices carry `variant = 0`),
so the 0x28 vector command ran on the SRAM-test engine and outputs
read low. Vectors expecting `L` passed trivially; only the all-high
vector failed — the signature to look for.

The fix orchestrates bitstream upload + vector pass per direction in
`operations::logic_ic_test` (T76 branch), shares `do_ic_test_pass`
with the TL866 path, and calls `protocol.invalidate_bitstream()`
afterwards so a stale `TestLgcDown` isn't mistaken for the next
device's algorithm. T56 needs no per-pass upload — its TTL1/TTL2
bitstream honors the runtime pull flag, so the shared path stays.

## Missing input file reported as "USB error" — and the chip got erased first (fixed)

`minipro -p <chip> -w missing.bin` failed with
`USB error: The system cannot find the file specified. (os error 2)` —
two bugs stacked:

1. `nusb::Error` is an `io::Error` alias, so the blanket
   `impl From<nusb::Error> for MiniproError` covers **every** `io::Error`
   in the codebase, including `std::fs` failures. `read_file`'s
   `std::fs::read(path)?` produced `MiniproError::Usb`, which prints
   "USB error: <os message>" — a file-not-found masquerading as a USB
   failure (it sent a T76 SPI write investigation chasing phantom
   endpoint/transaction problems; the write path itself was fine).
2. The CLI opened the input file only inside `write_chip`, **after**
   the auto-erase — a bad path cost a full chip erase for nothing.

`read_file`/`write_file` now reclassify `Usb(io)` into
`FileFormat("cannot read|write {path:?}: {io}")`, and the CLI pre-reads
the input before the protect/erase sequence and writes the buffer via
`write_chip_bytes`. Guard: any new bare `?` on an `io::Error` result
silently becomes `Usb` — wrap file I/O with an explicit `map_err`.

## SPI-NAND geometry is packed, not missing — `code_memory_size == 0` is the signature (fixed)

~1900 SPI-NAND entries in `infoic.xml` report `code_memory_size = 0` —
not a data omission but XGecu's packed encoding: `page_size` holds the
**block count**, `pages_per_block` carries vendor flags in its top byte
(real count in the low 24 bits), and `write_buffer_size` is page + spare.
Upstream `database.c` (Matt Brown, MR #292) unpacks it as
`code_memory_size = blocks × pages_per_block × (page+spare)` when the
signature matches: NAND protocol `0x2d`, zero size, top-byte flag set —
a deliberately tight signature so properly-sized parallel NAND and all
other devices pass through untouched. `data_memory2_size` is also a
packed leftover and is cleared, otherwise it reads as a spurious "user"
section. The fix-up is **excluded on INFOIC (TL866A/CS) sections** —
upstream's `version != INFOIC_DATABASE` gate; our equivalent is the
`Tl866a|Tl866cs` model check in `build_device`.

Two use-site details mirrored from upstream:

- `pages_per_block` reaches the wire and size math as `uint16_t`
  upstream — our `u32` field needed `& 0xffff` at the four T76 sites.
  The `CMD_NAND_PROGRAM` command writes ppb as a 4-byte LE field where
  raw flag bits would leak onto the wire, and
  `(ppb * page_or_blocks) > 0x10000` in the begin prelude overflows u32
  when the packed value is still present.
- `page_size` is **left in place** as the block count — the
  begin-transaction prelude (`pre[10..14]`) needs it verbatim.

Verified on real data: `GD5F1GQ5UExxG(x4)@WSON8` reports
`0x8800000` (1024 × 64 × 0x880) post-fix — was `0` bytes with
`pages_per_block = 2147483712`.

## TL866A/CS firmware hangs on `MP_FUSE_USER` — never send it (constraint)

The TL866A/CS firmware does not answer the user-id fuse-type request
(`MP_FUSE_USER = 0x00`): the read stalls indefinitely — first observed
in the GUI where the user-fuse read had to be dropped ("user fuse read
hangs firmware"). Upstream C minipro has the same exposure; it just
isn't hit often.

Rule: `read_fuses`/`write_fuses` in `operations.rs` gate the user-id
section on `handle.info.model` — `Tl866a`/`Tl866cs` emit **no**
`user_idN` rows on read and skip the section on write (with a
`log::warn` when a config file still carries `user_id` lines). Any new
caller that touches `MP_FUSE_USER` directly must keep the same gate;
the binary `-c user` page (`MP_USER = 0x02`, a different command) is
unaffected and works on all models.

## TL866A update.dat: `ENC_FIRMWARE_SIZE` was 0x25C00, not 0x25D00 (fixed)

`firmware_update_tl866a` sliced the two encrypted firmware images at
154,624 bytes (`0x25C00`) instead of upstream's 154,880 (`0x25D00`) —
a hex-literal slip: the adjacent comment said 154,880 and the file is
exactly `2,588 + 2 × 154,880 = 312,348` bytes. The A image lost its
last 256 bytes and the CS image started 256 bytes early, so both CRC
checks failed and every real `update.dat` was rejected with
`AlgorithmCrc` before the bootloader was ever contacted — the path had
never completed on real input. Found while reproducing upstream
`tl866a.c`'s decryption to compare firmware payloads across MiniPro
installer versions.

**Fix:** `ENC_FIRMWARE_SIZE = 0x25D00`; the parse/decrypt/verify stage
is extracted into `decrypt_update_dat` (no handle needed) so tests can
exercise it without hardware; a `const` assert pins
`UPDATE_DAT_SIZE == 2588 + 2 * ENC_FIRMWARE_SIZE` so a future
hex/decimal slip fails at compile time; a synthetic roundtrip test
builds a valid file in memory, and `UPDATE_DAT=<path> cargo test
update_dat_real` validates decryption+CRC against real vendor blobs
(03.2.82, 03.2.85, 03.2.86 all verified).

## rar4 `skip_sfx` only scans 16-aligned offsets (upstream parity, constraint)

The vendored RAR4 decoder locates the archive mark inside SFX stubs via
`skip_sfx`, which — like libarchive's original — checks only 16-byte-
aligned offsets. Real WinRAR SFX stubs pad the archive to an aligned
boundary, so this works on genuine files; a mark at an arbitrary offset
(hand-built or repacked stub) would be missed and the archive rejected
with `SignatureNotFound`. `xgpro_fetch::rar4_archive` therefore
pre-locates the mark byte-precisely (`find_signature`) and slices the
input before constructing `Archive` — a deliberate superset of upstream.
Do not "simplify" the call sites back to `Archive::new(data)` on
unverified stubs, and keep the alignment constraint in mind when writing
synthetic fixtures (a stub length that isn't a multiple of 16 exercises
the tolerant path, not the real-world shape).

## TL866A/CS bootloader `GET_INFO` reply is 39 bytes, not 40 (fixed)

The application firmware's `GET_INFO` response is 40 bytes; the
**bootloader** answers with **39** — it omits only the trailing
`hardware_version` byte (an app-firmware field the boot block doesn't
report). Captured on real hardware after `CMD_RESET` into boot mode:
`[00, 02, 20, 00, 00, 00, 01, "60110174", <serial…>]` — status byte
`0x02` = bootloader, everything through `serial_number` present.

Two compounding bugs hid this: `get_system_info` demanded `resp.len()
>= 40`, so the reconnect inside `firmware_update_tl866a` failed
immediately after the switch — and **every later open hit the same
wall**, since a boot-mode device's first reply is always short.
Upstream `tl866a.c` never length-gates this reply (fixed 64-byte
buffer; `msg[39]` just stays 0), so the port's added strictness was the
regression. Second, `MiniproHandle::open` unconditionally rejected
`status == Bootloader`, so a unit left in boot mode by an interrupted
update could never be re-flashed — the update command is *supposed* to
be the recovery path.

**Fix:** parse extracted into `parse_system_info` with a 39-byte floor
(hardware_version defaults to 0); `MiniproHandle::open_allowing_bootloader`
skips the boot-mode rejection and the meaningless min-firmware check
(the bootloader reports firmware 0); the CLI `-F` path uses it.
Re-running `-F` on a boot-mode device now skips the switch and goes
straight to erase/write. Verified on hardware: TL866A upgraded
03.2.72 → 03.2.85 via this exact recovery path. The GUI keeps strict
opens (`ProgrammerInfoDto` carries no status field), so a boot-mode
unit there still means "unplug, replug, reconnect, retry" — the
firmware-update command itself is unaffected since it uses the
already-open handle plus `reconnect(true)`.

## TL866A/CS firmware ≥03.2.84: software-entered boot sessions are unstable (documented behavior, defensive UX)

Hardware-verified on a TL866A at firmware 03.2.85 (2026-05): `CMD_RESET`
into boot mode *appears* to work — the session enumerates and answers
`GET_INFO` — but the session it produces is fragile. Across repeated
trials on the same unit and host:

- ~half the re-enumerations after a software reset failed outright —
  the device arrives as `USB\VID_04D8&PID_E11C` but Windows marks it
  "cannot start (Code 10)" and nusb never sees it;
- on the sessions that did enumerate, the first command that does real
  device-side work (`CMD_BTLDR_ERASE`) wedged the boot block — the
  erase executes (the app image is gone on the next plug-in) but its
  ACK never surfaces and the device answers nothing afterward;
- every boot session entered by **power-cycling** instead of `CMD_RESET`
  completed erase → 1936-block write → reset cleanly (4/4);
- a .72-firmware unit produced a healthy software-entered session —
  the flakiness began only after the .85 upgrade, matching upstream's
  ported note that "03.2.84+ may block the software reset mechanism".

There is no documented hardware boot-entry on TL866A/CS, so the
software switch remains the only practical path. Since a wedged
session cannot be talked back, `firmware_update_tl866a` now treats the
switch as unreliable-but-recoverable on installed firmware ≥03.2.84:

- prints a warning that the session may be unstable before switching;
- `MiniproHandle::reconnect` drops the old USB handle **before**
  waiting for re-enumeration (previously the stale handle stayed open
  through the new claim — the pending devnode teardown landed on the
  live session — and there is a 1 s settle after the device reappears
  before claiming it);
- probes the boot session with a bounded `GET_INFO` (~1 s settle +
  3 s read) before the erase commits the app image — a session that
  died on its own is caught while the device can still boot normally;
- bounds the erase ACK wait to 60 s instead of the generic 360 s, and
  every post-switch failure (reconnect, probe, erase, write, final
  reset) appends the concrete recovery instruction — unplug, wait
  ~20 s, replug, re-run `-F` — since the device either reboots its
  intact app or resumes in bootloader mode where the update
  completes.

Recovery is reliable: a unit left in boot mode re-enumerates cleanly
after a physical replug and re-running `minipro -F` flashes it. The
~20 s wait in the advisory matters for two reasons: residual rail
charge can warm-boot the PIC and preserve the wedged USB state the
replug is meant to clear, and re-arriving while Windows is still
tearing down the port-scoped devnode is one of the enumeration
failure modes observed.

## PIC chip-ID compare ignored silicon-revision bits (fixed)

`compare_mask_for` in `database.rs` maps the `chip_info` word to
`(compare_mask, rev_bits)` — upstream's per-PIC-family split of the
devid word into device-identity bits and stepping bits (PIC_14 → 5
rev bits, PIC18F → 4, PIC18J → 5, PIC_12 → 0). Only the fuse mask was
kept; `rev_bits` was discarded at parse time, so both chip-ID compare
sites (`check_chip_id` and `chip_id_info`) ran strict normalized
equality and treated stepping as identity. A genuine PIC12F629
reporting `0x00000f8b` (dev `0x7c`, rev `0x0b`) errored as a
`ChipIdMismatch` against the database's REV=0 baseline `0x00000f80` —
and the gating check blocked otherwise-valid operations.

**Fix:** `rev_bits` is stored on `Device::chip_id_rev_bits` and both
compare sites mask it off the raw ID before byte-align normalization
(mask *before* normalize — `normalize_chip_id` top-aligns, moving the
rev bits out of the low positions). Revision-only differences pass
with an info log carrying the stepping; `ChipIdInfo::revision`
(Option<u8>) surfaces it to the GUI/TUI. Non-PIC devices keep
rev_bits = 0, i.e. unchanged strict comparison.

## Verify/blank-check failed on PIC word padding (fixed)

Baseline/midrange PICs keep 12/14-bit code words in 16-bit storage
cells: reads and erased memory return `0x0FFF`/`0x3FFF`, but file
loaders pad sparse regions with byte-level `blank_value` (`0xff` →
`0xFFFF` words). `verify_chip`/`verify_chip_bytes` byte-compared raw,
so every gap word in a sparse PIC hex mismatched on the high byte —
and `blank_check` compared each byte to `0xff`, reporting a truly
blank 14-bit PIC (all `0x3FFF`) as not blank at offset 1. Reported in
the field as writes only working with "skip verify" enabled.

**Fix:** `Device::word_compare_mask` carries the significant bits per
code word — `compare_mask` for word-organised PIC baseline/midrange
cores (chip_info `0x84`/`0x83` → `0x0fff`/`0x3fff`), `0xffff` for
everything else. The mask must NOT be taken from `compare_mask`
blindly: non-PIC word devices get the table's default `0x00ff`
per-byte fuse mask, which is not a word width. `first_verify_mismatch`
compares byte-wise under a per-byte mask derived from the absolute
offset parity; `blank_check` tests `b & mask == blank & mask`. Writes
needed no fix — cells can only store the bits they physically have.

## Pin contact test reported "All pins OK" on devices with no contact data (fixed)

`device.pin_map & 0xFF == 0` is the database's "no contact data" marker
(e.g. generic `628512` → `pin_map=0x8800` → index 0). `get_pin_map`
returns `None` for it and `pin_contact_check` returned
`PinTestResult::default()` after printing "not available" via `outln!`
— which is invisible to the GUI. Every caller then graded
`bad_pins.is_empty()` as a pass: GUI Diagnostics showed "All pins OK"
on a literally *empty* ZIF socket, CLI `-z` printed `OK`, and the TUI
strip rendered a green "all pins OK". The automatic pre-op gate was
already safe (`pin_check_gate_applies` returns false on index 0), so
the bug was confined to the standalone/manual paths — plus the narrow
case of a nonzero index resolving to a `<map>` with `<mask
count="0"/>`, which the gate does not cover.

**Fix:** `PinTestResult::ran()` (`!expected_pins.is_empty()`) is the
single predicate for "the check actually measured something" — the
empty default result is never a pass. `pin_contact_check` treats a
resolved-but-empty mask identically to a missing map ("not
available"). The CLI `-z` grader, GUI `do_pin_test` (returns
`supported:false` + "no contact data"), GUI `run_pin_gate` (logs the
skip and proceeds — no data must not block the op), TUI worker log,
and TUI pin-test strip all report the unavailable case explicitly.


## Write-failure errors reported current-sense readings as expected/got bytes (fixed)

`OvcStatus.c1`/`c2` are raw current-sense channel readings, but the
per-block write-status check in `write_chip`/`write_chip_bytes` mapped a
nonzero `wstatus.error` to `VerifyFailed { expected: c2, actual: c1 }` —
fabricating byte detail the firmware status word does not carry. On an
empty socket the programmer flags a write error with both sense channels
idle-high, producing the nonsense `expected 0xff, got 0xff`. The firmware
status word carries only an error flag + failing address (upstream C
minipro treats it the same way — no byte detail exists to report).

**Fix:** new `MiniproError::WriteFailed { address, code }` — honest
`Write failed at 0x… (programmer status 0xNN)`. Do not "restore"
expected/actual fields on write errors: there is no byte data in the
status response on any model. Read-path verify mismatches still use
`VerifyFailed` — those bytes are genuinely compared locally.

## Volatile SRAM loses data across the write→verify repower (fixed)

Volatile-SRAM devices (XGecu "(TEST)" class) are powered only for the
duration of an operation: `end_transaction` drops VCC and the next
`begin_transaction` re-applies it. The CLI `-w` path mirrored upstream
`write_page_file`'s `end_transaction` + `begin_transaction` between
write and verify — a flush/commit boundary that flash families may
genuinely need — but for SRAM that repower erases the very contents
verify is about to read. The GUI and TUI never had the boundary (their
write→verify runs in one powered session for all devices, validated on
real flash hardware), so the CLI was the lone outlier.

**Fix:** the CLI skips the write→verify repower when
`device.is_volatile_sram()` — SRAM writes latch on the WE pulse and have
nothing to flush. Do not "restore" the boundary for TEST-class devices
to match upstream: for volatile memory the repower is the bug, not the
fix.

**Protocol family:** the "(TEST)" class is **six** protocol IDs, not one —
the same three capacity tiers encoded twice, once per database section:
`0xd0`/`0xd1`/`0xd2` in `INFOIC` (TL866A/CS), `0x27`/`0x28`/`0x29` in
`INFOIC2PLUS`/`INFOICT76`. `VOLATILE_SRAM_PROTOCOL_IDS` holds the set;
checking only `0x29` (the original implementation) silently missed every
TL866A/CS SRAM and the smaller-capacity TEST tiers on newer programmers.
Battery-backed classes `0x0e` ("(RW)" NVRAM) and `0x2f` (RAM36) are
excluded by construction; the TEST protocols do include `(TEST)`
variants of NVRAM parts, where the "(RW)" entry is the right choice
when the backup cell is live.

## Uppercase file extensions skipped format autodetection (fixed)

`effective_format` matched `path.extension()` case-sensitively —
`"hex"`/`"srec"`/`"mot"`/`"jed"` only — so `MM3usa12f629.HEX` resolved
to `"bin"` and `read_file` returned the file's raw bytes. For a text
format that means the ASCII source itself became the image: a real
PIC12F629 report showed `buffer size 2896` (the .HEX file's byte
length) and verify failing at offset 0 with `expected 0x3a` — ASCII
`':'`, the Intel HEX record start code. The same miss on the output
side wrote binary data to `dump.HEX`. The GUI's `read_file_bytes`
preview check *did* lowercase the extension, so the file loaded
"successfully" while the actual format stayed binary — two layers
disagreeing on the same filename.

**Fix:** lowercase the extension before matching in
`effective_format`. Keep it that way — every new extension arm must
match against the lowercased value, and any new call site that
classifies files by extension should go through `effective_format`
rather than re-checking extensions itself.

## `TMS2716@DIP24` is a wrong-pinout clone — never use with real silicon (upstream data)

The real TI TMS2716 is a three-rail NMOS EPROM (+5V VCC, −5V VBB on
pin 21, +12V VDD on pin 19) with a **different pinout** from the Intel
2716 family. The `TMS2716@DIP24` entry in `infoic.xml` — present in all
three database sections — was cloned from a conventional 2716 entry and
carries the same `pin_map`. Selecting it with a real TMS2716 in the
socket applies +5V VPP to the chip's −5V substrate-bias pin and drives
address logic into the +12V supply pin: wrong on every axis and
potentially destructive to a hard-to-replace part. Treat the entry as
unusable; it is upstream XGecu data, so a database refresh will not fix
it. If a read/ID path is ever added for it, gate it behind an explicit
override or drop the entry at parse time.

## Bit-bang `custom_protocol` devices: support matrix is narrower than the database suggests

The 82Sxxx/74Sxxx PROM entries and `D2364C@DIP24` use `custom_protocol`
(protocol_id `0x80000001`) — a host-side bit-bang where `prom.c` toggles
ZIF pins through `minipro_set_zif_direction`/`set_zif_state`/
`set_pin_drivers`/`set_voltages`. Upstream `minipro.c` wires those
primitives for **TL866A/CS, TL866II+ and T48 only**:

- **T56** has the `bb_*` routing in `t56.c` and the PROM entries in
  INFOIC2PLUS, but no zif primitives registered — a PROM op fails in
  `prom_init`'s first `minipro_set_zif_direction` call with
  "not implemented".
- **T76** likewise routes `custom_protocol` to `bb_*` in `t76.c`, has no
  primitives, and additionally has **no** custom-protocol entries in
  INFOICT76 — the parts aren't even selectable.

minipro-rs now implements the PROM path for **TL866A/CS, TL866II+ and
T48** (`minipro_core::prom` + the `custom_protocol` dispatch in
`tl866a.rs`/`tl866iiplus.rs` — including the T48-native 56-driver pin
control and the A/CS latch-based driver packet, neither of which is
II+-shaped). On T56/T76 — and for any non-PROM `custom_protocol`
device — `begin_transaction` fails cleanly with a "not implemented on
this model" error. The `vcc`/`vpp_voltage_table` custom-protocol
branches (T48 bit-bang tables, `None` for T56/T76) are correct as-is —
they describe the tables that apply on each model.

## KeyboardEvent.key is case-sensitive to Shift and CapsLock (fixed)

The hex viewer's redo hotkey never fired: the handler compared
`e.key === "z"` while Ctrl+Shift+Z produces `"Z"` — `key` reflects the
*shifted character* for letters, so any Shift+letter shortcut compared
against a lowercase literal is dead code, and even plain Ctrl+letter
combos break when CapsLock is engaged. Ctrl+Y masked the bug because the
unshifted letter matched. **Fix:** normalize with `e.key.toLowerCase()`
at every letter-hotkey comparison (the logic vector editor already did
this; the hex viewer now does too). Any future hotkey involving letters —
especially shifted ones — must normalize case or it will silently never
fire.

## Backdrop click targets the nearest common ancestor of press and release (fixed)

Every hand-rolled modal backdrop in the GUI used the naive light-dismiss
guard — `onclick` with `e.target === e.currentTarget` — which has a hole in
the UI Events spec: a click's target is the *nearest common inclusive
ancestor* of the mousedown and mouseup targets. A press starting inside the
modal whose release lands on the backdrop therefore targets the backdrop
itself and passes the naive check: drag-selecting text in an input field
and letting the cursor stray outside the modal before releasing closed the
dialog out from under the user, discarding in-progress input (reported in
the Insert-file dialog, where drag-selecting hex text is constant).

**Fix:** `gui/src/lib/backdropDismiss.ts` — light-dismiss must require the
press to have STARTED on the backdrop as well as ended there. Track press
origin on the bubbling `mousedown` and dismiss on `mouseup` (which, unlike
click, targets the exact release element — so press-on-backdrop /
release-inside-modal correctly stays inert too). All thirteen hand-rolled
backdrops route through the shared helper. Never reintroduce a bare
`onclick` + `target === currentTarget` backdrop dismissal — it is not
equivalent, and the failure mode eats user input. Skeleton/Zag alert
dialogs (ConfirmDialog) manage their own dismissal and are unaffected.

## Settings-dependent invoke parameters race settings hydration at startup (fixed)

The serial-mask feature worked in-session but probabilistically reverted
on relaunch: sometimes the diagnostics panel showed the real serial after
startup despite masking being enabled. Root cause: the mask is passed
per-invocation (`serialMask` argument to `get_programmer_info`), read
from the settings store at call time — but the startup `refreshProgrammer`
fired on a fixed 100 ms timer while `initSettings()` hydrated the store
asynchronously from disk. When the refresh won the race it read the
DEFAULTS (masking off) and cached the real serial in the programmer store
for the whole session; nothing re-fetches on hydration completion. Whether
masking survived a relaunch was a coin flip on disk timing.

**Fix:** the startup refresh now sequences behind the hydration promise
(`.catch`'d so a settings-file failure can't sever connectivity — the
gate always resolves). The trap class: **any invoke parameter read from
the settings store is only correct after hydration completes** — startup
code paths that pass settings-derived values must sequence behind
`initSettings()`, not beside it on a timer. Fixed timers never order
against async I/O; they only appear to in testing on fast disks.
