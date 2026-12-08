//! XML chip-database parser for `infoic.xml` and `logicic.xml`.
//!
//! The upstream C project uses a custom SAX-style streaming parser.  Here we
//! use `quick-xml` with a two-pass approach over the in-memory file:
//!
//!  1. Collect all `<config>` entries from `<configurations>` into a map.
//!  2. Stream `<ic>` entries; when one matches `name`, build a `Device` from
//!     its attributes and look up its config from the map.

use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
};

use quick_xml::{
    events::{BytesStart, Event},
    Reader, XmlVersion,
};

#[cfg(not(feature = "bundled-db"))]
use crate::outln;
use crate::{
    device::ProgrammerModel,
    device::{
        ChipConfig, DataOrg, Device, DeviceFlags, FuseConfig, FuseField, GalConfig, PackageDetails,
        Voltages,
    },
    error::{MiniproError, Result},
};

// ── Database type tags (from database.c) ────────────────────────────────────

const INFOIC_FILENAME: &str = "infoic.xml";
const LOGICIC_FILENAME: &str = "logicic.xml";
const ALGORITHMS_FILENAME: &str = "algorithm.xml";

const DB_ATTR_INFOIC: &str = "INFOIC";
const DB_ATTR_INFOIC2: &str = "INFOIC2PLUS";
const DB_ATTR_INFOICT76: &str = "INFOICT76";
const DB_ATTR_LOGIC: &str = "LOGIC";

// Programmer-flags in the pin_map field
const T56_FLAG: u32 = 0x1000_0000;
const TL866II_FLAG: u32 = 0x2000_0000;
const T48_FLAG: u32 = 0x4000_0000;
const DEVICE_MASK: u32 = T56_FLAG | T48_FLAG | TL866II_FLAG;

// ── Public API ───────────────────────────────────────────────────────────────

/// Locate the chip database files in standard search paths.
///
/// Search order:
///  1. Path override provided by the caller (e.g. `--infoic`).
///  2. Current working directory.
///  3. Directory containing the running executable.
///  4. (macOS only) Tauri resource directory: `.app/Contents/Resources/`
///  5. Repo `data/` directory (dev builds only).
///  6. `MINIPRO_HOME` environment variable.
///  7. Per-user data directory (writable without elevation):
///     - Linux: `${XDG_DATA_HOME:-~/.local/share}/minipro-rs/`
///     - macOS: `~/Library/Application Support/minipro-rs/`
///     - Windows: `%LOCALAPPDATA%\minipro-rs\`
///  8. Platform data directory (minipro-rs first, then minipro as fallback):
///     - Linux: `/usr/share/minipro-rs/` then `/usr/share/minipro/`
///     - macOS: `/Library/Application Support/minipro-rs/` then `/Library/Application Support/minipro/`
///     - Windows: `%PROGRAMDATA%\minipro-rs\` then `%PROGRAMDATA%\minipro\`
///  9. Embedded copy compiled into the binary (`bundled-db` feature, default
///     on): gzipped snapshots of the repo `data/` files, so a bare exe works
///     from any directory. Any on-disk hit above still wins — the embedded
///     copy is a floor, not an override. Disable the feature for packaging
///     that ships the XMLs separately (e.g. `/usr/share` data dirs).
#[derive(Clone)]
pub struct DatabasePaths {
    /// Source of the main device database (`infoic.xml`).
    pub infoic: DbSource,
    /// Source of the logic-IC database (`logicic.xml`).
    pub logicic: DbSource,
    /// Path to algorithm.xml for T56/T76 FPGA bitstreams, if found or overridden.
    pub algorithms: Option<PathBuf>,
}

/// Where a database file's content comes from.
///
/// Every on-disk search candidate is tried before the build-time embedded
/// copy is used, so a fresher database dropped into any search directory
/// always wins over the version the binary was built with.
#[derive(Clone)]
pub enum DbSource {
    /// Content read from a file on disk.
    Path(PathBuf),
    /// Content embedded in the binary at build time (`bundled-db` feature,
    /// gzipped). `Embedded` holds the compressed bytes; [`DbSource::load`]
    /// decompresses on demand.
    #[cfg(feature = "bundled-db")]
    Embedded(&'static [u8]),
    /// Base content with the user overlay (`custom-*.xml` in the per-user
    /// data dir) merged in at load time — see `crate::overlay`. The overlay
    /// file is re-read on every load so edits take effect without a
    /// restart; a missing/unreadable/empty overlay degrades to the base
    /// content alone, while a malformed overlay contributes only the entries
    /// the tolerant parser can read before the corruption.
    WithOverlay {
        base: Box<DbSource>,
        overlay: PathBuf,
    },
}

impl DbSource {
    /// Load the full XML text — from disk for `Path`, or gunzipped from the
    /// embedded copy for `Embedded`. `WithOverlay` returns the base text
    /// with overlay entries merged in (never fails on overlay problems).
    pub fn load(&self) -> Result<String> {
        match self {
            Self::Path(p) => read_file(p),
            #[cfg(feature = "bundled-db")]
            Self::Embedded(gz) => {
                let mut s = String::new();
                flate2::read::GzDecoder::new(*gz)
                    .read_to_string(&mut s)
                    .map_err(|e| {
                        MiniproError::Protocol(format!("embedded database corrupt: {e}"))
                    })?;
                Ok(s)
            }
            Self::WithOverlay { base, overlay } => {
                let base_text = base.load()?;
                match std::fs::read_to_string(overlay) {
                    Ok(overlay_text) if !overlay_text.trim().is_empty() => {
                        Ok(crate::overlay::merge_overlay(&base_text, &overlay_text))
                    }
                    _ => Ok(base_text),
                }
            }
        }
    }

    /// Wrap a source with its user overlay path in the per-user data dir.
    ///
    /// The wrapper is installed even when the file does not exist yet:
    /// [`DbSource::load`] treats a missing overlay as the base alone, and
    /// installing the path up front means an overlay created after database
    /// resolution is picked up on the next load without rebuilding the
    /// [`DatabasePaths`] value. Calling this on an already-wrapped source
    /// collapses back to the underlying base first, so rewrapping is safe.
    pub fn with_overlay(self, overlay_filename: &str) -> DbSource {
        let base = match self {
            DbSource::WithOverlay { base, .. } => *base,
            other => other,
        };
        if let Some(dir) = user_data_dir() {
            return DbSource::WithOverlay {
                base: Box::new(base),
                overlay: dir.join(overlay_filename),
            };
        }
        base
    }

    /// The underlying base source, stripping overlay wrappers. The base is
    /// what donor cloning and overlay validation must scan — scanning the
    /// merged view would let custom entries become their own donors.
    pub fn base_source(&self) -> &DbSource {
        match self {
            DbSource::WithOverlay { base, .. } => base.base_source(),
            other => other,
        }
    }

    /// The overlay file this source merges at load time, when wrapped.
    pub fn overlay_path(&self) -> Option<&Path> {
        match self {
            DbSource::WithOverlay { overlay, .. } => Some(overlay),
            _ => None,
        }
    }
}

impl DatabasePaths {
    /// Resolve database file paths, accepting optional CLI overrides.
    pub fn resolve(
        infoic_override: Option<&Path>,
        logicic_override: Option<&Path>,
        algorithms_override: Option<&Path>,
    ) -> Result<Self> {
        let infoic = resolve_one(INFOIC_FILENAME, infoic_override)?
            .with_overlay(crate::overlay::CUSTOM_INFOIC_FILENAME);
        let logicic = resolve_one(LOGICIC_FILENAME, logicic_override)?
            .with_overlay(crate::overlay::CUSTOM_LOGICIC_FILENAME);
        let algorithms = resolve_optional(ALGORITHMS_FILENAME, algorithms_override);
        Ok(Self {
            infoic,
            logicic,
            algorithms,
        })
    }
}

fn resolve_one(filename: &str, override_path: Option<&Path>) -> Result<DbSource> {
    if let Some(p) = override_path {
        return Ok(DbSource::Path(p.to_path_buf()));
    }
    let candidates = candidate_paths(filename);
    if let Some(p) = candidates.iter().find(|p| p.exists()) {
        return Ok(DbSource::Path(p.clone()));
    }

    // Last resort: the copy embedded at build time.
    #[cfg(feature = "bundled-db")]
    {
        let embedded: &'static [u8] = match filename {
            INFOIC_FILENAME => include_bytes!("../embedded/infoic.xml.gz"),
            _ => include_bytes!("../embedded/logicic.xml.gz"),
        };
        Ok(DbSource::Embedded(embedded))
    }

    // Without the embedded copy (bundled-db feature off — e.g. distro
    // packaging), a missing file is an error: show exactly where we looked
    // on stderr, then keep the error itself a single line — the CLI top
    // level prints it via `{:?}`, which escapes embedded newlines.
    #[cfg(not(feature = "bundled-db"))]
    {
        let mut seen = std::collections::HashSet::new();
        let listing = candidates
            .iter()
            .map(|p| display_candidate(filename, p))
            .filter(|s| seen.insert(s.clone()))
            .map(|s| format!("  {s}"))
            .collect::<Vec<_>>()
            .join("\n");
        outln!("cannot find database file '{filename}'; searched:\n{listing}");

        let flag = if filename == LOGICIC_FILENAME {
            "--logicic"
        } else {
            "--infoic"
        };
        let hint = match user_data_dir() {
            Some(d) => format!("place a copy next to the executable or in {}", d.display()),
            None => "place a copy next to the executable".to_string(),
        };
        Err(MiniproError::DeviceNotFound(format!(
            "cannot find database file '{filename}' ({hint}, or pass {flag} / set MINIPRO_HOME)"
        )))
    }
}

/// Like `resolve_one` but returns `None` instead of an error when the file
/// cannot be found.  Used for optional databases (e.g. `algorithm.xml`) —
/// missing optional files must not print the searched-paths diagnostic.
fn resolve_optional(filename: &str, override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = override_path {
        return Some(p.to_path_buf());
    }
    candidate_paths(filename).into_iter().find(|p| p.exists())
}

/// Render a search candidate for the "searched:" listing. The cwd entry is
/// stored relative (just `infoic.xml`), which reads poorly in a list of
/// absolute paths — show it joined to the real cwd there.
#[cfg(not(feature = "bundled-db"))]
fn display_candidate(filename: &str, p: &Path) -> String {
    if p == Path::new(filename) {
        if let Ok(cwd) = std::env::current_dir() {
            return cwd.join(filename).display().to_string();
        }
    }
    p.display().to_string()
}

/// Ordered candidate paths for a database file, mirroring the search order
/// documented on [`DatabasePaths::resolve`].
fn candidate_paths(filename: &str) -> Vec<PathBuf> {
    let mut v = Vec::new();

    // 1. Current directory
    v.push(PathBuf::from(filename));

    // 2. Directory containing the running executable (useful on Windows when
    //    users drop the XML files alongside minipro.exe)
    // 2a. (macOS) Tauri resource directory: .app/Contents/Resources/
    //     (the executable is at .app/Contents/MacOS/, resources are one level up)
    // 2b. Repo `data/` directory — useful for dev builds where the binary
    //     lives under target/<profile>/ and the XMLs sit at the repo root.
    //     No-op for installed binaries: `C:\Program Files\minipro\bin\..\..\data`
    //     does not exist, so this falls through harmlessly.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join(filename));
            #[cfg(target_os = "macos")]
            v.push(dir.join("..").join("Resources").join(filename));
            v.push(dir.join("..").join("..").join("data").join(filename));
        }
    }

    // 3. MINIPRO_HOME env var
    if let Ok(home) = std::env::var("MINIPRO_HOME") {
        v.push(PathBuf::from(home).join(filename));
    }

    // 3a. Per-user data directory — writable without elevation, so it's the
    //     default target for features that fetch data files at runtime.
    if let Some(dir) = user_data_dir() {
        v.push(dir.join(filename));
    }

    // 4. Platform data directory — try minipro-rs first, then fall back to
    //    the C minipro's directory so users with the C version installed
    //    don't need to duplicate the XML files.
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("PROGRAMDATA") {
        for subdir in ["minipro-rs", "minipro"] {
            v.push(PathBuf::from(&appdata).join(subdir).join(filename));
        }
    }
    #[cfg(target_os = "macos")]
    for dir in [
        "/Library/Application Support/minipro-rs",
        "/Library/Application Support/minipro",
    ] {
        v.push(PathBuf::from(dir).join(filename));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let share_dir = option_env!("SHARE_INSTDIR").unwrap_or("/usr/share/minipro-rs");
        v.push(PathBuf::from(share_dir).join(filename));
        // Fall back to C minipro's data directory.
        v.push(PathBuf::from("/usr/share/minipro").join(filename));
    }

    v
}

/// `std::env::var_os` that treats a set-but-empty variable as unset.
fn env_non_empty(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The user's home directory as a path prefix, env-var based for the same
/// MSRV reason as `user_data_dir`.
#[cfg(target_os = "windows")]
fn home_dir_prefix() -> Option<PathBuf> {
    env_non_empty("USERPROFILE")
}

/// The user's home directory as a path prefix, env-var based for the same
/// MSRV reason as `user_data_dir`.
#[cfg(not(target_os = "windows"))]
fn home_dir_prefix() -> Option<PathBuf> {
    env_non_empty("HOME")
}

/// Pure prefix substitution behind [`abbreviate_home_path`]. Returns `None`
/// when `path` is not under `home`, so callers fall back to the full path.
fn abbreviate_with_home(path: &std::path::Path, home: &std::path::Path) -> Option<String> {
    let rest = path.strip_prefix(home).ok()?;
    if rest.as_os_str().is_empty() {
        return Some("~".to_string());
    }
    Some(format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()))
}

/// Display form of `path` with the home-directory prefix replaced by `~`.
/// Paths outside the home directory render unchanged. Intended for UI
/// surfaces: the username segment of a home path carries no information to
/// the user, and the abbreviated form is safe to capture in screenshots.
pub fn abbreviate_home_path(path: &std::path::Path) -> String {
    home_dir_prefix()
        .and_then(|home| abbreviate_with_home(path, &home))
        .unwrap_or_else(|| path.display().to_string())
}

/// Per-user data directory for this platform, or `None` when the relevant
/// env vars are unset (minimal environments like systemd units or cron).
///
/// Hand-rolled to match the platform blocks above — no `dirs` dependency for
/// a single path.  `std::env::home_dir()` can't be used: it was only
/// un-deprecated in Rust 1.86, above this crate's MSRV (1.85).
#[cfg(target_os = "windows")]
pub fn user_data_dir() -> Option<PathBuf> {
    env_non_empty("LOCALAPPDATA").map(|d| d.join("minipro-rs"))
}

#[cfg(target_os = "macos")]
pub fn user_data_dir() -> Option<PathBuf> {
    env_non_empty("HOME").map(|h| {
        h.join("Library")
            .join("Application Support")
            .join("minipro-rs")
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn user_data_dir() -> Option<PathBuf> {
    // $XDG_DATA_HOME wins; otherwise $HOME/.local/share (XDG base-dir spec).
    env_non_empty("XDG_DATA_HOME")
        .or_else(|| env_non_empty("HOME").map(|h| h.join(".local").join("share")))
        .map(|d| d.join("minipro-rs"))
}

// ── Database query ───────────────────────────────────────────────────────────

/// Find a device by name for the given programmer model.
///
/// Device names are case-insensitive and may appear as a comma-separated list
/// in the `name` attribute of an `<ic>` tag.
pub fn find_device(paths: &DatabasePaths, name: &str, model: ProgrammerModel) -> Result<Device> {
    // Logic ICs live in logicic.xml, everything else in infoic.xml.
    // We check logicic first; the C code does both in sequence.
    if let Some(dev) = search_file(&paths.logicic, name, model, true)? {
        return Ok(dev);
    }
    if let Some(dev) = search_file(&paths.infoic, name, model, false)? {
        return Ok(dev);
    }
    // Device not found for this model. Look for `{base}@pkg` variants that
    // *do* resolve for it, or report which models actually carry the name.
    match unsupported_device_hint(&paths.infoic, name, model)? {
        Some(msg) => Err(MiniproError::DeviceNotFound(msg)),
        None => Err(MiniproError::DeviceNotFound(format!(
            "Device '{name}' not found in the chip database",
        ))),
    }
}

/// A lightweight device entry for list/search views.
#[derive(Debug, Clone)]
pub struct DeviceListItem {
    /// Device part name.
    pub name: String,
    /// Manufacturer string.
    pub manufacturer: String,
    /// True when the entry comes from the user overlay database
    /// (`custom-infoic.xml` / `custom-logicic.xml`) rather than the base.
    pub custom: bool,
}

/// List all device names matching an optional filter string.
///
/// Results are deduplicated — devices that appear in multiple database
/// sections (e.g. both INFOIC2PLUS and INFOICT76) are listed only once.
pub fn list_devices(paths: &DatabasePaths, filter: Option<&str>) -> Result<Vec<DeviceListItem>> {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    collect_names(&paths.logicic, filter, &mut items, &mut seen)?;
    collect_names(&paths.infoic, filter, &mut items, &mut seen)?;
    Ok(items)
}

/// List all logic ICs in `logicic.xml` with a specific pin count.
///
/// Used by the "Identify" (auto-find) feature to enumerate candidate
/// devices to test against an unknown chip.  Returns deduplicated entries
/// with manufacturer names.
pub fn list_logic_ics_by_pin_count(
    paths: &DatabasePaths,
    pin_count: u8,
) -> Result<Vec<DeviceListItem>> {
    let xml = paths.logicic.load()?;
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut current_manufacturer = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e)) => {
                let tag = e.name();
                if tag.as_ref() == b"manufacturer" || tag.as_ref() == b"custom" {
                    current_manufacturer = get_attr_str(e, b"name").unwrap_or_default();
                    continue;
                }
                if tag.as_ref() == b"ic" {
                    let pins = get_attr_u32(e, b"pins").unwrap_or(0) as u8;
                    if pins != pin_count {
                        continue;
                    }
                    if let Some(raw_name) = get_attr_str(e, b"name") {
                        for part in raw_name.split(',') {
                            let part = part.trim();
                            if seen.insert(part.to_ascii_lowercase()) {
                                items.push(DeviceListItem {
                                    name: part.to_string(),
                                    manufacturer: current_manufacturer.to_string(),
                                    custom: is_user_entry(e),
                                });
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(items)
}

/// Collect distinct manufacturer group names from database XML — the
/// `<manufacturer name="...">` tags that group `<ic>` entries. One scan of
/// the infoic text covers every database section inside it. Used to suggest
/// consistent group names in the custom-entry editor; dedupes
/// case-insensitively and keeps first-seen casing.
pub fn list_manufacturer_group_names(xml: &str) -> Result<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut names = Vec::new();
    let mut seen = std::collections::HashSet::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e)) => {
                if e.name().as_ref() == b"manufacturer" {
                    if let Some(name) = get_attr_str(e, b"name") {
                        if seen.insert(name.to_ascii_lowercase()) {
                            names.push(name);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(names)
}

/// List device names compatible with a specific programmer model.
///
/// Logic ICs (shared across all models) are always included.
/// Memory/MCU devices are filtered to those supported by `model`.
pub fn list_devices_for_model(
    paths: &DatabasePaths,
    filter: Option<&str>,
    model: ProgrammerModel,
) -> Result<Vec<DeviceListItem>> {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    collect_names(&paths.logicic, filter, &mut items, &mut seen)?;
    collect_names_for_model(&paths.infoic, filter, model, &mut items, &mut seen)?;
    Ok(items)
}

/// List device names grouped by programmer model in a single XML pass.
///
/// Logic ICs (from `logicic.xml`) are shared across all models and appear in
/// every list. `infoic.xml` devices are grouped by `<database type>` section
/// and `pin_map` model flags, matching `list_devices_for_model`.
///
/// Used to determine which models' device lists contain a given name — e.g.
/// favorites saved while a different programmer was connected.
pub fn list_devices_by_model(
    paths: &DatabasePaths,
) -> Result<HashMap<ProgrammerModel, Vec<DeviceListItem>>> {
    use ProgrammerModel::*;
    const ALL: [ProgrammerModel; 6] = [Tl866a, Tl866cs, Tl866iiPlus, T48, T56, T76];

    let mut out: HashMap<ProgrammerModel, Vec<DeviceListItem>> =
        ALL.iter().map(|m| (*m, Vec::new())).collect();
    let mut seen: HashMap<ProgrammerModel, std::collections::HashSet<String>> = ALL
        .iter()
        .map(|m| (*m, std::collections::HashSet::new()))
        .collect();

    // Logic ICs are shared — every model gets them.
    let mut logic_names = Vec::new();
    let mut logic_seen = std::collections::HashSet::new();
    collect_names(&paths.logicic, None, &mut logic_names, &mut logic_seen)?;
    for (m, list) in out.iter_mut() {
        if let Some(entry) = seen.get_mut(m) {
            for item in &logic_names {
                if entry.insert(item.name.to_ascii_lowercase()) {
                    list.push(item.clone());
                }
            }
        }
    }

    let xml = paths.infoic.load()?;
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    // Which models the current <database type="…"> section belongs to.
    let mut section_models: &[ProgrammerModel] = &[];
    let mut skip_section = false;
    let mut current_manufacturer = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();
                let tag = tag.as_ref();

                if tag == b"database" {
                    section_models = match get_attr_str(e, b"type") {
                        Some(t) if t.eq_ignore_ascii_case(DB_ATTR_INFOIC) => &[Tl866a, Tl866cs],
                        Some(t) if t.eq_ignore_ascii_case(DB_ATTR_INFOICT76) => &[T76],
                        Some(t) if t.eq_ignore_ascii_case(DB_ATTR_INFOIC2) => {
                            &[Tl866iiPlus, T48, T56]
                        }
                        _ => &[],
                    };
                    continue;
                }

                if tag == b"manufacturer" || tag == b"custom" {
                    current_manufacturer = get_attr_str(e, b"name").unwrap_or_default();
                    continue;
                }

                if tag == b"configurations" {
                    skip_section = true;
                    continue;
                }

                if tag == b"ic" && !skip_section && !section_models.is_empty() {
                    if let Some(raw_name) = get_attr_str(e, b"name") {
                        for m in section_models {
                            // pin_map flags only discriminate within INFOIC2PLUS;
                            // for other models it always returns true.
                            if !device_matches_model(e, *m) {
                                continue;
                            }
                            if let (Some(entry), Some(list)) = (seen.get_mut(m), out.get_mut(m)) {
                                for part in raw_name.split(',') {
                                    let part = part.trim();
                                    if entry.insert(part.to_ascii_lowercase()) {
                                        list.push(DeviceListItem {
                                            name: part.to_string(),
                                            manufacturer: current_manufacturer.clone(),
                                            custom: is_user_entry(e),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"configurations" {
                    skip_section = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    Ok(out)
}

/// Find a device by name, trying all programmer models.
///
/// Tries TL866II+, T48, T56, T76, TL866A, TL866CS in order and returns
/// the first match.  Useful for displaying device info without knowing
/// which programmer is connected.
pub fn find_device_any(paths: &DatabasePaths, name: &str) -> Result<Device> {
    use ProgrammerModel::*;
    for model in [Tl866iiPlus, T48, T56, T76, Tl866a, Tl866cs] {
        if let Ok(dev) = find_device(paths, name, model) {
            return Ok(dev);
        }
    }
    Err(MiniproError::DeviceNotFound(format!(
        "Device '{}' not found in the chip database",
        name
    )))
}

/// Find all devices in `infoic.xml` whose `chip_id` matches the given JEDEC ID.
///
/// Mirrors upstream C `compare_device()` in `database.c`: searches only the
/// model-appropriate database section (not `logicic.xml` — logic ICs have no
/// chip IDs), matches on `chip_id` equality and optional pin-count filter.
///
/// `pin_count` of 0 means "match any pin count" (wildcard), matching upstream's
/// `match_package` logic where `sm->device->package_details.pin_count == 0`
/// disables the package filter.
///
/// Does NOT filter by `pin_map` model flags — upstream's `compare_device()`
/// does not do this either. A T56 user will see TL866II+/T48-only devices in
/// the results. This is upstream behavior.
pub fn find_devices_by_chip_id(
    paths: &DatabasePaths,
    chip_id: u32,
    pin_count: u8,
    model: ProgrammerModel,
) -> Result<Vec<DeviceListItem>> {
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    collect_by_chip_id(
        &paths.infoic,
        chip_id,
        pin_count,
        model,
        &mut items,
        &mut seen,
    )?;
    Ok(items)
}

/// Build a "Note: ..." line for a chip-ID mismatch, naming which database
/// devices carry the ID that was actually read.
///
/// Three cases: an unresponsive read (`0` or all-ones — the chip isn't
/// answering; seating/contact, not an unknown part), no database match
/// (unsupported part or corrupt ID), or a capped list of matching device
/// names with a "+N more" suffix. `pin_count` filters to the selected
/// device's package first; a wildcard retry widens the net when nothing
/// matches — the same die ships in multiple packages under one chip ID.
pub struct ChipIdMismatchNote {
    /// User-facing explanatory note.
    pub message: String,
    /// True when at least one database device carries the read ID.
    pub has_matches: bool,
    /// True when the read value indicates no chip response rather than a real ID.
    pub unresponsive: bool,
}

/// Structured form of [`chip_id_mismatch_note`], for frontends that need to
/// distinguish “no database match” from a bad-contact/unresponsive read.
pub fn chip_id_mismatch_info(
    paths: &DatabasePaths,
    actual: u32,
    pin_count: u8,
    model: ProgrammerModel,
) -> Option<ChipIdMismatchNote> {
    // Unresponsive reads: 0x0 and any-width all-ones (0xFF, 0xFFFF, …) —
    // MISO held low / floating high, not a real identifier.
    if actual == 0 || actual.checked_add(1).is_none_or(|v| v.is_power_of_two()) {
        return Some(ChipIdMismatchNote {
            message: format!(
                "Note: chip ID {actual:#010x} means the chip did not answer the ID                  command — check seating and pin contact (or the chip may be dead)"
            ),
            has_matches: false,
            unresponsive: true,
        });
    }
    let mut matches = find_devices_by_chip_id(paths, actual, pin_count, model).unwrap_or_default();
    if matches.is_empty() {
        matches = find_devices_by_chip_id(paths, actual, 0, model).unwrap_or_default();
    }
    if matches.is_empty() {
        return Some(ChipIdMismatchNote {
            message: format!(
                "Note: no database device matches chip ID {actual:#010x} —                  unsupported part, or a bad contact produced a wrong ID"
            ),
            has_matches: false,
            unresponsive: false,
        });
    }
    const MAX_SHOWN: usize = 6;
    let names: Vec<&str> = matches
        .iter()
        .take(MAX_SHOWN)
        .map(|m| m.name.as_str())
        .collect();
    let more = matches.len() - names.len();
    let suffix = if more > 0 {
        format!(" +{more} more")
    } else {
        String::new()
    };
    Some(ChipIdMismatchNote {
        message: format!(
            "Note: read ID {actual:#010x} matches: {}{suffix} —              select the matching device and retry",
            names.join(", ")
        ),
        has_matches: true,
        unresponsive: false,
    })
}

pub fn chip_id_mismatch_note(
    paths: &DatabasePaths,
    actual: u32,
    pin_count: u8,
    model: ProgrammerModel,
) -> Option<String> {
    chip_id_mismatch_info(paths, actual, pin_count, model).map(|info| info.message)
}

/// Pin-contact test configuration for a chip, parsed from the `<maps>` section
/// of `infoic.xml`.
///
/// Mirrors the C `pin_map_t` structure used by `tl866iiplus_pin_test`.
pub struct PinMap {
    /// ZIF socket pin numbers (1-based) to drive as outputs during the test.
    pub gnd_table: Vec<u16>,
    /// ZIF socket pin numbers (1-based) that must make electrical contact.
    pub mask: Vec<u16>,
}

/// Look up the pin-contact test map for a chip from `infoic.xml`.
///
/// `index` is the lower byte of `device.pin_map` from the database.
/// Returns `None` if `index == 0` or if no matching `<map>` entry is found.
pub fn get_pin_map(infoic_src: &DbSource, index: u32) -> Result<Option<PinMap>> {
    if index == 0 {
        return Ok(None);
    }
    let xml = infoic_src.load()?;
    parse_pin_map(&xml, index)
}

// ── File-level search ────────────────────────────────────────────────────────

fn read_file(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}

/// Map a single-char token from a logicic.xml vector to its numeric state.
///
/// Encoding (matches C `pst[]` string "01LHCZXGV"):
/// '0'→0, '1'→1, 'L'→2, 'H'→3, 'C'→4, 'Z'→5, 'X'→6, 'G'→7, 'V'→8
fn char_to_logic_state(tok: &str) -> u8 {
    match tok {
        "0" => 0,
        "1" => 1,
        "L" | "l" => 2,
        "H" | "h" => 3,
        "C" | "c" => 4,
        "Z" | "z" => 5,
        "X" | "x" => 6,
        "G" | "g" => 7,
        "V" | "v" => 8,
        _ => 6, // treat unknown as don't-care
    }
}

/// Parse `<vector id="N">…</vector>` children for the first `<ic>` element
/// whose name attribute contains `name` (case-insensitive).
///
/// Returns `(flat_bytes, vector_count)` where flat_bytes is laid out as
/// `flat[v * pin_count + p]` = state of pin `p` in vector `v`.
fn parse_logic_vectors(xml: &str, name: &str, pin_count: u8) -> Result<(Option<Vec<u8>>, usize)> {
    let pc = pin_count as usize;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut in_target_ic = false;
    let mut in_vector = false;
    let mut cur_id = 0u32;
    let mut ordered: Vec<(u32, Vec<u8>)> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) if e.name().as_ref() == b"ic" => {
                if !in_target_ic {
                    if let Some(raw) = get_attr_str(e, b"name") {
                        if raw.split(',').any(|s| s.trim().eq_ignore_ascii_case(name)) {
                            in_target_ic = true;
                        }
                    }
                }
            }
            Ok(Event::Start(ref ve)) if in_target_ic && ve.name().as_ref() == b"vector" => {
                cur_id = get_attr_u32(ve, b"id").unwrap_or(cur_id + 1);
                in_vector = true;
            }
            Ok(Event::Text(ref te)) if in_vector => {
                let cow = te.decode().unwrap_or_default();
                let mut pins: Vec<u8> = cow
                    .split_ascii_whitespace()
                    .take(pc)
                    .map(char_to_logic_state)
                    .collect();
                pins.resize(pc, 6); // pad missing pins with X (don't-care)
                ordered.push((cur_id, pins));
            }
            Ok(Event::End(ref ee)) => {
                match ee.name().as_ref() {
                    b"vector" => in_vector = false,
                    b"ic" if in_target_ic => {
                        break; // found and fully parsed the target IC
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    ordered.sort_by_key(|(id, _)| *id);
    let vector_count = ordered.len();
    let flat: Vec<u8> = ordered.into_iter().flat_map(|(_, pins)| pins).collect();
    Ok((
        if flat.is_empty() { None } else { Some(flat) },
        vector_count,
    ))
}

/// Parse one logic device, including its `<vector>` rows, directly from
/// logic-database XML text. This is the in-memory equivalent of searching
/// `logicic.xml`; callers use it for ephemeral editor-test entries that must
/// not be written into any database before hardware validation.
pub fn parse_logic_device_xml(
    xml: &str,
    name: &str,
    model: ProgrammerModel,
) -> Result<Option<Device>> {
    let configs = parse_configs(xml)?;
    let mut device = parse_ic(xml, name, model, true, &configs)?;
    if let Some(ref mut dev) = device {
        let pin_count = dev.package_details.pin_count;
        let (vectors, count) = parse_logic_vectors(xml, name, pin_count)?;
        dev.vectors = vectors;
        dev.vector_count = count;
    }
    Ok(device)
}

/// Search `src` for a device with the given name. Returns `None` if not found.
fn search_file(
    src: &DbSource,
    name: &str,
    model: ProgrammerModel,
    is_logic: bool,
) -> Result<Option<Device>> {
    let xml = src.load()?;
    if is_logic {
        return parse_logic_device_xml(&xml, name, model);
    }
    let configs = parse_configs(&xml)?;
    parse_ic(&xml, name, model, false, &configs)
}

fn collect_names(
    src: &DbSource,
    filter: Option<&str>,
    out: &mut Vec<DeviceListItem>,
    seen: &mut std::collections::HashSet<String>,
) -> Result<()> {
    let xml = src.load()?;
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut current_manufacturer = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(ref e)) | Ok(Event::Start(ref e)) => {
                let name = e.name();
                let tag = name.as_ref();
                if tag == b"manufacturer" || tag == b"custom" {
                    current_manufacturer = get_attr_str(e, b"name").unwrap_or_default();
                    continue;
                }
                if tag == b"ic" {
                    if let Some(raw_name) = get_attr_str(e, b"name") {
                        for part in raw_name.split(',') {
                            let part = part.trim();
                            if filter.is_none_or(|f| {
                                part.to_ascii_lowercase().contains(&f.to_ascii_lowercase())
                            }) && seen.insert(part.to_ascii_lowercase())
                            {
                                out.push(DeviceListItem {
                                    name: part.to_string(),
                                    manufacturer: current_manufacturer.to_string(),
                                    custom: is_user_entry(e),
                                });
                            }
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

/// Like `collect_names`, but only includes devices compatible with `model`.
fn collect_names_for_model(
    src: &DbSource,
    filter: Option<&str>,
    model: ProgrammerModel,
    out: &mut Vec<DeviceListItem>,
    seen: &mut std::collections::HashSet<String>,
) -> Result<()> {
    let xml = src.load()?;
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let expected_db = match model {
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => DB_ATTR_INFOIC,
        ProgrammerModel::T76 => DB_ATTR_INFOICT76,
        _ => DB_ATTR_INFOIC2,
    };

    let mut in_correct_db = false;
    let mut skip_section = false;
    let mut current_manufacturer = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();

                if tag.as_ref() == b"database" {
                    if let Some(db_type) = get_attr_str(e, b"type") {
                        in_correct_db = db_type.eq_ignore_ascii_case(expected_db);
                    }
                    continue;
                }

                if tag.as_ref() == b"manufacturer" || tag.as_ref() == b"custom" {
                    current_manufacturer = get_attr_str(e, b"name").unwrap_or_default();
                    continue;
                }

                if tag.as_ref() == b"configurations" {
                    skip_section = true;
                    continue;
                }

                if skip_section || !in_correct_db {
                    continue;
                }

                if tag.as_ref() == b"ic" {
                    // For INFOIC2PLUS models, check pin_map compatibility flags
                    if matches!(
                        model,
                        ProgrammerModel::Tl866iiPlus | ProgrammerModel::T48 | ProgrammerModel::T56
                    ) && !device_matches_model(e, model)
                    {
                        continue;
                    }

                    if let Some(raw_name) = get_attr_str(e, b"name") {
                        for part in raw_name.split(',') {
                            let part = part.trim();
                            if filter.is_none_or(|f| {
                                part.to_ascii_lowercase().contains(&f.to_ascii_lowercase())
                            }) && seen.insert(part.to_ascii_lowercase())
                            {
                                out.push(DeviceListItem {
                                    name: part.to_string(),
                                    manufacturer: current_manufacturer.to_string(),
                                    custom: is_user_entry(e),
                                });
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"configurations" {
                    skip_section = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

/// Stream-parse `infoic.xml` and collect device names whose `chip_id` matches.
///
/// This mirrors upstream `compare_device()` in `database.c`:
/// - Only searches the model-appropriate `<database type="...">` section.
/// - Skips entries with `chip_id == 0` or `id_bytes_count(chip_id) == 0`
///   (degenerate/placeholder IDs).
/// - Matches when `chip_id == target` AND pin count matches (or either side
///   is 0 = wildcard).
/// - Does NOT filter by `pin_map` model flags (upstream doesn't either).
/// - Splits comma-separated names into separate entries.
fn collect_by_chip_id(
    src: &DbSource,
    target_chip_id: u32,
    target_pin_count: u8,
    model: ProgrammerModel,
    out: &mut Vec<DeviceListItem>,
    seen: &mut std::collections::HashSet<String>,
) -> Result<()> {
    if target_chip_id == 0 {
        return Ok(()); // No valid chip ID to search for
    }

    let xml = src.load()?;
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let expected_db = match model {
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => DB_ATTR_INFOIC,
        ProgrammerModel::T76 => DB_ATTR_INFOICT76,
        _ => DB_ATTR_INFOIC2,
    };

    let mut in_correct_db = false;
    let mut skip_section = false;
    let mut current_manufacturer = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();

                if tag.as_ref() == b"database" {
                    if let Some(db_type) = get_attr_str(e, b"type") {
                        in_correct_db = db_type.eq_ignore_ascii_case(expected_db);
                    }
                    continue;
                }

                if tag.as_ref() == b"manufacturer" || tag.as_ref() == b"custom" {
                    current_manufacturer = get_attr_str(e, b"name").unwrap_or_default();
                    continue;
                }

                if tag.as_ref() == b"configurations" {
                    skip_section = true;
                    continue;
                }

                if skip_section || !in_correct_db {
                    continue;
                }

                if tag.as_ref() == b"ic" {
                    let chip_id = get_attr_u32(e, b"chip_id").unwrap_or(0);
                    if chip_id == 0 || id_bytes_count(chip_id) == 0 {
                        continue;
                    }
                    // Normalize both IDs before comparison.
                    // The firmware autodetect always returns 3 bytes big-endian
                    // (e.g. 0x9D7C00), but the database may store a shorter ID
                    // (e.g. 0x00009D7C — 2 bytes). Shift right to remove
                    // trailing zero bytes so the significant bytes align.
                    if normalize_chip_id(chip_id) != normalize_chip_id(target_chip_id) {
                        continue;
                    }

                    // Pin count filter (wildcard if either side is 0)
                    if target_pin_count != 0 {
                        let pkg_raw = get_attr_u32(e, b"package_details").unwrap_or(0);
                        let pkg = PackageDetails::from_raw(pkg_raw);
                        if pkg.pin_count != 0 && pkg.pin_count != target_pin_count {
                            continue;
                        }
                    }

                    if let Some(raw_name) = get_attr_str(e, b"name") {
                        for part in raw_name.split(',') {
                            let part = part.trim();
                            if seen.insert(part.to_ascii_lowercase()) {
                                out.push(DeviceListItem {
                                    name: part.to_string(),
                                    manufacturer: current_manufacturer.to_string(),
                                    custom: is_user_entry(e),
                                });
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"configurations" {
                    skip_section = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(())
}

/// Return true if `name` appears in `src` under any database section.
/// Build an actionable message for a "not supported by this model" lookup.
///
/// Single scan over infoic.xml collecting two things:
/// - `{base}@pkg` names in the model's own database section that pass the
///   pin_map compatibility flags — the device IS supported, just not by the
///   bare name (`base` is the queried name stripped at the first `@`, so a
///   mistyped or foreign-section variant still suggests the right socketed
///   entries).
/// - the programmer models that carry the bare `base` name — an honest
///   "exists for …" list. INFOIC2PLUS hits are discriminated per-model via
///   `device_matches_model` since the section is shared by TL866II+/T48/T56.
fn unsupported_device_hint(
    src: &DbSource,
    name: &str,
    model: ProgrammerModel,
) -> Result<Option<String>> {
    let xml = src.load()?;
    let base = name.split('@').next().unwrap_or(name).trim();
    let prefix = format!("{}@", base.to_ascii_uppercase());

    let expected_db = match model {
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => DB_ATTR_INFOIC,
        ProgrammerModel::T76 => DB_ATTR_INFOICT76,
        _ => DB_ATTR_INFOIC2,
    };

    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut current_db = String::new();
    let mut skip_section = false;
    let mut variants: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut others: Vec<String> = Vec::new();

    let mut push_other = |label: &str| {
        if !others.iter().any(|o| o == label) {
            others.push(label.to_string());
        }
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();
                if tag.as_ref() == b"database" {
                    current_db = get_attr_str(e, b"type").unwrap_or_default();
                    continue;
                }
                if tag.as_ref() == b"configurations" {
                    skip_section = true;
                    continue;
                }
                if skip_section || tag.as_ref() != b"ic" {
                    continue;
                }
                let raw_name = match get_attr_str(e, b"name") {
                    Some(n) => n,
                    None => continue,
                };
                let in_correct = current_db.eq_ignore_ascii_case(expected_db);
                if in_correct && device_matches_model(e, model) {
                    for part in raw_name.split(',') {
                        let part = part.trim();
                        if part.to_ascii_uppercase().starts_with(&prefix)
                            && seen.insert(part.to_ascii_uppercase())
                        {
                            variants.push(part.to_string());
                        }
                    }
                }
                if raw_name.split(',').any(|s| {
                    let s = s.trim();
                    s.eq_ignore_ascii_case(base) || s.to_ascii_uppercase().starts_with(&prefix)
                }) {
                    if current_db.eq_ignore_ascii_case(DB_ATTR_INFOIC) {
                        push_other("TL866A / TL866CS");
                    } else if current_db.eq_ignore_ascii_case(DB_ATTR_INFOICT76) {
                        push_other("T76");
                    } else if current_db.eq_ignore_ascii_case(DB_ATTR_INFOIC2) {
                        for (m, label) in [
                            (ProgrammerModel::Tl866iiPlus, "TL866II+"),
                            (ProgrammerModel::T48, "T48"),
                            (ProgrammerModel::T56, "T56"),
                        ] {
                            if device_matches_model(e, m) {
                                push_other(label);
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"configurations" {
                    skip_section = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    if !variants.is_empty() {
        Ok(Some(format!(
            "'{name}' is supported by {model:?} — select the package variant \
             matching your chip: {}",
            variants.join(", ")
        )))
    } else if !others.is_empty() {
        Ok(Some(format!(
            "'{name}' is not supported by {model:?}; the {base} device exists \
             for {}",
            others.join(", ")
        )))
    } else {
        Ok(None)
    }
}

// ── Pin-map parser ────────────────────────────────────────────────────────────

/// Parse the `<maps>` section of infoic.xml and return the entry whose
/// `index` attribute equals `target`.
fn parse_pin_map(xml: &str, target: u32) -> Result<Option<PinMap>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    let mut in_maps = false;
    let mut in_target_map = false;
    let mut gnd_count: Option<usize> = None;
    let mut mask_count: Option<usize> = None;
    let mut pending_gnd = false;
    let mut pending_mask = false;
    let mut gnd_table: Vec<u16> = Vec::new();
    let mut mask: Vec<u16> = Vec::new();
    let mut gnd_found = false;
    let mut mask_found = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"maps" => in_maps = true,
                b"map" if in_maps && !in_target_map => {
                    if get_attr_u32(e, b"index") == Some(target) {
                        in_target_map = true;
                    }
                }
                b"gnd" if in_target_map => {
                    gnd_count = get_attr_u32(e, b"count").map(|n| n as usize);
                    pending_gnd = true;
                }
                b"mask" if in_target_map => {
                    mask_count = get_attr_u32(e, b"count").map(|n| n as usize);
                    pending_mask = true;
                }
                _ => {}
            },
            Ok(Event::Empty(ref e)) => match e.name().as_ref() {
                b"gnd" if in_target_map => {
                    gnd_count = get_attr_u32(e, b"count").map(|n| n as usize);
                    gnd_found = true;
                }
                b"mask" if in_target_map => {
                    mask_count = get_attr_u32(e, b"count").map(|n| n as usize);
                    mask_found = true;
                }
                _ => {}
            },
            Ok(Event::Text(ref te)) => {
                let cow = te.decode().unwrap_or_default();
                let text = cow.trim();
                if pending_gnd {
                    pending_gnd = false;
                    gnd_table = parse_csv_u16(text);
                    gnd_found = true;
                } else if pending_mask {
                    pending_mask = false;
                    mask = parse_csv_u16(text);
                    mask_found = true;
                }
            }
            Ok(Event::End(ref ee)) => match ee.name().as_ref() {
                b"maps" => {
                    break; // no further maps needed
                }
                b"map" if in_target_map => break,
                b"gnd" => pending_gnd = false,
                b"mask" => pending_mask = false,
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    if !gnd_found && !mask_found {
        return Ok(None);
    }

    if let Some(n) = gnd_count {
        gnd_table.truncate(n);
    }
    if let Some(n) = mask_count {
        mask.truncate(n);
    }

    Ok(Some(PinMap { gnd_table, mask }))
}

fn parse_csv_u16(text: &str) -> Vec<u16> {
    text.split(',')
        .filter_map(|s| s.trim().parse::<u16>().ok())
        .collect()
}

// ── Pass 1: collect <config> entries ─────────────────────────────────────────

fn parse_configs(xml: &str) -> Result<HashMap<String, ChipConfig>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut configs = HashMap::new();

    let mut in_configurations = false;
    let mut current_config: Option<(String, ConfigBuilder)> = None;
    let mut in_fuses = false;
    let mut in_locks = false;
    let mut in_acw = false;

    // Pending state: we see <fuse name="x"> then wait for the Text event
    // with the CSV content "mask,default" before closing </fuse>.
    let mut pending_fuse_name: Option<String> = None;
    let mut pending_lock_name: Option<String> = None;
    let mut pending_acw_bit = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let tag = e.name();
                match tag.as_ref() {
                    b"configurations" => in_configurations = true,
                    b"config" if in_configurations => {
                        if let Some(name) = get_attr_str(e, b"name") {
                            let builder = if get_attr_u32(e, b"row_width").is_some() {
                                ConfigBuilder::Pld(build_gal_config(e))
                            } else {
                                ConfigBuilder::Mcu(build_fuse_config(e, &name))
                            };
                            current_config = Some((name, builder));
                        }
                    }
                    b"fuses" if current_config.is_some() => {
                        if let Some((_, ConfigBuilder::Mcu(ref mut fc))) = current_config {
                            if let Some(n) = get_attr_u32(e, b"count") {
                                fc.fuses.reserve(n as usize);
                            }
                        }
                        in_fuses = true;
                    }
                    b"locks" if current_config.is_some() => {
                        if let Some((_, ConfigBuilder::Mcu(ref mut fc))) = current_config {
                            if let Some(n) = get_attr_u32(e, b"count") {
                                fc.locks.reserve(n as usize);
                            }
                        }
                        in_locks = true;
                    }
                    b"acw_bits" if current_config.is_some() => {
                        if let Some((_, ConfigBuilder::Pld(ref mut gc))) = current_config {
                            if let Some(n) = get_attr_u32(e, b"count") {
                                gc.acw_bits.reserve(n as usize);
                            }
                        }
                        in_acw = true;
                    }
                    b"fuse" if in_fuses => {
                        // Record the name; the CSV content arrives in the Text event
                        pending_fuse_name = get_attr_str(e, b"name");
                    }
                    b"lock" if in_locks => {
                        pending_lock_name = get_attr_str(e, b"name");
                    }
                    b"fuse" if in_acw => {
                        pending_acw_bit = true;
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(ref e)) => {
                // Parse fuse/lock CSV text content: "mask_hex,default_hex"
                let cow = e.decode().unwrap_or_default();
                let text = cow.trim();
                if !text.is_empty() {
                    if let Some(name) = pending_fuse_name.take() {
                        let (mask, default) = parse_csv_mask_default(text);
                        if let Some((_, ConfigBuilder::Mcu(ref mut fc))) = current_config {
                            fc.fuses.push(FuseField {
                                name,
                                mask,
                                default,
                            });
                        }
                    } else if let Some(name) = pending_lock_name.take() {
                        let (mask, default) = parse_csv_mask_default(text);
                        if let Some((_, ConfigBuilder::Mcu(ref mut fc))) = current_config {
                            fc.locks.push(FuseField {
                                name,
                                mask,
                                default,
                            });
                        }
                    } else if pending_acw_bit {
                        pending_acw_bit = false;
                        if let Some(v) = parse_u16_hex(text) {
                            if let Some((_, ConfigBuilder::Pld(ref mut gc))) = current_config {
                                gc.acw_bits.push(v);
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                match e.name().as_ref() {
                    b"configurations" => in_configurations = false,
                    b"config" => {
                        if let Some((name, builder)) = current_config.take() {
                            configs.insert(name, builder.finish());
                        }
                    }
                    b"fuses" => in_fuses = false,
                    b"locks" => in_locks = false,
                    b"acw_bits" => in_acw = false,
                    // If the element had no text (empty), push defaults
                    b"fuse" if in_fuses => {
                        if let Some(name) = pending_fuse_name.take() {
                            if let Some((_, ConfigBuilder::Mcu(ref mut fc))) = current_config {
                                fc.fuses.push(FuseField {
                                    name,
                                    mask: 0xff,
                                    default: 0xff,
                                });
                            }
                        }
                    }
                    b"lock" if in_locks => {
                        if let Some(name) = pending_lock_name.take() {
                            if let Some((_, ConfigBuilder::Mcu(ref mut fc))) = current_config {
                                fc.locks.push(FuseField {
                                    name,
                                    mask: 0xff,
                                    default: 0xff,
                                });
                            }
                        }
                    }
                    b"fuse" if in_acw => {
                        pending_acw_bit = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }
    Ok(configs)
}

enum ConfigBuilder {
    Mcu(FuseConfig),
    Pld(GalConfig),
}

impl ConfigBuilder {
    fn finish(self) -> ChipConfig {
        match self {
            Self::Mcu(fc) => ChipConfig::Mcu(fc),
            Self::Pld(gc) => ChipConfig::Pld(gc),
        }
    }
}

fn build_fuse_config(e: &BytesStart, name: &str) -> FuseConfig {
    FuseConfig {
        name: name.to_string(),
        num_calibytes: get_attr_u32(e, b"num_calibytes").unwrap_or(0),
        num_uids: get_attr_u32(e, b"num_uids").unwrap_or(0),
        config_addr: get_attr_u32(e, b"config_addr").unwrap_or(0),
        osccal_save: get_attr_u32(e, b"osccal_save").unwrap_or(0),
        eep_addr: get_attr_u32(e, b"eep_addr").unwrap_or(0),
        bg_mask: get_attr_u32(e, b"bg_mask").unwrap_or(0),
        rev_bits: 0,
        fuses: Vec::new(),
        locks: Vec::new(),
    }
}

fn build_gal_config(e: &BytesStart) -> GalConfig {
    GalConfig {
        fuses_size: get_attr_u32(e, b"fuses_size").unwrap_or(0),
        row_width: get_attr_u32(e, b"row_width").unwrap_or(0),
        ues_address: get_attr_u32(e, b"ues_addr").unwrap_or(0),
        ues_size: get_attr_u32(e, b"ues_size").unwrap_or(0),
        powerdown_row: get_attr_u32(e, b"pwrdown_row").unwrap_or(0),
        acw_address: get_attr_u32(e, b"acw_addr").unwrap_or(0),
        acw_bits: Vec::new(),
    }
}

/// Parse "mask_hex,default_hex" CSV text (element text content of <fuse> / <lock>).
fn parse_csv_mask_default(text: &str) -> (u16, u16) {
    let mut parts = text.splitn(2, ',');
    let mask = parse_u16_hex(parts.next().unwrap_or("").trim()).unwrap_or(0);
    let default = parse_u16_hex(parts.next().unwrap_or("").trim()).unwrap_or(0);
    (mask, default)
}

/// Parse a hex (0xNN) or decimal u16 from a string.
fn parse_u16_hex(s: &str) -> Option<u16> {
    let s = s.trim();
    let stripped = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    u16::from_str_radix(stripped, 16)
        .or_else(|_| s.parse::<u16>())
        .ok()
}

// ── Pass 2: find and build the <ic> entry ────────────────────────────────────

fn parse_ic(
    xml: &str,
    search: &str,
    model: ProgrammerModel,
    is_logic: bool,
    configs: &HashMap<String, ChipConfig>,
) -> Result<Option<Device>> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    // Determine which database type we expect based on programmer model
    let expected_db = match model {
        ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs => DB_ATTR_INFOIC,
        ProgrammerModel::T76 => DB_ATTR_INFOICT76,
        _ => DB_ATTR_INFOIC2,
    };

    let mut in_correct_db = is_logic; // logic.xml has only one db type
    let mut skip_section = false;
    let mut result: Option<Device> = None;
    let mut current_manufacturer = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                let tag = e.name();

                if tag.as_ref() == b"database" {
                    if let Some(db_type) = get_attr_str(e, b"type") {
                        in_correct_db = db_type.eq_ignore_ascii_case(expected_db)
                            || (is_logic && db_type.eq_ignore_ascii_case(DB_ATTR_LOGIC));
                    }
                    continue;
                }

                if tag.as_ref() == b"manufacturer" || tag.as_ref() == b"custom" {
                    current_manufacturer = get_attr_str(e, b"name").unwrap_or_default();
                    continue;
                }

                if tag.as_ref() == b"configurations" {
                    skip_section = true;
                    continue;
                }

                if skip_section || !in_correct_db {
                    continue;
                }

                if tag.as_ref() == b"ic" {
                    let raw_name = match get_attr_str(e, b"name") {
                        Some(n) => n,
                        None => continue,
                    };

                    // Check if any comma-separated name matches (case-insensitive)
                    let matched_name = raw_name
                        .split(',')
                        .map(|s| s.trim())
                        .find(|s| s.eq_ignore_ascii_case(search));

                    if let Some(matched) = matched_name {
                        // Filter by programmer model using pin_map flags
                        if !is_logic && !device_matches_model(e, model) {
                            continue;
                        }

                        if let Some(dev) = build_device(
                            e,
                            matched,
                            &current_manufacturer,
                            model,
                            is_logic,
                            configs,
                        )? {
                            result = Some(dev);
                            break;
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                if e.name().as_ref() == b"configurations" {
                    skip_section = false;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(MiniproError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    Ok(result)
}

fn device_matches_model(e: &BytesStart, model: ProgrammerModel) -> bool {
    // For INFOIC2PLUS databases, the pin_map field has device-support flags.
    let pin_map = match get_attr_u32(e, b"pin_map") {
        Some(v) => v,
        None => return true, // if absent, assume compatible
    };

    let device_flags = pin_map & DEVICE_MASK;

    // If no flag is set, the entry is compatible with all INFOIC2PLUS programmers
    if device_flags == 0 {
        return true;
    }

    match model {
        ProgrammerModel::Tl866iiPlus => (device_flags & TL866II_FLAG) != 0,
        ProgrammerModel::T48 => (device_flags & T48_FLAG) != 0,
        ProgrammerModel::T56 => (device_flags & T56_FLAG) != 0,
        _ => true,
    }
}

fn build_device(
    e: &BytesStart,
    name: &str,
    manufacturer: &str,
    model: ProgrammerModel,
    is_logic: bool,
    configs: &HashMap<String, ChipConfig>,
) -> Result<Option<Device>> {
    if is_logic {
        return build_logic_device(e, name, manufacturer);
    }

    let chip_type = get_attr_u32(e, b"type").unwrap_or(0);
    let protocol_id_raw = get_attr_u32(e, b"protocol_id").unwrap_or(0);
    let variant = get_attr_u32(e, b"variant").unwrap_or(0);
    let read_buffer_size = get_attr_u32(e, b"read_buffer_size").unwrap_or(0) as u16;
    let write_buffer_size = get_attr_u32(e, b"write_buffer_size").unwrap_or(0) as u16;
    let mut code_memory_size = get_attr_u32(e, b"code_memory_size").unwrap_or(0);
    let data_memory_size = get_attr_u32(e, b"data_memory_size").unwrap_or(0);
    let mut data_memory2_size = get_attr_u32(e, b"data_memory2_size").unwrap_or(0);
    let page_size = get_attr_u32(e, b"page_size").unwrap_or(0);
    let mut pages_per_block = get_attr_u32(e, b"pages_per_block").unwrap_or(0);
    let chip_id = get_attr_u32(e, b"chip_id").unwrap_or(0);
    let voltages_raw = get_attr_u32(e, b"voltages").unwrap_or(0);
    let pulse_delay = get_attr_u32(e, b"pulse_delay").unwrap_or(0);
    let flags_raw = get_attr_u32(e, b"flags").unwrap_or(0);
    let chip_info = get_attr_u32(e, b"chip_info").unwrap_or(0);
    let pin_map_raw = get_attr_u32(e, b"pin_map").unwrap_or(0);
    let package_raw = get_attr_u32(e, b"package_details").unwrap_or(0);
    let blank_value = get_attr_u32(e, b"blank_value").unwrap_or(0xff) as u16;

    let voltages = Voltages::from_raw(voltages_raw);
    let mut flags = DeviceFlags::from_raw(flags_raw, chip_info, voltages_raw);
    let package = PackageDetails::from_raw(package_raw);

    let protocol_id = protocol_id_raw as u8;
    if protocol_id_raw & 0x8000_0000 != 0 {
        flags.custom_protocol = true;
    }

    // Bit-bang PROMs are read-only by design — fuse blowing needs current
    // pulses this hardware family can't generate (upstream database.c sets
    // MP_READ_ONLY for custom_protocol + CP_PROM the same way).
    if flags.custom_protocol && protocol_id == crate::prom::CP_PROM {
        flags.prog_support = crate::device::MP_READ_ONLY;
    }

    // XGecu SPI-NAND geometry fix-up (ported from upstream database.c):
    // packed entries leave code_memory_size == 0 and stash the block
    // count in page_size, vendor flags in the top byte of
    // pages_per_block (real count in the low 24 bits), and page + spare
    // in write_buffer_size.  data_memory2_size is a packed leftover that
    // would read as a spurious "user" section.  INFOIC (TL866A/CS)
    // entries are excluded, matching upstream.
    const IC2_ALG_NAND: u8 = 0x2d;
    if !matches!(model, ProgrammerModel::Tl866a | ProgrammerModel::Tl866cs)
        && protocol_id == IC2_ALG_NAND
        && code_memory_size == 0
        && pages_per_block & 0xff00_0000 != 0
    {
        code_memory_size = (page_size as u64
            * (pages_per_block & 0x00ff_ffff) as u64
            * write_buffer_size as u64) as u32;
        pages_per_block &= 0x00ff_ffff;
        data_memory2_size = 0;
    }

    // Apply can_adjust_clock / can_adjust_address per programmer model
    const IC2_ALG_SPI25F_1: u8 = 0x03;
    const IC2_ALG_SPI25F_2: u8 = 0x0f;
    const IC2_ALG_AT45D: u8 = 0x04;
    const IC2_ALG_IIC24C: u8 = 0x01;

    match model {
        ProgrammerModel::T48 | ProgrammerModel::T56 | ProgrammerModel::T76 => {
            if matches!(
                protocol_id,
                IC2_ALG_SPI25F_1 | IC2_ALG_SPI25F_2 | IC2_ALG_AT45D
            ) {
                flags.can_adjust_clock = true;
            }
            if model == ProgrammerModel::T76 && protocol_id == IC2_ALG_IIC24C {
                flags.can_adjust_address = true;
            }
        }
        _ => {}
    }

    // Programmer-specific flags from pin_map field
    let tl866_only = (pin_map_raw & TL866II_FLAG) != 0;
    let t48_only = (pin_map_raw & T48_FLAG) != 0;
    let t56_only = (pin_map_raw & T56_FLAG) != 0;

    let chip_id_bytes_count = id_bytes_count(chip_id);

    // compare_mask and chip-ID revision-bits count from chip_info
    // (PIC families)
    let (compare_mask, chip_id_rev_bits) = compare_mask_for(chip_info);

    // Code-word compare width: only PIC baseline (0x84) and midrange
    // (0x83) cores have code words narrower than the 16-bit storage cell
    // (12/14 bits); their compare_mask carries the real width. Everything
    // else compares the full word — including other word-organised devices
    // whose default compare_mask (0x00ff) is a per-byte fuse mask, not a
    // word width.
    let word_compare_mask = if flags.data_org == DataOrg::Words && matches!(chip_info, 0x83 | 0x84)
    {
        compare_mask
    } else {
        0xffff
    };

    // Config lookup
    let config = if let Some(cfg_name) = get_attr_str(e, b"config") {
        if cfg_name.eq_ignore_ascii_case("null") {
            None
        } else {
            configs.get(&cfg_name).cloned()
        }
    } else {
        None
    };

    // SPI clock / I2C address defaults
    const DEFAULT_T48_SPI_CLOCK: u8 = 0x01;
    const DEFAULT_T56_SPI_CLOCK: u8 = 0x01;
    const DEFAULT_T76_SPI_CLOCK_1: u8 = 0x02;
    #[allow(dead_code)]
    const DEFAULT_T76_SPI_CLOCK_2: u8 = 0x01;
    const DEFAULT_24C_ADDRESS: u8 = 0xA0;

    let spi_clock = match model {
        ProgrammerModel::T48 => DEFAULT_T48_SPI_CLOCK,
        ProgrammerModel::T56 => DEFAULT_T56_SPI_CLOCK,
        ProgrammerModel::T76 => DEFAULT_T76_SPI_CLOCK_1,
        _ => 0,
    };
    let i2c_address = if model == ProgrammerModel::T76 {
        DEFAULT_24C_ADDRESS
    } else {
        0
    };

    Ok(Some(Device {
        name: name.to_string(),
        manufacturer: manufacturer.to_string(),
        chip_type,
        protocol_id,
        variant,
        read_buffer_size,
        write_buffer_size,
        code_memory_size,
        data_memory_size,
        data_memory2_size,
        page_size,
        pages_per_block,
        chip_id,
        chip_id_bytes_count,
        voltages,
        pulse_delay,
        flags,
        chip_info,
        pin_map: pin_map_raw,
        compare_mask,
        chip_id_rev_bits,
        word_compare_mask,
        blank_value,
        package_details: package,
        config,
        vectors: None,
        vector_count: 0,
        tl866_only,
        t48_only,
        t56_only,
        spi_clock,
        i2c_address,
        ovc_level: 0,
        algorithm: None,
        custom: is_user_entry(e),
    }))
}

fn build_logic_device(e: &BytesStart, name: &str, manufacturer: &str) -> Result<Option<Device>> {
    let voltage_str = match get_attr_str(e, b"voltage") {
        Some(v) => v,
        None => return Ok(None),
    };
    let pin_count = get_attr_u32(e, b"pins").unwrap_or(0) as u8;

    // Map the voltage attribute (e.g. "5V") to a firmware VCC code.
    // lookup_voltage strips the trailing 'V'; unknown voltages are an error
    // rather than silently testing at 5 V (upstream skips such devices).
    let vcc = crate::device::lookup_voltage(crate::device::LOGIC_VCC_VOLTAGES, &voltage_str)
        .ok_or_else(|| {
            MiniproError::Xml(format!(
                "logic IC '{name}' has unknown voltage '{voltage_str}'; valid values: {}",
                crate::device::voltage_table_names(crate::device::LOGIC_VCC_VOLTAGES)
            ))
        })?;

    let package = PackageDetails {
        pin_count,
        ..Default::default()
    };

    let mut device = Device {
        name: name.to_string(),
        manufacturer: manufacturer.to_string(),
        chip_type: 0x05, // MP_LOGIC
        protocol_id: 0,
        variant: 0,
        read_buffer_size: 0,
        write_buffer_size: 0,
        code_memory_size: 0,
        data_memory_size: 0,
        data_memory2_size: 0,
        page_size: 0,
        pages_per_block: 0,
        chip_id: 0,
        chip_id_bytes_count: 0,
        voltages: crate::device::Voltages {
            vcc,
            ..Default::default()
        },
        pulse_delay: 0,
        flags: crate::device::DeviceFlags::default(),
        chip_info: 0,
        pin_map: 0,
        compare_mask: 0xff,
        chip_id_rev_bits: 0,
        word_compare_mask: 0xffff,
        blank_value: 0xff,
        package_details: package,
        config: None,
        vectors: None,
        vector_count: 0,
        tl866_only: false,
        t48_only: false,
        t56_only: false,
        spi_clock: 0,
        i2c_address: 0,
        ovc_level: 0,
        algorithm: None,
        custom: is_user_entry(e),
    };

    // Logic vectors will be loaded separately when executing the test
    let _ = &mut device;
    Ok(Some(device))
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// True when the `<ic>` element carries the overlay merge's provenance
/// marker (`x-user="1"`) — i.e. the entry came from the user's
/// `custom-*.xml` overlay rather than the vendor/bundled database.
fn is_user_entry(e: &BytesStart) -> bool {
    get_attr_str(e, b"x-user").is_some()
}

fn get_attr_str(e: &BytesStart, key: &[u8]) -> Option<String> {
    e.attributes()
        .filter_map(|a| a.ok())
        .find(|a| a.key.as_ref() == key)
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(|v| v.into_owned())
}

fn get_attr_u32(e: &BytesStart, key: &[u8]) -> Option<u32> {
    let s = get_attr_str(e, key)?;
    if s.starts_with("0x") || s.starts_with("0X") {
        u32::from_str_radix(&s[2..], 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

fn id_bytes_count(chip_id: u32) -> u8 {
    if chip_id == 0 {
        return 0;
    }
    let masks = [0xff_u32, 0xff00, 0xff_0000, 0xff00_0000];
    for (i, &m) in masks.iter().enumerate().rev() {
        if chip_id & m != 0 {
            return (i + 1) as u8;
        }
    }
    0
}

/// Normalize a chip ID by removing trailing zero bytes.
///
/// The firmware SPI autodetect always returns 3 bytes big-endian (e.g.
/// `0x9D7C00`), but the database may store a shorter ID (e.g. `0x00009D7C`
/// — 2 significant bytes). This function shifts right until the least
/// significant byte is non-zero, so the significant bytes align for
/// comparison:
///   `0x9D7C00` → `0x9D7C`
///   `0x00009D7C` → `0x9D7C`
///   `0xEF4014` → `0xEF4014` (no trailing zeros, unchanged)
fn normalize_chip_id(chip_id: u32) -> u32 {
    let mut id = chip_id;
    while id != 0 && id & 0xff == 0 {
        id >>= 8;
    }
    id
}

/// Returns `(compare_mask, rev_bits)` for PIC-family chip_info values.
fn compare_mask_for(chip_info: u32) -> (u16, u8) {
    const PIC_12: u32 = 0x84;
    const PIC_14: u32 = 0x83;
    const PIC18F: u32 = 0x82;
    const PIC18J: u32 = 0x85;
    match chip_info {
        PIC_12 => (0x0fff, 0),
        PIC_14 => (0x3fff, 5),
        PIC18F => (0xffff, 4),
        PIC18J => (0xffff, 5),
        _ => (0x00ff, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The embedded .gz copies must match the authoritative data/*.xml.
    /// Skips silently when the repo `data/` dir isn't present (published
    /// package).
    #[cfg(feature = "bundled-db")]
    #[test]
    fn embedded_matches_data_xml() {
        for (gz, name) in [
            (
                include_bytes!("../embedded/infoic.xml.gz") as &[u8],
                "infoic.xml",
            ),
            (
                include_bytes!("../embedded/logicic.xml.gz") as &[u8],
                "logicic.xml",
            ),
        ] {
            let disk = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../data")
                .join(name);
            if !disk.exists() {
                continue;
            }
            let mut unpacked = String::new();
            flate2::read::GzDecoder::new(gz)
                .read_to_string(&mut unpacked)
                .unwrap();
            assert_eq!(
                unpacked,
                std::fs::read_to_string(&disk).unwrap(),
                "embedded {name}.gz is stale — regenerate crates/minipro-core/embedded/"
            );
        }
    }

    const LOGICIC_FIXTURE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<logicic>
  <database type="LOGIC">
    <manufacturer name="Logic Ic">
      <ic name="7404" type="5" voltage="5V" pins="14">
        <vector id="00"> 0 H 0 H 0 H G H 0 H 0 H 0 V </vector>
        <vector id="01"> 1 L 1 L 1 L G L 1 L 1 L 1 V </vector>
      </ic>
      <ic name="74HC00" type="5" voltage="3.3V" pins="14">
        <vector id="00"> 0 H 0 H 0 H G H 0 H 0 H 0 V </vector>
      </ic>
      <ic name="BADIC" type="5" voltage="6V" pins="14">
        <vector id="00"> 0 H 0 H 0 H G H 0 H 0 H 0 V </vector>
      </ic>
    </manufacturer>
  </database>
</logicic>
"#;

    fn fixture_paths(xml: &str) -> DatabasePaths {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("minipro-rs-test-{}-{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        let logicic = dir.join("logicic.xml");
        std::fs::write(&logicic, xml).unwrap();
        // Create an empty infoic.xml so that find_device's fallback search
        // doesn't fail with a file-not-found error (which on Linux gets
        // misclassified as a USB error via nusb::Error's From<io::Error>).
        let infoic = dir.join("infoic.xml");
        std::fs::write(
            &infoic,
            r#"<?xml version="1.0" encoding="utf-8"?>
<infoic>
</infoic>
"#,
        )
        .unwrap();
        DatabasePaths {
            infoic: DbSource::Path(infoic),
            logicic: DbSource::Path(logicic),
            algorithms: None,
        }
    }

    #[test]
    fn test_logic_voltage_attribute_parsing() {
        let paths = fixture_paths(LOGICIC_FIXTURE);
        // "5V" → 0x00 (trailing 'V' stripped)
        let dev = find_device(&paths, "7404", ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.voltages.vcc, 0x00);
        assert_eq!(dev.chip_type, crate::device::ChipType::Logic as u32);
        assert_eq!(dev.vector_count, 2);
        // "3.3V" → 0x01 (previously fell through to the 5 V default)
        let dev = find_device(&paths, "74HC00", ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.voltages.vcc, 0x01);
    }

    #[test]
    fn test_logic_voltage_unknown_is_error() {
        let paths = fixture_paths(LOGICIC_FIXTURE);
        let err = find_device(&paths, "BADIC", ProgrammerModel::Tl866iiPlus).unwrap_err();
        assert!(
            err.to_string().contains("unknown voltage '6V'"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn parse_logic_device_xml_reads_ephemeral_editor_fragment() {
        // `test_logic_vectors` builds this rootless in-memory fragment for
        // editor-held rows; it must parse exactly like a logicic.xml entry.
        let xml = concat!(
            "<database type=\"LOGIC\"><manufacturer name=\"Editor\">",
            "<ic name=\"EditorVectors\" type=\"5\" voltage=\"3.3V\" pins=\"14\">",
            "<vector id=\"00\">0 H 0 H 0 H G H 0 H 0 H 0 V</vector>",
            "</ic></manufacturer></database>"
        );
        let dev = parse_logic_device_xml(xml, "EditorVectors", ProgrammerModel::T48)
            .unwrap()
            .expect("ephemeral editor entry should parse");
        assert_eq!(dev.chip_type, crate::device::ChipType::Logic as u32);
        assert_eq!(dev.voltages.vcc, 0x01);
        assert_eq!(dev.vector_count, 1);
        assert_eq!(dev.vectors.as_ref().map(Vec::len), Some(14));
    }

    // ── find_devices_by_chip_id tests ──────────────────────────────────────

    const INFOIC_CHIPID_FIXTURE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="Winbond">
      <ic name="W25Q80" type="0" protocol_id="3" variant="0" chip_id="0xef4014"
         package_details="0x08000000" voltages="0x0" />
      <ic name="W25Q16" type="0" protocol_id="3" variant="0" chip_id="0xef4015"
         package_details="0x08000000" voltages="0x0" />
      <ic name="W25Q128,W25Q128JV" type="0" protocol_id="3" variant="0" chip_id="0xef4018"
         package_details="0x10000000" voltages="0x0" />
    </manufacturer>
    <manufacturer name="Macronix">
      <ic name="MX25L8005" type="0" protocol_id="3" variant="0" chip_id="0xc22014"
         package_details="0x08000000" voltages="0x0" />
    </manufacturer>
    <manufacturer name="ISSI">
      <!-- 2-byte chip_id stored as 0x00009D7C (zero-padded high bytes).
           Firmware autodetect returns 3-byte 0x9D7C00.
           normalize_chip_id() aligns them: 0x9D7C == 0x9D7C -->
      <ic name="PM25LV010" type="0" protocol_id="3" variant="0" chip_id="0x00009d7c"
         package_details="0x08000000" voltages="0x0" />
    </manufacturer>
    <manufacturer name="NoID">
      <ic name="NOCHEAP" type="0" protocol_id="3" variant="0" chip_id="0x0"
         package_details="0x08000000" voltages="0x0" />
    </manufacturer>
    <manufacturer name="Microchip">
      <!-- PIC12F629: chip_info 0x83 (14-bit core) → compare_mask 0x3fff,
           5 silicon-revision bits in the devid word's low end, and
           word-organised code memory (flags bit 0x2000) so padding bits
           above the 14-bit word are excluded from verify/blank compares. -->
      <ic name="PIC12F629" type="2" protocol_id="24" variant="0" chip_id="0x00000f80"
         flags="0x01102330" chip_info="0x0083" package_details="0x08000000"
         voltages="0x0" />
    </manufacturer>
  </database>
  <database type="INFOIC">
    <manufacturer name="Winbond">
      <ic name="W25Q80A" type="0" protocol_id="3" variant="0" chip_id="0xef4014"
         package_details="0x08000000" voltages="0x0" />
    </manufacturer>
  </database>
  <database type="INFOICT76">
    <manufacturer name="Winbond">
      <ic name="W25Q80T76" type="0" protocol_id="3" variant="0" chip_id="0xef4014"
         package_details="0x08000000" voltages="0x0" />
    </manufacturer>
  </database>
</infoic>
"#;

    fn infoic_fixture_paths(xml: &str) -> DatabasePaths {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "minipro-rs-infoic-test-{}-{}",
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let infoic = dir.join("infoic.xml");
        std::fs::write(&infoic, xml).unwrap();
        let logicic = dir.join("logicic.xml");
        std::fs::write(&logicic, r#"<logicic></logicic>"#).unwrap();
        DatabasePaths {
            infoic: DbSource::Path(infoic),
            logicic: DbSource::Path(logicic),
            algorithms: None,
        }
    }

    fn chipid_fixture_paths() -> DatabasePaths {
        infoic_fixture_paths(INFOIC_CHIPID_FIXTURE)
    }

    #[test]
    fn test_find_by_chip_id_basic_match() {
        let paths = chipid_fixture_paths();
        // W25Q80 has chip_id 0xef4014, 8-pin
        let matches =
            find_devices_by_chip_id(&paths, 0xef4014, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "W25Q80");
        assert_eq!(matches[0].manufacturer, "Winbond");
    }

    #[test]
    fn test_find_by_chip_id_comma_separated_names() {
        let paths = chipid_fixture_paths();
        // W25Q128,W25Q128JV has chip_id 0xef4018, 16-pin
        let matches =
            find_devices_by_chip_id(&paths, 0xef4018, 16, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 2);
        let names: Vec<&str> = matches.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"W25Q128"));
        assert!(names.contains(&"W25Q128JV"));
    }

    #[test]
    fn test_pic_chip_info_populates_rev_bits() {
        // PIC 14-bit core (chip_info 0x83): the devid word carries a
        // silicon-revision field in bits [4:0] — the count must reach the
        // Device so chip-ID comparison can mask it (previously discarded).
        let paths = chipid_fixture_paths();
        let dev = find_device(&paths, "PIC12F629", ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.compare_mask, 0x3fff);
        assert_eq!(dev.chip_id_rev_bits, 5);
        // Non-PIC entries have no revision field.
        let dev = find_device(&paths, "W25Q80", ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.chip_id_rev_bits, 0);
    }

    #[test]
    fn test_pic_word_compare_mask() {
        // Word-organised PIC baseline/midrange (chip_info 0x84/0x83) get a
        // sub-16-bit code-word mask; everything else compares full-width.
        let paths = chipid_fixture_paths();
        let dev = find_device(&paths, "PIC12F629", ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.flags.data_org, DataOrg::Words);
        assert_eq!(dev.word_compare_mask, 0x3fff);
        // W25Q80 has no word-org flag → full-width compare.
        let dev = find_device(&paths, "W25Q80", ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(dev.word_compare_mask, 0xffff);
    }

    #[test]
    fn test_find_by_chip_id_pin_count_filter() {
        let paths = chipid_fixture_paths();
        // W25Q128 has 16-pin package; searching with 8-pin should not match
        let matches =
            find_devices_by_chip_id(&paths, 0xef4018, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 0);
    }

    #[test]
    fn test_find_by_chip_id_wildcard_pin_count() {
        let paths = chipid_fixture_paths();
        // pin_count=0 means wildcard — should match regardless of package
        let matches =
            find_devices_by_chip_id(&paths, 0xef4018, 0, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 2); // W25Q128 + W25Q128JV
    }

    #[test]
    fn test_find_by_chip_id_no_match() {
        let paths = chipid_fixture_paths();
        let matches =
            find_devices_by_chip_id(&paths, 0xdeadbeef, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 0);
    }

    #[test]
    fn test_list_manufacturer_group_names_dedupes_case_insensitively() {
        let xml = r#"<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="AMD"><ic name="A"/></manufacturer>
    <manufacturer name="XMC"><ic name="B"/></manufacturer>
  </database>
  <database type="INFOICT76">
    <manufacturer name="amd"><ic name="C"/></manufacturer>
    <manufacturer name="STMicroelectronics"><ic name="D"/></manufacturer>
  </database>
</infoic>"#;
        let names = list_manufacturer_group_names(xml).unwrap();
        assert_eq!(names, vec!["AMD", "XMC", "STMicroelectronics"]);
    }

    #[test]
    fn test_abbreviate_with_home_substitutes_prefix() {
        let home = std::path::Path::new(if cfg!(windows) {
            "C:\\Users\\someone"
        } else {
            "/home/someone"
        });
        let sep = std::path::MAIN_SEPARATOR;
        let nested = home
            .join("appdata")
            .join("minipro-rs")
            .join("custom-infoic.xml");
        assert_eq!(
            abbreviate_with_home(&nested, home),
            Some(format!(
                "~{sep}appdata{sep}minipro-rs{sep}custom-infoic.xml"
            ))
        );
        // Exact home path abbreviates to bare tilde.
        assert_eq!(abbreviate_with_home(home, home), Some("~".to_string()));
        // Paths outside home yield no substitution.
        let outside = if cfg!(windows) {
            std::path::Path::new("D:\\data\\custom-infoic.xml")
        } else {
            std::path::Path::new("/opt/data/custom-infoic.xml")
        };
        assert_eq!(abbreviate_with_home(outside, home), None);
        // A path merely sharing a string prefix is not under home.
        let sibling = if cfg!(windows) {
            std::path::Path::new("C:\\Users\\someone-else\\x")
        } else {
            std::path::Path::new("/home/someone-else/x")
        };
        assert_eq!(abbreviate_with_home(sibling, home), None);
    }

    #[test]
    fn test_find_by_chip_id_zero_target() {
        let paths = chipid_fixture_paths();
        // Searching for chip_id=0 should return nothing (early return)
        let matches = find_devices_by_chip_id(&paths, 0, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 0);
    }

    #[test]
    fn test_find_by_chip_id_skips_zero_chip_id_entries() {
        let paths = chipid_fixture_paths();
        // NOCHEAP has chip_id=0 — should never match even if target is 0
        // (already covered by test_find_by_chip_id_zero_target, but this
        // documents the intent)
        let matches = find_devices_by_chip_id(&paths, 0, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert!(matches.iter().all(|m| m.name != "NOCHEAP"));
    }

    #[test]
    fn test_find_by_chip_id_model_section_filter() {
        let paths = chipid_fixture_paths();
        // TL866II+ searches INFOIC2PLUS section — should NOT see W25Q80A (INFOIC) or W25Q80T76 (INFOICT76)
        let matches =
            find_devices_by_chip_id(&paths, 0xef4014, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert!(matches.iter().all(|m| m.name != "W25Q80A"));
        assert!(matches.iter().all(|m| m.name != "W25Q80T76"));

        // TL866A searches INFOIC section — should see W25Q80A but not W25Q80
        let matches =
            find_devices_by_chip_id(&paths, 0xef4014, 8, ProgrammerModel::Tl866a).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "W25Q80A");

        // T76 searches INFOICT76 section — should see W25Q80T76
        let matches = find_devices_by_chip_id(&paths, 0xef4014, 8, ProgrammerModel::T76).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "W25Q80T76");
    }

    #[test]
    fn test_find_by_chip_id_multiple_manufacturers() {
        let paths = chipid_fixture_paths();
        // Different manufacturers, different chip_ids — verify manufacturer is tracked
        let matches =
            find_devices_by_chip_id(&paths, 0xc22014, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "MX25L8005");
        assert_eq!(matches[0].manufacturer, "Macronix");
    }

    #[test]
    fn test_find_by_chip_id_byte_alignment() {
        let paths = chipid_fixture_paths();
        // PM25LV010 has chip_id 0x00009D7C (2 bytes) in the database.
        // Firmware autodetect returns 0x9D7C00 (3 bytes).
        // normalize_chip_id aligns them: 0x9D7C == 0x9D7C.
        let matches =
            find_devices_by_chip_id(&paths, 0x9D7C00, 8, ProgrammerModel::Tl866iiPlus).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "PM25LV010");
        assert_eq!(matches[0].manufacturer, "ISSI");
    }

    // ── chip_id_mismatch_note tests ─────────────────────────────────────────

    #[test]
    fn test_mismatch_note_names_matching_devices() {
        let paths = chipid_fixture_paths();
        let note = chip_id_mismatch_note(&paths, 0xef4014, 8, ProgrammerModel::Tl866iiPlus)
            .expect("note for a real ID");
        assert!(note.contains("0x00ef4014"), "note shows read ID: {note}");
        assert!(note.contains("W25Q80"), "note names the match: {note}");
        assert!(
            note.contains("select the matching device"),
            "note is actionable: {note}"
        );
        let info = chip_id_mismatch_info(&paths, 0xef4014, 8, ProgrammerModel::Tl866iiPlus)
            .expect("structured note");
        assert!(info.has_matches);
        assert!(!info.unresponsive);
    }

    #[test]
    fn test_mismatch_note_wildcard_pin_fallback() {
        let paths = chipid_fixture_paths();
        // PIC12F629 fixture is 8-pin; asking for pin_count=40 misses it under
        // the exact filter, so the wildcard retry must find it — same die
        // ships in multiple packages under one chip ID.
        let note = chip_id_mismatch_note(&paths, 0x00000f80, 40, ProgrammerModel::Tl866iiPlus)
            .expect("note for a real ID");
        assert!(
            note.contains("PIC12F629"),
            "wildcard retry found the part: {note}"
        );
    }

    #[test]
    fn test_mismatch_note_no_database_match() {
        let paths = chipid_fixture_paths();
        let note = chip_id_mismatch_note(&paths, 0xdeadbe, 8, ProgrammerModel::Tl866iiPlus)
            .expect("note for an unknown ID");
        assert!(note.contains("no database device matches"), "{note}");
        let info = chip_id_mismatch_info(&paths, 0xdeadbe, 8, ProgrammerModel::Tl866iiPlus)
            .expect("structured note");
        assert!(!info.has_matches);
        assert!(!info.unresponsive);
    }

    #[test]
    fn test_mismatch_note_unresponsive_ids() {
        let paths = chipid_fixture_paths();
        for id in [0x0, 0xff, 0xffff, 0xffffff, 0xffffffff] {
            let note = chip_id_mismatch_note(&paths, id, 8, ProgrammerModel::Tl866iiPlus)
                .expect("note for stuck ID");
            assert!(note.contains("did not answer"), "id {id:#x}: {note}");
            let info = chip_id_mismatch_info(&paths, id, 8, ProgrammerModel::Tl866iiPlus)
                .expect("structured note");
            assert!(!info.has_matches);
            assert!(info.unresponsive);
        }
    }

    #[test]
    fn test_mismatch_note_caps_long_lists() {
        // Eight same-ID entries in INFOIC2PLUS — the note must cap at 6
        // shown names and report the remainder as "+2 more".
        const MANY_FIXTURE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="M">
      <ic name="A1" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A2" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A3" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A4" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A5" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A6" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A7" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
      <ic name="A8" type="0" protocol_id="1" variant="0" chip_id="0xaabb"
         package_details="0x08000000" voltages="0x0" />
    </manufacturer>
  </database>
</infoic>
"#;
        let paths = infoic_fixture_paths(MANY_FIXTURE);
        let note = chip_id_mismatch_note(&paths, 0xaabb, 8, ProgrammerModel::Tl866iiPlus)
            .expect("note for matching ID");
        assert!(
            note.contains("+2 more"),
            "cap reports the remainder: {note}"
        );
        assert!(!note.contains("A7"), "only 6 names are listed: {note}");
    }

    // ── list_devices_by_model tests ────────────────────────────────────────

    const INFOIC_MODELS_FIXTURE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<infoic>
  <database type="INFOIC">
    <manufacturer name="Microchip">
      <ic name="PIC16F628A" type="0" protocol_id="1" variant="0"
         package_details="0x12000000" voltages="0x0" />
    </manufacturer>
  </database>
  <database type="INFOIC2PLUS">
    <manufacturer name="Microchip">
      <ic name="PIC16F628A@DIP18,PIC16F628A@SOIC18" type="0" protocol_id="1"
         variant="0" pin_map="0x60000000"
         package_details="0x12000000" voltages="0x0" />
      <ic name="PIC16F877A@DIP40" type="0" protocol_id="1" variant="0"
         pin_map="0x20000000" package_details="0x28000000" voltages="0x0" />
    </manufacturer>
  </database>
  <database type="INFOICT76">
    <manufacturer name="Microchip">
      <ic name="PIC16F628A@DIP18,PIC16F628A@SOIC18,PIC16F628A@SSOP20"
         type="0" protocol_id="1" variant="0"
         package_details="0x12000000" voltages="0x0" />
    </manufacturer>
  </database>
</infoic>
"#;

    fn models_fixture_paths() -> DatabasePaths {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "minipro-rs-models-test-{}-{}",
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let infoic = dir.join("infoic.xml");
        std::fs::write(&infoic, INFOIC_MODELS_FIXTURE).unwrap();
        let logicic = dir.join("logicic.xml");
        std::fs::write(&logicic, LOGICIC_FIXTURE).unwrap();
        DatabasePaths {
            infoic: DbSource::Path(infoic),
            logicic: DbSource::Path(logicic),
            algorithms: None,
        }
    }

    #[test]
    fn test_list_devices_by_model() {
        let paths = models_fixture_paths();
        let by_model = list_devices_by_model(&paths).unwrap();
        let names = |m: ProgrammerModel| -> std::collections::HashSet<String> {
            by_model[&m].iter().map(|i| i.name.clone()).collect()
        };

        // INFOIC section — bare name under TL866A and TL866CS only.
        let a = names(ProgrammerModel::Tl866a);
        assert!(a.contains("PIC16F628A"));
        assert!(!a.contains("PIC16F628A@DIP18"));
        assert_eq!(names(ProgrammerModel::Tl866cs), a);

        // INFOICT76 — comma-joined aliases each become a name.
        let t76 = names(ProgrammerModel::T76);
        assert!(t76.contains("PIC16F628A@DIP18"));
        assert!(t76.contains("PIC16F628A@SOIC18"));
        assert!(t76.contains("PIC16F628A@SSOP20"));
        assert!(!t76.contains("PIC16F628A"));

        // INFOIC2PLUS pin_map flags — 0x60000000 = TL866II+|T48 (not T56),
        // 0x20000000 = TL866II+ only.
        let ii = names(ProgrammerModel::Tl866iiPlus);
        let t48 = names(ProgrammerModel::T48);
        let t56 = names(ProgrammerModel::T56);
        assert!(ii.contains("PIC16F628A@DIP18"));
        assert!(t48.contains("PIC16F628A@DIP18"));
        assert!(!t56.contains("PIC16F628A@DIP18"));
        assert!(ii.contains("PIC16F877A@DIP40"));
        assert!(!t48.contains("PIC16F877A@DIP40"));

        // Logic ICs are shared — present under every model.
        for m in [
            ProgrammerModel::Tl866a,
            ProgrammerModel::Tl866cs,
            ProgrammerModel::Tl866iiPlus,
            ProgrammerModel::T48,
            ProgrammerModel::T56,
            ProgrammerModel::T76,
        ] {
            assert!(names(m).contains("74HC00"), "74HC00 missing for {m}");
        }
    }

    #[test]
    fn test_unsupported_device_hint() {
        let paths = models_fixture_paths();
        let err =
            |name: &str, m: ProgrammerModel| find_device(&paths, name, m).unwrap_err().to_string();

        // Bare name exists for TL866A/CS; T48 resolves the @ variants —
        // the message must say the chip IS supported, not "not supported".
        let msg = err("PIC16F628A", ProgrammerModel::T48);
        assert_eq!(
            msg,
            "'PIC16F628A' is supported by T48 — select the package variant \
             matching your chip: PIC16F628A@DIP18, PIC16F628A@SOIC18"
        );

        // T56 has no resolvable variant (2PLUS flags are II+|T48) — honest
        // model list: INFOIC section, both 2PLUS supporters, and T76.
        let msg = err("PIC16F628A", ProgrammerModel::T56);
        assert_eq!(
            msg,
            "'PIC16F628A' is not supported by T56; the PIC16F628A device \
             exists for TL866A / TL866CS, TL866II+, T48, T76"
        );

        // Only a II+-flagged variant exists — T48 gets the supporters list,
        // not the misleading hard-coded model list.
        let msg = err("PIC16F877A", ProgrammerModel::T48);
        assert_eq!(
            msg,
            "'PIC16F877A' is not supported by T48; the PIC16F877A device \
             exists for TL866II+"
        );

        // Unknown name — unchanged fallback.
        let msg = err("NOSUCHCHIP", ProgrammerModel::T48);
        assert_eq!(msg, "Device 'NOSUCHCHIP' not found in the chip database");
    }

    // ── SPI-NAND geometry fix-up ───────────────────────────────────────

    const NAND_GEOMETRY_FIXTURE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<infoic>
  <database type="INFOIC2PLUS">
    <manufacturer name="GigaDevice">
      <!-- Packed SPI-NAND — mirrors real GD5F1GQ5UExxG fields. -->
      <ic name="NANDPACKED" type="6" protocol_id="0x2d" variant="0xd540"
         chip_id="0x0000c851" voltages="0x80008"
         read_buffer_size="0x2200" write_buffer_size="0x880"
         code_memory_size="0x00" data_memory_size="0x00"
         data_memory2_size="0x04" page_size="0x0400"
         pages_per_block="0x80000040"
         package_details="0x08000000" />
      <!-- Properly-sized NAND — must be left untouched. -->
      <ic name="NANDSIZED" type="6" protocol_id="0x2d" variant="0"
         chip_id="0x0" voltages="0x0"
         write_buffer_size="0x840" code_memory_size="0x8400000"
         page_size="0x800" pages_per_block="0x40"
         package_details="0x08000000" />
    </manufacturer>
  </database>
  <database type="INFOIC">
    <manufacturer name="GigaDevice">
      <!-- Same packing in the TL866A/CS section — upstream excludes INFOIC. -->
      <ic name="NANDPACKED" type="6" protocol_id="0x2d" variant="0xd540"
         chip_id="0x0000c851" voltages="0x80008"
         read_buffer_size="0x2200" write_buffer_size="0x880"
         code_memory_size="0x00" data_memory_size="0x00"
         data_memory2_size="0x04" page_size="0x0400"
         pages_per_block="0x80000040"
         package_details="0x08000000" />
    </manufacturer>
  </database>
</infoic>
"#;

    #[test]
    fn test_spi_nand_geometry_fixup() {
        let paths = infoic_fixture_paths(NAND_GEOMETRY_FIXTURE);
        let dev = find_device(&paths, "NANDPACKED", ProgrammerModel::T48).unwrap();
        // 0x400 blocks * 0x40 pages * 0x880 bytes (page+spare) = 0x8800000
        assert_eq!(dev.code_memory_size, 0x880_0000);
        assert_eq!(dev.pages_per_block, 0x40);
        assert_eq!(dev.data_memory2_size, 0);
        // page_size keeps the block count — the begin-transaction
        // prelude needs it verbatim.
        assert_eq!(dev.page_size, 0x400);
    }

    #[test]
    fn test_spi_nand_fixup_skips_infoic_section() {
        let paths = infoic_fixture_paths(NAND_GEOMETRY_FIXTURE);
        // INFOIC (TL866A/CS) is excluded upstream — packed fields pass
        // through unchanged.
        let dev = find_device(&paths, "NANDPACKED", ProgrammerModel::Tl866a).unwrap();
        assert_eq!(dev.code_memory_size, 0);
        assert_eq!(dev.pages_per_block, 0x8000_0040);
        assert_eq!(dev.data_memory2_size, 4);
    }

    #[test]
    fn test_spi_nand_fixup_skips_sized_devices() {
        let paths = infoic_fixture_paths(NAND_GEOMETRY_FIXTURE);
        // A NAND entry with a real code_memory_size is left alone.
        let dev = find_device(&paths, "NANDSIZED", ProgrammerModel::T48).unwrap();
        assert_eq!(dev.code_memory_size, 0x840_0000);
        assert_eq!(dev.pages_per_block, 0x40);
    }
}

/// Validate the user overlay files against the current base databases.
///
/// Returns donor-integrity warnings (missing donors, pin_map drift after
/// vendor database updates) for every custom entry that references a
/// donor. Empty when no overlay exists or everything is consistent.
pub fn validate_overlays(paths: &DatabasePaths) -> Result<Vec<crate::overlay::OverlayWarning>> {
    let mut out = Vec::new();
    for src in [&paths.infoic, &paths.logicic] {
        if let DbSource::WithOverlay { base, overlay } = src {
            if let Ok(overlay_text) = std::fs::read_to_string(overlay) {
                if overlay_text.trim().is_empty() {
                    continue;
                }
                out.extend(crate::overlay::validate_overlay(
                    &base.load()?,
                    &overlay_text,
                ));
            }
        }
    }
    Ok(out)
}

/// Filesystem path of a user overlay file in the per-user data dir,
/// whether or not it exists yet — the write path's target. `None` when
/// no per-user data dir is available on this platform.
pub fn overlay_file_path(filename: &str) -> Option<PathBuf> {
    user_data_dir().map(|d| d.join(filename))
}

#[cfg(test)]
mod overlay_integration_tests {
    use super::*;
    use std::collections::HashMap;

    /// Minimal but schema-realistic INFOIC2PLUS database: pin_map flags in
    /// the maps section are required for `device_matches_model` to pass.
    const BASE: &str = r#"<?xml version="1.0"?>
<infoic version="1.0">
  <database type="INFOIC2PLUS">
    <manufacturer name="WINBOND">
      <ic name="W25Q32BV" type="1" protocol_id="0x03" variant="0x00" read_buffer_size="0x00" write_buffer_size="0x100" code_memory_size="0x00400000" data_memory_size="0x00" data_memory2_size="0x00" chip_id="0xef4016" section_id="0x00" chip_info="0x00" pin_map="0x00" opts="0x00" voltages="0x9310" pulse_delay="0x64" />
    </manufacturer>
  </database>
  <maps>
    <map index="0" t56="1" t76="1" tl866ii="1" t48="1" />
  </maps>
</infoic>"#;

    const OVERLAY: &str = r#"<?xml version="1.0"?>
<infoic>
  <database type="INFOIC2PLUS">
    <custom name="XMC">
      <ic name="XM25QH32B" type="1" protocol_id="0x03" variant="0x00" read_buffer_size="0x00" write_buffer_size="0x100" code_memory_size="0x00400000" data_memory_size="0x00" data_memory2_size="0x00" chip_id="0x000000" section_id="0x00" chip_info="0x00" pin_map="0x00" opts="0x00" voltages="0x9310" pulse_delay="0x64" x-donor="W25Q32BV" />
    </custom>
  </database>
</infoic>"#;

    fn merged() -> String {
        crate::overlay::merge_overlay(BASE, OVERLAY)
    }

    #[test]
    fn custom_entry_parses_with_provenance_and_manufacturer() {
        let xml = merged();
        let dev = parse_ic(
            &xml,
            "XM25QH32B",
            ProgrammerModel::T48,
            false,
            &HashMap::new(),
        )
        .unwrap()
        .expect("custom entry should resolve");
        assert!(dev.custom, "provenance flag must be set");
        assert!(!dev.name.is_empty());
        assert_eq!(
            dev.manufacturer, "XMC",
            "custom group name is the display manufacturer"
        );
    }

    #[test]
    fn base_entry_has_no_provenance_flag() {
        let xml = merged();
        let dev = parse_ic(
            &xml,
            "W25Q32BV",
            ProgrammerModel::T48,
            false,
            &HashMap::new(),
        )
        .unwrap()
        .expect("base entry should resolve");
        assert!(!dev.custom);
        assert_eq!(dev.manufacturer, "WINBOND");
    }

    #[test]
    fn custom_entry_wins_name_collision() {
        // Overlay entry shadowing a base name: first match wins, flagged.
        let shadow = OVERLAY.replace("XM25QH32B", "W25Q32BV");
        let xml = crate::overlay::merge_overlay(BASE, &shadow);
        let dev = parse_ic(
            &xml,
            "W25Q32BV",
            ProgrammerModel::T48,
            false,
            &HashMap::new(),
        )
        .unwrap()
        .expect("shadowed lookup should resolve");
        assert!(dev.custom, "overlay entry must shadow the base entry");
        assert_eq!(dev.manufacturer, "XMC");
    }

    #[test]
    fn shadowed_name_lists_once_and_flagged_custom() {
        // End-to-end through the listing machinery: write the merged text
        // to a temp file, load via DbSource::Path, collect names.
        let shadow = OVERLAY.replace("XM25QH32B", "W25Q32BV");
        let xml = crate::overlay::merge_overlay(BASE, &shadow);
        let dir = std::env::temp_dir().join(format!("mp-overlay-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("infoic.xml");
        std::fs::write(&file, xml).unwrap();

        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        collect_names_for_model(
            &DbSource::Path(file.clone()),
            None,
            ProgrammerModel::T48,
            &mut out,
            &mut seen,
        )
        .unwrap();
        std::fs::remove_file(&file).ok();
        std::fs::remove_dir(&dir).ok();

        let hits: Vec<_> = out.iter().filter(|i| i.name == "W25Q32BV").collect();
        assert_eq!(
            hits.len(),
            1,
            "shadowed base entry must not double-list: {out:?}"
        );
        assert!(hits[0].custom, "the surviving entry is the custom one");
        assert_eq!(hits[0].manufacturer, "XMC");
    }

    #[test]
    fn overlay_source_lists_and_resolves_custom_entry_end_to_end() {
        // This mirrors the exact public paths used by the CLI and TUI:
        // `DbSource::WithOverlay::load` → `list_devices_for_model` for the
        // device list, then `find_device` when the user selects a row.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("mp-overlay-e2e-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let infoic = dir.join("infoic.xml");
        let overlay = dir.join("custom-infoic.xml");
        let logicic = dir.join("logicic.xml");
        std::fs::write(&infoic, BASE).unwrap();
        std::fs::write(&overlay, OVERLAY).unwrap();
        std::fs::write(
            &logicic,
            r#"<?xml version="1.0"?><logicic><database type="LOGIC"></database></logicic>"#,
        )
        .unwrap();

        let paths = DatabasePaths {
            infoic: DbSource::WithOverlay {
                base: Box::new(DbSource::Path(infoic.clone())),
                overlay: overlay.clone(),
            },
            logicic: DbSource::Path(logicic.clone()),
            algorithms: None,
        };

        let items = list_devices_for_model(&paths, Some("XM25"), ProgrammerModel::T48).unwrap();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].name, "XM25QH32B");
        assert!(items[0].custom);

        let dev = find_device(&paths, "XM25QH32B", ProgrammerModel::T48).unwrap();
        assert!(dev.custom);
        assert_eq!(dev.manufacturer, "XMC");

        std::fs::remove_file(&infoic).ok();
        std::fs::remove_file(&overlay).ok();
        std::fs::remove_file(&logicic).ok();
        std::fs::remove_dir(&dir).ok();
    }
}
