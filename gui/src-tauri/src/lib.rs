use tauri::Manager;
use tauri_plugin_store::StoreExt;

/// Compute a sensible window size based on the primary monitor.
/// Returns (width, height) in logical pixels.
fn dynamic_window_size(app: &tauri::App) -> Option<(u32, u32)> {
    let monitor = app.primary_monitor().ok()??;
    let scale = monitor.scale_factor();
    let screen_w = (monitor.size().width as f64 / scale) as u32;
    let screen_h = (monitor.size().height as f64 / scale) as u32;

    let win_w = ((screen_w as f64 * 0.90) as u32).clamp(1280, 1600);
    let win_h = ((screen_h as f64 * 0.85) as u32).clamp(768, 1000);
    Some((win_w, win_h))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
// force rebuild
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Debug)
                        .build(),
                )?;
            }
            // Initialize shared application state and pre-load device names
            let state = std::sync::Arc::new(state::AppState::default());
            {
                let mut guard = state.db_paths.lock().unwrap();

                // Check for a saved custom database directory in settings
                let custom_db_dir: Option<String> =
                    app.app_handle().store("settings.json").ok().and_then(|s| {
                        s.get("customDbDir")
                            .and_then(|v| v.as_str().map(|s| s.to_string()))
                    });

                let mut db_paths = None;

                // Try the saved custom directory first (if set)
                if let Some(ref dir) = custom_db_dir {
                    let dir_path = std::path::Path::new(dir);
                    let infoic = dir_path.join("infoic.xml");
                    let logicic = dir_path.join("logicic.xml");
                    if infoic.exists() && logicic.exists() {
                        // algorithm.xml is optional — pass it as an override only if present
                        let algorithms = dir_path.join("algorithm.xml");
                        let algo_override = if algorithms.exists() {
                            Some(algorithms.as_path())
                        } else {
                            None
                        };
                        db_paths = minipro_core::database::DatabasePaths::resolve(
                            Some(&infoic),
                            Some(&logicic),
                            algo_override,
                        )
                        .ok();
                    } else {
                        // Custom dir is invalid — mark it so the GUI can warn
                        state
                            .db_dir_invalid
                            .store(true, std::sync::atomic::Ordering::SeqCst);
                        eprintln!(
                            "Warning: saved custom database directory '{}' is missing \
                             infoic.xml or logicic.xml — falling back to default search paths",
                            dir_path.display()
                        );
                    }
                }

                // Fall back to standard search paths (CWD, exe dir, MINIPRO_HOME, %PROGRAMDATA%)
                if db_paths.is_none() {
                    db_paths =
                        minipro_core::database::DatabasePaths::resolve(None, None, None).ok();
                }

                // If still not found, try Tauri bundled resources (for installed builds)
                if db_paths.is_none() {
                    if let (Ok(infoic_res), Ok(logicic_res)) = (
                        app.path()
                            .resolve("infoic.xml", tauri::path::BaseDirectory::Resource),
                        app.path()
                            .resolve("logicic.xml", tauri::path::BaseDirectory::Resource),
                    ) {
                        if infoic_res.exists() && logicic_res.exists() {
                            db_paths = Some(minipro_core::database::DatabasePaths {
                                infoic: minipro_core::database::DbSource::Path(infoic_res)
                                    .with_overlay(minipro_core::overlay::CUSTOM_INFOIC_FILENAME),
                                logicic: minipro_core::database::DbSource::Path(logicic_res)
                                    .with_overlay(minipro_core::overlay::CUSTOM_LOGICIC_FILENAME),
                                algorithms: None,
                            });
                        }
                    }
                }

                *guard = db_paths;
            }
            if let Err(e) = state.load_device_names() {
                eprintln!("Warning: failed to load device names: {}", e);
            }
            app.manage(state);

            // Window sizing: restore saved size on subsequent launches,
            // apply dynamic sizing only on first launch.
            if let Ok(store) = app.app_handle().store("settings.json") {
                let saved_w: Option<f64> = store.get("windowWidth").and_then(|v| v.as_f64());
                let saved_h: Option<f64> = store.get("windowHeight").and_then(|v| v.as_f64());

                if let (Some(w), Some(h)) = (saved_w, saved_h) {
                    // Restore saved size
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize {
                            width: w,
                            height: h,
                        }));
                        let _ = window.center();
                    }
                } else if let Some((win_w, win_h)) = dynamic_window_size(app) {
                    // First launch — apply dynamic sizing and save
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.set_size(tauri::Size::Logical(tauri::LogicalSize {
                            width: win_w as f64,
                            height: win_h as f64,
                        }));
                        let _ = window.center();
                    }
                    store.set("windowWidth", serde_json::json!(win_w));
                    store.set("windowHeight", serde_json::json!(win_h));
                    let _ = store.save();
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_programmer_info,
            commands::force_reconnect,
            commands::set_simulated_programmer,
            commands::get_programmer_details,
            commands::search_devices,
            commands::check_favorite_devices,
            commands::get_device_info,
            commands::get_device_pin_map,
            commands::get_icsp_wiring,
            commands::get_zif_layout,
            commands::select_device,
            commands::deselect_device,
            commands::do_read,
            commands::read_chip_to_bytes,
            commands::save_bytes_to_file,
            commands::save_buffer_to_file,
            commands::open_folder,
            commands::file_exists,
            commands::do_write,
            commands::do_batch_write_chip,
            commands::do_write_bytes,
            commands::do_verify,
            commands::do_erase,
            commands::do_blank_check,
            commands::do_chip_id,
            commands::do_logic_test,
            commands::test_logic_vectors,
            commands::do_logic_identify,
            commands::do_spi_autodetect,
            commands::run_health_check,
            commands::run_sram_test,
            commands::do_firmware_update,
            commands::read_file_bytes,
            commands::do_smart_diff,
            commands::check_database,
            commands::get_db_status,
            commands::set_custom_db_dir,
            commands::list_manufacturer_suggestions,
            commands::list_custom_chip_entries,
            commands::rank_custom_chip_donors,
            commands::rank_logic_chip_donors,
            commands::get_logic_chip_donor_details,
            commands::rank_unified_donors,
            commands::create_logic_chip_entry,
            commands::clone_logic_chip_entry,
            commands::update_logic_chip_entry,
            commands::validate_custom_chip_entry,
            commands::clone_custom_chip_entry,
            commands::update_custom_chip_entry,
            commands::delete_custom_chip_entry,
            commands::export_custom_entries,
            commands::preview_custom_import,
            commands::import_custom_entries,
            commands::get_voltage_options,
            commands::check_overcurrent,
            commands::read_calibration,
            commands::run_hardware_check,
            commands::do_pin_test,
            commands::get_dynamic_window_size,
            commands::read_fuses,
            commands::write_fuses_verified,
            commands::check_lock_protection,
            commands::spi_status_read,
            commands::spi_status_write,
            commands::get_fuse_bit_defs,
            commands::download_algorithms,
            commands::cancel_algo_download,
            commands::open_download_dir,
            commands::open_custom_overlay_dir,
            commands::find_downloaded_firmware,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

mod commands;
mod fuse_defs;
mod state;
