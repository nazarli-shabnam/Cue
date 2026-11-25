mod ctl;
mod ground;
mod companion;
mod hotkeys;
mod hud;
mod llm_presets;
mod planner;
mod runner;
mod settings;
mod sidecar;
mod tray;
mod tutor;
mod tutorials;
mod uia_match;
mod win32;
mod windows;

use ctl::AppState;
use hotkeys::Keymap;
use hud::HudState;
use settings::Settings;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager, State, WindowEvent};

/// Debug only: `CUE_UIA_PROBE=<exe>|<instruction>` finds the app's window, lists its UIA elements, ranks them against
/// the instruction and logs the best match as a window-relative DIP rect (the unit tutorials use). Used by verify\run-m6-checks.ps1.
#[cfg(debug_assertions)]
fn uia_probe() {
    let Some(spec) = std::env::var("CUE_UIA_PROBE").ok() else { return };
    let Some((exe, query)) = spec.split_once('|') else { return };
    let (exe, query) = (exe.to_string(), query.to_string());
    std::thread::spawn(move || {
        let m = tutor::WindowMatch { exe: Some(exe), title: None };
        let Some(h) = win32::target::find_window(&m) else { return eprintln!("[cue] uia probe: no window") };
        let (frame, dpi) = win32::target::frame(h).unwrap();
        let run = || {
            let t = std::time::Instant::now();
            win32::uia::elements(h).map(|e| (e, t.elapsed().as_millis()))
        };
        // The first call pays COM/UIA start-up and a freshly opened app may still be loading: retry once, then time a warm call.
        let (els, cold) = match run().or_else(|_| {
            std::thread::sleep(Duration::from_secs(1));
            run()
        }) {
            Ok(v) => v,
            Err(e) => return eprintln!("[cue] uia probe: error {e}"),
        };
        let ms = run().map(|(_, w)| w).unwrap_or(cold);
        match uia_match::rank(&query, &els).first() {
            Some((e, s)) => {
                let k = 96.0 / dpi as f64;
                let rel = |v: i32| (v as f64 * k).round() as i32;
                eprintln!(
                    "[cue] uia probe: elements={} cold_ms={cold} ms={ms} best='{}' score={s:.2} rel=[{},{},{},{}]",
                    els.len(),
                    e.name,
                    rel(e.rect.x - frame.x),
                    rel(e.rect.y - frame.y),
                    rel(e.rect.w),
                    rel(e.rect.h)
                );
            }
            None => eprintln!("[cue] uia probe: elements={} cold_ms={cold} ms={ms} no match", els.len()),
        }
    });
}

/// Debug only: `CUE_GROUND_PROBE=<exe>|<instruction>` captures the app's window, asks the sidecar to find the control, and logs the
/// physical rect next to the UIA match for the same instruction (used by verify\run-m8c-checks.ps1).
#[cfg(debug_assertions)]
fn ground_probe(handle: &AppHandle) {
    let Some(spec) = std::env::var("CUE_GROUND_PROBE").ok() else { return };
    let Some((exe, query)) = spec.split_once('|') else { return };
    let (exe, query) = (exe.to_string(), query.to_string());
    let sidecar = handle.state::<sidecar::Handle>().inner().clone();
    tauri::async_runtime::spawn(async move {
        let Some(h) = win32::target::find_window(&tutor::WindowMatch { exe: Some(exe), title: None }) else {
            return eprintln!("[cue] ground probe: no window");
        };
        // a freshly opened app may not expose its elements yet: retry for a few seconds
        let mut uia = None;
        for _ in 0..6 {
            uia = win32::uia::elements(h).ok().and_then(|e| uia_match::rank(&query, &e).first().map(|(e, _)| e.rect));
            if uia.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        let fmt = |r: Option<tutor::Rect>| r.map_or("none".into(), |r| format!("[{},{},{},{}]", r.x, r.y, r.w, r.h));
        // the sidecar loads its models on the first call, so time a second one as well
        for pass in ["cold", "warm"] {
            let t = std::time::Instant::now();
            match ground::locate(&sidecar, h, &query).await {
                Ok(hit) => eprintln!(
                    "[cue] ground probe: {pass} total_ms={} sidecar_ms={} stage={} rect={} uia={}",
                    t.elapsed().as_millis(),
                    hit.as_ref().map_or(0, |h| h.ms),
                    hit.as_ref().map_or("none", |h| h.stage.as_str()),
                    fmt(hit.as_ref().map(|h| h.rect)),
                    fmt(uia)
                ),
                Err(e) => return eprintln!("[cue] ground probe: error {e}"),
            }
        }
    });
}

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

#[tauri::command]
fn hud_action(app: AppHandle, name: String) {
    ctl::hud_action(&app, &name);
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PresetView {
    id: &'static str,
    label: &'static str,
    needs_key: bool,
    default_model: &'static str,
}

/// What the settings panel shows. The key itself is never sent to the webview, only whether one is stored.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LlmView {
    provider: String,
    model: String,
    default_model: String,
    /// Effective service address (shown read-only under Advanced; editable for Custom).
    base_url: String,
    has_key: bool,
    needs_key: bool,
    presets: Vec<PresetView>,
}

#[tauri::command]
fn llm_get(app: AppHandle) -> LlmView {
    let llm = app.state::<ctl::AppState>().llm.lock().unwrap().clone();
    let r = llm.resolve();
    let preset = llm_presets::find(&r.provider);
    LlmView {
        default_model: preset.map(|p| p.model.to_string()).unwrap_or_default(),
        base_url: r.base_url.clone(),
        provider: r.provider,
        model: r.model,
        has_key: ctl::key_present(),
        needs_key: r.needs_key,
        presets: llm_presets::PRESETS
            .iter()
            .map(|p| PresetView { id: p.id, label: p.label, needs_key: p.needs_key, default_model: p.model })
            .collect(),
    }
}

/// Save the provider choice. A model equal to the preset's default is stored as empty so default updates reach users.
#[tauri::command]
fn llm_save(app: AppHandle, provider: String, model: String, base_url: String) -> Result<(), String> {
    let preset = llm_presets::find(&provider).ok_or("Unknown provider")?;
    let base_url = base_url.trim().to_string();
    if preset.id == "custom" && !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
        return Err("Enter the service address, starting with http:// or https://".into());
    }
    let model = model.trim();
    let llm = settings::Llm {
        provider: Some(provider),
        base_url: if preset.id == "custom" { base_url } else { String::new() },
        model: if model == preset.model { String::new() } else { model.to_string() },
    };
    let st = app.state::<ctl::AppState>();
    Settings::save_llm(&st.config_dir, &llm)?;
    *st.llm.lock().unwrap() = llm;
    Ok(())
}

#[tauri::command]
fn key_save(key: String) -> Result<(), String> {
    ctl::key_save(&key)
}

#[tauri::command]
fn key_remove() -> bool {
    ctl::key_remove()
}

/// Ask the sidecar to make one tiny request with the saved settings and key. Returns a short message either way.
#[tauri::command]
async fn llm_test(app: AppHandle) -> Result<String, String> {
    let r = app.state::<ctl::AppState>().llm.lock().unwrap().resolve();
    let key = win32::cred::get(ctl::KEY_TARGET);
    if key.is_none() && r.needs_key {
        return Err("Save an API key first".into());
    }
    let handle = app.state::<sidecar::Handle>().inner().clone();
    let payload = serde_json::json!({"base_url": r.base_url, "model": r.model, "key": key});
    match handle.request("llm_test", payload).await {
        sidecar::Reply::Result(v) if v["ok"].as_bool() == Some(true) => Ok("Connected".into()),
        sidecar::Reply::Result(v) => Err(v["message"].as_str().unwrap_or("The test failed").to_string()),
        sidecar::Reply::Error(e) => Err(format!("The assistant is not available: {e}")),
        sidecar::Reply::Cancelled => Err("Cancelled".into()),
    }
}

/// A canvas window finished loading its listeners: send it the current ring.
#[tauri::command]
fn canvas_ready(app: AppHandle) {
    runner::resend_marker(&app);
    companion::resend_cursor(&app);
}

/// Settings folder. Debug builds can point `CUE_CONFIG_DIR` at a throwaway folder (used by the live checks).
fn config_dir(app: &AppHandle) -> tauri::Result<std::path::PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os("CUE_CONFIG_DIR") {
        return Ok(d.into());
    }
    app.path().app_config_dir()
}

/// First run: nothing to ask the model with yet, so show the settings panel. Debug builds only do this with
/// `CUE_FIRST_RUN_PANEL=1`, so the live suites that start cue without a key are not interrupted.
fn open_settings_on_first_run(app: &AppHandle) {
    let wanted = if cfg!(debug_assertions) { std::env::var_os("CUE_FIRST_RUN_PANEL").is_some() } else { true };
    if !wanted || std::env::var_os("CUE_API_KEY").is_some() {
        return;
    }
    let r = app.state::<ctl::AppState>().llm.lock().unwrap().resolve();
    if r.needs_key && !ctl::key_present() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await; // let the HUD finish appearing
            ctl::settings_open(&app);
        });
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .invoke_handler(tauri::generate_handler![hud_get, hud_resize, hud_quick_submit, hud_quick_cancel, canvas_ready, hud_action, llm_get, llm_save, key_save, key_remove, llm_test])
        .on_window_event(|window, event| {
            // Clicking away from Quick Type cancels it; the user already chose a new focus, so don't steal it back.
            if let (WindowEvent::Focused(false), "hud") = (event, window.label()) {
                ctl::quick_type_end(window.app_handle(), None, false);
            }
        })
        .setup(|app| {
            windows::mark_main_thread();
            let handle = app.handle().clone();

            let config_dir = config_dir(&handle)?;
            let (settings, settings_warning) = Settings::load(config_dir.clone());
            let mut hud = HudState::default();
            hud.companion = settings.companion;
            let (keymap, key_warnings) = Keymap::from_settings(&settings.hotkeys);
            let dpi_warning = (!win32::dpi::is_per_monitor_v2())
                .then(|| "DPI awareness is not Per-Monitor-V2: overlay placement may be off".to_string());
            let tutorial_warnings = tutorials::list(&config_dir.join("tutorials")).1;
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
            app.manage(AppState::new(settings, config_dir.clone(), settings_warning, std::mem::take(&mut hud)));
            handle.plugin(hotkeys::plugin(keymap.clone()))?;
            app.manage(sidecar::start(&handle));
            keymap.register_always(&handle);

            windows::create_hud(&handle)?;
            tray::build(&handle)?;
            companion::start(&handle);
            windows::sync_canvas(&handle);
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
            open_settings_on_first_run(&handle);
            #[cfg(debug_assertions)]
            {
                // debug-only switches used by verify\run-m5b-checks.ps1
                if std::env::var_os("CUE_SET_KEY_FROM_CLIPBOARD").is_some() {
                    ctl::key_from_clipboard(&handle);
                }
                if std::env::var_os("CUE_REMOVE_KEY").is_some() {
                    ctl::key_remove();
                }
            }
            #[cfg(debug_assertions)]
            if let Ok(spec) = std::env::var("CUE_AUTOPLAN") {
                // live checks: `CUE_AUTOPLAN=<exe>|<question>` plans a walkthrough for that app once the sidecar is up
                if let Some((exe, q)) = spec.split_once('|') {
                    let (app, exe, q) = (handle.clone(), exe.to_string(), q.to_string());
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                        let hwnd = win32::target::find_window(&tutor::WindowMatch { exe: Some(exe), title: None }).unwrap_or(0);
                        planner::plan(&app, &q, hwnd, None);
                    });
                }
            }
            #[cfg(debug_assertions)]
            uia_probe();
            #[cfg(debug_assertions)]
            ground_probe(&handle);
            #[cfg(debug_assertions)]
            if let Some(p) = std::env::var_os("CUE_TUTORIAL") {
                runner::start_file(&handle, std::path::Path::new(&p));
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Cue");
}
