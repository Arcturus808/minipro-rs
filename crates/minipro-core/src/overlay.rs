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

use quick_xml::{events::Event, Reader, XmlVersion};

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
                        .and_then(|a| attr_value(&a))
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
            .and_then(|a| attr_value(&a))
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
/// `/>` for empty elements, before the opening tag's closing `>` otherwise.
/// The tag end comes from quick-xml rather than a string search: `>` is legal
/// inside an XML attribute value and must not be mistaken for the tag end.
fn inject_x_user(span: &str) -> String {
    if span_attr(span, b"x-user").is_some() {
        return span.to_string();
    }
    let mut reader = Reader::from_str(span);
    let mut buf = Vec::new();
    let tag_end = match reader.read_event_into(&mut buf) {
        Ok(Event::Start(_)) | Ok(Event::Empty(_)) => reader.buffer_position() as usize,
        _ => return span.to_string(),
    };
    if tag_end == 0 || tag_end > span.len() || span.as_bytes()[tag_end - 1] != b'>' {
        return span.to_string();
    }
    let gt = tag_end - 1;
    let insert_at = if gt > 0 && span.as_bytes()[gt - 1] == b'/' {
        gt - 1
    } else {
        gt
    };
    format!("{} x-user=\"1\"{}", &span[..insert_at], &span[insert_at..])
}

/// Escape the few characters that may legally need it in an attribute
/// value. Group names are manufacturer strings — plain ASCII in practice.
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Decode an attribute value using XML's attribute-value normalization.
///
/// quick-xml exposes the raw byte representation in `Attribute::value`; using
/// that directly makes `&amp;` come back out as `&amp;amp;` when an entry is
/// rebuilt. Database XML is UTF-8, so the non-decoding normalized-value API
/// is sufficient here (and avoids quick-xml's deprecated compatibility shim).
fn attr_value(attr: &quick_xml::events::attributes::Attribute<'_>) -> Option<String> {
    attr.normalized_value(XmlVersion::Implicit1_0)
        .ok()
        .map(|v| v.into_owned())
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
        assert_eq!(
            inject_x_user("<ic name=\"A\" x-user=\"1\"/>"),
            "<ic name=\"A\" x-user=\"1\"/>",
            "hand-authored/copy-pasted entries must not gain a duplicate attribute"
        );
        assert_eq!(
            inject_x_user("<ic name=\"A\" note=\"1 > 0\"/>"),
            "<ic name=\"A\" note=\"1 > 0\" x-user=\"1\"/>",
            "a literal > inside a quoted attribute is not the tag end"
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
                "The device the custom entry '{entry}' was copied from ('{donor}') no \
                 longer exists in the database — recreate the entry from a current device"
            ),
            OverlayWarning::DonorPinMapDrift {
                entry,
                donor,
                entry_pin_map,
                donor_pin_map,
            } => write!(
                f,
                "The device database has changed since the custom entry '{entry}' was \
                 copied from '{donor}', so its pin connection settings may no longer \
                 be correct — recreate the entry before use \
                 (pin_map {entry_pin_map}, source now {donor_pin_map})"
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
            Some(donor_pin_map)
                if match (parse_xml_u32(&donor_pin_map), parse_xml_u32(&entry_pin_map)) {
                    (Some(donor), Some(entry)) => donor != entry,
                    _ => donor_pin_map != entry_pin_map,
                } =>
            {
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
            .and_then(|a| attr_value(&a));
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
                        .and_then(|a| attr_value(&a))
                        .map(|t| t.eq_ignore_ascii_case(section))
                        .unwrap_or(false);
                }
                b"ic" if in_section => {
                    let get = |key: &[u8]| {
                        e.attributes()
                            .filter_map(|a| a.ok())
                            .find(|a| a.key.as_ref() == key)
                            .and_then(|a| attr_value(&a))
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
        assert!(w[0].to_string().contains("recreate"));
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
    fn validate_pin_map_comparison_is_numeric_not_textual() {
        let overlay = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="XM25QH32B" pin_map="0x00000009" x-donor="W25Q32BV" />
    </custom>
  </database>
</infoic>"#;
        assert!(
            validate_overlay(BASE, overlay).is_empty(),
            "0x09 and 0x00000009 are the same pin-map index"
        );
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
    let (attrs, self_closing, open_end) = match reader.read_event_into(&mut buf) {
        Ok(Event::Start(ref e)) => (
            e.attributes()
                .filter_map(|a| a.ok())
                .filter_map(|a| {
                    Some((
                        String::from_utf8(a.key.as_ref().to_vec()).ok()?,
                        attr_value(&a)?,
                    ))
                })
                .collect::<Vec<_>>(),
            false,
            reader.buffer_position() as usize,
        ),
        Ok(Event::Empty(ref e)) => (
            e.attributes()
                .filter_map(|a| a.ok())
                .filter_map(|a| {
                    Some((
                        String::from_utf8(a.key.as_ref().to_vec()).ok()?,
                        attr_value(&a)?,
                    ))
                })
                .collect::<Vec<_>>(),
            true,
            reader.buffer_position() as usize,
        ),
        _ => return None,
    };
    let body = if self_closing {
        String::new()
    } else {
        // Tag-end positions must come from the parser: `>` is legal inside
        // quoted attribute values, so string searching can truncate the body.
        let mut close_start = None;
        loop {
            match reader.read_event_into(&mut buf) {
                Ok(Event::End(ref e)) if e.name().as_ref() == b"ic" => {
                    let close_end = reader.buffer_position() as usize;
                    close_start = span.get(..close_end).and_then(|s| s.rfind("</"));
                    break;
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
            buf.clear();
        }
        match close_start {
            Some(close) if close > open_end && close <= span.len() => {
                span[open_end..close].to_string()
            }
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
                        .and_then(|a| attr_value(&a))
                        .map(|t| t.eq_ignore_ascii_case(section))
                        .unwrap_or(false);
                    Ev::Skip
                }
                b"manufacturer" | b"custom" => {
                    group = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| attr_value(&a))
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
                        .and_then(|a| attr_value(&a))
                        .map(|t| t.eq_ignore_ascii_case(section))
                        .unwrap_or(false);
                    Ev::Skip
                }
                b"manufacturer" | b"custom" => {
                    group = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| attr_value(&a))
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
        .and_then(|a| attr_value(&a))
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
    /// User note captured at clone/edit time, when present.
    pub note: Option<String>,
    /// Expected chip ID as stored in the XML attribute, when present.
    pub chip_id: Option<String>,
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
                note: span_attr(&e.span, b"note"),
                chip_id: span_attr(&e.span, b"chip_id"),
                span: e.span,
            })
        })
        .collect()
}

/// If the XML tag ending at `end_pos` is self-closing, return its byte
/// range. Attribute values cannot contain a literal `<`, so the last `<`
/// before the end position is the start of this tag.
fn empty_tag_range(text: &str, end_pos: usize) -> Option<(usize, usize)> {
    let start = text.get(..end_pos)?.rfind('<')?;
    let tag = text.get(start..end_pos)?;
    let before_gt = tag.strip_suffix('>')?;
    before_gt
        .trim_end()
        .ends_with('/')
        .then_some((start, end_pos))
}

/// The open-tag form and line indentation used when expanding a
/// self-closing container element.
fn empty_tag_expansion_parts(text: &str, start: usize, end: usize) -> Option<(String, String)> {
    let tag = text.get(start..end)?;
    let before_gt = tag.strip_suffix('>')?;
    let slash = before_gt.rfind('/')?;
    let open = format!("{}>", before_gt[..slash].trim_end());
    let line_start = text[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let prefix = &text[line_start..start];
    let indent = if prefix.trim().is_empty() { prefix } else { "" };
    Some((open, indent.to_string()))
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
                        .and_then(|a| attr_value(&a))
                        .unwrap_or_default();
                }
                b"custom" | b"manufacturer" if cur_section.eq_ignore_ascii_case(section) => {
                    let name = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| attr_value(&a))
                        .unwrap_or_default();
                    if name.eq_ignore_ascii_case(group) {
                        let pos = reader.buffer_position() as usize;
                        if let Some((start, end)) = empty_tag_range(overlay, pos) {
                            // A hand-authored empty `<custom .../>` cannot
                            // receive children by insertion after the tag —
                            // expand it into open/close form first so the
                            // overlay keeps the schema's group hierarchy.
                            if let Some((open, indent)) =
                                empty_tag_expansion_parts(overlay, start, end)
                            {
                                let close_tag = if e.name().as_ref() == b"custom" {
                                    "custom"
                                } else {
                                    "manufacturer"
                                };
                                let replacement = format!(
                                    "{open}\n{indent}  {}\n{indent}</{close_tag}>",
                                    span.trim()
                                );
                                let mut out = overlay.to_string();
                                out.replace_range(start..end, &replacement);
                                return out;
                            }
                        }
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
                        .and_then(|a| attr_value(&a))
                        .unwrap_or_default();
                    if ty.eq_ignore_ascii_case(section) {
                        let pos = reader.buffer_position() as usize;
                        if let Some((start, end)) = empty_tag_range(overlay, pos) {
                            if let Some((open, indent)) =
                                empty_tag_expansion_parts(overlay, start, end)
                            {
                                let replacement = format!(
                                    "{open}\n{indent}  <custom name=\"{}\">\n{indent}    {}\n{indent}  </custom>\n{indent}</database>",
                                    xml_escape(group),
                                    span.trim()
                                );
                                let mut out = overlay.to_string();
                                out.replace_range(start..end, &replacement);
                                return out;
                            }
                        }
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
    let Some(pos) = overlay.rfind(root_close) else {
        return overlay.to_string();
    };
    let mut out = overlay.to_string();
    out.insert_str(pos, &block);
    out
}

/// Bounds for removing an XML element without disturbing other markup on
/// the same line. When the element occupies a whole line, its indentation
/// and newline are swallowed too; when hand-authored XML packs several
/// elements onto one line, only the exact element range is removed.
fn element_removal_bounds(text: &str, start: usize, end: usize) -> (usize, usize) {
    let line_start = text[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let newline = text[end..].find('\n').map(|i| end + i);
    let line_content_end = newline.unwrap_or(text.len());
    let line_end = newline.map(|i| i + 1).unwrap_or(text.len());
    if text[line_start..start].trim().is_empty() && text[end..line_content_end].trim().is_empty() {
        (line_start, line_end)
    } else {
        (start, end)
    }
}

/// Remove one exact raw `<ic>` span from overlay text. Returns
/// (updated_text, removed). Empty `<custom>` groups left behind are dropped.
fn remove_exact_span(overlay: &str, span: &str) -> (String, bool) {
    let Some(pos) = overlay.find(span) else {
        return (overlay.to_string(), false);
    };
    let mut out = overlay.to_string();
    let (start, end) = element_removal_bounds(&out, pos, pos + span.len());
    out.replace_range(start..end, "");

    drop_empty_custom_groups(&mut out);
    (out, true)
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
    remove_exact_span(overlay, &victim.span)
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
                                    let (start, end) =
                                        element_removal_bounds(text, open_start, close_end);
                                    text.replace_range(start..end, "");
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
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("xml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Read the overlay file at `path`, treating a missing or whitespace-empty
/// file as the empty skeleton (the write path creates on demand). Real I/O
/// errors are reported rather than silently replaced — mistaking an
/// unreadable populated overlay for an empty one could destroy user entries
/// on the next save.
pub fn read_overlay_or_skeleton(path: &Path, is_logic: bool) -> std::io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(t) if !t.trim().is_empty() => Ok(t),
        Ok(_) => Ok(skeleton(is_logic).to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(skeleton(is_logic).to_string()),
        Err(e) => Err(e),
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

    let q_base = q.split('@').next().unwrap_or("");
    let c_base = c.split('@').next().unwrap_or("");
    if c == q {
        score += 30;
    } else if !q_base.is_empty()
        && !c_base.is_empty()
        && (c_base.starts_with(q_base) || q_base.starts_with(c_base))
    {
        // One base is a prefix of the other: in part numbering the shared
        // prefix IS the family (ATTINY within ATTINY85V), so the bonus
        // scales with matched length rather than a flat value. Family-level
        // queries for letter-only MCU families — no capacity digits, no
        // hardcoded family token — otherwise cap out at 16 and can never
        // clear the ranker's noise threshold of 20. Exact base equality is
        // the longest possible prefix match and scores accordingly.
        let matched = q_base.len().min(c_base.len()) as u32;
        score += (4 * matched).min(28);
    }

    // Shared prefix length (vendor family naming) — capped contribution.
    let shared = q.chars().zip(c.chars()).take_while(|(a, b)| a == b).count() as u32;
    score += shared.min(6);
    if shared >= 8 {
        // Long shared leading prefixes are near-conclusive family evidence:
        // capacity/revision variants of long vendor part numbers diverge
        // only in the tail (MTFC8GACAAAM-4M vs -1M, SDIN4C2-8G vs -16G) —
        // neither prefix-matches the other, and single-digit capacities
        // are invisible to digit-runs. Short accidental sharing is common,
        // 8+ characters essentially never are.
        score += 16;
    }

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
    scored.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.len().cmp(&b.0.len()))
            .then_with(|| a.0.cmp(&b.0))
    });
    scored
}

// ── High-level custom-chip management ────────────────────────────────────────

/// Memory-device database sections custom chip entries can target. `LOGIC`
/// is deliberately excluded: logic-vector editing is a separate feature,
/// though hand-authored logic overlays already merge through the same path.
pub const INFOIC_SECTIONS: [&str; 3] = ["INFOIC", "INFOIC2PLUS", "INFOICT76"];

fn canonical_section(section: &str) -> Option<&'static str> {
    INFOIC_SECTIONS
        .iter()
        .copied()
        .find(|s| s.eq_ignore_ascii_case(section.trim()))
}

fn section_order(section: &str) -> usize {
    INFOIC_SECTIONS
        .iter()
        .position(|s| s.eq_ignore_ascii_case(section))
        .unwrap_or(INFOIC_SECTIONS.len())
}

/// Parse the decimal/hex integer format used by every numeric XML attribute.
fn parse_xml_u32(value: &str) -> Option<u32> {
    let value = value.trim();
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16).ok()
    } else {
        value.parse::<u32>().ok()
    }
}

fn normalized_xml_u32(value: &str) -> Option<String> {
    parse_xml_u32(value).map(|v| format!("0x{v:08x}"))
}

/// Structural summary of a donor entry in one database section — enough for
/// a picker row and the editor's computed configuration summary without
/// exposing XML details to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DonorSectionInfo {
    pub section: String,
    /// Manufacturer group the donor entry belongs to in this section.
    pub group: String,
    pub chip_type: u32,
    pub protocol_id: u32,
    pub pin_map: u32,
    pub pin_count: u8,
    pub code_memory_size: u32,
    pub data_memory_size: u32,
    pub voltages: u32,
    pub pulse_delay: u32,
}

/// A ranked donor candidate. `name` is the individual alias that matched the
/// query; `sections` records every memory-database section where that alias
/// resolves, first entry wins within a section exactly as normal lookup does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedDonor {
    pub name: String,
    pub manufacturer: String,
    pub score: u32,
    pub sections: Vec<DonorSectionInfo>,
}

struct BaseIcRow {
    section: String,
    group: String,
    names: Vec<String>,
    info: DonorSectionInfo,
}

fn scan_base_rows(base: &str) -> Vec<BaseIcRow> {
    let mut out = Vec::new();
    let mut reader = Reader::from_str(base);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut section = String::new();
    let mut group = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"database" => {
                    section = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"type")
                        .and_then(|a| attr_value(&a))
                        .unwrap_or_default();
                }
                b"manufacturer" | b"custom" => {
                    group = e
                        .attributes()
                        .filter_map(|a| a.ok())
                        .find(|a| a.key.as_ref() == b"name")
                        .and_then(|a| attr_value(&a))
                        .unwrap_or_default();
                }
                b"ic" if !section.is_empty() => {
                    let mut name_attr = None;
                    let mut chip_type = 0;
                    let mut protocol_id = 0;
                    let mut pin_map = 0;
                    let mut package_details = 0;
                    let mut code_memory_size = 0;
                    let mut data_memory_size = 0;
                    let mut voltages = 0;
                    let mut pulse_delay = 0;
                    for attr in e.attributes().filter_map(|a| a.ok()) {
                        let value = attr_value(&attr).unwrap_or_default();
                        match attr.key.as_ref() {
                            b"name" => name_attr = Some(value),
                            b"type" => chip_type = parse_xml_u32(&value).unwrap_or(0),
                            b"protocol_id" => protocol_id = parse_xml_u32(&value).unwrap_or(0),
                            b"pin_map" => pin_map = parse_xml_u32(&value).unwrap_or(0),
                            b"package_details" => {
                                package_details = parse_xml_u32(&value).unwrap_or(0)
                            }
                            b"code_memory_size" => {
                                code_memory_size = parse_xml_u32(&value).unwrap_or(0)
                            }
                            b"data_memory_size" => {
                                data_memory_size = parse_xml_u32(&value).unwrap_or(0)
                            }
                            b"voltages" => voltages = parse_xml_u32(&value).unwrap_or(0),
                            b"pulse_delay" => pulse_delay = parse_xml_u32(&value).unwrap_or(0),
                            _ => {}
                        }
                    }
                    if let Some(raw_names) = name_attr {
                        let names: Vec<String> = raw_names
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        if !names.is_empty() {
                            let package = crate::device::PackageDetails::from_raw(package_details);
                            out.push(BaseIcRow {
                                section: section.clone(),
                                group: group.clone(),
                                names,
                                info: DonorSectionInfo {
                                    section: section.clone(),
                                    group: group.clone(),
                                    chip_type,
                                    protocol_id,
                                    pin_map,
                                    pin_count: package.pin_count,
                                    code_memory_size,
                                    data_memory_size,
                                    voltages,
                                    pulse_delay,
                                },
                            });
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// Parse a logic part name into (series digits, family letters, function
/// digits). 74-series names interleave silicon-family letters between the
/// series prefix and the function number — `74LS00` is 74/LS/00, `7400`
/// is 74//00 — and 4000-series names are pure digits (`4001` = 40//01).
/// Unstructured names (optocouplers like `PC827`) yield empty series and
/// cannot function-match, which is correct: cross-family donor matching is
/// meaningless for them.
fn split_logic_name(name: &str) -> (&str, &str, &str) {
    let base = name.split('@').next().unwrap_or(name);
    // Series prefixes are two digits across the logic naming families this
    // corpus contains (74/54xx, 40/45xx, 82Sxx). Consuming every leading
    // digit would swallow the function number of familyless names — 7400
    // must parse as 74//00, not series 7400 with no function at all.
    let series_len = base
        .chars()
        .take(2)
        .take_while(|c| c.is_ascii_digit())
        .count();
    let rest = &base[series_len..];
    let family_len = rest.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    let family = &rest[..family_len];
    let func_part = &rest[family_len..];
    let func_len = func_part.chars().take_while(|c| c.is_ascii_digit()).count();
    (&base[..series_len], family, &func_part[..func_len])
}

/// Score a logic donor candidate against a query. The dominant signal is
/// the FUNCTION number: a `7400` test is the correct donor for `74HC00`
/// or `74LS00` because the pinout and truth table are identical across
/// silicon families — family letters only change edge behavior, which is
/// precisely what the clone-and-relax workflow exists for. Memory-centric
/// heuristics actively misfire here (digit-run containment can never fire
/// across inserted family letters), which is why logic needs its own
/// scorer rather than a shared one.
pub fn logic_donor_score(query: &str, candidate: &str) -> u32 {
    let q = query.to_ascii_uppercase();
    let c = candidate.to_ascii_uppercase();
    if q.is_empty() || c.is_empty() {
        return 0;
    }
    if c == q {
        return 100;
    }
    let (qs, qf, qfunc) = split_logic_name(&q);
    let (cs, cf, cfunc) = split_logic_name(&c);
    let mut score = 0u32;

    if !qs.is_empty() && qs == cs && !qfunc.is_empty() && qfunc == cfunc {
        // Same series, same function — the correct donor regardless of
        // silicon family. Exact family agreement is better still, and a
        // familyless query or candidate (plain `7400`) is neutral: the
        // family is simply unspecified, not evidence against.
        score += 55;
        if qf == cf {
            score += 20;
        }
    } else if !qs.is_empty()
        && qs == cs
        && !qfunc.is_empty()
        && !cfunc.is_empty()
        && (qfunc.starts_with(cfunc) || cfunc.starts_with(qfunc))
    {
        // Function-number prefix relationship (`7416` vs `74161`) — related
        // parts, sometimes pin-compatible subsets, worth surfacing weakly.
        score += 22;
    } else {
        // No structural relationship. Shared leading characters still carry
        // a little information (same broad series neighborhood) but cap low
        // so junk hits stay near or below the noise floor.
        let shared = q.chars().zip(c.chars()).take_while(|(a, b)| a == b).count() as u32;
        score += shared.min(4) * 3;
    }

    score.min(100)
}

/// Rank donor candidates from the base `logicic` text, grouped by alias.
/// Logic has exactly one database section, so the multi-section grouping
/// of [`rank_base_donors`] collapses to a flat scan; the [`RankedDonor`]
/// shape is reused so the unified picker can merge both lists, with the
/// `LOGIC` section membership itself serving as the memory/logic type tag.
pub fn rank_logic_donors(base: &str, query: &str, limit: usize) -> Vec<RankedDonor> {
    let mut rows: Vec<RankedDonor> = Vec::new();
    let mut indices: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for row in scan_base_rows(base) {
        if !row.section.eq_ignore_ascii_case("LOGIC") {
            continue;
        }
        for alias in &row.names {
            let score = logic_donor_score(query, alias);
            if score < 20 {
                continue;
            }
            let key = alias.to_ascii_lowercase();
            if let std::collections::hash_map::Entry::Vacant(slot) = indices.entry(key) {
                slot.insert(rows.len());
                rows.push(RankedDonor {
                    name: alias.clone(),
                    manufacturer: row.group.clone(),
                    score,
                    sections: vec![row.info.clone()],
                });
            }
        }
    }

    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.name.len().cmp(&b.name.len()))
            .then_with(|| a.name.cmp(&b.name))
    });
    if limit > 0 {
        rows.truncate(limit);
    }
    rows
}

/// Rank donor candidates from the base `infoic` text, grouped by alias.
///
/// This is the backend form of the editor's donor picker: scoring uses the
/// same family/capacity/package heuristics as [`rank_donors`], while the
/// result carries per-section structure so the caller does not need to scan
/// the 19 MB database again to render summaries. At most `limit` rows are
/// returned; `limit == 0` means unbounded.
pub fn rank_base_donors(base: &str, query: &str, limit: usize) -> Vec<RankedDonor> {
    let mut rows: Vec<RankedDonor> = Vec::new();
    let mut indices: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for row in scan_base_rows(base) {
        if canonical_section(&row.section).is_none() {
            continue;
        }
        for alias in &row.names {
            let score = donor_score(query, alias);
            if score < 20 {
                continue;
            }
            let key = alias.to_ascii_lowercase();
            let index = match indices.get(&key) {
                Some(i) => *i,
                None => {
                    indices.insert(key, rows.len());
                    rows.push(RankedDonor {
                        name: alias.clone(),
                        manufacturer: row.group.clone(),
                        score,
                        sections: Vec::new(),
                    });
                    rows.len() - 1
                }
            };
            let target = &mut rows[index];
            if !target
                .sections
                .iter()
                .any(|s| s.section.eq_ignore_ascii_case(&row.info.section))
            {
                target.sections.push(row.info.clone());
            }
            if target.manufacturer.is_empty() {
                target.manufacturer = row.group.clone();
            }
        }
    }

    for row in &mut rows {
        row.sections
            .sort_by(|a, b| section_order(&a.section).cmp(&section_order(&b.section)));
    }
    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.name.len().cmp(&b.name.len()))
            .then_with(|| a.name.cmp(&b.name))
    });
    if limit > 0 {
        rows.truncate(limit);
    }
    rows
}

/// User-provided fields for cloning a donor into one or more sections.
///
/// `name` may be a comma-separated alias list; the first alias is primary.
/// `chip_id: None` or an empty value writes `0x00000000` deliberately — an
/// unedited clone must not inherit the donor's identity and pass ID checks
/// against the wrong silicon. Attribute overrides are raw numeric XML values
/// restricted to parameter/geometry fields; routing, protocol, package, and
/// flag attributes always remain inherited verbatim from the donor.
#[derive(Debug, Clone)]
pub struct CloneSpec {
    pub donor: String,
    pub sections: Vec<String>,
    pub group: String,
    pub name: String,
    pub chip_id: Option<String>,
    pub note: Option<String>,
    pub attrs: Vec<(String, String)>,
}

/// User-provided fields for editing an existing logical custom entry.
///
/// `chip_id`/`note`: `None` leaves the current value untouched; `Some("")`
/// clears it (chip ID becomes zero, the note attribute is removed). The
/// donor is fixed after cloning — XGPro's "Reference" field is read-only for
/// the same reason — except that it is reused internally when adding a
/// section the logical entry did not previously target.
#[derive(Debug, Clone)]
pub struct UpdateSpec {
    pub sections: Vec<String>,
    pub group: String,
    pub name: String,
    pub chip_id: Option<String>,
    pub note: Option<String>,
    pub attrs: Vec<(String, String)>,
}

/// A complete overlay mutation prepared in memory. Nothing touches the
/// filesystem until the caller explicitly writes `text`; either the whole
/// multi-section edit applies or no write happens at all.
#[derive(Debug, Clone)]
pub struct OverlayWritePlan {
    pub text: String,
    pub warnings: Vec<String>,
    /// Resulting entries created or updated by this mutation.
    pub entries: Vec<CustomEntry>,
    /// Entries removed by this mutation (update moves count as removals).
    pub removed: Vec<CustomEntry>,
}

const EDITABLE_NUMERIC_ATTRS: &[&str] = &[
    "voltages",
    "pulse_delay",
    "code_memory_size",
    "data_memory_size",
    "data_memory2_size",
    "page_size",
    "pages_per_block",
    "read_buffer_size",
    "write_buffer_size",
    "blank_value",
];

fn split_aliases(name: &str) -> Result<Vec<String>, String> {
    if name.split(',').any(|part| part.trim().is_empty()) {
        return Err("device name contains an empty alias".into());
    }
    let aliases: Vec<String> = name
        .split(',')
        .map(|part| part.trim().to_string())
        .collect();
    let mut seen = std::collections::HashSet::new();
    for alias in &aliases {
        if !seen.insert(alias.to_ascii_lowercase()) {
            return Err(format!("duplicate device alias '{alias}'"));
        }
    }
    Ok(aliases)
}

fn validate_text_field(label: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{label} must not be empty"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{label} must not contain control characters"));
    }
    Ok(())
}

fn validate_sections(sections: &[String]) -> Result<Vec<&'static str>, String> {
    if sections.is_empty() {
        return Err("select at least one database section/programmer family".into());
    }
    let mut out = Vec::new();
    for raw in sections {
        let section = canonical_section(raw).ok_or_else(|| {
            format!(
                "unknown database section '{}'; valid sections: {}",
                raw,
                INFOIC_SECTIONS.join(", ")
            )
        })?;
        if !out.contains(&section) {
            out.push(section);
        }
    }
    out.sort_by_key(|s| section_order(s));
    Ok(out)
}

fn validate_attr_edits(attrs: &[(String, String)]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (key, value) in attrs {
        let key = key.trim();
        if key.is_empty() {
            return Err("attribute override key must not be empty".into());
        }
        if matches!(key, "name" | "chip_id" | "note" | "x-donor" | "x-user") {
            return Err(format!(
                "attribute '{key}' is managed separately and cannot be overridden"
            ));
        }
        if !EDITABLE_NUMERIC_ATTRS.contains(&key) {
            return Err(format!(
                "attribute '{key}' is not editable; protocol, pin routing, package, flags, \
                 and unknown donor attributes are preserved unchanged"
            ));
        }
        if out.iter().any(|(existing, _)| existing == key) {
            return Err(format!("duplicate override for attribute '{key}'"));
        }
        let normalized = normalized_xml_u32(value).ok_or_else(|| {
            format!("attribute '{key}' value '{value}' is not a decimal or 0x-prefixed integer")
        })?;
        out.push((key.to_string(), normalized));
    }
    Ok(out)
}

type ValidatedCommon = (Vec<&'static str>, Vec<String>, Vec<(String, String)>);

fn validate_common(
    sections: &[String],
    group: &str,
    name: &str,
    note: Option<&str>,
    attrs: &[(String, String)],
) -> Result<ValidatedCommon, String> {
    let sections = validate_sections(sections)?;
    validate_text_field("manufacturer/group", group)?;
    validate_text_field("device name", name)?;
    if let Some(note) = note.filter(|n| !n.trim().is_empty()) {
        validate_text_field("note", note)?;
    }
    let aliases = split_aliases(name)?;
    let attrs = validate_attr_edits(attrs)?;
    Ok((sections, aliases, attrs))
}

fn aliases_overlap(left: &[String], right: &[String]) -> Option<String> {
    for a in left {
        if right.iter().any(|b| a.eq_ignore_ascii_case(b)) {
            return Some(a.clone());
        }
    }
    None
}

fn span_aliases(span: &str) -> Vec<String> {
    span_attr(span, b"name")
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn overlay_alias_conflicts(
    overlay: &str,
    aliases: &[String],
    ignore_spans: &[String],
) -> Vec<String> {
    let mut conflicts = Vec::new();
    for entry in list_entries(overlay) {
        if ignore_spans.iter().any(|span| span == &entry.span) {
            continue;
        }
        let existing = span_aliases(&entry.span);
        if let Some(alias) = aliases_overlap(aliases, &existing) {
            conflicts.push(format!(
                "alias '{alias}' is already used by custom entry '{}' in {}",
                entry.name, entry.section
            ));
        }
    }
    conflicts.sort();
    conflicts.dedup();
    conflicts
}

fn base_alias_warnings(base: &str, section: &str, aliases: &[String]) -> Vec<String> {
    let mut warnings = Vec::new();
    for row in scan_base_rows(base) {
        if !row.section.eq_ignore_ascii_case(section) {
            continue;
        }
        if let Some(alias) = aliases_overlap(aliases, &row.names) {
            warnings.push(format!(
                "alias '{alias}' shadows built-in device '{}' in {section}",
                row.names.join(", ")
            ));
        }
    }
    warnings
}

/// Chip IDs are an inherently hex semantic — datasheets never express them
/// in decimal — so editor input parses as hex always, `0x` prefix optional.
/// (Contrast generic XML attribute values, which keep the decimal-or-0x
/// convention of `parse_xml_u32`.) Accepting bare digits as hex also removes
/// the silent-corruption trap of `"2000"` parsing as decimal two thousand.
fn normalize_chip_id_value(value: Option<&str>) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(v) if v.trim().is_empty() => Ok(Some("0x00000000".to_string())),
        Some(v) => {
            let trimmed = v.trim();
            let digits = trimmed
                .strip_prefix("0x")
                .or_else(|| trimmed.strip_prefix("0X"))
                .unwrap_or(trimmed);
            u32::from_str_radix(digits, 16)
                .ok()
                .map(|parsed| Some(format!("0x{parsed:08x}")))
                .ok_or_else(|| format!("chip ID '{v}' is not valid hex (0x prefix optional)"))
        }
    }
}

fn edit_span_attrs_with_removals(span: &str, edits: &[(&str, &str)], removals: &[&str]) -> String {
    let Some((mut attrs, body, _)) = parse_span(span) else {
        return span.to_string();
    };
    attrs.retain(|(key, _)| !removals.iter().any(|remove| key == remove));
    for (k, v) in edits {
        if let Some(slot) = attrs.iter_mut().find(|(key, _)| key == k) {
            slot.1 = v.to_string();
        } else {
            attrs.push((k.to_string(), v.to_string()));
        }
    }
    build_span(&attrs, &body)
}

fn apply_clone_edits(
    donor_span: &str,
    donor_name: &str,
    name: &str,
    chip_id: Option<&str>,
    note: Option<&str>,
    attrs: &[(String, String)],
) -> Result<String, String> {
    let chip_id = normalize_chip_id_value(chip_id)?.unwrap_or_else(|| "0x00000000".to_string());
    let mut edits = vec![
        ("name", name),
        ("chip_id", chip_id.as_str()),
        ("x-donor", donor_name),
    ];
    if let Some(note) = note.map(str::trim).filter(|n| !n.is_empty()) {
        edits.push(("note", note));
    }
    let normalized: Vec<(&str, &str)> = attrs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    edits.extend(normalized);
    Ok(edit_span_attrs(donor_span, &edits))
}

fn apply_update_edits(
    existing_span: &str,
    name: &str,
    chip_id: Option<&str>,
    note: Option<&str>,
    attrs: &[(String, String)],
) -> Result<String, String> {
    let mut edits = vec![("name", name)];
    let normalized_chip = normalize_chip_id_value(chip_id)?;
    if let Some(ref chip) = normalized_chip {
        edits.push(("chip_id", chip.as_str()));
    }
    let mut removals = Vec::new();
    match note {
        Some(n) if n.trim().is_empty() => removals.push("note"),
        Some(n) => edits.push(("note", n.trim())),
        None => {}
    }
    let normalized: Vec<(&str, &str)> = attrs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    edits.extend(normalized);
    Ok(edit_span_attrs_with_removals(
        existing_span,
        &edits,
        &removals,
    ))
}

fn entry_from_span(section: &str, group: &str, span: &str) -> Option<CustomEntry> {
    let name = span_attr(span, b"name")?;
    let primary = name.split(',').next()?.trim().to_string();
    Some(CustomEntry {
        section: section.to_string(),
        group: group.to_string(),
        name: primary,
        donor: span_attr(span, b"x-donor"),
        note: span_attr(span, b"note"),
        chip_id: span_attr(span, b"chip_id"),
        span: span.to_string(),
    })
}

fn insert_checked(
    overlay: String,
    section: &str,
    group: &str,
    span: &str,
) -> Result<String, String> {
    let before = overlay.len();
    let out = insert_entry(&overlay, section, group, span);
    if out.len() == before {
        return Err(format!(
            "could not insert into section '{section}' — the overlay XML is malformed; \
             repair or remove the malformed section manually (a backup is written before edits)"
        ));
    }
    Ok(out)
}

/// Prepare creation of a custom entry in memory. The donor is cloned
/// verbatim in every requested section, then only validated identity and
/// parameter attributes are changed. Overlay-internal alias collisions are
/// errors; collisions with base devices are warnings because intentional
/// overrides are a supported overlay feature.
pub fn prepare_clone(
    base: &str,
    overlay: &str,
    spec: &CloneSpec,
) -> Result<OverlayWritePlan, String> {
    validate_text_field("source device name", &spec.donor)?;
    let (sections, aliases, attrs) = validate_common(
        &spec.sections,
        &spec.group,
        &spec.name,
        spec.note.as_deref(),
        &spec.attrs,
    )?;

    let conflicts = overlay_alias_conflicts(overlay, &aliases, &[]);
    if !conflicts.is_empty() {
        return Err(conflicts.join("; "));
    }

    let mut out = overlay.to_string();
    let mut warnings = Vec::new();
    let mut entries = Vec::new();
    for section in sections {
        warnings.extend(base_alias_warnings(base, section, &aliases));
        let (donor_span, _donor_group) = extract_donor_span(base, section, &spec.donor)
            .ok_or_else(|| {
                format!(
                    "source device '{}' not found in database section {section}",
                    spec.donor
                )
            })?;
        let span = apply_clone_edits(
            &donor_span,
            &spec.donor,
            &spec.name,
            spec.chip_id.as_deref(),
            spec.note.as_deref(),
            &attrs,
        )?;
        out = insert_checked(out, section, &spec.group, &span)?;
        entries.push(
            entry_from_span(section, &spec.group, &span)
                .ok_or_else(|| "internal error: cloned entry has no name".to_string())?,
        );
    }

    Ok(OverlayWritePlan {
        text: out,
        warnings,
        entries,
        removed: Vec::new(),
    })
}

fn find_logical_entries(overlay: &str, original_name: &str) -> Vec<CustomEntry> {
    list_entries(overlay)
        .into_iter()
        .filter(|entry| entry.name.eq_ignore_ascii_case(original_name))
        .collect()
}

/// Prepare an update of every section entry belonging to the logical custom
/// device `original_name` (matched by primary name). Entries are rebuilt and
/// reinserted so manufacturer/group changes cannot strand a span inside its
/// old `<custom>` block. Adding a section clones the recorded donor in that
/// section; removing one drops only that section's entry.
pub fn prepare_update(
    base: &str,
    overlay: &str,
    original_name: &str,
    spec: &UpdateSpec,
) -> Result<OverlayWritePlan, String> {
    validate_text_field("original device name", original_name)?;
    let (sections, aliases, attrs) = validate_common(
        &spec.sections,
        &spec.group,
        &spec.name,
        spec.note.as_deref(),
        &spec.attrs,
    )?;

    let existing = find_logical_entries(overlay, original_name);
    if existing.is_empty() {
        return Err(format!("custom entry '{original_name}' not found"));
    }
    let first_group = existing[0].group.to_ascii_lowercase();
    if existing
        .iter()
        .any(|e| e.group.to_ascii_lowercase() != first_group)
    {
        return Err(format!(
            "custom entry '{original_name}' has inconsistent manufacturer groups across sections; \
             repair the overlay manually before editing it"
        ));
    }
    let mut section_seen = std::collections::HashSet::new();
    for entry in &existing {
        if canonical_section(&entry.section).is_none() {
            return Err(format!(
                "custom entry '{original_name}' is in unknown section {}; \
                 repair the overlay manually before editing it",
                entry.section
            ));
        }
        if !section_seen.insert(entry.section.to_ascii_lowercase()) {
            return Err(format!(
                "custom entry '{original_name}' is duplicated in section {}; \
                 repair the overlay manually before editing it",
                entry.section
            ));
        }
    }

    let existing_spans: Vec<String> = existing.iter().map(|e| e.span.clone()).collect();
    let conflicts = overlay_alias_conflicts(overlay, &aliases, &existing_spans);
    if !conflicts.is_empty() {
        return Err(conflicts.join("; "));
    }

    let existing_chip_id = existing.iter().find_map(|e| e.chip_id.clone());
    let existing_note = existing.iter().find_map(|e| e.note.clone());

    let mut out = overlay.to_string();
    for victim in &existing {
        let (next, removed) = remove_exact_span(&out, &victim.span);
        if !removed {
            return Err(format!(
                "could not locate the exact span for '{original_name}' in section {}; \
                 the overlay may have been edited concurrently",
                victim.section
            ));
        }
        out = next;
    }

    let mut warnings = Vec::new();
    let mut entries = Vec::new();
    for section in sections {
        warnings.extend(base_alias_warnings(base, section, &aliases));
        let span = if let Some(old) = existing
            .iter()
            .find(|e| e.section.eq_ignore_ascii_case(section))
        {
            apply_update_edits(
                &old.span,
                &spec.name,
                spec.chip_id.as_deref(),
                spec.note.as_deref(),
                &attrs,
            )?
        } else {
            // Adding a section clones from the recorded donor. That is only
            // unambiguous when every existing section carries the same donor;
            // otherwise the overlay has been hand-edited into a state where
            // guessing would silently change the electrical parameters.
            let mut donors = std::collections::BTreeSet::new();
            let mut missing_donor = false;
            for entry in &existing {
                match entry.donor.as_deref().filter(|d| !d.trim().is_empty()) {
                    Some(donor) => {
                        donors.insert(donor);
                    }
                    None => missing_donor = true,
                }
            }
            let donor = if !missing_donor && donors.len() == 1 {
                donors.into_iter().next().unwrap_or_default()
            } else if donors.is_empty() {
                return Err(format!(
                    "custom entry '{original_name}' has no recorded x-donor; \
                     hand-authored entries can be edited in place but cannot add sections \
                     (missing section {section} was requested)"
                ));
            } else {
                return Err(format!(
                    "custom entry '{original_name}' has inconsistent or incomplete x-donor \
                     metadata across sections; repair the overlay manually before adding \
                     section {section}"
                ));
            };
            let (donor_span, _) = extract_donor_span(base, section, donor).ok_or_else(|| {
                format!("source device '{donor}' not found in database section {section}")
            })?;
            let chip_id = spec.chip_id.clone().or_else(|| existing_chip_id.clone());
            let note = spec.note.clone().or_else(|| existing_note.clone());
            apply_clone_edits(
                &donor_span,
                donor,
                &spec.name,
                chip_id.as_deref(),
                note.as_deref(),
                &attrs,
            )?
        };
        out = insert_checked(out, section, &spec.group, &span)?;
        entries.push(
            entry_from_span(section, &spec.group, &span)
                .ok_or_else(|| "internal error: updated entry has no name".to_string())?,
        );
    }

    Ok(OverlayWritePlan {
        text: out,
        warnings,
        entries,
        removed: existing,
    })
}

/// Prepare deletion of every section entry belonging to a logical custom
/// device. Matching is by primary name so deleting one alias cannot remove an
/// unrelated hand-authored entry.
pub fn prepare_delete(overlay: &str, name: &str) -> Result<OverlayWritePlan, String> {
    validate_text_field("device name", name)?;
    let existing = find_logical_entries(overlay, name);
    if existing.is_empty() {
        return Err(format!("custom entry '{name}' not found"));
    }
    let mut out = overlay.to_string();
    for victim in &existing {
        let (next, removed) = remove_exact_span(&out, &victim.span);
        if !removed {
            return Err(format!(
                "could not locate the exact span for '{name}' in section {}; \
                 the overlay may have been edited concurrently",
                victim.section
            ));
        }
        out = next;
    }
    Ok(OverlayWritePlan {
        text: out,
        warnings: Vec::new(),
        entries: Vec::new(),
        removed: existing,
    })
}

/// True when `xml` is well-formed enough for every opened element to close
/// with a matching element before EOF. The merge path is deliberately more
/// tolerant than this; the check exists so the write path can back up a
/// hand-corrupted overlay before modifying it.
pub fn xml_is_well_formed(xml: &str) -> bool {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut stack: Vec<Vec<u8>> = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => stack.push(e.name().as_ref().to_vec()),
            Ok(Event::End(ref e)) => {
                let qname = e.name();
                let name = qname.as_ref();
                if stack.pop().as_deref() != Some(name) {
                    return false;
                }
            }
            Ok(Event::Eof) => return stack.is_empty(),
            Err(_) => return false,
            _ => {}
        }
        buf.clear();
    }
}

/// If an existing overlay file is malformed, copy it aside before an edit.
/// The edit itself preserves whatever text was already present; the backup
/// is belt-and-braces evidence for hand-edited content the tolerant parser
/// could not understand. Returns the backup path when one was written.
pub fn backup_if_malformed(path: &Path, text: &str) -> std::io::Result<Option<std::path::PathBuf>> {
    if !path.exists() || xml_is_well_formed(text) {
        return Ok(None);
    }
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("custom-overlay.xml");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = path.with_file_name(format!(
        "{file_name}.malformed-{stamp}-{}",
        std::process::id()
    ));
    std::fs::copy(path, &backup)?;
    Ok(Some(backup))
}

// ── Import/export sharing ─────────────────────────────────────────────────

/// One entry parsed from an import file, with validation results attached.
/// `errors` exclude the entry from import; `warnings` import anyway but are
/// surfaced in the preview (overrides, missing source devices).
#[derive(Debug, Clone)]
pub struct ImportEntryPreview {
    /// Database section the entry targets.
    pub section: String,
    /// Manufacturer group from the file.
    pub group: String,
    /// Primary (first comma-separated) device name.
    pub name: String,
    /// Every comma-separated alias, primary first.
    pub aliases: Vec<String>,
    /// Recorded source device, when present.
    pub donor: Option<String>,
    /// Hard problems — the entry cannot be imported.
    pub errors: Vec<String>,
    /// Advisory problems — the entry imports but needs user awareness.
    pub warnings: Vec<String>,
    /// Raw `<ic>` span for the merge step.
    span: String,
}

/// Parsed import file with per-entry validation.
#[derive(Debug, Clone)]
pub struct ImportPreview {
    /// Root database kind: `infoic` or `logicic` — decides which overlay
    /// file the entries merge into.
    pub database: String,
    /// Every entry found in the file, in document order.
    pub entries: Vec<ImportEntryPreview>,
}

/// Name of the root element — `infoic` for device overlays, `logicic` for
/// logic-vector overlays. Anything else is not a custom-entry export.
fn root_element_name(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                return Some(String::from_utf8_lossy(e.name().as_ref()).into_owned());
            }
            Ok(Event::Eof) | Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }
}

/// True when `section` is valid inside a file rooted at `database`
/// (`infoic` or `logicic`).
fn section_valid_for_root(database: &str, section: &str) -> bool {
    if database == "logicic" {
        section.eq_ignore_ascii_case("LOGIC")
    } else {
        canonical_section(section).is_some()
    }
}

/// Identify which database kind an import file belongs to — `infoic` or
/// `logicic` — without validating its entries. The command layer needs this
/// before it can pick which overlay file and base database to validate
/// against.
pub fn import_root_kind(import_text: &str) -> Result<&'static str, String> {
    if !xml_is_well_formed(import_text) {
        return Err(
            "the file is not well-formed XML; export files must be valid overlay documents".into(),
        );
    }
    match root_element_name(import_text).as_deref() {
        Some("infoic") => Ok("infoic"),
        Some("logicic") => Ok("logicic"),
        Some(other) => Err(format!(
            "the file is not a custom-entry export: root element is '{other}', expected 'infoic' or 'logicic'"
        )),
        None => Err("the file does not contain an XML document".into()),
    }
}

/// Parse and validate a prospective import file against the base database
/// and the existing overlay it would merge into. Nothing is written — this
/// is the validate-before-write half of the sharing flow. `base` must be the
/// base text matching the file's root kind (infoic or logicic).
pub fn preview_import(
    base: &str,
    existing_overlay: &str,
    import_text: &str,
) -> Result<ImportPreview, String> {
    let database = import_root_kind(import_text)?.to_string();

    let extracted = extract_ics(import_text);
    if extracted.is_empty() {
        return Err("the file contains no device entries".into());
    }

    let mut entries = Vec::new();
    for (idx, raw) in extracted.iter().enumerate() {
        let aliases = span_aliases(&raw.span);
        let name = aliases.first().cloned().unwrap_or_default();
        let donor = span_attr(&raw.span, b"x-donor");
        let mut errors = Vec::new();
        let mut warnings = Vec::new();

        if aliases.is_empty() {
            errors.push("entry has no device name".to_string());
        } else {
            for alias in &aliases {
                if let Err(e) = validate_text_field("device name", alias) {
                    errors.push(e);
                    break;
                }
            }
        }
        if let Err(e) = validate_text_field("manufacturer/group", &raw.group) {
            errors.push(e);
        }
        if !section_valid_for_root(&database, &raw.section) {
            errors.push(format!(
                "unknown database section '{}' for a {database} file",
                raw.section
            ));
        }

        if database == "logicic" {
            match span_attr(&raw.span, b"pins").and_then(|p| p.parse::<usize>().ok()) {
                Some(pins) => {
                    let report = validate_logic_vectors(pins, &parse_vector_rows(&raw.span));
                    errors.extend(report.errors);
                    warnings.extend(report.warnings);
                }
                None => errors.push("entry has no valid 'pins' attribute".into()),
            }
        }

        // Duplicate aliases inside the import file itself — both copies of
        // a name cannot merge into the same overlay. Only earlier entries
        // are compared so exactly one of the duplicates carries the error.
        for other in &extracted[..idx] {
            if !other.section.eq_ignore_ascii_case(&raw.section) {
                continue;
            }
            if let Some(alias) = aliases_overlap(&aliases, &span_aliases(&other.span)) {
                errors.push(format!(
                    "alias '{alias}' is used by more than one entry in the import file"
                ));
                break;
            }
        }

        if errors.is_empty() {
            for conflict in overlay_alias_conflicts(existing_overlay, &aliases, &[]) {
                errors.push(format!(
                    "{conflict} — delete or rename the existing entry first"
                ));
            }
            warnings.extend(base_alias_warnings(base, &raw.section, &aliases));
            if database == "infoic" {
                if let Some(donor) = donor.as_deref().filter(|d| !d.is_empty()) {
                    if find_ic_pin_map(base, &raw.section, donor).is_none() {
                        warnings.push(format!(
                            "source device '{donor}' does not exist in {} — the copied \
                             parameters may not match any device in this database",
                            raw.section
                        ));
                    }
                }
            }
        }

        entries.push(ImportEntryPreview {
            section: raw.section.clone(),
            group: raw.group.clone(),
            name,
            aliases,
            donor,
            errors,
            warnings,
            span: raw.span.clone(),
        });
    }

    Ok(ImportPreview { database, entries })
}

/// Symbols with meaning in a logic-test vector row: `0`/`1`/`C` drive the
/// pin (input stimulus), `L`/`H`/`Z` measure it, `X` masks the pin for
/// that row, `G`/`V` mark the ground and supply pins.
const LOGIC_VECTOR_SYMBOLS: &[char] = &['0', '1', 'L', 'H', 'C', 'X', 'Z', 'G', 'V'];

/// Extract the vector rows of a logic `<ic>` span — one `Vec<char>` of
/// symbols per `<vector>` element, in document order. Row bodies are
/// whitespace-separated single-character symbols; unspaced runs (a
/// hand-editing slip) expand to the same characters and surface as width
/// or symbol errors during validation rather than being silently dropped.
pub fn parse_vector_rows(span: &str) -> Vec<Vec<char>> {
    let mut rows = Vec::new();
    let mut rest = span;
    while let Some(start) = rest.find("<vector") {
        rest = &rest[start..];
        let Some(open_end) = rest.find('>') else {
            break;
        };
        let Some(close) = rest.find("</vector>") else {
            break;
        };
        if open_end < close {
            rows.push(
                rest[open_end + 1..close]
                    .split_whitespace()
                    .flat_map(|tok| tok.chars())
                    .collect(),
            );
        }
        rest = &rest[close + "</vector>".len()..];
    }
    rows
}

/// Result of validating a logic entry's test vectors against its pin
/// count. Errors make the entry untestable; warnings flag unusual but
/// legitimate shapes — unpowered parts such as optocouplers carry neither
/// ground nor supply pins, and pins driven in some rows but measured in
/// others (vendor `4026`/`4034` style) are valid, so neither is an error.
#[derive(Debug, Clone, Default)]
pub struct LogicVectorReport {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Validate logic-test vectors against the chip's pin count. The rules
/// are evidence-derived from the vendor corpus: width, symbol set, and
/// power-pin column purity are errors (zero vendor violations); missing
/// power pins are warnings only. Column mixing of input (`0`/`1`/`C`) and
/// output (`L`/`H`/`Z`) symbols is deliberately NOT flagged — vendor data
/// does it legitimately because every row applies fresh pin directions.
pub fn validate_logic_vectors(pins: usize, rows: &[Vec<char>]) -> LogicVectorReport {
    let mut report = LogicVectorReport::default();
    if rows.is_empty() {
        report.errors.push("entry has no test vectors".into());
        return report;
    }
    for (idx, row) in rows.iter().enumerate() {
        if row.len() != pins {
            report.errors.push(format!(
                "vector row {} has {} symbols but the chip has {pins} pins",
                idx + 1,
                row.len()
            ));
        }
        if let Some(bad) = row.iter().find(|s| !LOGIC_VECTOR_SYMBOLS.contains(s)) {
            report.errors.push(format!(
                "vector row {} uses unknown symbol '{bad}' — valid symbols are 0 1 L H C X Z G V",
                idx + 1
            ));
        }
    }
    // Column-level checks are only meaningful on full-width rows.
    if rows.iter().all(|r| r.len() == pins) {
        let mut ground_cols = 0usize;
        let mut supply_cols = 0usize;
        for col in 0..pins {
            let mut syms: std::collections::HashSet<char> = rows.iter().map(|r| r[col]).collect();
            syms.remove(&'X');
            let has_g = syms.remove(&'G');
            let has_v = syms.remove(&'V');
            if (has_g || has_v) && !syms.is_empty() {
                report.errors.push(format!(
                    "pin {} is marked as power (G/V) in some rows but carries signal                      symbols in others",
                    col + 1
                ));
            }
            if has_g && has_v {
                report.errors.push(format!(
                    "pin {} is marked as both ground (G) and supply (V)",
                    col + 1
                ));
            }
            if syms.is_empty() {
                if has_g && !has_v {
                    ground_cols += 1;
                }
                if has_v && !has_g {
                    supply_cols += 1;
                }
            }
        }
        if ground_cols == 0 {
            report.warnings.push(
                "no pin is marked as ground (G) — correct only for unpowered parts                  such as optocouplers"
                    .into(),
            );
        }
        if supply_cols == 0 {
            report.warnings.push(
                "no pin is marked as supply (V) — correct only for unpowered parts                  such as optocouplers"
                    .into(),
            );
        }
    }
    report
}

/// User-provided fields for creating or replacing a custom logic entry.
/// `vectors` are rows of symbols (`0 1 L H C X Z G V`); lowercase is
/// accepted and normalized. Unlike memory entries there is no donor —
/// scratch creation is the primary logic workflow because retro-repair
/// targets (PLAs, undocumented parts) have no donor in any database.
#[derive(Debug, Clone)]
pub struct LogicEntrySpec {
    pub group: String,
    pub name: String,
    pub voltage: String,
    pub pins: usize,
    pub note: Option<String>,
    pub vectors: Vec<Vec<char>>,
}

/// User-provided fields for cloning an existing logic database entry.
/// The vector table copies verbatim — cloning exists for the
/// variant-relaxation workflow (clone a strict test, mask
/// implementation-specific outputs with `X` for second-source silicon).
#[derive(Debug, Clone)]
pub struct LogicCloneSpec {
    pub donor: String,
    pub group: String,
    pub name: String,
    pub note: Option<String>,
    /// Optional supply-voltage override (`None` copies the donor). The
    /// clone-then-relax workflow often targets same-pinout parts with a
    /// different rated voltage.
    pub voltage: Option<String>,
    /// Optional pin-count override (`None` copies the donor). Supplying
    /// this without replacement vectors is valid only when the donor rows
    /// already have the new width.
    pub pins: Option<usize>,
    /// Optional replacement vector rows. The UI sends these whenever the
    /// user edits the cloned table; `None` preserves the donor span's
    /// vector XML byte-for-byte.
    pub vectors: Option<Vec<Vec<char>>>,
}

fn normalize_logic_symbols(rows: &[Vec<char>]) -> Vec<Vec<char>> {
    rows.iter()
        .map(|row| row.iter().map(|c| c.to_ascii_uppercase()).collect())
        .collect()
}

fn normalize_logic_voltage(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let Some(num) = trimmed
        .strip_suffix('V')
        .or_else(|| trimmed.strip_suffix('v'))
    else {
        return Err("voltage must be a number followed by 'V' — for example '5V' or '3.3V'".into());
    };
    let valid = !num.is_empty()
        && num.matches('.').count() <= 1
        && num
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    if !valid {
        return Err(format!(
            "voltage '{trimmed}' must be a number followed by 'V' — for example '5V' or '3.3V'"
        ));
    }
    Ok(format!("{num}V"))
}

/// Logic testing supports only the firmware's four VCC entries. Validate
/// at the write boundary rather than persisting an entry the device parser
/// will later reject as unusable.
fn validate_logic_voltage_supported(voltage: &str) -> Result<(), String> {
    if crate::device::lookup_voltage(crate::device::LOGIC_VCC_VOLTAGES, voltage).is_some() {
        return Ok(());
    }
    Err(format!(
        "unsupported logic supply voltage '{voltage}' — valid values: {}",
        crate::device::voltage_table_names(crate::device::LOGIC_VCC_VOLTAGES)
    ))
}

/// Editable fields of a logic donor entry for the vector editor. Rows
/// decode to symbols in document order; the donor span itself stays in the
/// base database and is never mutated.
#[derive(Debug, Clone)]
pub struct LogicDonorDetails {
    pub name: String,
    pub group: String,
    pub voltage: String,
    pub pins: usize,
    pub note: Option<String>,
    pub rows: Vec<Vec<char>>,
}

/// Extract a logic donor's metadata and vector table from base database
/// text. `donor_name` follows the same comma-separated alias matching as
/// cloning.
pub fn logic_donor_details(base: &str, donor_name: &str) -> Result<LogicDonorDetails, String> {
    let (span, group) = extract_donor_span(base, "LOGIC", donor_name)
        .ok_or_else(|| format!("source device '{donor_name}' not found in the logic database"))?;
    let voltage = span_attr(&span, b"voltage")
        .ok_or_else(|| format!("logic donor '{donor_name}' has no voltage attribute"))?;
    let pins = span_attr(&span, b"pins")
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or_else(|| format!("logic donor '{donor_name}' has no valid pins attribute"))?;
    Ok(LogicDonorDetails {
        name: span_attr(&span, b"name").unwrap_or_else(|| donor_name.to_string()),
        group,
        voltage,
        pins,
        note: span_attr(&span, b"note"),
        rows: parse_vector_rows(&span),
    })
}

/// Normalized and validated pieces of a [`LogicEntrySpec`], factored out
/// so create and update share one validation path.
struct ValidatedLogicSpec {
    aliases: Vec<String>,
    voltage: String,
    rows: Vec<Vec<char>>,
    warnings: Vec<String>,
}

/// Shared validation for create/update: identity fields, voltage format,
/// pin-count sanity bounds (vendor corpus spans 8–40; 4–64 is generous),
/// then vector validation.
fn validate_logic_spec(spec: &LogicEntrySpec) -> Result<ValidatedLogicSpec, String> {
    validate_text_field("device name", &spec.name)?;
    validate_text_field("manufacturer/group", &spec.group)?;
    if let Some(note) = spec.note.as_deref().filter(|n| !n.trim().is_empty()) {
        validate_text_field("note", note)?;
    }
    let aliases = split_aliases(&spec.name)?;
    let voltage = normalize_logic_voltage(&spec.voltage)?;
    validate_logic_voltage_supported(&voltage)?;
    if !(4..=64).contains(&spec.pins) {
        return Err(format!(
            "pin count {} is outside the supported range 4–64",
            spec.pins
        ));
    }
    let rows = normalize_logic_symbols(&spec.vectors);
    let report = validate_logic_vectors(spec.pins, &rows);
    if !report.errors.is_empty() {
        return Err(report.errors.join("; "));
    }
    Ok(ValidatedLogicSpec {
        aliases,
        voltage,
        rows,
        warnings: report.warnings,
    })
}

/// Build a logic `<ic>` span from scratch. `type="5"` is a structural
/// constant — uniform across all 261 vendor entries — and vector ids are
/// zero-padded row indices matching vendor formatting. Attribute values
/// are XML-escaped by `build_span`.
fn build_logic_span(
    name: &str,
    voltage: &str,
    pins: usize,
    note: Option<&str>,
    donor: Option<&str>,
    rows: &[Vec<char>],
) -> String {
    let mut attrs = vec![
        ("name".to_string(), name.to_string()),
        ("type".to_string(), "5".to_string()),
        ("voltage".to_string(), voltage.to_string()),
        ("pins".to_string(), pins.to_string()),
    ];
    if let Some(note) = note.map(str::trim).filter(|n| !n.is_empty()) {
        attrs.push(("note".to_string(), note.to_string()));
    }
    if let Some(donor) = donor {
        attrs.push(("x-donor".to_string(), donor.to_string()));
    }
    let mut body = String::new();
    for (idx, row) in rows.iter().enumerate() {
        let syms: Vec<String> = row.iter().map(|c| c.to_string()).collect();
        body.push_str(&format!(
            "\n        <vector id=\"{idx:02}\"> {} </vector>",
            syms.join(" ")
        ));
    }
    body.push_str("\n      ");
    build_span(&attrs, &body)
}

/// Replace every `<vector>` element in a logic `<ic>` span while preserving
/// the `<ic>` attributes and any non-vector children. Replacement rows use
/// the canonical id/format `build_logic_span` produces; vector elements carry
/// no semantic attributes beyond that row id in the vendor corpus. The scan
/// mirrors `parse_vector_rows`; malformed input falls back to the
/// best-effort cut rather than inventing XML.
fn replace_logic_vectors(span: &str, rows: &[Vec<char>]) -> String {
    let Some((attrs, body, _)) = parse_span(span) else {
        return span.to_string();
    };
    let mut extras = String::new();
    let mut rest = body.as_str();
    while let Some(start) = rest.find("<vector") {
        extras.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(open_end) = tail.find('>') else {
            extras.push_str(tail);
            rest = "";
            break;
        };
        if tail[..open_end].trim_end().ends_with('/') {
            rest = &tail[open_end + 1..];
            continue;
        }
        let Some(close) = tail.find("</vector>") else {
            extras.push_str(tail);
            rest = "";
            break;
        };
        rest = &tail[close + "</vector>".len()..];
    }
    extras.push_str(rest);

    let mut new_body = String::new();
    for (idx, row) in rows.iter().enumerate() {
        let syms: Vec<String> = row.iter().map(|c| c.to_string()).collect();
        new_body.push_str(&format!(
            "\n        <vector id=\"{idx:02}\"> {} </vector>",
            syms.join(" ")
        ));
    }
    let extras = extras.trim();
    if !extras.is_empty() {
        new_body.push_str("\n        ");
        new_body.push_str(extras);
    }
    new_body.push_str("\n      ");
    build_span(&attrs, &new_body)
}

/// Prepare creation of a custom logic entry from scratch — no donor.
/// Alias collisions within the overlay are errors; collisions with base
/// devices are warnings because intentional overrides are supported.
pub fn prepare_create_logic(
    base: &str,
    overlay: &str,
    spec: &LogicEntrySpec,
) -> Result<OverlayWritePlan, String> {
    let validated = validate_logic_spec(spec)?;
    let conflicts = overlay_alias_conflicts(overlay, &validated.aliases, &[]);
    if !conflicts.is_empty() {
        return Err(conflicts.join("; "));
    }
    let mut warnings = validated.warnings.clone();
    warnings.extend(base_alias_warnings(base, "LOGIC", &validated.aliases));
    let span = build_logic_span(
        spec.name.trim(),
        &validated.voltage,
        spec.pins,
        spec.note.as_deref(),
        None,
        &validated.rows,
    );
    let out = insert_checked(overlay.to_string(), "LOGIC", &spec.group, &span)?;
    let entry = entry_from_span("LOGIC", &spec.group, &span)
        .ok_or_else(|| "internal error: created entry has no name".to_string())?;
    Ok(OverlayWritePlan {
        text: out,
        warnings,
        entries: vec![entry],
        removed: Vec::new(),
    })
}

/// Prepare cloning of a logic database entry. The donor span copies
/// verbatim — vectors included — with only identity attributes changed
/// and `x-donor` provenance recorded, mirroring memory-clone behavior.
pub fn prepare_clone_logic(
    base: &str,
    overlay: &str,
    spec: &LogicCloneSpec,
) -> Result<OverlayWritePlan, String> {
    validate_text_field("source device name", &spec.donor)?;
    validate_text_field("device name", &spec.name)?;
    validate_text_field("manufacturer/group", &spec.group)?;
    let aliases = split_aliases(&spec.name)?;
    let conflicts = overlay_alias_conflicts(overlay, &aliases, &[]);
    if !conflicts.is_empty() {
        return Err(conflicts.join("; "));
    }
    let (donor_span, _donor_group) =
        extract_donor_span(base, "LOGIC", &spec.donor).ok_or_else(|| {
            format!(
                "source device '{}' not found in the logic database",
                spec.donor
            )
        })?;
    let donor_voltage = span_attr(&donor_span, b"voltage")
        .ok_or_else(|| format!("logic donor '{}' has no voltage attribute", spec.donor))?;
    let donor_pins = span_attr(&donor_span, b"pins")
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or_else(|| format!("logic donor '{}' has no valid pins attribute", spec.donor))?;
    let pins = spec.pins.unwrap_or(donor_pins);
    if !(4..=64).contains(&pins) {
        return Err(format!(
            "pin count {pins} is outside the supported range 4–64"
        ));
    }
    let voltage = match spec.voltage.as_deref() {
        Some(v) => normalize_logic_voltage(v)?,
        None => donor_voltage,
    };
    validate_logic_voltage_supported(&voltage)?;
    let rows = match spec.vectors.as_ref() {
        Some(rows) => normalize_logic_symbols(rows),
        None => parse_vector_rows(&donor_span),
    };
    let vector_report = validate_logic_vectors(pins, &rows);
    if !vector_report.errors.is_empty() {
        return Err(vector_report.errors.join("; "));
    }

    let pins_text = pins.to_string();
    let mut edits = vec![
        ("name", spec.name.trim()),
        ("x-donor", spec.donor.as_str()),
        ("voltage", voltage.as_str()),
        ("pins", pins_text.as_str()),
    ];
    if let Some(note) = spec
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        validate_text_field("note", note)?;
        edits.push(("note", note));
    }
    let edited = edit_span_attrs(&donor_span, &edits);
    // Without replacement rows the donor vector XML remains byte-for-byte
    // intact. Once the user edits rows, ids/formatting normalize to the same
    // canonical shape scratch-created entries use.
    let span = if spec.vectors.is_some() {
        replace_logic_vectors(&edited, &rows)
    } else {
        edited
    };
    let mut warnings = vector_report.warnings;
    warnings.extend(base_alias_warnings(base, "LOGIC", &aliases));
    let out = insert_checked(overlay.to_string(), "LOGIC", &spec.group, &span)?;
    let entry = entry_from_span("LOGIC", &spec.group, &span)
        .ok_or_else(|| "internal error: cloned entry has no name".to_string())?;
    Ok(OverlayWritePlan {
        text: out,
        warnings,
        entries: vec![entry],
        removed: Vec::new(),
    })
}

/// Prepare an update of a custom logic entry. The span is rebuilt from
/// the spec — vectors replace wholesale, so per-cell editing is purely a
/// UI concern — and `x-donor` provenance carries forward automatically.
/// Note semantics mirror memory updates: `None` leaves the existing note
/// untouched, `Some("")` clears it.
pub fn prepare_update_logic(
    base: &str,
    overlay: &str,
    original_name: &str,
    spec: &LogicEntrySpec,
) -> Result<OverlayWritePlan, String> {
    validate_text_field("original device name", original_name)?;
    let existing = find_logical_entries(overlay, original_name);
    if existing.is_empty() {
        return Err(format!("custom entry '{original_name}' not found"));
    }
    let validated = validate_logic_spec(spec)?;
    let ignore: Vec<String> = existing.iter().map(|e| e.span.clone()).collect();
    let conflicts = overlay_alias_conflicts(overlay, &validated.aliases, &ignore);
    if !conflicts.is_empty() {
        return Err(conflicts.join("; "));
    }
    let mut warnings = validated.warnings.clone();
    let prior = &existing[0].span;
    let donor = span_attr(prior, b"x-donor");
    let note = match spec.note.as_deref() {
        None => span_attr(prior, b"note"),
        Some(n) if n.trim().is_empty() => None,
        Some(n) => Some(n.trim().to_string()),
    };
    warnings.extend(base_alias_warnings(base, "LOGIC", &validated.aliases));
    let span = build_logic_span(
        spec.name.trim(),
        &validated.voltage,
        spec.pins,
        note.as_deref(),
        donor.as_deref(),
        &validated.rows,
    );
    let mut out = overlay.to_string();
    for victim in &existing {
        let (next, removed) = remove_exact_span(&out, &victim.span);
        if !removed {
            return Err(format!(
                "could not locate the exact span for '{original_name}' in the overlay;                  the overlay may have been edited concurrently"
            ));
        }
        out = next;
    }
    let out = insert_checked(out, "LOGIC", &spec.group, &span)?;
    let entry = entry_from_span("LOGIC", &spec.group, &span)
        .ok_or_else(|| "internal error: updated entry has no name".to_string())?;
    Ok(OverlayWritePlan {
        text: out,
        warnings,
        entries: vec![entry],
        removed: existing,
    })
}

/// Export the named entries from `overlay` as a standalone overlay document
/// — the same schema as the overlay file itself, so exports re-import
/// cleanly and remain hand-editable. `names` are primary entry names;
/// every section entry belonging to each logical device is included.
pub fn export_entries(overlay: &str, names: &[String], is_logic: bool) -> Result<String, String> {
    let all = list_entries(overlay);
    let mut missing: Vec<String> = Vec::new();
    let mut selected: Vec<&CustomEntry> = Vec::new();
    for wanted in names {
        let matches: Vec<_> = all
            .iter()
            .filter(|e| e.name.eq_ignore_ascii_case(wanted))
            .collect();
        if matches.is_empty() {
            missing.push(wanted.clone());
        } else {
            selected.extend(matches);
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "entries not found in the overlay: {}",
            missing.join(", ")
        ));
    }

    let mut out = skeleton(is_logic).to_string();
    for entry in selected {
        out = insert_entry(&out, &entry.section, &entry.group, &entry.span);
    }
    Ok(out)
}

/// Merge the named entries from an import file into the overlay text.
/// Re-validates everything the preview checked — the caller may have spent
/// minutes in the confirm dialog while the overlay changed underneath.
/// All-or-nothing: any hard error aborts before a single insertion, so the
/// overlay is never partially merged. Returns the new overlay text and the
/// primary names imported.
pub fn apply_import(
    existing_overlay: &str,
    import_text: &str,
    base: &str,
    names: &[String],
) -> Result<(String, Vec<String>), String> {
    let preview = preview_import(base, existing_overlay, import_text)?;
    if names.is_empty() {
        return Err("no entries selected for import".into());
    }

    let mut chosen: Vec<&ImportEntryPreview> = Vec::new();
    let mut missing = Vec::new();
    for wanted in names {
        let matches: Vec<_> = preview
            .entries
            .iter()
            .filter(|e| e.name.eq_ignore_ascii_case(wanted))
            .collect();
        if matches.is_empty() {
            missing.push(wanted.clone());
        } else {
            chosen.extend(matches);
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "entries not found in the import file: {}",
            missing.join(", ")
        ));
    }

    let mut hard_errors = Vec::new();
    for entry in &chosen {
        for error in &entry.errors {
            hard_errors.push(format!("{}: {error}", entry.name));
        }
    }
    if !hard_errors.is_empty() {
        return Err(format!(
            "cannot import entries with errors:\n{}",
            hard_errors.join("\n")
        ));
    }

    let mut out = existing_overlay.to_string();
    let mut imported = Vec::new();
    for entry in chosen {
        out = insert_entry(&out, &entry.section, &entry.group, &entry.span);
        if !imported.iter().any(|n: &String| n == &entry.name) {
            imported.push(entry.name.clone());
        }
    }
    if !xml_is_well_formed(&out) {
        return Err("the merge produced malformed XML; the overlay was left unchanged".into());
    }
    Ok((out, imported))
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
    fn edit_span_attrs_does_not_double_escape_entities() {
        let span = "<ic name=\"OLD\" x-weird=\"1 &lt; 2 &amp; &quot;ok&quot;\"/>";
        let out = edit_span_attrs(span, &[("name", "NEW")]);
        assert!(
            out.contains("x-weird=\"1 &lt; 2 &amp; &quot;ok&quot;\""),
            "entities must survive one encode/decode cycle verbatim: {out}"
        );
        assert!(!out.contains("&amp;amp;"), "double-escaped output: {out}");
    }

    #[test]
    fn insert_reuses_escaped_group_name() {
        let xml = insert_entry(skeleton(false), "INFOIC2PLUS", "A&B", "<ic name=\"ONE\"/>");
        let xml = insert_entry(&xml, "INFOIC2PLUS", "A&B", "<ic name=\"TWO\"/>");
        assert_eq!(xml.matches("<custom name=\"A&amp;B\">").count(), 1, "{xml}");
        assert!(xml.contains("name=\"ONE\""));
        assert!(xml.contains("name=\"TWO\""));
    }

    #[test]
    fn edit_span_attrs_keeps_vector_children() {
        let span = "<ic name=\"4011X\" pins=\"14\">\n  <vector id=\"00\"> 0 0 H H </vector>\n</ic>";
        let out = edit_span_attrs(span, &[("name", "4011Y")]);
        assert!(out.contains("<vector id=\"00\"> 0 0 H H </vector>"));
        assert!(out.contains("</ic>"));
        assert!(out.starts_with("<ic name=\"4011Y\""));

        // A literal `>` inside a quoted attribute is valid XML and must not
        // be mistaken for the opening tag's end while preserving the body.
        let span = "<ic name=\"A\" note=\"1 > 0\">\n  <vector id=\"00\"> X </vector>\n</ic>";
        let out = edit_span_attrs(span, &[("name", "B")]);
        assert!(
            out.contains("<vector id=\"00\"> X </vector>"),
            "body survived attribute containing a literal >: {out}"
        );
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
    fn extract_donor_handles_real_multiline_database() {
        // The fixtures above use compact one-line tags; the shipping database
        // uses multi-line tags and split close markers (`</database\n>`).
        // Exercise the byte-span logic against that real shape when the repo
        // data file is present (it is absent in published crate packages).
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/infoic.xml");
        if !path.exists() {
            return;
        }
        let base = std::fs::read_to_string(path).unwrap();
        let (span, group) = extract_donor_span(&base, "INFOIC2PLUS", "W25Q32FV")
            .expect("W25Q32FV is a stable alias in the shipping database");
        assert_eq!(group, "WINBOND");
        assert!(span.starts_with("<ic"), "{span}");
        assert!(span.contains("W25Q32FV"), "{span}");
        assert!(span.contains("chip_id=\"0x00ef4016\""), "{span}");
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
    fn insert_expands_self_closing_group_instead_of_escaping_it() {
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC" />
  </database>
</infoic>"#;
        let xml = insert_entry(overlay, "INFOIC2PLUS", "XMC", "<ic name=\"A\"/>");
        assert!(xml.contains("<custom name=\"XMC\">"), "{xml}");
        assert!(xml.contains("</custom>"), "{xml}");
        assert!(
            xml.find("name=\"A\"").unwrap() < xml.find("</custom>").unwrap(),
            "entry must be inside the group hierarchy: {xml}"
        );
        assert!(super::xml_is_well_formed(&xml), "{xml}");
        let entries = list_entries(&xml);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].group, "XMC");
    }

    #[test]
    fn insert_expands_self_closing_database_section() {
        let overlay = r#"<infoic><database type="INFOIC2PLUS" /></infoic>"#;
        let xml = insert_entry(overlay, "INFOIC2PLUS", "XMC", "<ic name=\"A\"/>");
        assert!(xml.contains("<database type=\"INFOIC2PLUS\">"), "{xml}");
        assert!(xml.contains("</database>"), "{xml}");
        let db_open = xml.find("<database type=\"INFOIC2PLUS\">").unwrap();
        let custom = xml.find("<custom name=\"XMC\">").unwrap();
        let entry = xml.find("name=\"A\"").unwrap();
        let db_close = xml.find("</database>").unwrap();
        assert!(
            db_open < custom && custom < entry && entry < db_close,
            "entry/group must remain inside the section hierarchy: {xml}"
        );
        assert!(super::xml_is_well_formed(&xml), "{xml}");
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
    fn remove_entry_preserves_other_elements_on_the_same_line() {
        let xml = r#"<infoic><database type="INFOIC2PLUS"><custom name="XMC"><ic name="A"/><ic name="B"/></custom><custom name="SST"><ic name="C"/></custom></database></infoic>"#;

        let (xml, removed) = remove_entry(xml, "A");
        assert!(removed);
        assert!(!xml.contains("name=\"A\""));
        assert!(xml.contains("name=\"B\""), "sibling entry preserved: {xml}");
        assert!(xml.contains("name=\"C\""), "later group preserved: {xml}");
        assert!(xml.contains("<custom name=\"XMC\">"), "{xml}");

        let (xml, removed) = remove_entry(&xml, "C");
        assert!(removed);
        assert!(!xml.contains("SST"), "empty compact group removed: {xml}");
        assert!(
            xml.contains("name=\"B\""),
            "unrelated entry preserved: {xml}"
        );
        assert!(xml.contains("<database type=\"INFOIC2PLUS\">"), "{xml}");
        assert!(super::xml_is_well_formed(&xml), "{xml}");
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
        let updated = xml.replace("name=\"A\"", "name=\"B\"");
        write_overlay_atomic(&file, &updated).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), updated);
        assert!(!dir.join("custom-infoic.xml.tmp").exists());
        std::fs::remove_file(&file).ok();
        std::fs::remove_dir(&dir).ok();
    }

    #[test]
    fn donor_score_mcu_family_queries_clear_threshold() {
        // Letter-only MCU family names carry no capacity digits and no
        // hardcoded family token — length-scaled prefix scoring is the
        // only arm that can surface them, and it must clear the ranker's
        // noise threshold of 20.
        assert!(donor_score("attiny", "ATTINY85V@DIP8") >= 20);
        assert!(donor_score("atmega", "ATMEGA328P@DIP28") >= 20);
        // Query longer than the candidate base scores on the candidate
        // length, symmetrically.
        assert!(donor_score("attiny85v", "ATTINY85@DIP8") >= 20);
        // Very short prefixes stay below the noise floor.
        assert!(donor_score("at", "ATTINY85V@DIP8") < 20);
        assert!(donor_score("a", "ATTINY85V@DIP8") < 20);
    }

    #[test]
    fn donor_score_long_shared_prefix_capacity_variants() {
        // eMMC-style long vendor names diverging only in the capacity tail.
        assert!(donor_score("mtfc8gacaaam-4m", "MTFC8GACAAAM-1M__1Bit@BGA153") >= 20);
        assert!(donor_score("sdin4c2-8g", "SDIN4C2-16G_1Bit@BGA169") >= 20);
        // Exactly 8 shared chars triggers the bonus, 7 does not.
        assert!(donor_score("abcdefgh1", "ABCDEFGH2") >= 20);
        assert!(donor_score("abcdefg1", "ABCDEFG2") < 20);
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

    #[test]
    fn rank_donors_prioritizes_queried_alias() {
        let candidates: Vec<String> = [
            "W25Q32(OTP)@MLP8",
            "W25Q32(OTP)@SOIC16",
            "W25Q32@MLP8",
            "W25Q32@SOIC16",
            "W25Q32V",
            "W25Q32BV",
            "W25Q32BW",
            "W25Q32DW",
            "W25Q32FV",
            "W25Q32FW",
            "W25Q32JV",
            "W25Q32JW",
            "W25Q32FV@SOIC8",
            "W25Q32FV(OTP)",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let ranked = rank_donors("W25Q32FV", &candidates);
        assert_eq!(ranked[0].0, "W25Q32FV", "{ranked:?}");
        assert_eq!(ranked[0].1, 100);
        let fv = ranked.iter().position(|(n, _)| n == "W25Q32FV").unwrap();
        let otp = ranked
            .iter()
            .position(|(n, _)| n == "W25Q32(OTP)@MLP8")
            .unwrap();
        assert!(fv < otp, "{ranked:?}");

        let broad = rank_donors("W25Q32", &candidates);
        let fv = broad.iter().position(|(n, _)| n == "W25Q32FV").unwrap();
        let otp = broad
            .iter()
            .position(|(n, _)| n == "W25Q32(OTP)@MLP8")
            .unwrap();
        assert!(fv < otp, "{broad:?}");
        assert!(fv < 10, "{broad:?}");
    }

    const MANAGE_BASE: &str = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="WINBOND">
      <ic name="W25Q32BV, W25Q32FV" type="1" protocol_id="0x03" variant="0x00"
          read_buffer_size="0x00" write_buffer_size="0x100" code_memory_size="0x00400000"
          data_memory_size="0x00" data_memory2_size="0x00" chip_id="0x00ef4016"
          pin_map="0x09" package_details="0x08000000" voltages="0x9310"
          pulse_delay="0x64" x-weird="keep"/>
    </manufacturer>
  </database>
  <database type="INFOICT76">
    <manufacturer name="WINBOND-T76">
      <ic name="W25Q32BV" type="1" protocol_id="0x03" variant="0x00"
          read_buffer_size="0x00" write_buffer_size="0x100" code_memory_size="0x00400000"
          data_memory_size="0x00" data_memory2_size="0x00" chip_id="0x00ef4016"
          pin_map="0x19" package_details="0x08000000" voltages="0x9310"
          pulse_delay="0x64" x-t76="keep-too"/>
    </manufacturer>
  </database>
</infoic>"#;

    fn clone_spec(sections: &[&str]) -> CloneSpec {
        CloneSpec {
            donor: "W25Q32BV".into(),
            sections: sections.iter().map(|s| s.to_string()).collect(),
            group: "XMC".into(),
            name: "XM25QH32B".into(),
            chip_id: None,
            note: Some("second-source part".into()),
            attrs: Vec::new(),
        }
    }

    #[test]
    fn rank_base_donors_groups_aliases_and_sections() {
        let ranked = rank_base_donors(MANAGE_BASE, "XM25QH32B", 10);
        let donor = ranked
            .iter()
            .find(|d| d.name == "W25Q32BV")
            .expect("W25Q32BV should rank");
        assert_eq!(donor.sections.len(), 2, "{donor:?}");
        assert_eq!(donor.sections[0].section, "INFOIC2PLUS");
        assert_eq!(donor.sections[1].section, "INFOICT76");
        assert_eq!(donor.sections[0].pin_count, 8);
        assert_eq!(donor.sections[0].code_memory_size, 0x0040_0000);
        assert_eq!(donor.sections[1].group, "WINBOND-T76");

        // Aliases rank independently but point at the same section entry.
        assert!(ranked.iter().any(|d| d.name == "W25Q32FV"));
    }

    #[test]
    fn rank_base_donors_real_database_surfaces_w25q32fv() {
        let path =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/infoic.xml");
        let Ok(base) = std::fs::read_to_string(path) else {
            return;
        };
        let ranked = rank_base_donors(&base, "W25Q32FV", 10);
        assert_eq!(ranked[0].name, "W25Q32FV", "{ranked:?}");

        let broad = rank_base_donors(&base, "W25Q32", 10);
        assert!(broad.iter().any(|d| d.name == "W25Q32FV"), "{broad:?}");
    }

    #[test]
    fn prepare_clone_creates_all_sections_and_zeroes_identity() {
        let plan = prepare_clone(
            MANAGE_BASE,
            skeleton(false),
            &clone_spec(&["INFOIC2PLUS", "INFOICT76"]),
        )
        .unwrap();
        assert_eq!(plan.entries.len(), 2);
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        assert_eq!(list_entries(&plan.text).len(), 2);
        for entry in &plan.entries {
            assert_eq!(entry.chip_id.as_deref(), Some("0x00000000"));
            assert_eq!(entry.donor.as_deref(), Some("W25Q32BV"));
            assert_eq!(entry.note.as_deref(), Some("second-source part"));
            assert!(
                entry.span.contains("x-donor=\"W25Q32BV\""),
                "{}",
                entry.span
            );
        }
        let plus = plan
            .entries
            .iter()
            .find(|e| e.section == "INFOIC2PLUS")
            .unwrap();
        assert!(plus.span.contains("x-weird=\"keep\""), "{}", plus.span);
        let t76 = plan
            .entries
            .iter()
            .find(|e| e.section == "INFOICT76")
            .unwrap();
        assert!(t76.span.contains("x-t76=\"keep-too\""), "{}", t76.span);
        assert!(t76.span.contains("pin_map=\"0x19\""), "{}", t76.span);
    }

    #[test]
    fn prepare_clone_warns_on_base_shadow_and_rejects_overlay_collision() {
        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.name = "W25Q32BV".into();
        let plan = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap();
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.contains("shadows built-in device")),
            "{:?}",
            plan.warnings
        );

        let err = prepare_clone(MANAGE_BASE, &plan.text, &spec).unwrap_err();
        assert!(err.contains("already used by custom entry"), "{err}");
    }

    #[test]
    fn prepare_update_preserves_identity_moves_group_and_adds_section() {
        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.chip_id = Some("0x1234".into());
        let created = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap();

        let updated = prepare_update(
            MANAGE_BASE,
            &created.text,
            "XM25QH32B",
            &UpdateSpec {
                sections: vec!["INFOIC2PLUS".into(), "INFOICT76".into()],
                group: "XMC-NEW".into(),
                name: "XM25QH32C, XM25QH32C-ALT".into(),
                chip_id: None,
                note: None,
                attrs: vec![("pulse_delay".into(), "0x80".into())],
            },
        )
        .unwrap();
        assert_eq!(updated.entries.len(), 2);
        assert_eq!(updated.removed.len(), 1);
        for entry in &updated.entries {
            assert_eq!(entry.group, "XMC-NEW");
            assert_eq!(entry.name, "XM25QH32C");
            assert_eq!(entry.chip_id.as_deref(), Some("0x00001234"));
            assert_eq!(entry.note.as_deref(), Some("second-source part"));
            assert!(
                entry.span.contains("pulse_delay=\"0x00000080\""),
                "{}",
                entry.span
            );
            assert!(entry.span.contains("x-donor="), "{}", entry.span);
        }
        assert_eq!(list_entries(&updated.text).len(), 2);
        assert!(
            !updated.text.contains("<custom name=\"XMC\">"),
            "{}",
            updated.text
        );
    }

    #[test]
    fn prepare_update_can_clear_note_and_chip_id() {
        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.chip_id = Some("0x1234".into());
        let created = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap();
        let updated = prepare_update(
            MANAGE_BASE,
            &created.text,
            "XM25QH32B",
            &UpdateSpec {
                sections: vec!["INFOIC2PLUS".into()],
                group: "XMC".into(),
                name: "XM25QH32B".into(),
                chip_id: Some(String::new()),
                note: Some(String::new()),
                attrs: Vec::new(),
            },
        )
        .unwrap();
        let entry = &updated.entries[0];
        assert_eq!(entry.chip_id.as_deref(), Some("0x00000000"));
        assert_eq!(entry.note, None);
        assert!(!entry.span.contains("note="), "{}", entry.span);
    }

    #[test]
    fn chip_id_input_parses_as_hex_with_optional_0x_prefix() {
        for input in ["200A", "0x200A", "0X200a"] {
            let mut spec = clone_spec(&["INFOIC2PLUS"]);
            spec.chip_id = Some(input.into());
            let plan = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap();
            assert_eq!(
                plan.entries[0].chip_id.as_deref(),
                Some("0x0000200a"),
                "input {input}"
            );
        }

        // Bare digits that look decimal are still hex: "2000" means 0x2000,
        // never decimal two thousand.
        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.chip_id = Some("2000".into());
        let plan = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap();
        assert_eq!(plan.entries[0].chip_id.as_deref(), Some("0x00002000"));

        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.chip_id = Some("not-hex".into());
        let err = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap_err();
        assert!(err.contains("not valid hex"), "{err}");
    }

    #[test]
    fn prepare_update_rejects_unknown_sections_instead_of_dropping_them() {
        let overlay = r#"<infoic>
  <database type="INFOIC2PLUS"><custom name="XMC"><ic name="A" x-donor="W25Q32BV"/></custom></database>
  <database type="BOGUS"><custom name="XMC"><ic name="A" x-donor="W25Q32BV"/></custom></database>
</infoic>"#;
        let err = prepare_update(
            MANAGE_BASE,
            overlay,
            "A",
            &UpdateSpec {
                sections: vec!["INFOIC2PLUS".into()],
                group: "XMC".into(),
                name: "A".into(),
                chip_id: None,
                note: None,
                attrs: Vec::new(),
            },
        )
        .unwrap_err();
        assert!(err.contains("unknown section"), "{err}");
    }

    #[test]
    fn prepare_delete_removes_every_section_entry() {
        let created = prepare_clone(
            MANAGE_BASE,
            skeleton(false),
            &clone_spec(&["INFOIC2PLUS", "INFOICT76"]),
        )
        .unwrap();
        let deleted = prepare_delete(&created.text, "XM25QH32B").unwrap();
        assert_eq!(deleted.removed.len(), 2);
        assert!(list_entries(&deleted.text).is_empty(), "{}", deleted.text);
        assert!(!deleted.text.contains("XM25QH32B"));
    }

    #[test]
    fn attribute_overrides_are_whitelisted_and_normalized() {
        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.attrs = vec![("pin_map".into(), "0x01".into())];
        let err = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap_err();
        assert!(err.contains("not editable"), "{err}");

        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.attrs = vec![("pulse_delay".into(), "128".into())];
        let plan = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap();
        assert!(plan.entries[0].span.contains("pulse_delay=\"0x00000080\""));

        let mut spec = clone_spec(&["INFOIC2PLUS"]);
        spec.note = Some("bad\nnote".into());
        let err = prepare_clone(MANAGE_BASE, skeleton(false), &spec).unwrap_err();
        assert!(err.contains("note"), "{err}");
    }

    #[test]
    fn malformed_xml_detection_and_backup() {
        assert!(xml_is_well_formed(skeleton(false)));
        assert!(!xml_is_well_formed("<infoic><database></infoic>"));
        assert!(!xml_is_well_formed("<infoic>"));

        let dir = std::env::temp_dir().join(format!("mp-overlay-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("custom-infoic.xml");
        std::fs::write(&file, "<infoic><database></infoic>").unwrap();
        let backup = backup_if_malformed(&file, "<infoic><database></infoic>").unwrap();
        assert!(backup.is_some());
        assert!(std::fs::read_to_string(backup.unwrap())
            .unwrap()
            .contains("<database>"));
        std::fs::remove_file(&file).ok();
        for entry in std::fs::read_dir(&dir).unwrap() {
            std::fs::remove_file(entry.unwrap().path()).ok();
        }
        std::fs::remove_dir(&dir).ok();
    }
}

#[cfg(test)]
mod sharing_tests {
    use super::*;

    const BASE: &str = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="WINBOND">
      <ic name="W25Q32BV, W25Q32FV" type="1" protocol_id="0x03" variant="0x00"
          read_buffer_size="0x00" write_buffer_size="0x100" code_memory_size="0x00400000"
          data_memory_size="0x00" data_memory2_size="0x00" chip_id="0x00ef4016"
          pin_map="0x09" package_details="0x08000000" voltages="0x9310"
          pulse_delay="0x64"/>
    </manufacturer>
  </database>
</infoic>"#;

    fn overlay_with_entry() -> String {
        let mut out = skeleton(false).to_string();
        out = insert_entry(
            &out,
            "INFOIC2PLUS",
            "XMC",
            r#"<ic name="XM25QH32B" type="1" protocol_id="0x03" pin_map="0x09" chip_id="0x00000000" x-donor="W25Q32BV" x-user="1"/>"#,
        );
        out = insert_entry(
            &out,
            "INFOIC2PLUS",
            "XMC",
            r#"<ic name="XM25QH64B" type="1" protocol_id="0x03" pin_map="0x09" chip_id="0x00000000" x-donor="W25Q32BV" x-user="1"/>"#,
        );
        out
    }

    #[test]
    fn export_round_trips_through_import_preview() {
        let overlay = overlay_with_entry();
        let exported = export_entries(&overlay, &["XM25QH32B".into()], false).unwrap();
        assert!(xml_is_well_formed(&exported), "{exported}");
        assert!(exported.contains("XM25QH32B"));
        assert!(!exported.contains("XM25QH64B"));

        // Re-importing into an empty overlay yields a clean preview.
        let preview = preview_import(BASE, skeleton(false), &exported).unwrap();
        assert_eq!(preview.database, "infoic");
        assert_eq!(preview.entries.len(), 1);
        assert!(
            preview.entries[0].errors.is_empty(),
            "{:?}",
            preview.entries[0].errors
        );
    }

    #[test]
    fn export_missing_entry_errors() {
        let overlay = overlay_with_entry();
        let err = export_entries(&overlay, &["NOPE".into()], false).unwrap_err();
        assert!(err.contains("NOPE"), "{err}");
    }

    #[test]
    fn preview_rejects_malformed_and_wrong_root() {
        let err = preview_import(BASE, skeleton(false), "<infoic><database>").unwrap_err();
        assert!(err.contains("well-formed"), "{err}");

        let err = preview_import(BASE, skeleton(false), "<html><body/></html>").unwrap_err();
        assert!(err.contains("root element"), "{err}");

        let err = preview_import(BASE, skeleton(false), "<infoic>\n</infoic>").unwrap_err();
        assert!(err.contains("no device entries"), "{err}");
    }

    #[test]
    fn preview_flags_overlay_collision_as_error() {
        let overlay = overlay_with_entry();
        let exported = export_entries(&overlay, &["XM25QH32B".into()], false).unwrap();
        // Same file imported back into the overlay it came from — collision.
        let preview = preview_import(BASE, &overlay, &exported).unwrap();
        let errors = &preview.entries[0].errors;
        assert!(!errors.is_empty());
        assert!(
            errors.iter().any(|e| e.contains("already used")),
            "{errors:?}"
        );
    }

    #[test]
    fn preview_warns_on_base_shadow_and_missing_donor() {
        let import = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="W25Q32FV" type="1" pin_map="0x09" x-donor="W25Q32BV"/>
      <ic name="ZZTEST1" type="1" pin_map="0x09" x-donor="NOSUCHCHIP"/>
    </custom>
  </database>
</infoic>"#;
        let preview = preview_import(BASE, skeleton(false), import).unwrap();
        let shadow = &preview.entries[0];
        assert!(shadow.errors.is_empty(), "{:?}", shadow.errors);
        assert!(
            shadow
                .warnings
                .iter()
                .any(|w| w.contains("shadows built-in")),
            "{:?}",
            shadow.warnings
        );

        let missing = &preview.entries[1];
        assert!(missing.errors.is_empty(), "{:?}", missing.errors);
        assert!(
            missing.warnings.iter().any(|w| w.contains("NOSUCHCHIP")),
            "{:?}",
            missing.warnings
        );
    }

    #[test]
    fn preview_flags_in_file_duplicates_and_bad_sections() {
        let import = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="DUPA,DUPC" type="1" pin_map="0x09"/>
      <ic name="DUPB,DUPC" type="1" pin_map="0x09"/>
    </custom>
  </database>
  <database type="BOGUS">
    <custom name="XMC">
      <ic name="ZZTEST2" type="1" pin_map="0x09"/>
    </custom>
  </database>
</infoic>"#;
        let preview = preview_import(BASE, skeleton(false), import).unwrap();
        assert!(
            preview.entries[0].errors.is_empty(),
            "{:?}",
            preview.entries[0].errors
        );
        assert!(
            preview.entries[1]
                .errors
                .iter()
                .any(|e| e.contains("more than one entry")),
            "{:?}",
            preview.entries[1].errors
        );
        assert!(
            preview.entries[2]
                .errors
                .iter()
                .any(|e| e.contains("unknown database section")),
            "{:?}",
            preview.entries[2].errors
        );
    }

    #[test]
    fn apply_import_merges_and_is_all_or_nothing() {
        let import = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="XM25QH32B" type="1" pin_map="0x09" x-donor="W25Q32BV"/>
    </custom>
  </database>
  <database type="INFOICT76">
    <custom name="XMC">
      <ic name="XM25QH32B" type="1" pin_map="0x19" x-donor="W25Q32BV"/>
    </custom>
  </database>
</infoic>"#;
        // Both section rows merge for one logical name.
        let (text, names) =
            apply_import(skeleton(false), import, BASE, &["XM25QH32B".into()]).unwrap();
        assert_eq!(names, vec!["XM25QH32B".to_string()]);
        assert!(xml_is_well_formed(&text), "{text}");
        assert_eq!(list_entries(&text).len(), 2);

        // A collision anywhere aborts the whole merge.
        let err = apply_import(&text, import, BASE, &["XM25QH32B".into()]).unwrap_err();
        assert!(err.contains("cannot import"), "{err}");
        assert_eq!(list_entries(&text).len(), 2, "overlay must be unchanged");
    }

    #[test]
    fn logic_entries_round_trip_with_vectors() {
        let mut overlay = skeleton(true).to_string();
        overlay = insert_entry(
            &overlay,
            "LOGIC",
            "TEST",
            "<ic name=\"ZZT7400\" type=\"5\" voltage=\"5V\" pins=\"14\">\n        <vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 V </vector>\n      </ic>",
        );
        let exported = export_entries(&overlay, &["ZZT7400".into()], true).unwrap();
        assert!(exported.contains("<vector"), "{exported}");

        let preview = preview_import(overlay.as_str(), skeleton(true), &exported).unwrap();
        assert_eq!(preview.database, "logicic");
        assert!(
            preview.entries[0].errors.is_empty(),
            "{:?}",
            preview.entries[0].errors
        );

        let (text, _) = apply_import(
            skeleton(true),
            &exported,
            overlay.as_str(),
            &["ZZT7400".into()],
        )
        .unwrap();
        assert!(text.contains("<vector"), "{text}");
        assert!(text.contains("ZZT7400"));
        assert!(xml_is_well_formed(&text), "{text}");
    }

    fn logic_span(rows: &str) -> String {
        format!("<ic name=\"ZZT7400\" type=\"5\" voltage=\"5V\" pins=\"14\">{rows}</ic>")
    }

    #[test]
    fn parse_vector_rows_extracts_symbols_in_order() {
        let span = logic_span(
            "<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 V </vector>\
             <vector id=\"01\"> 1 0 L 0 0 H G H 0 0 L 0 0 V </vector>",
        );
        let rows = parse_vector_rows(&span);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].len(), 14);
        assert_eq!(rows[0][0], '0');
        assert_eq!(rows[0][6], 'G');
        assert_eq!(rows[1][0], '1');
        assert_eq!(rows[1][2], 'L');
    }

    #[test]
    fn validate_logic_vectors_accepts_valid_rows() {
        let rows = parse_vector_rows(&logic_span(
            "<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 V </vector>\
             <vector id=\"01\"> 1 0 L 0 0 H G H 0 0 L 0 0 V </vector>",
        ));
        let report = validate_logic_vectors(14, &rows);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    #[test]
    fn validate_logic_vectors_requires_rows() {
        let report = validate_logic_vectors(14, &[]);
        assert!(report.errors.iter().any(|e| e.contains("no test vectors")));
    }

    #[test]
    fn validate_logic_vectors_flags_width_mismatch() {
        let rows = parse_vector_rows(&logic_span(
            "<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 </vector>",
        ));
        let report = validate_logic_vectors(14, &rows);
        assert!(
            report
                .errors
                .iter()
                .any(|e| e.contains("13 symbols") && e.contains("14 pins")),
            "{:?}",
            report.errors
        );
    }

    #[test]
    fn validate_logic_vectors_flags_unknown_symbols() {
        let rows = parse_vector_rows(&logic_span(
            "<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 W </vector>",
        ));
        let report = validate_logic_vectors(14, &rows);
        assert!(
            report.errors.iter().any(|e| e.contains("'W'")),
            "{:?}",
            report.errors
        );
    }

    #[test]
    fn validate_logic_vectors_flags_power_pin_signal_mix() {
        // Pin 7 is ground in row 00 but driven low in row 01 — impossible
        // for real silicon, unlike input/output direction mixing.
        let rows = parse_vector_rows(&logic_span(
            "<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 V </vector>\
             <vector id=\"01\"> 0 0 H 0 0 H 0 H 0 0 H 0 0 V </vector>",
        ));
        let report = validate_logic_vectors(14, &rows);
        assert!(
            report.errors.iter().any(|e| e.contains("pin 7")),
            "{:?}",
            report.errors
        );
    }

    #[test]
    fn validate_logic_vectors_allows_io_direction_mixing() {
        // Vendor 4026/4034 pattern: pin 2 driven in row 00, measured in
        // row 01. Electrically valid — every row applies fresh directions.
        let rows = parse_vector_rows(&logic_span(
            "<vector id=\"00\"> 0 1 H 0 0 H G H 0 0 H 0 0 V </vector>\
             <vector id=\"01\"> 0 L H 0 0 H G H 0 0 H 0 0 V </vector>",
        ));
        let report = validate_logic_vectors(14, &rows);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    #[test]
    fn validate_logic_vectors_warns_without_power_pins() {
        // Optocoupler shape: inputs driven, outputs measured, no G or V.
        let rows = parse_vector_rows(&logic_span(
            "<vector id=\"00\"> 0 0 H 0 0 H X H 0 0 H 0 0 X </vector>",
        ));
        let report = validate_logic_vectors(14, &rows);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
    }

    #[test]
    fn vendor_logic_entries_pass_vector_validation() {
        use std::io::Read as _;
        let gz = include_bytes!("../embedded/logicic.xml.gz");
        let mut xml = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut xml)
            .unwrap();
        let entries = extract_ics(&xml);
        assert!(
            entries.len() > 200,
            "corpus sanity — expected the full vendor set, got {}",
            entries.len()
        );
        let mut failures = Vec::new();
        for entry in &entries {
            let pins: usize = span_attr(&entry.span, b"pins")
                .and_then(|p| p.parse().ok())
                .unwrap_or(0);
            let report = validate_logic_vectors(pins, &parse_vector_rows(&entry.span));
            if !report.errors.is_empty() {
                let name = span_attr(&entry.span, b"name").unwrap_or_default();
                failures.push(format!("{name}: {:?}", report.errors));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn preview_import_flags_bad_logic_vectors() {
        let import = concat!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
            "<logicic>\n",
            "  <database type=\"LOGIC\">\n",
            "    <custom name=\"TEST\">\n",
            "      <ic name=\"ZZTBAD\" type=\"5\" voltage=\"5V\" pins=\"14\">",
            "<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 </vector>",
            "</ic>\n",
            "    </custom>\n",
            "  </database>\n",
            "</logicic>\n"
        );
        let preview = preview_import("", skeleton(true), import).unwrap();
        assert!(
            preview.entries[0]
                .errors
                .iter()
                .any(|e| e.contains("13 symbols")),
            "{:?}",
            preview.entries[0].errors
        );
    }

    fn logic_base_fixture() -> String {
        concat!(
            "<logicic>\n",
            "  <database type=\"LOGIC\">\n",
            "    <manufacturer name=\"Logic Ic\">\n",
            "      <ic name=\"7400\" type=\"5\" voltage=\"5V\" pins=\"14\">\n",
            "        <vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 V </vector>\n",
            "        <vector id=\"01\"> 0 1 H 0 1 H G H 0 1 H 0 1 V </vector>\n",
            "      </ic>\n",
            "    </manufacturer>\n",
            "  </database>\n",
            "</logicic>\n"
        )
        .to_string()
    }

    fn nand_spec() -> LogicEntrySpec {
        LogicEntrySpec {
            group: "TEST".into(),
            name: "ZZT74LS00".into(),
            voltage: "5V".into(),
            pins: 14,
            note: None,
            vectors: vec![
                vec![
                    '0', '0', 'H', '0', '0', 'H', 'G', 'H', '0', '0', 'H', '0', '0', 'V',
                ],
                vec![
                    '1', '1', 'L', '1', '1', 'L', 'G', 'L', '1', '1', 'L', '1', '1', 'V',
                ],
            ],
        }
    }

    #[test]
    fn create_logic_inserts_validated_entry_into_skeleton() {
        let base = logic_base_fixture();
        let plan = prepare_create_logic(&base, skeleton(true), &nand_spec()).unwrap();
        assert!(xml_is_well_formed(&plan.text), "{}", plan.text);
        assert!(plan.text.contains("ZZT74LS00"), "{}", plan.text);
        assert!(plan.text.contains("<vector id=\"00\">"), "{}", plan.text);
        assert!(plan.text.contains("type=\"5\""), "{}", plan.text);
        assert_eq!(plan.entries.len(), 1);
        assert_eq!(plan.entries[0].section, "LOGIC");
        // Scratch creation carries no donor provenance.
        assert!(!plan.text.contains("x-donor"), "{}", plan.text);
    }

    #[test]
    fn create_logic_rejects_invalid_vectors_before_writing() {
        let base = logic_base_fixture();
        let mut spec = nand_spec();
        spec.vectors[0].pop();
        let err = prepare_create_logic(&base, skeleton(true), &spec).unwrap_err();
        assert!(err.contains("13 symbols"), "{err}");
    }

    #[test]
    fn create_logic_normalizes_lowercase_symbols_and_voltage() {
        let base = logic_base_fixture();
        let mut spec = nand_spec();
        spec.voltage = "5v".into();
        spec.vectors[0][2] = 'h';
        let plan = prepare_create_logic(&base, skeleton(true), &spec).unwrap();
        assert!(plan.text.contains("voltage=\"5V\""), "{}", plan.text);
        assert!(plan.text.contains(" 0 0 H "), "{}", plan.text);
    }

    #[test]
    fn create_logic_rejects_bad_voltage_and_pin_count() {
        let base = logic_base_fixture();
        let mut spec = nand_spec();
        spec.voltage = "five".into();
        assert!(prepare_create_logic(&base, skeleton(true), &spec).is_err());
        let mut spec = nand_spec();
        spec.voltage = "4V".into();
        let err = prepare_create_logic(&base, skeleton(true), &spec).unwrap_err();
        assert!(err.contains("unsupported logic supply voltage"), "{err}");
        let mut spec = nand_spec();
        spec.pins = 200;
        assert!(prepare_create_logic(&base, skeleton(true), &spec).is_err());
    }

    #[test]
    fn create_logic_shadowing_base_warns_but_succeeds() {
        let base = logic_base_fixture();
        let mut spec = nand_spec();
        spec.name = "7400".into();
        let plan = prepare_create_logic(&base, skeleton(true), &spec).unwrap();
        assert!(
            plan.warnings.iter().any(|w| w.contains("7400")),
            "{:?}",
            plan.warnings
        );
    }

    #[test]
    fn clone_logic_copies_vectors_verbatim_with_provenance() {
        let base = logic_base_fixture();
        let spec = LogicCloneSpec {
            donor: "7400".into(),
            group: "TEST".into(),
            name: "ZZT7400-RELAXED".into(),
            note: Some("relaxed for GAL replacement".into()),
            voltage: None,
            pins: None,
            vectors: None,
        };
        let plan = prepare_clone_logic(&base, skeleton(true), &spec).unwrap();
        assert!(xml_is_well_formed(&plan.text), "{}", plan.text);
        // The donor's exact vector rows ride along unchanged.
        assert!(
            plan.text
                .contains("<vector id=\"00\"> 0 0 H 0 0 H G H 0 0 H 0 0 V </vector>"),
            "{}",
            plan.text
        );
        assert!(plan.text.contains("x-donor=\"7400\""), "{}", plan.text);
        assert!(plan.text.contains("ZZT7400-RELAXED"), "{}", plan.text);
        assert!(
            plan.text.contains("relaxed for GAL replacement"),
            "{}",
            plan.text
        );
        // The donor name itself is gone from the cloned identity.
        assert!(!plan.text.contains("name=\"7400\""), "{}", plan.text);
    }

    #[test]
    fn logic_donor_details_reads_metadata_and_vectors() {
        let base = logic_base_fixture();
        let details = logic_donor_details(&base, "7400").unwrap();
        assert_eq!(details.group, "Logic Ic");
        assert_eq!(details.voltage, "5V");
        assert_eq!(details.pins, 14);
        assert_eq!(details.rows.len(), 2);
        assert_eq!(details.rows[0][2], 'H');
        assert_eq!(details.rows[0][6], 'G');
        assert_eq!(details.rows[0][13], 'V');
    }

    #[test]
    fn clone_logic_can_replace_vectors_voltage_and_pin_count() {
        let base = logic_base_fixture();
        let edited = nand_spec();
        let spec = LogicCloneSpec {
            donor: "7400".into(),
            group: "TEST".into(),
            name: "ZZT7400-33V".into(),
            note: None,
            voltage: Some("3.3V".into()),
            pins: Some(14),
            vectors: Some(edited.vectors.clone()),
        };
        let plan = prepare_clone_logic(&base, skeleton(true), &spec).unwrap();
        assert!(xml_is_well_formed(&plan.text), "{}", plan.text);
        assert!(plan.text.contains("voltage=\"3.3V\""), "{}", plan.text);
        assert!(plan.text.contains("x-donor=\"7400\""), "{}", plan.text);
        let entries = list_entries(&plan.text);
        let rows = parse_vector_rows(&entries[0].span);
        assert_eq!(rows, edited.vectors);
    }

    #[test]
    fn clone_logic_rejects_unsupported_voltage_override() {
        let base = logic_base_fixture();
        let spec = LogicCloneSpec {
            donor: "7400".into(),
            group: "TEST".into(),
            name: "ZZT7400-4V".into(),
            note: None,
            voltage: Some("4V".into()),
            pins: None,
            vectors: None,
        };
        let err = prepare_clone_logic(&base, skeleton(true), &spec).unwrap_err();
        assert!(err.contains("unsupported logic supply voltage"), "{err}");
    }

    #[test]
    fn clone_logic_missing_donor_errors() {
        let base = logic_base_fixture();
        let spec = LogicCloneSpec {
            donor: "82S100".into(),
            group: "TEST".into(),
            name: "ZZTPLA".into(),
            note: None,
            voltage: None,
            pins: None,
            vectors: None,
        };
        let err = prepare_clone_logic(&base, skeleton(true), &spec).unwrap_err();
        assert!(err.contains("82S100"), "{err}");
    }

    #[test]
    fn clone_logic_from_real_vendor_corpus() {
        use std::io::Read as _;
        let gz = include_bytes!("../embedded/logicic.xml.gz");
        let mut base = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut base)
            .unwrap();
        let spec = LogicCloneSpec {
            donor: "7400".into(),
            group: "TEST".into(),
            name: "ZZT7400".into(),
            note: None,
            voltage: None,
            pins: None,
            vectors: None,
        };
        let plan = prepare_clone_logic(&base, skeleton(true), &spec).unwrap();
        let entries = list_entries(&plan.text);
        assert_eq!(entries.len(), 1);
        // The cloned vectors must themselves pass corpus-grade validation.
        let rows = parse_vector_rows(&entries[0].span);
        let report = validate_logic_vectors(14, &rows);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(
            rows.len(),
            4,
            "vendor 7400: one row per input combination, gates in parallel"
        );
    }

    #[test]
    fn update_logic_replaces_vectors_and_preserves_donor() {
        let base = logic_base_fixture();
        let clone = LogicCloneSpec {
            donor: "7400".into(),
            group: "TEST".into(),
            name: "ZZT7400".into(),
            note: None,
            voltage: None,
            pins: None,
            vectors: None,
        };
        let plan = prepare_clone_logic(&base, skeleton(true), &clone).unwrap();
        // Relax: mask gate-3 output (pin 11, index 10) with X in both rows.
        let mut spec = nand_spec();
        spec.name = "ZZT7400".into();
        for row in spec.vectors.iter_mut() {
            row[10] = 'X';
        }
        let updated = prepare_update_logic(&base, &plan.text, "ZZT7400", &spec).unwrap();
        assert!(xml_is_well_formed(&updated.text), "{}", updated.text);
        assert!(
            updated.text.contains("x-donor=\"7400\""),
            "{}",
            updated.text
        );
        assert_eq!(updated.removed.len(), 1);
        let entries = list_entries(&updated.text);
        assert_eq!(entries.len(), 1, "update replaces rather than duplicates");
        let rows = parse_vector_rows(&entries[0].span);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][10], 'X');
    }

    #[test]
    fn update_logic_note_semantics_match_memory_updates() {
        let base = logic_base_fixture();
        let mut spec = nand_spec();
        spec.note = Some("first".into());
        let plan = prepare_create_logic(&base, skeleton(true), &spec).unwrap();
        // None leaves the note untouched.
        let mut spec = nand_spec();
        spec.note = None;
        let updated = prepare_update_logic(&base, &plan.text, "ZZT74LS00", &spec).unwrap();
        assert!(updated.text.contains("note=\"first\""), "{}", updated.text);
        // Some("") clears it.
        let mut spec = nand_spec();
        spec.note = Some(String::new());
        let updated = prepare_update_logic(&base, &updated.text, "ZZT74LS00", &spec).unwrap();
        assert!(!updated.text.contains("note="), "{}", updated.text);
    }

    #[test]
    fn update_logic_missing_entry_errors() {
        let base = logic_base_fixture();
        let err = prepare_update_logic(&base, skeleton(true), "ZZTNOPE", &nand_spec()).unwrap_err();
        assert!(err.contains("ZZTNOPE"), "{err}");
    }

    #[test]
    fn create_logic_alias_conflict_is_error() {
        let base = logic_base_fixture();
        let plan = prepare_create_logic(&base, skeleton(true), &nand_spec()).unwrap();
        let err = prepare_create_logic(&base, &plan.text, &nand_spec()).unwrap_err();
        assert!(err.contains("ZZT74LS00"), "{err}");
    }

    #[test]
    fn logic_scorer_function_match_beats_family_mismatch_noise() {
        // The core evidence-driven case: 7400 is the correct donor for
        // 74HC00 even though the memory scorer cannot see it.
        assert!(logic_donor_score("74HC00", "7400") >= 55);
        assert!(logic_donor_score("74LS00", "7400") >= 55);
        // Exact matches top out.
        assert_eq!(logic_donor_score("7400", "7400"), 100);
        // Wrong function in the same series must stay weak — this is the
        // failure mode the memory scorer exhibited (74HC00 → 74LS54).
        assert!(logic_donor_score("74HC00", "74LS54") < 20);
        assert!(logic_donor_score("74LS00", "74LS54") < 20);
        // Unstructured names cannot function-match across families.
        assert!(logic_donor_score("82S100", "82C55A-5(OKI)") < 20);
    }

    #[test]
    fn logic_scorer_family_agreement_outranks_family_mismatch() {
        let exact_family = logic_donor_score("74LS00", "74LS00");
        let plain = logic_donor_score("74LS00", "7400");
        assert!(exact_family > plain, "{exact_family} vs {plain}");
    }

    #[test]
    fn logic_scorer_4000_series_matches_exact_function() {
        assert!(logic_donor_score("4001", "4001") >= 55);
        assert!(logic_donor_score("4001", "4002") < 20);
        assert!(logic_donor_score("40161", "40161") >= 55);
    }

    #[test]
    fn rank_logic_donors_finds_correct_donors_in_real_corpus() {
        use std::io::Read as _;
        let gz = include_bytes!("../embedded/logicic.xml.gz");
        let mut base = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut base)
            .unwrap();

        // 74HC00 must rank 7400-family entries — the case the memory
        // scorer failed outright.
        let hits = rank_logic_donors(&base, "74HC00", 10);
        assert!(!hits.is_empty(), "no donors found for 74HC00");
        let top = &hits[0];
        assert!(
            top.name.contains("7400"),
            "top hit for 74HC00 should be the 7400 group, got {}",
            top.name
        );
        assert!(
            hits.iter().all(|h| !h.name.contains("54")),
            "wrong-function 74xx54 parts must not appear: {:?}",
            hits.iter().map(|h| &h.name).collect::<Vec<_>>()
        );

        // Exact-name queries surface the entry itself.
        let hits = rank_logic_donors(&base, "74161", 10);
        assert_eq!(hits[0].name, "74161");

        // Results self-tag through their section membership.
        assert!(
            hits[0]
                .sections
                .iter()
                .any(|s| s.section.eq_ignore_ascii_case("LOGIC")),
            "sections must carry LOGIC membership as the type tag"
        );

        // Unknown parts find nothing rather than misleading junk — the
        // 82S100 PLA has no donor, and honesty beats noise.
        let hits = rank_logic_donors(&base, "82S100", 10);
        assert!(
            hits.is_empty(),
            "82S100 should find no donors, got {:?}",
            hits.iter().map(|h| &h.name).collect::<Vec<_>>()
        );
    }
}
