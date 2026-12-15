//! Controller: applies HUD actions to the state machine, then syncs windows, hotkeys and the webview.
//! Every state change goes through `mutate`; side effects live only in `sync`.
use crate::hotkeys::{Action, Keymap};
use crate::hud::{HudState, Listen, Phase, Who};
use crate::settings::{Llm, Settings};
use std::path::PathBuf;
use crate::win32::{cred, focus};
use crate::windows;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

pub struct AppState {
    pub hud: Mutex<HudState>,
    pub settings: Settings,
    /// The model service in use; edited from the settings panel and saved to settings.json.
    pub llm: Mutex<Llm>,
    pub config_dir: PathBuf,
    pub settings_warning: Option<String>,
    /// Window that had focus before Quick Type took it (raw HWND, 0 = none).
    pub prev_fg: AtomicIsize,
    /// Last card height reported by the webview, logical px.
    pub card_height: Mutex<f64>,
    pub visible: AtomicBool,
    /// Cursor companion on/off (starts from settings.json, switched from the settings panel or the tray).
    pub companion: AtomicBool,
    /// Voice questions (hold Ctrl+Alt) on/off.
    pub voice_ask: AtomicBool,
    /// Running tutorial, if any (see runner.rs).
    pub tutor: Mutex<Option<crate::runner::Active>>,
    /// Set while the Python sidecar is down (see sidecar.rs).
    pub sidecar_warning: Mutex<Option<String>>,
    /// Set while the HUD is hidden because capture protection could not be applied.
    pub protection_warning: Mutex<Option<String>>,
}

impl AppState {
    pub fn new(settings: Settings, config_dir: PathBuf, settings_warning: Option<String>, hud: HudState) -> Self {
        Self {
            hud: Mutex::new(hud),
            llm: Mutex::new(settings.llm.clone()),
            companion: AtomicBool::new(settings.companion),
            voice_ask: AtomicBool::new(settings.voice_ask),
            config_dir,
            settings,
            settings_warning,
            prev_fg: AtomicIsize::new(0),
            card_height: Mutex::new(160.0),
            visible: AtomicBool::new(true),
            tutor: Mutex::new(None),
            sidecar_warning: Mutex::new(None),
            protection_warning: Mutex::new(None),
        }
    }
}

/// Apply `f` to the state; if it reports a change, run the side effects. Returns whether anything changed.
pub(crate) fn mutate(app: &AppHandle, f: impl FnOnce(&mut HudState) -> bool) -> bool {
    let st = app.state::<AppState>();
    let (old, new) = {
        let mut g = st.hud.lock().unwrap();
        let old = g.clone();
        if !f(&mut g) {
            return false;
        }
        (old, g.clone())
    };
    sync(app, &old, &new);
    true
}

fn sync(app: &AppHandle, old: &HudState, new: &HudState) {
    if old.phase != new.phase {
        windows::layout(app, new.phase);
        let typing = |p: Phase| matches!(p, Phase::QuickType | Phase::Settings);
        let (enter, exit) = (typing(new.phase) && !typing(old.phase), typing(old.phase) && !typing(new.phase));
        if enter || exit {
            windows::set_interactive(app, enter); // must precede activation
        }
        if enter {
            windows::activate_hud(app);
        } else if old.phase == Phase::Pill {
            windows::raise_hud(app); // other topmost windows may have covered us since the last assert
        }
    }
    if (old.card_open(), old.has_code()) != (new.card_open(), new.has_code()) {
        app.state::<Arc<Keymap>>().sync_card_keys(app, new.card_open(), new.has_code());
        refresh_warning(app);
    }
    if old.tutor.is_some() != new.tutor.is_some() {
        windows::sync_canvas(app);
    }
    if (&old.companion_look, old.companion_state()) != (&new.companion_look, new.companion_state()) {
        let _ = app.emit("companion-style", crate::companion::style_of(new));
    }
    let _ = app.emit_to("hud", "hud-state", new);
}

/// Combine settings problems and hotkey conflicts into the persistent warning shown by the HUD.
pub fn refresh_warning(app: &AppHandle) {
    let st = app.state::<AppState>();
    let parts: Vec<String> = [
        st.settings_warning.clone(),
        app.state::<Arc<Keymap>>().failure_text(),
        st.sidecar_warning.lock().unwrap().clone(),
        st.protection_warning.lock().unwrap().clone(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let text = if parts.is_empty() { None } else { Some(parts.join("; ")) };
    #[cfg(debug_assertions)]
    if let Some(t) = &text {
        eprintln!("[cue] warning: {t}");
    }
    mutate(app, |s| {
        if s.warning == text {
            return false;
        }
        s.warning = text;
        true
    });
}

/// A sidecar push: transcript lines and audio state. Malformed events are ignored.
pub fn audio_event(app: &AppHandle, kind: &str, p: &serde_json::Value) {
    match kind {
        "transcript" => {
            let (Some(who), Some(id), Some(text)) =
                (p["channel"].as_str().and_then(Who::parse), p["line_id"].as_u64(), p["text"].as_str())
            else {
                return;
            };
            let fin = p["final"].as_bool().unwrap_or(false);
            #[cfg(debug_assertions)]
            eprintln!("[cue] transcript {} {} t_ms={}", if fin { "final" } else { "interim" }, p["channel"], p["t_ms"]); // no text in logs
            mutate(app, |s| s.apply_line(who, id, text, fin));
            #[cfg(debug_assertions)]
            if fin && who == Who::Remote && std::env::var_os("CUE_AUTOASK").is_some() && !AUTO_ASKED.swap(true, Ordering::Relaxed) {
                ask(app, text);
            }
        }
        "answer" => {
            let Some(id) = p["request_id"].as_str().and_then(|s| s.parse::<u64>().ok()) else { return };
            let bullets: Vec<String> =
                p["bullets"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
            let code = p["code"]["text"].as_str().map(|t| crate::hud::Code {
                lang: p["code"]["lang"].as_str().unwrap_or("text").to_string(),
                text: t.to_string(),
            });
            let done = p["done"].as_bool().unwrap_or(false);
            let error = p["error"].as_str().map(String::from);
            #[cfg(debug_assertions)]
            if let Some((aid, t)) = *ASK_AT.lock().unwrap() {
                if aid == id && (done || !bullets.is_empty()) {
                    eprintln!("[cue] answer {} id={id} after {} ms bullets={}", if done { "done" } else { "first" }, t.elapsed().as_millis(), bullets.len());
                    if done {
                        eprintln!("[cue] answer error={}", error.is_some());
                        if let Some(e) = &error {
                            eprintln!("[cue] answer error text: {e}"); // fixed messages only: no key, no response body
                        }
                    }
                }
            }
            mutate(app, |s| s.apply_answer(id, bullets, code, done, error));
        }
        "voice_status" => {
            if p["state"].as_str() == Some("error") {
                crate::voice::failed(app, p["message"].as_str().unwrap_or("Voice failed"));
            }
        }
        "audio_status" => {
            let state = p["state"].as_str().unwrap_or("");
            #[cfg(debug_assertions)]
            eprintln!("[cue] audio {state}");
            mutate(app, |s| s.apply_audio(state, p["message"].as_str()));
            if let (Some(note), "listening") = (p["message"].as_str(), state) {
                flash(app, note); // e.g. capture was restarted on a new device
            }
        }
        _ => {}
    }
}

/// Start listening, or stop if already listening or loading. State changes come back as sidecar events.
pub fn listen_toggle(app: &AppHandle) {
    let on = app.state::<AppState>().hud.lock().unwrap().listen != Listen::Off;
    let handle = app.state::<crate::sidecar::Handle>().inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (kind, payload) = if on { ("listen_stop", serde_json::json!({})) } else { ("listen_start", listen_payload()) };
        if let crate::sidecar::Reply::Error(e) = handle.request(kind, payload).await {
            mutate(&app, |s| s.apply_audio("error", Some(&e)));
        }
    });
}

/// Debug builds can play a wav file instead of the live devices: `CUE_AUDIO_FILE=<wav>` (+ `CUE_AUDIO_CHANNEL=me`).
fn listen_payload() -> serde_json::Value {
    #[cfg(debug_assertions)]
    if let Some(f) = std::env::var_os("CUE_AUDIO_FILE") {
        let ch = std::env::var("CUE_AUDIO_CHANNEL").unwrap_or_else(|_| "remote".into());
        return serde_json::json!({"file": f.to_string_lossy(), "channel": ch, "realtime": true});
    }
    serde_json::json!({})
}

/// Capture protection could not be applied to the HUD, so it is hidden (never left visible to screen capture). Ctrl+Space
/// tries again, and the warning is shown with the HUD.
pub fn protection_failed(app: &AppHandle) {
    let st = app.state::<AppState>();
    hide_hud_state(app);
    *st.protection_warning.lock().unwrap() =
        Some("Capture protection could not be applied, so the HUD was hidden. Press Ctrl+Space to try again".into());
    refresh_warning(app);
}

/// The HUD was protected again: clear the warning above.
pub fn protection_restored(app: &AppHandle) {
    let had = app.state::<AppState>().protection_warning.lock().unwrap().take().is_some();
    if had {
        refresh_warning(app);
    }
}

pub fn set_sidecar_warning(app: &AppHandle, text: Option<String>) {
    *app.state::<AppState>().sidecar_warning.lock().unwrap() = text;
    refresh_warning(app);
}

pub(crate) fn flash(app: &AppHandle, text: &str) {
    let t = text.to_string();
    mutate(app, |s| {
        s.toast = Some(t.clone());
        true
    });
    let (a, t2) = (app.clone(), text.to_string());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        mutate(&a, |s| {
            if s.toast.as_deref() == Some(t2.as_str()) {
                s.toast = None;
                true
            } else {
                false
            }
        });
    });
}

fn visible(app: &AppHandle) -> bool {
    app.state::<AppState>().visible.load(Ordering::Relaxed)
}

pub fn dispatch(app: &AppHandle, action: Action) {
    // session keys work even while the HUD is hidden: they are only claimed during a session
    match action {
        Action::TutorNext => return crate::runner::navigate(app, true),
        Action::TutorBack => return crate::runner::navigate(app, false),
        Action::TutorStop => return crate::runner::stop(app, Some("Tutorial stopped")),
        Action::HudToggle => return toggle_visible(app), // must work while hidden: it is how the HUD comes back
        _ => {}
    }
    if !visible(app) {
        return; // hidden HUD ignores hotkeys
    }
    match action {
        Action::AnswerToggle => answer_toggle(app),
        Action::QuickType => quick_type_begin(app),
        Action::ScrollUp => scroll(app, -1),
        Action::ScrollDown => scroll(app, 1),
        Action::CopyCode => copy_code(app),
        Action::ListenToggle => listen_toggle(app),
        Action::TutorNext | Action::TutorBack | Action::TutorStop | Action::HudToggle => {}
    }
}

fn answer_toggle(app: &AppHandle) {
    let mut question = None;
    mutate(app, |s| {
        let changed = s.toggle_card();
        if changed && s.card_open() {
            question = s.pending_question();
        }
        changed
    });
    if let Some(q) = question {
        ask(app, &q);
    }
}

pub(crate) const KEY_TARGET: &str = "Cue/llm-api-key";

/// Where model requests go: the resolved provider, model and key.
pub struct LlmTarget {
    pub base_url: String,
    pub model: String,
    pub key: Option<String>,
    pub needs_key: bool,
    /// The Ollama provider is chosen (Cue starts it when it is not running).
    pub ollama: bool,
}

/// The key is read from Credential Manager here and travels only over the authenticated local socket. Debug builds can override
/// the address and key with `CUE_LLM_BASE_URL` / `CUE_API_KEY`.
pub fn llm_target(app: &AppHandle) -> LlmTarget {
    let r = app.state::<AppState>().llm.lock().unwrap().resolve();
    let (mut base_url, model, needs_key, ollama) = (r.base_url.clone(), r.model.clone(), r.needs_key, r.is_ollama());
    let mut key = cred::get(KEY_TARGET);
    #[cfg(debug_assertions)]
    {
        if let Ok(u) = std::env::var("CUE_LLM_BASE_URL") {
            base_url = u;
        }
        if let Ok(k) = std::env::var("CUE_API_KEY") {
            key = Some(k);
        }
    }
    LlmTarget { base_url, model, key, needs_key, ollama }
}

/// Ask the model for a text answer.
pub fn ask(app: &AppHandle, question: &str) {
    let question = question.trim().to_string();
    if question.is_empty() {
        return;
    }
    let st = app.state::<AppState>();
    let LlmTarget { base_url, model, key, needs_key, ollama } = llm_target(app);
    let transcript: Vec<serde_json::Value> = st
        .hud
        .lock()
        .unwrap()
        .lines
        .iter()
        .map(|l| serde_json::json!({"who": l.who.as_str(), "text": l.text}))
        .collect();
    let mut id = 0;
    mutate(app, |s| {
        id = s.begin_answer(&question); // clears the card and shows "thinking" right away
        true
    });
    #[cfg(debug_assertions)]
    {
        *ASK_AT.lock().unwrap() = Some((id, std::time::Instant::now()));
    }
    if key.is_none() && needs_key && !crate::llm_presets::is_local(&base_url) {
        #[cfg(debug_assertions)]
        eprintln!("[cue] answer blocked: no API key");
        mutate(app, |s| {
            s.apply_answer(id, vec![], None, true, Some("Add an API key to get answers.".into()));
            s.content.error_action = Some("settings".into());
            true
        });
        return;
    }
    let handle = app.state::<crate::sidecar::Handle>().inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // A local Ollama that is not running is started first (see ollama.rs).
        if let Some(addr) = ollama.then(|| crate::ollama::host_port(&base_url)).flatten() {
            let why = match app.state::<crate::ollama::Host>().ensure_running(&addr).await {
                crate::ollama::Start::NotInstalled => Some("Ollama is not installed. Get it from ollama.com."),
                crate::ollama::Start::Failed => Some("Ollama did not start. Open it yourself and ask again."),
                _ => None,
            };
            if let Some(why) = why {
                mutate(&app, |s| s.apply_answer(id, vec![], None, true, Some(why.into())));
                return;
            }
        }
        // A newer question may have been asked while Ollama was starting: sending this one would cancel it in the sidecar.
        if !app.state::<AppState>().hud.lock().unwrap().is_current_answer(id) {
            return;
        }
        let payload = serde_json::json!({
            "request_id": id.to_string(), "question": question, "transcript": transcript,
            "base_url": base_url, "model": model, "key": key,
        });
        if let crate::sidecar::Reply::Error(e) = handle.request("answer", payload).await {
            let msg = format!("The assistant is not available: {e}");
            mutate(&app, |s| s.apply_answer(id, vec![], None, true, Some(msg.clone())));
        }
    });
}

#[cfg(debug_assertions)]
static ASK_AT: Mutex<Option<(u64, std::time::Instant)>> = Mutex::new(None);
#[cfg(debug_assertions)]
static AUTO_ASKED: AtomicBool = AtomicBool::new(false);

fn key_valid(k: &str) -> bool {
    (8..=400).contains(&k.len()) && k.chars().all(|c| c.is_ascii_graphic())
}

/// Store a key typed or pasted in the settings panel. The key is never echoed back to the webview.
pub fn key_save(key: &str) -> Result<(), String> {
    let key = key.trim();
    if !key_valid(key) {
        return Err("That does not look like an API key (no spaces, 8 to 400 characters)".into());
    }
    cred::set(KEY_TARGET, key)
}

pub fn key_present() -> bool {
    cred::get(KEY_TARGET).is_some()
}

/// Debug-only helper used by verify\run-m5b-checks.ps1: store the clipboard text as the key.
#[cfg(debug_assertions)]
pub fn key_from_clipboard(app: &AppHandle) {
    let read = app.clipboard().read_text();
    eprintln!("[cue] key from clipboard: read ok={} len={}", read.is_ok(), read.as_ref().map(|t| t.trim().len()).unwrap_or(0));
    match key_save(&read.unwrap_or_default()) {
        Ok(()) => flash(app, "API key saved"),
        Err(e) => flash(app, &e),
    }
}

pub fn key_remove() -> bool {
    cred::delete(KEY_TARGET)
}

const SETTINGS_MAX_HEIGHT: f64 = 460.0;

/// Open the settings panel (it needs the keyboard, so like Quick Type it takes focus and gives it back when closed).
pub fn settings_open(app: &AppHandle) {
    quick_type_end(app, None, false); // never both at once
    let st = app.state::<AppState>();
    let fg = focus::foreground();
    let own = windows::hud_raw(app).unwrap_or(0);
    if mutate(app, |s| s.begin_settings()) {
        st.prev_fg.store(if fg == own { 0 } else { fg }, Ordering::Relaxed);
    }
}

pub fn settings_close(app: &AppHandle) {
    if mutate(app, |s| s.end_settings()) {
        let prev = app.state::<AppState>().prev_fg.swap(0, Ordering::Relaxed);
        focus::activate(prev);
    }
}

pub fn settings_toggle(app: &AppHandle) {
    let open = app.state::<AppState>().hud.lock().unwrap().phase == Phase::Settings;
    if open { settings_close(app) } else { settings_open(app) }
}

/// Everything the HUD buttons can do. Hotkeys and buttons share the same functions.
pub fn hud_action(app: &AppHandle, name: &str) {
    #[cfg(debug_assertions)]
    eprintln!("[cue] hud action {name}");
    match name {
        "listen" => listen_toggle(app),
        "ask" => quick_type_begin(app),
        "settings" => settings_toggle(app),
        "companion_toggle" => crate::companion::toggle(app),
        "voice_ask_toggle" => crate::voice::toggle(app),
        "copy" => copy_code(app),
        "expand" => {
            if app.state::<AppState>().hud.lock().unwrap().phase == Phase::Pill {
                answer_toggle(app);
            }
        }
        "collapse" => {
            mutate(app, |s| s.card_open() && s.toggle_card());
        }
        "tutor_next" => crate::runner::navigate(app, true),
        "tutor_back" => crate::runner::navigate(app, false),
        "tutor_stop" => crate::runner::stop(app, Some("Tutorial stopped")),
        "tutor_replan" => crate::planner::replan(app),
        "plan_from_answer" => crate::planner::plan_from_card(app),
        _ => {}
    }
}

pub fn quick_type_begin(app: &AppHandle) {
    let st = app.state::<AppState>();
    let fg = focus::foreground();
    let own = windows::hud_raw(app).unwrap_or(0);
    // only remember a real foreground window that is not us
    if mutate(app, |s| s.begin_quick_type()) {
        // (prev_fg is read at end; stored after begin so a refused begin never overwrites it)
        st.prev_fg.store(if fg == own { 0 } else { fg }, Ordering::Relaxed);
    }
}

/// `submitted = Some(text)` answers it; `None` cancels. `restore` gives focus back to the previous window.
pub fn quick_type_end(app: &AppHandle, submitted: Option<String>, restore: bool) {
    let has_text = submitted.is_some();
    let ended = mutate(app, |s| {
        s.end_quick_type(submitted.clone())
    });
    let prev = if ended { app.state::<AppState>().prev_fg.swap(0, Ordering::Relaxed) } else { 0 };
    if ended && restore {
        focus::activate(prev);
    }
    if ended && has_text {
        let text = submitted.as_deref().unwrap_or_default();
        match crate::planner::walkthrough_question(text) {
            Some(q) => crate::planner::plan(app, &q, prev, None), // plan for the app that was in front when the question was typed
            None => ask(app, text),
        }
    }
}

pub fn quick_type_submit(app: &AppHandle, text: String) {
    let t = text.trim().to_string();
    quick_type_end(app, if t.is_empty() { None } else { Some(t) }, true);
}

pub fn card_height(app: &AppHandle, logical: f64) {
    let st = app.state::<AppState>();
    // the settings panel is taller than an answer card
    let max = if st.hud.lock().unwrap().phase == Phase::Settings { SETTINGS_MAX_HEIGHT } else { st.settings.hud.card_max_height };
    let h = logical.clamp(st.settings.hud.pill_height, max);
    {
        let mut g = st.card_height.lock().unwrap();
        if (*g - h).abs() < 0.5 {
            return;
        }
        *g = h;
    }
    let phase = st.hud.lock().unwrap().phase;
    if phase != Phase::Pill {
        windows::layout(app, phase);
    }
}

fn scroll(app: &AppHandle, dir: i32) {
    let _ = app.emit_to("hud", "hud-scroll", dir);
}

fn copy_code(app: &AppHandle) {
    let text = app.state::<AppState>().hud.lock().unwrap().content.code.as_ref().map(|c| c.text.clone());
    let Some(text) = text else { return };
    match app.clipboard().write_text(text) {
        Ok(()) => flash(app, "Copied"),
        Err(_) => flash(app, "Copy failed"),
    }
}

/// Hide the whole HUD: end Quick Type and Settings, collapse the card, then hide the window.
fn hide_hud_state(app: &AppHandle) {
    quick_type_end(app, None, true);
    settings_close(app);
    mutate(app, |s| if s.card_open() { s.toggle_card() } else { false });
    app.state::<AppState>().visible.store(false, Ordering::Relaxed);
    windows::hide_hud(app);
}

/// Tray: show or hide the whole HUD. Hiding also collapses the card and ends Quick Type.
pub fn toggle_visible(app: &AppHandle) {
    let st = app.state::<AppState>();
    #[cfg(debug_assertions)]
    eprintln!("[cue] hud visible={}", !st.visible.load(Ordering::Relaxed));
    if st.visible.load(Ordering::Relaxed) {
        hide_hud_state(app);
    } else {
        st.visible.store(true, Ordering::Relaxed);
        let _ = windows::show_hud(app);
    }
}

#[cfg(test)]
mod tests {
    /// The uninstaller (windows/hooks.nsh) deletes the key by name: it must be the name this app stores it under.
    #[test]
    fn the_uninstaller_removes_the_key_target_the_app_uses() {
        let hook = include_str!("../windows/hooks.nsh");
        assert!(hook.contains(&format!("/delete:{}", super::KEY_TARGET)));
    }
}
