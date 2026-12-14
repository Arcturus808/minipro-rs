# Hand-authoring custom device entries

A guide to writing `custom-infoic.xml` and `custom-logicic.xml` by hand —
for power users who want full control, and for anyone who wants to understand
what the custom-entries editor actually does.

You do **not** need this guide to add an ordinary chip variant. The GUI
editor (`+ Custom` in the device panel) is the recommended path and covers
most real needs: second-source parts, new markings, small geometry
deviations. Hand-authoring earns its complexity when you want to:

- write or maintain **several entries** in one pass, in a real text editor;
- use attribute combinations the editor deliberately does not expose;
- create or maintain **logic IC test-vector entries** in bulk — the GUI
  editor covers interactive authoring, while text editing or generation is
  often better for large vector tables;
- understand the system well enough to debug why an entry misbehaves.

A note on safety: chip database entries control real voltages on real pins.
Everything in the "hazards" section exists because someone can physically
damage silicon by getting this wrong. Read it before your first experiment,
not after.

## How the programmer really works

Everything in this guide follows from one fact, so start here.

![Command chain](diagrams/hand-authoring-command-chain.svg)

Your computer sends transaction commands to the programmer over USB. The
programmer's firmware and FPGA contain the **programming algorithms** — the
step-by-step procedures that erase, write, and read each family of chip —
plus the **pin routing tables** that decide which socket pin gets which
signal, and the voltage rail drivers. None of that lives on your computer,
and none of it can be extended by editing data files.

What *does* live on your computer is the device database (`infoic.xml`):
tens of thousands of parameter records. Each entry says, in effect: *"for
this chip, use algorithm `protocol_id`, routing `pin_map`, these voltages,
this much memory, this timing."* The entry is **input to machinery that
already exists** — a parameter sheet, not a program.

This is why custom entries can create *variants* — a second-source part, a
new marking, a chip with slightly different geometry — but can never add
support for an arbitrary chip family. If no existing algorithm knows how to
program it, no XML can help. It is also why the GUI editor is clone-based:
the only safe source of structural parameters is an entry that already
works. And it is why the dangerous fields are dangerous — `voltages` and
`pin_map` are instructions to physical hardware.

## The overlay model

You never edit the vendor database. Your entries live in a small overlay
file that merges over it every time the database loads:

![Overlay merge](diagrams/hand-authoring-overlay-merge.svg)

Two files, both in the per-user data directory:

| file | contents |
|---|---|
| `custom-infoic.xml` | memory, MCU, PLD, NAND, eMMC and similar programmable devices |
| `custom-logicic.xml` | logic IC test-vector entries |

Locations: `%LOCALAPPDATA%\minipro-rs\` on Windows,
`~/.local/share/minipro-rs/` on Linux,
`~/Library/Application Support/minipro-rs/` on macOS. The GUI editor's
footer shows the exact path and has a button that opens the folder.

Merge semantics worth knowing:

- **First match wins.** Entries are looked up by name, and overlay entries
  are inserted ahead of vendor entries. An overlay entry whose alias matches
  a built-in device *shadows* it — deliberately supported, and the GUI marks
  such entries amber ("user-defined override") versus emerald for pure
  additions.
- **The base file is never modified.** Database updates replace the vendor
  file freely; your overlay carries forward untouched.
- **The overlay is re-read on every database load.** Save the file, and the
  next device lookup sees your edit — no restart needed in most cases.
- **Malformed XML degrades, never destroys.** If you break the file, the
  loader keeps what it can parse up to the corruption and the app keeps
  working. The GUI editor, if asked to rewrite a malformed file, first
  copies it aside as `custom-infoic.xml.malformed-<timestamp>-<pid>`.
- Writes from the editor are atomic (temp file + rename), so a crash
  mid-write cannot truncate your file. Your text editor may not offer the
  same guarantee — editors with atomic-save modes are worth using.

## Anatomy of an entry

Here is a real entry, as written by the GUI editor — a clone of the vendor's
`AM27C128@DIP28` adjusted into the second-source `M27C128A@DIP28`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="SGS-THOMSON">
      <ic name="M27C128A@DIP28" type="1" protocol_id="0x07" variant="0x3313"
          read_buffer_size="0x400" write_buffer_size="0x80"
          code_memory_size="0x4000" data_memory_size="0x00" data_memory2_size="0x00"
          page_size="0x0000" pages_per_block="0x0000"
          chip_id="0x0000200a" voltages="0x5070" pulse_delay="0x0064"
          flags="0x00000068" chip_info="0x0006"
          pin_map="0x00000c16" package_details="0x1c000000"
          config="NULL" x-donor="AM27C128@DIP28"/>
    </custom>
  </database>
</infoic>
```

The hierarchy, outside in:

| element | role |
|---|---|
| `<infoic>` | root — one per file, exactly this name for memory devices |
| `<database type="INFOIC2PLUS">` | a *section* — one per programmer family (see below) |
| `<custom name="SGS-THOMSON">` | the manufacturer/group — **must be `<custom>`**, not `<manufacturer>` (the vendor schema reserves `<manufacturer>` for its own file) |
| `<ic …/>` | one device entry per section |

Numeric attributes are conventionally hex with a `0x` prefix; decimal is
also accepted for the parameterized fields. Hex is the safer habit because
several fields (chip IDs, flags, packed values) are inherently hexadecimal.

### Identity attributes — always safe to write

| attribute | meaning |
|---|---|
| `name` | comma-separated aliases; the **first is the primary** part number shown in search |
| `chip_id` | the ID the silicon itself reports, hex. `0x00000000` means "no meaningful check". Read it from real silicon with the editor's Read ID button or the Chip ID operation |
| `note` | free-text metadata for you (no newline characters). Ignored by the programmer — pure documentation |
| `x-donor` | the entry this one was cloned from — powers the database-update drift warning (see hazards) |

### Parameterized attributes — editable, with care

These are the fields the GUI editor exposes as overrides, and the set its
write path whitelists. They are the legitimately adjustable dials:

| attribute | meaning |
|---|---|
| `code_memory_size` | main memory capacity in **bytes** (`0x4000` = 16 KiB) |
| `data_memory_size` / `data_memory2_size` | secondary memory regions in bytes (EEPROM areas of MCUs, etc.), `0x00` when absent |
| `page_size` / `pages_per_block` | NAND/eMMC geometry — the fields that make NAND the most customizable family |
| `read_buffer_size` / `write_buffer_size` | transaction chunk sizes — copy from the donor; wrong values break transfers, not silicon |
| `blank_value` | the erased-state byte (typically `0xff`) |
| `pulse_delay` | programming pulse timing in the firmware's timebase — small deviations only, datasheet-driven |
| `voltages` | **packed, model-specific encoding — treat as opaque.** Copy verbatim from a donor. Do not compose by hand unless you have decoded the packing for your exact programmer generation (see hazards) |

### Structural attributes — copy verbatim, never invent

These select firmware behavior. Valid values exist only in the context of
real vendor entries for your programmer family; there is no documentation of
their meaning outside the database itself, and composing them from first
principles is guessing at hardware behavior.

| attribute | what it selects |
|---|---|
| `type` | chip class: `1` EEPROM, `2` MCU/MPU, `3` PLD/CPLD, `4` SRAM, `5` logic, `6` NAND, `7` eMMC, `8` VGA/HDMI |
| `protocol_id` | which programming algorithm the firmware runs |
| `variant` | algorithm submode for this chip family |
| `pin_map` | packed indices into the routing tables (low byte indexes the `<maps>` table used for pin-contact testing) |
| `flags` | behavior bitflags, including ID-check semantics |
| `chip_info` | packed family/feature information consumed by the app |
| `package_details` | package type and pin-count bitfields |
| `config` | usually literally `NULL` |

The correct way to "set" any of these is to copy them from the right donor
entry — which is exactly what cloning automates.

## Programmer families and multi-section entries

The vendor database — and your overlay — is divided into sections, one per
programmer generation:

| section | programmers |
|---|---|
| `INFOIC` | TL866A/CS |
| `INFOIC2PLUS` | TL866II+, T48, T56 |
| `INFOICT76` | T76 |

An entry only exists for a programmer family if it appears in that family's
`<database>` block. The example clone above appears twice in the real
overlay — once under `INFOIC2PLUS`, once under `INFOICT76` — because its
author owns both a T48 and a T76.

**Critical hazard:** the same chip can legitimately have *different*
`protocol_id`, `variant`, `pin_map`, and `voltages` values in different
sections — hardware generations route and drive pins differently. When
authoring a multi-section entry, copy the parameters from the donor entry
**in the same section of the vendor database** — search the vendor file for
the donor name and compare its sections; they often differ. Never copy a
T76 section's structural values into an `INFOIC2PLUS` block or vice versa.

## Logic IC entries — `custom-logicic.xml`

Logic entries are simpler than memory entries — the vector table *is* the
whole device definition. The GUI editor is the recommended interactive path
(scratch creation, donor cloning, paste/spreadsheet-style editing, and
test-before-save); hand-authoring remains useful for generated or bulk vector
tables and for understanding the format. Root element is `<logicic>` with a
single `<database type="LOGIC">` section:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<logicic>
  <database type="LOGIC">
    <custom name="MyLogic">
      <ic name="74LS00-CLONE" type="5" voltage="5V" pins="14">
        <vector id="00"> X X 0 0 0 H G 0 H H 0 0 0 V </vector>
        <vector id="01"> X X 1 0 0 L G 1 L L 0 0 1 V </vector>
      </ic>
    </custom>
  </database>
</logicic>
```

Anatomy:

- `pins` — pin count; every vector row must contain exactly this many
  symbols.
- `voltage` — test voltage: `1.8V`, `2.5V`, `3.3V`, or `5V`.
- Each `<vector>` is one test step, executed in document order. Columns are
  pins in order 1…N.
- Symbols: `0`/`1` drive a logic level on an input pin; `L`/`H` expect
  low/high on an output pin; `C` applies a clock pulse; `Z` checks for
  high-impedance; `X` is don't-care/unused; `G` marks the ground pin; `V`
  marks the supply pin. Input-only columns use `0`/`1`/`C`/`X` and
  output-only columns use `L`/`H`/`Z`/`X`, but mixed input/output columns
  are legitimate in vendor-shaped implementation-specific tests. The `G`/`V`
  positions are fixed in every row; do not mix signal symbols into power
  columns.
- Authoring strategy: cloning a pin-compatible part (a second-source 7400 is
  the canonical case) is safer than starting from nothing. In the GUI, use
  donor cloning or paste rows into a scratch entry. When hand-authoring,
  copy the vectors of the closest vendor entry and adjust the name. Writing
  vectors from scratch means deriving them from the datasheet truth table,
  which is exactly as tedious as it sounds.

## The validation workflow — use the GUI as your compiler

You never have to wonder whether your hand-written file is correct — the
GUI editor's **Import** flow is a full validation harness, and using it
costs nothing because nothing is written until you confirm:

1. Write your entries in a standalone XML file (a scratch file anywhere —
   not the overlay itself).
2. Open the custom entries editor → **Import…** → pick your file.
3. The import preview validates every entry against the vendor database
   *and* your existing overlay: malformed XML and wrong root elements are
   rejected outright; duplicate aliases within the file, collisions with
   your existing custom entries, invalid sections, and malformed names are
   per-entry hard errors; overriding a built-in name or a missing `x-donor`
   source are warnings you can accept deliberately.
4. Read the diagnostics. If everything is acceptable, confirming the import
   merges the entries into your overlay atomically — or cancel, fix, and
   repeat.

This makes import the recommended authoring loop even if you never share
files: write in your editor, validate via import, iterate. It also means
there is no reason to hand-edit the live overlay file directly for anything
beyond small tweaks — the import path is strictly safer.

If you *do* edit the overlay file in place: keep it well-formed, keep one
`<custom>` group per manufacturer per section, and remember that the
merge-time parser is tolerant — a file that "mostly works" may silently
drop everything after a corruption point. When in doubt, run a copy through
import validation.

## Hazards

**Voltages.** The `voltages` field packs VPP/VDD/VCC selections into a
model-specific encoding. Two consequences: first, never compose it by hand
— copy verbatim from a donor in the same section. Second, treat datasheet
voltage deviations as the *most safety-critical edits possible* — an
incorrect value can drive 12 V onto a pin expecting 3.3 V. Voltage edits
should come from the chip's datasheet, never guesswork, and should be
tested first on silicon you can afford to lose.

**Pin map drift across database updates.** Entries reference routing tables
in the vendor database *by index*. If a database update renumbers those
tables, a hand-copied structural value can silently point at the wrong
routing — the exact wrong-voltage-on-wrong-pin failure. This is what
`x-donor` exists for: at load time the app compares your entry's pin map
against the donor's *current* value in the same section and warns you in
the editor if they diverge ("database updated — re-clone"). **Always record
`x-donor`**, even when hand-authoring; it converts a silent hazard into a
visible warning.

**Copying parameters across sections.** Covered above, repeated because it
is the easiest mistake to make: structural attributes are per-section.
`INFOICT76` values in an `INFOIC2PLUS` block are wrong even when the chip
name matches.

**Chip ID traps.** A clone or hand-written entry that inherits a nonzero
donor `chip_id` can pass an ID check against the wrong silicon — you think
you verified your chip; you actually verified nothing. Start with
`chip_id="0x00000000"`, test behavior, then read the real ID and record it.
Note the editor writes chip IDs as hex always (bare `200A` means hex
`0x200A`, not decimal); match that convention in hand-authoring to avoid
confusing yourself.

**XML mechanics.** Attribute values containing `&`, `<`, or quotes need XML
escaping (`&amp;` etc.) — write them escaped exactly once. Test
well-formedness before blaming the loader; any XML validator or even a web
browser will flag the line. Multiple entries can share one line legally,
but keep one entry per line anyway — future you will diff this file.

## Worked example: the M27C128A clone, by hand

End to end, reproducing what the GUI editor does when it clones — using the
real example from this project's documentation:

1. **Find the donor.** Search the vendor `infoic.xml` for the closest
   supported part. For a second-source SGS-Thomson `M27C128A`, the donor is
   AMD's `AM27C128@DIP28` — same die family, same package. The `@DIP28`
   suffix matters: package is part of the entry name because pin routing
   depends on it.
2. **Copy the donor's entry verbatim** — the whole `<ic>` element — once per
   section you need. Pull each copy from the donor's entry *in that
   section*: `INFOIC2PLUS` for a T48, `INFOICT76` for a T76.
3. **Edit identity only.** Rename to `M27C128A@DIP28`. Set
   `chip_id="0x00000000"` for now. Add `x-donor="AM27C128@DIP28"`. Group it
   in `<custom name="SGS-THOMSON">`.
4. **Validate** through the import flow rather than writing the overlay
   directly.
5. **Test on real silicon** — insert the chip, select your new entry, and
   check read behavior carefully. This entry inherits working parameters,
   so it should read correctly immediately.
6. **Record the real chip ID** — use the Chip ID operation on the inserted
   part (an M27C128A reports `0x200A`), then update the entry:
   `chip_id="0x0000200a"`. From now on, ID verification protects you
   against inserting the wrong part.
7. **Deviate only where the datasheet justifies it.** If your variant's
   datasheet specifies different programming timing, adjust `pulse_delay`
   by small increments and retest. If it doesn't, change nothing — the most
   common hand-authoring mistake is adjusting parameters to "see if it
   helps". Every override should have a datasheet citation behind it.

The result is byte-for-byte what the GUI produces — which is the point: the
editor is not magic, it is a disciplined copier with guardrails.
Hand-authoring is doing the same job with the discipline applied by you.

## Further reading

- `README.md` — user-facing feature tour, test-first workflow, file
  locations.
- `docs/CUSTOM-CHIPS-INTERNALS.md` — implementation invariants, for
  contributors working on the overlay machinery itself.
