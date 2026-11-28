//! Overlay ("custom") chip database support — user-defined entries.
//!
//! A small, schema-identical overlay file (`custom-infoic.xml` /
//! `custom-logicic.xml` in the per-user data dir) holds only user-authored
//! `<ic>` entries. At load time its entries are spliced into the base
//! database text inside the matching `<database type>` sections, so every
//! existing query path (section filtering, pin_map model flags, chip-ID
//! lookup) sees them transparently. Injected entries carry an `x-user="1"`
//! marker attribute — merge-time provenance so the UIs can badge them.
//!
//! The overlay file itself is valid minipro XML: entries group under
//! `<custom name="...">` blocks (the schema's documented tag for custom
//! devices) inside `<database type>` sections, so it stays hand-editable
//! and paste-compatible with a full `infoic.xml` in both directions.

use quick_xml::{events::Event, Reader};

pub const CUSTOM_INFOIC_FILENAME: &str = "custom-infoic.xml";
pub const CUSTOM_LOGICIC_FILENAME: &str = "custom-logicic.xml";

/// Attribute injected into merged entries so parsers can tag provenance.
pub const X_USER_ATTR: &str = "x-user";

/// One extracted `<ic>` element: raw text span plus the `name` of its
/// parent `<custom>`/`<manufacturer>` block (the display-manufacturer).
struct ExtractedIc {
    section: String,
    group: String,
    span: String,
}

/// Merge overlay entries into the base database text.
///
/// Entries are inserted right after the matching `<database type>` open
/// tag — before every base entry — so user entries win name collisions
/// (parsers take the first match). The base database is never modified on
/// disk; the merge exists only in memory. A malformed overlay yields the
/// base text unchanged (callers surface the problem via validation).
pub fn merge_overlay(base: &str, overlay: &str) -> String {
    let entries = extract_ics(overlay);
    if entries.is_empty() {
        return base.to_string();
    }

    // Find injection points: byte offset just past each `<database>` open
    // tag in the base text.
    let mut insertion_points: Vec<(usize, String)> = Vec::new(); // (offset, section type)
    let mut reader = Reader::from_str(base);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                if e.name().as_ref() == b"database" {
                    let section = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .unwrap_or_default();
                    insertion_points.push((reader.buffer_position() as usize, section));
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => return base.to_string(),
            _ => {}
        }
        buf.clear();
    }
    if insertion_points.is_empty() {
        return base.to_string();
    }

    // Group entries by section, then by custom/manufacturer block name.
    let mut out = base.to_string();
    // Apply insertions back-to-front so earlier offsets stay valid.
    insertion_points.sort_by(|a, b| b.0.cmp(&a.0));
    for (offset, section) in insertion_points {
        let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
        for e in entries
            .iter()
            .filter(|e| e.section.eq_ignore_ascii_case(&section))
        {
            match groups.iter_mut().find(|(g, _)| *g == e.group) {
                Some((_, spans)) => spans.push(&e.span),
                None => groups.push((&e.group, vec![&e.span])),
            }
        }
        if groups.is_empty() {
            continue;
        }
        let mut block = String::new();
        for (group, spans) in groups {
            block.push_str("\n    <custom name=\"");
            block.push_str(&xml_escape(group));
            block.push_str("\">\n");
            for span in spans {
                block.push_str("      ");
                block.push_str(&inject_x_user(span));
                block.push('\n');
            }
            block.push_str("    </custom>\n");
        }
        out.insert_str(offset, &block);
    }
    out
}

/// Extract `<ic>` raw text spans from overlay XML, tagged with section and
/// parent group. Tolerant: malformed trailing content ends extraction
/// rather than failing — whatever parsed cleanly is still usable.
fn extract_ics(xml: &str) -> Vec<ExtractedIc> {
    let mut out = Vec::new();
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut section = String::new();
    let mut group = String::new();

    fn attr(e: &quick_xml::events::BytesStart, key: &[u8]) -> String {
        e.attributes()
            .filter_map(|a| a.ok())
            .find(|a| a.key.as_ref() == key)
            .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
            .unwrap_or_default()
    }

    // What the current event means for the state machine — resolved while
    // the event borrow is live, so nested reads can take `buf` back after.
    enum Ev {
        Database(String),
        Group(String),
        IcOpen,  // `<ic ...>` — children may follow
        IcEmpty, // `<ic .../>` — self-contained
        Skip,
        Done,
    }

    loop {
        let start_pos = reader.buffer_position() as usize;
        let ev = match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"database" => Ev::Database(attr(e, b"type")),
                b"custom" | b"manufacturer" => Ev::Group(attr(e, b"name")),
                b"ic" => Ev::IcEmpty,
                _ => Ev::Skip,
            },
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"database" => Ev::Database(attr(e, b"type")),
                b"custom" | b"manufacturer" => Ev::Group(attr(e, b"name")),
                b"ic" => Ev::IcOpen,
                _ => Ev::Skip,
            },
            Ok(Event::Eof) | Err(_) => Ev::Done,
            _ => Ev::Skip,
        };
        buf.clear();

        match ev {
            Ev::Database(t) => section = t,
            Ev::Group(n) => group = n,
            Ev::IcEmpty | Ev::IcOpen if !section.is_empty() => {
                let mut end_pos = reader.buffer_position() as usize;
                if matches!(ev, Ev::IcOpen) {
                    // `<ic>` with children (logic vectors) — read to `</ic>`.
                    let mut depth = 1usize;
                    loop {
                        match reader.read_event_into(&mut buf) {
                            Ok(Event::Start(ref e2)) if e2.name().as_ref() == b"ic" => depth += 1,
                            Ok(Event::End(ref e2)) if e2.name().as_ref() == b"ic" => {
                                depth -= 1;
                                if depth == 0 {
                                    end_pos = reader.buffer_position() as usize;
                                    break;
                                }
                            }
                            Ok(Event::Eof) | Err(_) => break,
                            _ => {}
                        }
                        buf.clear();
                    }
                }
                if end_pos > start_pos && end_pos <= xml.len() {
                    out.push(ExtractedIc {
                        section: section.clone(),
                        group: group.clone(),
                        span: xml[start_pos..end_pos].to_string(),
                    });
                }
            }
            Ev::Done => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// Insert `x-user="1"` into the opening tag of an `<ic>` span — before
/// `/>` for empty elements, before the first `>` otherwise. Assumes no
/// attribute value contains a literal `>` (true for the numeric/name
/// attributes of `<ic>` entries).
fn inject_x_user(span: &str) -> String {
    match span.find('>') {
        Some(gt) => {
            let insert_at = if gt > 0 && span.as_bytes()[gt - 1] == b'/' {
                gt - 1
            } else {
                gt
            };
            format!("{} x-user=\"1\"{}", &span[..insert_at], &span[insert_at..])
        }
        None => span.to_string(),
    }
}

/// Escape the few characters that may legally need it in an attribute
/// value. Group names are manufacturer strings — plain ASCII in practice.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOICT76">
    <manufacturer name="ATMEL">
      <ic name="AT28C256" type="1" protocol_id="0x07" pin_map="0x14" />
    </manufacturer>
  </database>
  <database type="INFOIC2PLUS">
    <manufacturer name="WINBOND">
      <ic name="W25Q32BV" type="1" protocol_id="0x03" pin_map="0x09" />
    </manufacturer>
  </database>
</infoic>"#;

    const OVERLAY: &str = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="XM25QH32B" type="1" protocol_id="0x03" pin_map="0x09" x-donor="W25Q32BV" />
    </custom>
  </database>
</infoic>"#;

    #[test]
    fn merge_injects_into_matching_section_only() {
        let merged = merge_overlay(BASE, OVERLAY);
        // Entry present, inside INFOIC2PLUS, before the base W25Q32BV.
        let xm_pos = merged.find("XM25QH32B").expect("entry injected");
        let w_pos = merged.find("W25Q32BV").expect("base entry present");
        assert!(xm_pos < w_pos, "user entry must precede base entries");
        // Not in INFOICT76 section: the only XM occurrence is the one above.
        assert_eq!(merged.matches("XM25QH32B").count(), 1);
        // Provenance marker injected.
        assert!(merged.contains("x-user=\"1\""));
        // Donor attribute survives verbatim.
        assert!(merged.contains("x-donor=\"W25Q32BV\""));
        // Grouped under the custom block with the right manufacturer name.
        assert!(merged.contains("<custom name=\"XMC\">"));
    }

    #[test]
    fn merge_empty_overlay_is_identity() {
        assert_eq!(merge_overlay(BASE, ""), BASE);
        assert_eq!(merge_overlay(BASE, "<infoic/>"), BASE);
    }

    #[test]
    fn merge_tolerates_malformed_overlay() {
        let merged = merge_overlay(BASE, "<database type=\"INFOIC2PLUS\"><ic name=\"BROKEN");
        // No clean <ic> extracted — base unchanged.
        assert_eq!(merged, BASE);
    }

    #[test]
    fn merge_logic_style_nested_ic() {
        let base = "<logicic>\n  <database type=\"LOGIC\">\n    <manufacturer name=\"Logic Ic\">\n      <ic name=\"4000\" pins=\"14\">\n        <vector id=\"00\"> X X </vector>\n      </ic>\n    </manufacturer>\n  </database>\n</logicic>";
        let overlay = "<logicic>\n  <database type=\"LOGIC\">\n    <custom name=\"User\">\n      <ic name=\"4011X\" pins=\"14\">\n        <vector id=\"00\"> 0 0 H H </vector>\n        <vector id=\"01\"> 1 1 L L </vector>\n      </ic>\n    </custom>\n  </database>\n</logicic>";
        let merged = merge_overlay(base, overlay);
        assert!(merged.contains("4011X"));
        assert!(merged.contains("<vector id=\"01\"> 1 1 L L </vector>"));
        assert!(merged.contains("x-user=\"1\""));
    }

    #[test]
    fn inject_x_user_handles_both_tag_forms() {
        assert_eq!(
            inject_x_user("<ic name=\"A\"/>"),
            "<ic name=\"A\" x-user=\"1\"/>"
        );
        assert_eq!(
            inject_x_user("<ic name=\"A\">\n</ic>"),
            "<ic name=\"A\" x-user=\"1\">\n</ic>"
        );
    }
}

// ── Load-time validation ─────────────────────────────────────────────────────

/// A non-fatal problem detected in the overlay at load time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayWarning {
    /// Entry references a donor that no longer exists in the base database
    /// (renamed or dropped by a vendor database update).
    DonorMissing { entry: String, donor: String },
    /// The donor still exists but its `pin_map` index in the current base
    /// differs from what the entry was cloned with — the vendor database
    /// reordered/rebuilt its map tables. The entry's routing may no longer
    /// match the silicon and should be re-cloned.
    DonorPinMapDrift {
        entry: String,
        donor: String,
        entry_pin_map: String,
        donor_pin_map: String,
    },
}

impl std::fmt::Display for OverlayWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OverlayWarning::DonorMissing { entry, donor } => write!(
                f,
                "custom entry '{entry}': donor '{donor}' no longer exists in the \
                 database — re-clone the entry from a current device"
            ),
            OverlayWarning::DonorPinMapDrift {
                entry,
                donor,
                entry_pin_map,
                donor_pin_map,
            } => write!(
                f,
                "custom entry '{entry}': database update changed donor '{donor}' \
                 pin routing (entry cloned with pin_map {entry_pin_map}, donor now \
                 uses {donor_pin_map}) — re-clone the entry before use"
            ),
        }
    }
}

/// Validate overlay entries against the base database they will merge into.
///
/// Checks the donor-reference integrity of entries carrying `x-donor`:
/// the donor must still exist in the same section of the base, and its
/// `pin_map` must not have drifted since cloning. Purely advisory — the
/// merge happens regardless; callers surface the warnings to the user.
pub fn validate_overlay(base: &str, overlay: &str) -> Vec<OverlayWarning> {
    let mut warnings = Vec::new();
    for entry in extract_ics(overlay) {
        let name = span_attr(&entry.span, b"name").unwrap_or_default();
        let donor = match span_attr(&entry.span, b"x-donor") {
            Some(d) if !d.is_empty() => d,
            _ => continue, // hand-authored entry — nothing to validate against
        };
        let entry_pin_map = span_attr(&entry.span, b"pin_map").unwrap_or_default();
        match find_ic_pin_map(base, &entry.section, &donor) {
            None => warnings.push(OverlayWarning::DonorMissing {
                entry: name.clone(),
                donor: donor.clone(),
            }),
            Some(donor_pin_map) if donor_pin_map != entry_pin_map => {
                warnings.push(OverlayWarning::DonorPinMapDrift {
                    entry: name.clone(),
                    donor: donor.clone(),
                    entry_pin_map: entry_pin_map.clone(),
                    donor_pin_map,
                });
            }
            _ => {}
        }
    }
    warnings
}

/// Read one attribute out of a raw `<ic>` span.
fn span_attr(span: &str, key: &[u8]) -> Option<String> {
    let mut reader = Reader::from_str(span);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    if let Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) = reader.read_event_into(&mut buf) {
        return e
            .attributes()
            .filter_map(|a| a.ok())
            .find(|a| a.key.as_ref() == key)
            .and_then(|a| String::from_utf8(a.value.to_vec()).ok());
    }
    None
}

/// Find the `pin_map` of the first `<ic>` in `section` of the base database
/// whose comma-separated name list contains `name` (case-insensitive).
fn find_ic_pin_map(base: &str, section: &str, name: &str) -> Option<String> {
    let mut reader = Reader::from_str(base);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_section = false;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"database" => {
                    in_section = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .map(|t| t.eq_ignore_ascii_case(section))
                        .unwrap_or(false);
                }
                b"ic" if in_section => {
                    let get = |key: &[u8]| {
                        e.attributes()
                            .filter_map(|a| a.ok())
                            .find(|a| a.key.as_ref() == key)
                            .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                    };
                    if let Some(raw) = get(b"name") {
                        let hit = raw
                            .split(',')
                            .map(|s| s.trim())
                            .any(|p| p.eq_ignore_ascii_case(name));
                        if hit {
                            return get(b"pin_map").or(Some(String::new()));
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::End(ref e)) if e.name().as_ref() == b"database" => in_section = false,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

#[cfg(test)]
mod validation_tests {
    use super::*;

    const BASE: &str = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="WINBOND">
      <ic name="W25Q32BV" type="1" protocol_id="0x03" pin_map="0x09" />
      <ic name="W25Q64BV, W25Q64FV" type="1" protocol_id="0x03" pin_map="0x09" />
    </manufacturer>
  </database>
</infoic>"#;

    #[test]
    fn validate_clean_overlay_no_warnings() {
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="XM25QH32B" pin_map="0x09" x-donor="W25Q32BV" />
    </custom>
  </database>
</infoic>"#;
        assert!(validate_overlay(BASE, overlay).is_empty());
    }

    #[test]
    fn validate_missing_donor_warns() {
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="MYCHIP" pin_map="0x09" x-donor="W25Q999X" />
    </custom>
  </database>
</infoic>"#;
        let w = validate_overlay(BASE, overlay);
        assert_eq!(w.len(), 1);
        assert!(matches!(
            &w[0],
            OverlayWarning::DonorMissing { entry, donor }
                if entry == "MYCHIP" && donor == "W25Q999X"
        ));
    }

    #[test]
    fn validate_pin_map_drift_warns() {
        // Donor exists but base now carries a different pin_map index.
        let base_drifted = BASE.replace("pin_map=\"0x09\"", "pin_map=\"0x0A\"");
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="XM25QH32B" pin_map="0x09" x-donor="W25Q32BV" />
    </custom>
  </database>
</infoic>"#;
        let w = validate_overlay(&base_drifted, overlay);
        assert_eq!(w.len(), 1);
        assert!(matches!(
            &w[0],
            OverlayWarning::DonorPinMapDrift { entry, .. } if entry == "XM25QH32B"
        ));
        assert!(w[0].to_string().contains("re-clone"));
    }

    #[test]
    fn validate_alias_donor_matches() {
        // Donor referenced by an alias in a comma-separated name list.
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="MYCHIP" pin_map="0x09" x-donor="w25q64fv" />
    </custom>
  </database>
</infoic>"#;
        assert!(validate_overlay(BASE, overlay).is_empty());
    }

    #[test]
    fn validate_entries_without_donor_skipped() {
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS">
    <custom name="User">
      <ic name="HANDWRITTEN" pin_map="0x42" />
    </custom>
  </database>
</infoic>"#;
        assert!(validate_overlay(BASE, overlay).is_empty());
    }
}
