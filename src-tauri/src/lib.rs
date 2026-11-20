mod ctl;
#[cfg(debug_assertions)]
mod hotkeys;
mod hud;
mod runner;
mod settings;
mod sidecar;
mod tray;
mod tutor;
mod tutorials;
mod win32;
mod windows;

use ctl::AppState;
use hotkeys::Keymap;
use hud::HudState;
use settings::Settings;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager, State, WindowEvent};

#[tauri::command]
fn hud_get(state: State<AppState>) -> HudState {
    state.hud.lock().unwrap().clone()
}

/// Webview reports its measured content height (logical px) so the window can match it.
#[tauri::command]
fn hud_resize(app: AppHandle, height: f64) {
    ctl::card_height(&app, height);
}

#[tauri::command]
fn hud_quick_submit(app: AppHandle, text: String) {
    ctl::quick_type_submit(&app, text);
}

#[tauri::command]
fn hud_quick_cancel(app: AppHandle) {
    ctl::quick_type_end(&app, None, true);
}

/// A canvas window finished loading its listeners: send it the current ring.
#[tauri::command]
fn canvas_ready(app: AppHandle) {
    runner::resend_marker(&app);
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![hud_get, hud_resize, hud_quick_submit, hud_quick_cancel, canvas_ready])
        .on_window_event(|window, event| {
            // Clicking away from Quick Type cancels it; the user already chose a new focus, so don't steal it back.
            if let (WindowEvent::Focused(false), "hud") = (event, window.label()) {
                ctl::quick_type_end(window.app_handle(), None, false);
            }
        })
        .setup(|app| {
            windows::mark_main_thread();
            let handle = app.handle().clone();

            let (settings, settings_warning) = Settings::load(app.path().app_config_dir()?);
            let mut hud = HudState::default();
            let (keymap, key_warnings) = Keymap::from_settings(&settings.hotkeys);
            let dpi_warning = (!win32::dpi::is_per_monitor_v2())
                .then(|| "DPI awareness is not Per-Monitor-V2: overlay placement may be off".to_string());
            let tutorial_warnings = tutorials::list(&app.path().app_config_dir()?.join("tutorials")).1;
            let warning = [
                settings_warning,
                dpi_warning,
                (!key_warnings.is_empty()).then(|| key_warnings.join("; ")),
                (!tutorial_warnings.is_empty()).then(|| format!("Tutorials skipped: {}", tutorial_warnings.join("; "))),
            ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            let settings_warning = (!warning.is_empty()).then(|| warning.join("; "));

            let keymap = Arc::new(keymap);
            app.manage(keymap.clone());
            app.manage(AppState::new(settings, settings_warning, std::mem::take(&mut hud)));
            handle.plugin(hotkeys::plugin(keymap.clone()))?;
            app.manage(sidecar::start(&handle));
            keymap.register_always(&handle);

            windows::create_hud(&handle)?;
            tray::build(&handle)?;
            win32::stealth::set_display_hook({
                let app = handle.clone();
                move || {
                    // settle first: Windows fires several change messages while a display reconfigures
                    let app = app.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(300));
                        let a = app.clone();
                        let _ = app.run_on_main_thread(move || windows::on_display_change(&a));
                    });
                }
            });
            ctl::refresh_warning(&handle);
            #[cfg(debug_assertions)]
            {
                // debug-only switches used by verify\run-m5b-checks.ps1
                if std::env::var_os("CUE_SET_KEY_FROM_CLIPBOARD").is_some() {
                    ctl::key_from_clipboard(&handle);
                }
                if std::env::var_os("CUE_REMOVE_KEY").is_some() {
                    ctl::key_remove(&handle);
                }
            }
            #[cfg(debug_assertions)]
            if let Some(p) = std::env::var_os("CUE_TUTORIAL") {
                runner::start_file(&handle, std::path::Path::new(&p));
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Cue");
}
