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
                    // quick-xml's trim_text suppresses whitespace-only text
                    // events, so start_pos may sit before the whitespace run
                    // preceding `<ic` — trim leading whitespace so the span
                    // covers exactly the element.
                    let raw = &xml[start_pos..end_pos];
                    let lead = raw.len() - raw.trim_start().len();
                    let span = xml[start_pos + lead..end_pos].to_string();
                    if span.starts_with("<ic") {
                        out.push(ExtractedIc {
                            section: section.clone(),
                            group: group.clone(),
                            span,
                        });
                    }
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

// ── Write path ───────────────────────────────────────────────────────────────

use std::path::Path;

/// Read an attribute-ordered list of (key, value) pairs plus the raw
/// children/body of an `<ic>` span. Returns (attrs, body, self_closing)
/// where body is the verbatim text between `>` and `</ic>` (empty for
/// self-closing spans).
type SpanParts = (Vec<(String, String)>, String, bool);

fn parse_span(span: &str) -> Option<SpanParts> {
    let mut reader = Reader::from_str(span);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let (attrs, self_closing) = match reader.read_event_into(&mut buf) {
        Ok(Event::Start(ref e)) => (
            e.attributes()
                .filter_map(|a| a.ok())
                .filter_map(|a| {
                    Some((
                        String::from_utf8(a.key.as_ref().to_vec()).ok()?,
                        String::from_utf8(a.value.to_vec()).ok()?,
                    ))
                })
                .collect::<Vec<_>>(),
            false,
        ),
        Ok(Event::Empty(ref e)) => (
            e.attributes()
                .filter_map(|a| a.ok())
                .filter_map(|a| {
                    Some((
                        String::from_utf8(a.key.as_ref().to_vec()).ok()?,
                        String::from_utf8(a.value.to_vec()).ok()?,
                    ))
                })
                .collect::<Vec<_>>(),
            true,
        ),
        _ => return None,
    };
    let body = if self_closing {
        String::new()
    } else {
        match (span.find('>'), span.rfind("</ic>")) {
            (Some(open), Some(close)) if close > open => span[open + 1..close].to_string(),
            _ => String::new(),
        }
    };
    Some((attrs, body, self_closing))
}

/// Rebuild an `<ic>` span from attribute list + verbatim body. Unknown
/// attributes keep their original order/values; formatting inside the tag
/// is normalized to single spaces (semantically identical XML).
fn build_span(attrs: &[(String, String)], body: &str) -> String {
    let mut s = String::from("<ic");
    for (k, v) in attrs {
        s.push(' ');
        s.push_str(k);
        s.push_str("=\"");
        s.push_str(&xml_escape(v));
        s.push('"');
    }
    if body.is_empty() {
        s.push_str("/>");
    } else {
        s.push('>');
        s.push_str(body);
        s.push_str("</ic>");
    }
    s
}

/// Set (or add) attributes on a raw `<ic>` span, preserving every
/// attribute not mentioned. Keys are plain attribute names.
pub fn edit_span_attrs(span: &str, edits: &[(&str, &str)]) -> String {
    let Some((mut attrs, body, _)) = parse_span(span) else {
        return span.to_string();
    };
    for (k, v) in edits {
        if let Some(slot) = attrs.iter_mut().find(|(key, _)| key == k) {
            slot.1 = v.to_string();
        } else {
            attrs.push((k.to_string(), v.to_string()));
        }
    }
    build_span(&attrs, &body)
}

/// Extract the donor's raw `<ic>` span from base database text — the
/// clone source. Searches the given section for a comma-separated name
/// match. Returns the span plus the donor's `<manufacturer>` group name.
pub fn extract_donor_span(base: &str, section: &str, donor_name: &str) -> Option<(String, String)> {
    let mut reader = Reader::from_str(base);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut in_section = false;
    let mut group = String::new();

    enum Ev {
        Ic { empty: bool },
        Skip,
        Done,
    }

    loop {
        let start_pos = reader.buffer_position() as usize;
        let mut hit = false;
        let ev = match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"database" => {
                    in_section = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .map(|t| t.eq_ignore_ascii_case(section))
                        .unwrap_or(false);
                    Ev::Skip
                }
                b"manufacturer" | b"custom" => {
                    group = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .unwrap_or_default();
                    Ev::Skip
                }
                b"ic" if in_section => {
                    hit = name_matches(e, donor_name);
                    Ev::Ic { empty: true }
                }
                _ => Ev::Skip,
            },
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"database" => {
                    in_section = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .map(|t| t.eq_ignore_ascii_case(section))
                        .unwrap_or(false);
                    Ev::Skip
                }
                b"manufacturer" | b"custom" => {
                    group = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .unwrap_or_default();
                    Ev::Skip
                }
                b"ic" if in_section => {
                    hit = name_matches(e, donor_name);
                    Ev::Ic { empty: false }
                }
                _ => Ev::Skip,
            },
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"database" {
                    in_section = false;
                }
                Ev::Skip
            }
            Ok(Event::Eof) | Err(_) => Ev::Done,
            _ => Ev::Skip,
        };
        buf.clear();

        match ev {
            Ev::Ic { empty } if hit => {
                let mut end_pos = reader.buffer_position() as usize;
                if !empty {
                    let mut depth = 1usize;
                    loop {
                        match reader.read_event_into(&mut buf) {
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
                if end_pos > start_pos && end_pos <= base.len() {
                    let raw = &base[start_pos..end_pos];
                    let lead = raw.len() - raw.trim_start().len();
                    let span = base[start_pos + lead..end_pos].to_string();
                    if span.starts_with("<ic") {
                        return Some((span, group));
                    }
                }
                return None;
            }
            Ev::Done => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

fn name_matches(e: &quick_xml::events::BytesStart, donor_name: &str) -> bool {
    e.attributes()
        .filter_map(|a| a.ok())
        .find(|a| a.key.as_ref() == b"name")
        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim())
                .any(|p| p.eq_ignore_ascii_case(donor_name))
        })
        .unwrap_or(false)
}

/// One custom entry as the management UI sees it.
#[derive(Debug, Clone)]
pub struct CustomEntry {
    /// Database section (`INFOIC`, `INFOIC2PLUS`, `INFOICT76`, `LOGIC`).
    pub section: String,
    /// Display manufacturer (the `<custom name>` group).
    pub group: String,
    /// Primary (first comma-separated) device name.
    pub name: String,
    /// Donor the entry was cloned from, when recorded.
    pub donor: Option<String>,
    /// Raw `<ic>` span — the source of truth for round-tripping.
    pub span: String,
}

/// Parse an overlay file into structured entries for the management UI.
pub fn list_entries(overlay: &str) -> Vec<CustomEntry> {
    extract_ics(overlay)
        .into_iter()
        .filter_map(|e| {
            let name = span_attr(&e.span, b"name")?;
            let primary = name.split(',').next()?.trim().to_string();
            Some(CustomEntry {
                section: e.section,
                group: e.group,
                name: primary,
                donor: span_attr(&e.span, b"x-donor"),
                span: e.span,
            })
        })
        .collect()
}

/// Insert an `<ic>` span into overlay XML text under the given section
/// and group, creating the `<database>`/`<custom>` scaffolding when
/// missing. Returns the updated overlay text.
pub fn insert_entry(overlay: &str, section: &str, group: &str, span: &str) -> String {
    // Fast path: the (section, group) pair already exists — insert right
    // after the group open tag.
    let mut reader = Reader::from_str(overlay);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut cur_section = String::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"database" => {
                    cur_section = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .unwrap_or_default();
                }
                b"custom" | b"manufacturer" if cur_section.eq_ignore_ascii_case(section) => {
                    let name = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .unwrap_or_default();
                    if name.eq_ignore_ascii_case(group) {
                        let pos = reader.buffer_position() as usize;
                        let insertion = format!("\n      {}", span.trim());
                        let mut out = overlay.to_string();
                        out.insert_str(pos, &insertion);
                        return out;
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    // Section exists but group doesn't: insert a new <custom> block right
    // after the section's <database> open tag.
    let mut reader = Reader::from_str(overlay);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                if e.name().as_ref() == b"database" {
                    let ty = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| String::from_utf8(a.value.to_vec()).ok())
                        .unwrap_or_default();
                    if ty.eq_ignore_ascii_case(section) {
                        let pos = reader.buffer_position() as usize;
                        let block = format!(
                            "\n    <custom name=\"{}\">\n      {}\n    </custom>\n",
                            xml_escape(group),
                            span.trim()
                        );
                        let mut out = overlay.to_string();
                        out.insert_str(pos, &block);
                        return out;
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    // Section missing entirely: append a new <database> block before the
    // root close tag.
    let root_close = if overlay.contains("</logicic>") {
        "</logicic>"
    } else {
        "</infoic>"
    };
    let block = format!(
        "  <database type=\"{}\">\n    <custom name=\"{}\">\n      {}\n    </custom>\n  </database>\n",
        xml_escape(section),
        xml_escape(group),
        span.trim()
    );
    overlay.replace(root_close, &format!("{block}{root_close}"))
}

/// Remove the entry whose name list contains `name` (case-insensitive)
/// from overlay text. Returns (updated_text, removed). Empty `<custom>`
/// groups left behind are dropped; empty `<database>` sections are kept
/// (harmless, and removing them risks corrupting hand-edits).
pub fn remove_entry(overlay: &str, name: &str) -> (String, bool) {
    let entries = extract_ics(overlay);
    let victim = entries.iter().find(|e| {
        span_attr(&e.span, b"name")
            .map(|n| {
                n.split(',')
                    .map(|s| s.trim())
                    .any(|p| p.eq_ignore_ascii_case(name))
            })
            .unwrap_or(false)
    });
    let Some(victim) = victim else {
        return (overlay.to_string(), false);
    };
    let Some(pos) = overlay.find(&victim.span) else {
        return (overlay.to_string(), false);
    };
    let mut out = overlay.to_string();
    // Extend backwards/forwards to swallow the line's indentation and
    // trailing newline so no blank line remains.
    let line_start = out[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let span_end = pos + victim.span.len();
    let line_end = out[span_end..]
        .find('\n')
        .map(|i| span_end + i + 1)
        .unwrap_or(span_end);
    out.replace_range(line_start..line_end, "");

    drop_empty_custom_groups(&mut out);
    (out, true)
}

/// Drop `<custom>` groups whose content is whitespace-only.
fn drop_empty_custom_groups(text: &mut String) {
    loop {
        let mut changed = false;
        let mut reader = Reader::from_str(text.as_str());
        reader.config_mut().trim_text(true);
        let mut buf = Vec::new();
        let mut group_open_end: Option<usize> = None;
        let mut group_has_ic = false;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::Start(ref e)) if e.name().as_ref() == b"custom" => {
                    group_open_end = Some(reader.buffer_position() as usize);
                    group_has_ic = false;
                }
                Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e))
                    if e.name().as_ref() == b"ic" && group_open_end.is_some() =>
                {
                    group_has_ic = true;
                }
                Ok(Event::End(ref e)) if e.name().as_ref() == b"custom" => {
                    if let Some(open_end) = group_open_end.take() {
                        if !group_has_ic {
                            let close_end = reader.buffer_position() as usize;
                            let close_start = close_end - "</custom>".len();
                            if text[open_end..close_start].trim().is_empty() {
                                if let Some(open_start) = text[..open_end].rfind("<custom") {
                                    // Swallow trailing newline after the close tag too.
                                    let swallow_end = if text[close_end..].starts_with('\n') {
                                        close_end + 1
                                    } else {
                                        close_end
                                    };
                                    text.replace_range(open_start..swallow_end, "");
                                    changed = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        if !changed {
            break;
        }
    }
}

/// Replace the span of an existing entry (matched by name) with a new
/// span — the update path. Returns (updated_text, replaced).
pub fn replace_entry(overlay: &str, name: &str, new_span: &str) -> (String, bool) {
    let entries = extract_ics(overlay);
    let victim = entries.iter().find(|e| {
        span_attr(&e.span, b"name")
            .map(|n| {
                n.split(',')
                    .map(|s| s.trim())
                    .any(|p| p.eq_ignore_ascii_case(name))
            })
            .unwrap_or(false)
    });
    let Some(victim) = victim else {
        return (overlay.to_string(), false);
    };
    if !overlay.contains(&victim.span) {
        return (overlay.to_string(), false);
    }
    (overlay.replacen(&victim.span, new_span.trim(), 1), true)
}

const INFOIC_SKELETON: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- User-defined chip entries. Entries merge over the base database at\n     load time; first match wins, so an entry naming a built-in device\n     overrides it. x-donor records the device an entry was cloned from\n     and is used for database-update validation. -->\n<infoic>\n</infoic>\n";
const LOGICIC_SKELETON: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- User-defined logic IC entries — see custom-infoic.xml. -->\n<logicic>\n</logicic>\n";

/// Skeleton overlay text for a fresh file.
pub fn skeleton(is_logic: bool) -> &'static str {
    if is_logic {
        LOGICIC_SKELETON
    } else {
        INFOIC_SKELETON
    }
}

/// Atomically write overlay text to `path` (tmp file + rename — the same
/// invariant `prefs::save_favorites` uses).
pub fn write_overlay_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("xml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Read the overlay file at `path`, treating a missing file as the empty
/// skeleton (never an error — the write path creates on demand).
pub fn read_overlay_or_skeleton(path: &Path, is_logic: bool) -> String {
    match std::fs::read_to_string(path) {
        Ok(t) if !t.trim().is_empty() => t,
        _ => skeleton(is_logic).to_string(),
    }
}

// ── Donor ranking ────────────────────────────────────────────────────────────

/// Score a candidate donor against the chip the user is trying to add —
/// the mechanized version of the vendor manual's advice ("the chip
/// package and chip capacity must be the same", donor should be as
/// similar as possible). Pure string heuristics over device names; the
/// caller supplies candidates from the device listing.
///
/// Returns 0–100. The signals, in weight order:
/// - shared memory-class family token (25-series SPI NOR, 27 EPROM,
///   24/93 serial EEPROM, 28/29 parallel, …) — the protocol predictor
/// - shared capacity digits in the family-conventional position
/// - shared package suffix (`@DIP28`, `@SOP8`, …)
/// - shared alphanumeric prefix (vendor family naming)
pub fn donor_score(query: &str, candidate: &str) -> u32 {
    let q = query.to_ascii_uppercase();
    let c = candidate.to_ascii_uppercase();
    let mut score = 0u32;

    // Family tokens ordered by specificity — check longer first so e.g.
    // "25Q" wins over "25".
    const FAMILIES: &[&str] = &[
        "25Q", "25X", "25L", "25F", "25S", "27C", "27E", "24C", "24AA", "24LC", "93C", "93LC",
        "28C", "28F", "29F", "29C", "29LV", "39F", "39LV", "39SF", "49F", "49LV", "45DB", "45PE",
        "34C", "35C", "M29W", "AM29", "S29", "MX29", "EN29", "HY29", "W49",
    ];
    let qf = FAMILIES.iter().find(|f| q.contains(**f));
    let cf = FAMILIES.iter().find(|f| c.contains(**f));
    if let (Some(a), Some(b)) = (qf, cf) {
        if a == b {
            score += 40;
        } else if a.len() >= 2 && b.len() >= 2 && a[..2] == b[..2] {
            // Same broad class (e.g. 25Q vs 25X — both SPI NOR).
            score += 25;
        }
    }

    // Capacity digits: digit-runs of 2+ chars inside the part number.
    let qd = digit_runs(&q);
    let cd = digit_runs(&c);
    if qd.iter().any(|d| cd.contains(d)) {
        score += 30;
    }

    // Package suffix after '@'.
    let qp = q.split('@').nth(1);
    let cp = c.split('@').nth(1);
    if let (Some(a), Some(b)) = (qp, cp) {
        if a == b {
            score += 20;
        } else if !a.is_empty() && !b.is_empty() && a.chars().next() == b.chars().next() {
            // Same package family letter (DIP/SOP/TSOP/PLCC…) but
            // different pin count — still structurally informative.
            score += 8;
        }
    }

    // Shared prefix length (vendor family naming) — capped contribution.
    let shared = q.chars().zip(c.chars()).take_while(|(a, b)| a == b).count() as u32;
    score += shared.min(6);

    score.min(100)
}

fn digit_runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else {
            if cur.len() >= 2 {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// Rank `candidates` (device names) against the user's query, best first.
/// Filters out zero-signal matches entirely — the empty-result case is
/// the UI's teaching moment ("no structurally similar chip exists").
pub fn rank_donors(query: &str, candidates: &[String]) -> Vec<(String, u32)> {
    let mut scored: Vec<(String, u32)> = candidates
        .iter()
        .filter_map(|c| {
            let s = donor_score(query, c);
            if s >= 20 {
                Some((c.clone(), s))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored
}

#[cfg(test)]
mod write_path_tests {
    use super::*;

    #[test]
    fn edit_span_attrs_preserves_unknowns_and_order() {
        let span = "<ic name=\"OLD\" protocol_id=\"0x03\" pin_map=\"0x09\" x-weird=\"keep\" voltages=\"0x9310\"/>";
        let out = edit_span_attrs(
            span,
            &[("name", "NEW"), ("chip_id", "0x1234"), ("x-donor", "DONOR")],
        );
        assert!(out.contains("name=\"NEW\""), "{out}");
        assert!(
            out.contains("x-weird=\"keep\""),
            "unknown attr preserved: {out}"
        );
        assert!(out.contains("chip_id=\"0x1234\""), "new attr added: {out}");
        assert!(out.contains("x-donor=\"DONOR\""), "{out}");
        assert!(!out.contains("name=\"OLD"), "old name replaced: {out}");
        // Order preserved: protocol_id still before pin_map.
        let p = out.find("protocol_id").unwrap();
        let m = out.find("pin_map").unwrap();
        assert!(p < m);
    }

    #[test]
    fn edit_span_attrs_keeps_vector_children() {
        let span = "<ic name=\"4011X\" pins=\"14\">\n  <vector id=\"00\"> 0 0 H H </vector>\n</ic>";
        let out = edit_span_attrs(span, &[("name", "4011Y")]);
        assert!(out.contains("<vector id=\"00\"> 0 0 H H </vector>"));
        assert!(out.contains("</ic>"));
        assert!(out.starts_with("<ic name=\"4011Y\""));
    }

    #[test]
    fn extract_donor_finds_span_and_group() {
        let base = r#"<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="WINBOND">
      <ic name="W25Q32BV, W25Q32FV" type="1" pin_map="0x09"/>
    </manufacturer>
  </database>
</infoic>"#;
        let (span, group) = extract_donor_span(base, "INFOIC2PLUS", "w25q32fv").unwrap();
        assert!(span.contains("W25Q32BV"));
        assert_eq!(group, "WINBOND");
        assert!(extract_donor_span(base, "INFOIC2PLUS", "NOPE").is_none());
        assert!(extract_donor_span(base, "INFOICT76", "W25Q32BV").is_none());
    }

    #[test]
    fn insert_into_skeleton_creates_scaffolding() {
        let xml = insert_entry(skeleton(false), "INFOIC2PLUS", "XMC", "<ic name=\"A\"/>");
        assert!(xml.contains("<database type=\"INFOIC2PLUS\">"), "{xml}");
        assert!(xml.contains("<custom name=\"XMC\">"), "{xml}");
        assert!(xml.contains("<ic name=\"A\"/>"), "{xml}");
        // Round-trips through extraction.
        let entries = list_entries(&xml);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "A");
        assert_eq!(entries[0].group, "XMC");
    }

    #[test]
    fn insert_reuses_existing_group() {
        let mut xml = insert_entry(skeleton(false), "INFOIC2PLUS", "XMC", "<ic name=\"A\"/>");
        xml = insert_entry(&xml, "INFOIC2PLUS", "XMC", "<ic name=\"B\"/>");
        assert_eq!(xml.matches("<custom name=\"XMC\">").count(), 1, "{xml}");
        assert_eq!(list_entries(&xml).len(), 2);
        // Different group in same section gets its own block.
        xml = insert_entry(&xml, "INFOIC2PLUS", "SST", "<ic name=\"C\"/>");
        assert!(xml.contains("<custom name=\"SST\">"));
        // Same group name in a DIFFERENT section is separate.
        xml = insert_entry(&xml, "INFOICT76", "XMC", "<ic name=\"A\"/>");
        assert_eq!(xml.matches("<custom name=\"XMC\">").count(), 2);
        assert_eq!(list_entries(&xml).len(), 4);
    }

    #[test]
    fn remove_entry_drops_span_and_empty_group() {
        let mut xml = insert_entry(skeleton(false), "INFOIC2PLUS", "XMC", "<ic name=\"A\"/>");
        xml = insert_entry(&xml, "INFOIC2PLUS", "XMC", "<ic name=\"B\"/>");
        xml = insert_entry(&xml, "INFOIC2PLUS", "SST", "<ic name=\"C\"/>");

        let (xml, removed) = remove_entry(&xml, "a");
        assert!(removed);
        assert!(!xml.contains("name=\"A\""));
        // XMC group survives — B is still in it.
        assert!(xml.contains("<custom name=\"XMC\">"));

        let (xml, removed) = remove_entry(&xml, "C");
        assert!(removed);
        // SST group is now empty and must be gone entirely.
        assert!(!xml.contains("SST"), "{xml}");
        assert!(xml.contains("<database type=\"INFOIC2PLUS\">"));

        let (_xml, removed) = remove_entry(&xml, "NONEXISTENT");
        assert!(!removed);
    }

    #[test]
    fn replace_entry_swaps_span() {
        let xml = insert_entry(
            skeleton(false),
            "INFOIC2PLUS",
            "XMC",
            "<ic name=\"A\" pin_map=\"0x09\"/>",
        );
        let (xml, ok) = replace_entry(&xml, "A", "<ic name=\"A\" pin_map=\"0x0A\"/>");
        assert!(ok);
        assert!(xml.contains("pin_map=\"0x0A\""));
        assert!(!xml.contains("pin_map=\"0x09\""));
    }

    #[test]
    fn atomic_write_roundtrip() {
        let dir = std::env::temp_dir().join(format!("mp-overlay-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("custom-infoic.xml");
        let xml = insert_entry(skeleton(false), "INFOIC2PLUS", "XMC", "<ic name=\"A\"/>");
        write_overlay_atomic(&file, &xml).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), xml);
        assert!(!dir.join("custom-infoic.xml.tmp").exists());
        std::fs::remove_file(&file).ok();
        std::fs::remove_dir(&dir).ok();
    }

    #[test]
    fn donor_score_family_capacity_package() {
        // The vendor manual's example: XM25QH32B should rank W25Q32BV high.
        let s = donor_score("XM25QH32B", "W25Q32BV");
        assert!(s >= 60, "25-family + 32-capacity match: {s}");
        // Wrong family scores low.
        assert!(donor_score("XM25QH32B", "AT28C256") < 40);
        // Same everything-ish.
        assert!(donor_score("AT28C256@DIP28", "AT28C64@DIP28") > 70);
        // Package difference costs points.
        let with_pkg = donor_score("AT28C256@DIP28", "AT28C64@DIP28");
        let wrong_pkg = donor_score("AT28C256@DIP28", "AT28C64@PLCC32");
        assert!(with_pkg > wrong_pkg);
    }

    #[test]
    fn rank_donors_orders_and_filters() {
        let candidates: Vec<String> = [
            "W25Q32BV",
            "AT28C256",
            "W25Q64BV",
            "XM25QH32C", // nonsense-but-close name for ordering check
            "7400",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let ranked = rank_donors("XM25QH32B", &candidates);
        assert!(!ranked.is_empty());
        assert_eq!(ranked[0].0, "XM25QH32C", "{ranked:?}");
        // SPI NOR parts outrank the EEPROM and the logic IC.
        let nor_pos = ranked.iter().position(|(n, _)| n == "W25Q32BV").unwrap();
        let eeprom_pos = ranked.iter().position(|(n, _)| n == "AT28C256");
        if let Some(p) = eeprom_pos {
            assert!(nor_pos < p);
        } // filtered-out-entirely is also acceptable
        assert!(
            !ranked.iter().any(|(n, _)| n == "7400"),
            "logic IC must not rank"
        );
    }
}
