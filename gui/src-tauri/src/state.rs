use std::{
    collections::HashSet,
    sync::{atomic::AtomicBool, atomic::Ordering, Arc, Mutex},
};

use minipro_core::{
    database::{list_devices, list_devices_for_model, DatabasePaths, DeviceListItem},
    device::{Device, ProgrammerInfo, ProgrammerModel},
    MiniproHandle,
};

/// Error for op paths that found no USB handle. A simulated connect has
/// no handle by design — name that instead of telling the user to replug
/// a real device.
pub(crate) fn no_programmer_error() -> String {
    match ProgrammerInfo::simulated_from_env() {
        Ok(Some(_)) => "simulated programmer — operations need real hardware".into(),
        _ => "No programmer connected".into(),
    }
}

/// Shared application state managed by Tauri.
pub struct AppState {
    /// The active USB programmer handle, if any.
    pub handle: Mutex<Option<MiniproHandle>>,
    /// Resolved database paths for infoic.xml / logicic.xml / algorithm.xml.
    pub db_paths: Mutex<Option<DatabasePaths>>,
    /// Cached programmer info for the UI status bar.
    pub programmer_info: Mutex<Option<ProgrammerInfo>>,
    /// Currently selected device (set when user picks one from the list).
    pub selected_device: Mutex<Option<Arc<Device>>>,
    /// Guards against concurrent operations.
    pub is_running: AtomicBool,
    /// Pre-loaded list of all device names + manufacturers (loaded once at startup).
    pub all_device_names: Mutex<Vec<DeviceListItem>>,
    /// Lowercase aliases present in the unmerged base database for the same
    /// model scope as `all_device_names`. Used to distinguish genuinely new
    /// custom entries from deliberate overrides of built-in entries.
    pub base_device_names: Mutex<HashSet<String>>,
    /// True when a custom database directory was saved but is no longer
    /// valid (missing or lacks infoic.xml/logicic.xml). The app fell back
    /// to standard search paths; the GUI shows a warning in Settings.
    pub db_dir_invalid: AtomicBool,
    /// Serializes custom-overlay read/prepare/write sequences. Overlay writes
    /// are atomic on disk, but two concurrent edits could otherwise both read
    /// the same starting text and silently discard each other's entries.
    pub custom_overlay_lock: Mutex<()>,
    /// Cancel flag for a running `download_algorithms` call — the core
    /// progress callback observes it and aborts the fetch.
    pub download_cancel: AtomicBool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            handle: Mutex::new(None),
            db_paths: Mutex::new(None),
            programmer_info: Mutex::new(None),
            selected_device: Mutex::new(None),
            is_running: AtomicBool::new(false),
            all_device_names: Mutex::new(Vec::new()),
            base_device_names: Mutex::new(HashSet::new()),
            db_dir_invalid: AtomicBool::new(false),
            custom_overlay_lock: Mutex::new(()),
            download_cancel: AtomicBool::new(false),
        }
    }
}

impl AppState {
    /// Attempt to acquire the running lock. Returns true if acquired.
    pub fn try_acquire(&self) -> bool {
        !self.is_running.swap(true, Ordering::SeqCst)
    }

    /// Release the running lock.
    pub fn release(&self) {
        self.is_running.store(false, Ordering::SeqCst);
    }

    /// Clear cached programmer state (handle + info).
    pub fn clear_programmer(&self) {
        if let Ok(mut guard) = self.handle.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.programmer_info.lock() {
            *guard = None;
        }
    }

    /// Take the programmer handle out of state.
    /// Also clears cached programmer info if no handle is present.
    pub fn take_handle(&self) -> Result<MiniproHandle, String> {
        let mut guard = self.handle.lock().map_err(|e| e.to_string())?;
        match guard.take() {
            Some(h) => Ok(h),
            None => {
                // Handle is gone — the programmer was likely unplugged.
                // Clear cached info so the UI badge updates on next check.
                drop(guard);
                self.clear_programmer();
                Err(no_programmer_error())
            }
        }
    }

    /// Store the programmer handle back into state.
    pub fn store_handle(&self, handle: MiniproHandle) -> Result<(), String> {
        let mut guard = self.handle.lock().map_err(|e| e.to_string())?;
        *guard = Some(handle);
        Ok(())
    }

    /// Get a clone of the selected device.
    pub fn get_device(&self) -> Result<Arc<Device>, String> {
        let guard = self.selected_device.lock().map_err(|e| e.to_string())?;
        guard.clone().ok_or_else(|| "No device selected".into())
    }

    /// Set the selected device.
    pub fn set_device(&self, device: Option<Arc<Device>>) -> Result<(), String> {
        let mut guard = self.selected_device.lock().map_err(|e| e.to_string())?;
        *guard = device;
        Ok(())
    }

    /// Build the lowercase alias set for the unmerged base database using the
    /// same model scope as the visible device list. Overlay entries whose
    /// alias occurs here are overrides; the rest are additions.
    fn base_name_set(
        db: &DatabasePaths,
        model: Option<ProgrammerModel>,
    ) -> Result<HashSet<String>, String> {
        let base_db = DatabasePaths {
            infoic: db.infoic.base_source().clone(),
            logicic: db.logicic.base_source().clone(),
            algorithms: db.algorithms.clone(),
        };
        let items = if let Some(m) = model {
            list_devices_for_model(&base_db, None, m).map_err(|e| e.to_string())?
        } else {
            list_devices(&base_db, None).map_err(|e| e.to_string())?
        };
        Ok(items
            .into_iter()
            .map(|item| item.name.to_ascii_lowercase())
            .collect())
    }

    /// Load all device names from the database (called once at startup).
    /// When no programmer is connected, loads devices from all database
    /// sections.  When a programmer is connected, filters to only devices
    /// supported by that model.
    pub fn load_device_names(&self) -> Result<(), String> {
        let model = {
            let guard = self.programmer_info.lock().map_err(|e| e.to_string())?;
            guard.as_ref().map(|info| info.model)
        };
        let guard = self.db_paths.lock().map_err(|e| e.to_string())?;
        let db = guard.as_ref().ok_or("Database not loaded")?;
        let items = if let Some(m) = model {
            list_devices_for_model(db, None, m).map_err(|e| e.to_string())?
        } else {
            list_devices(db, None).map_err(|e| e.to_string())?
        };
        let base_names = Self::base_name_set(db, model)?;
        drop(guard);
        let mut guard = self.all_device_names.lock().map_err(|e| e.to_string())?;
        *guard = items;
        drop(guard);
        let mut base_guard = self.base_device_names.lock().map_err(|e| e.to_string())?;
        *base_guard = base_names;
        Ok(())
    }

    /// Reload device names filtered by the given programmer model.
    /// Called after a programmer is (re)connected.
    pub fn reload_device_names_for_model(&self, model: ProgrammerModel) -> Result<(), String> {
        let guard = self.db_paths.lock().map_err(|e| e.to_string())?;
        let db = guard.as_ref().ok_or("Database not loaded")?;
        let items = list_devices_for_model(db, None, model).map_err(|e| e.to_string())?;
        let base_names = Self::base_name_set(db, Some(model))?;
        drop(guard);
        let mut guard = self.all_device_names.lock().map_err(|e| e.to_string())?;
        *guard = items;
        drop(guard);
        let mut base_guard = self.base_device_names.lock().map_err(|e| e.to_string())?;
        *base_guard = base_names;
        Ok(())
    }

    /// Search the pre-loaded device names by substring.
    pub fn search_device_names(&self, query: &str) -> Result<Vec<DeviceListItem>, String> {
        let guard = self.all_device_names.lock().map_err(|e| e.to_string())?;
        let filter = query.to_ascii_lowercase();
        let results: Vec<DeviceListItem> = guard
            .iter()
            .filter(|item| item.name.to_ascii_lowercase().contains(&filter))
            .cloned()
            .collect();
        Ok(results)
    }

    /// True when `name` is a custom entry that shadows an alias in the
    /// unmerged base database for the currently cached model scope.
    pub fn is_custom_override(&self, name: &str) -> bool {
        self.base_device_names
            .lock()
            .map(|names| names.contains(&name.to_ascii_lowercase()))
            .unwrap_or(false)
    }
}
