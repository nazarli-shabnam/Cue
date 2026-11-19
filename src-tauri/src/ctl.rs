//! Controller: applies HUD actions to the state machine, then syncs windows, hotkeys and the webview.
//! Every state change goes through `mutate`; side effects live only in `sync`.
use crate::hotkeys::{Action, Keymap};
use crate::hud::{Content, HudState, Listen, Mode, Phase, Who};
use crate::settings::Settings;
use crate::win32::focus;
use crate::windows;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;

pub struct AppState {
    pub hud: Mutex<HudState>,
    pub settings: Settings,
    pub settings_warning: Option<String>,
    /// Window that had focus before Quick Type took it (raw HWND, 0 = none).
    pub prev_fg: AtomicIsize,
    /// Last card height reported by the webview, logical px.
    pub card_height: Mutex<f64>,
    pub visible: AtomicBool,
    /// Running tutorial, if any (see runner.rs).
    pub tutor: Mutex<Option<crate::runner::Active>>,
    /// Set while the Python sidecar is down (see sidecar.rs).
    pub sidecar_warning: Mutex<Option<String>>,
}

impl AppState {
    pub fn new(settings: Settings, settings_warning: Option<String>, hud: HudState) -> Self {
        Self {
            hud: Mutex::new(hud),
            settings,
            settings_warning,
            prev_fg: AtomicIsize::new(0),
            card_height: Mutex::new(160.0),
            visible: AtomicBool::new(true),
            tutor: Mutex::new(None),
            sidecar_warning: Mutex::new(None),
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
        let (enter, exit) = (new.phase == Phase::QuickType, old.phase == Phase::QuickType);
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
    if old.mode != new.mode {
        let a = app.clone();
        let tutor = new.mode == Mode::Tutor;
        // never build/destroy windows from the main thread (deadlock on Windows)
        tauri::async_runtime::spawn(async move {
            if tutor {
                let _ = windows::show_canvas(a).await;
            } else {
                windows::hide_canvas(&a);
            }
        });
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
        }
        "audio_status" => {
            let state = p["state"].as_str().unwrap_or("");
            #[cfg(debug_assertions)]
            eprintln!("[cue] audio {state}");
            mutate(app, |s| s.apply_audio(state, p["message"].as_str()));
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
        _ => {}
    }
    if !visible(app) {
        return; // hidden HUD ignores hotkeys
    }
    match action {
        Action::AnswerToggle => answer_toggle(app),
        Action::QuickType => quick_type_begin(app),
        Action::ModeToggle => {
            mutate(app, |s| s.toggle_mode());
        }
        Action::ScrollUp => scroll(app, -1),
        Action::ScrollDown => scroll(app, 1),
        Action::CopyCode => copy_code(app),
        Action::TutorNext | Action::TutorBack | Action::TutorStop => {}
    }
}

#[cfg(debug_assertions)]
fn fill_sample_if_empty(c: &mut Content) {
    if c.question.is_none() {
        *c = crate::dev_mock::sample();
    }
}
#[cfg(not(debug_assertions))]
fn fill_sample_if_empty(_c: &mut Content) {}

#[cfg(debug_assertions)]
fn mock_answer(q: &str) -> Content {
    crate::dev_mock::answer_for(q)
}
#[cfg(not(debug_assertions))]
fn mock_answer(q: &str) -> Content {
    Content { question: Some(q.to_string()), ..Content::default() }
}

fn answer_toggle(app: &AppHandle) {
    mutate(app, |s| {
        let changed = s.toggle_card();
        if changed && s.card_open() {
            fill_sample_if_empty(&mut s.content);
        }
        changed
    });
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
        let ch = s.end_quick_type(submitted.clone());
        if ch && has_text {
            s.content = mock_answer(submitted.as_deref().unwrap_or_default());
        }
        ch
    });
    if ended && restore {
        let prev = app.state::<AppState>().prev_fg.swap(0, Ordering::Relaxed);
        focus::activate(prev);
    }
}

pub fn quick_type_submit(app: &AppHandle, text: String) {
    let t = text.trim().to_string();
    quick_type_end(app, if t.is_empty() { None } else { Some(t) }, true);
}

pub fn card_height(app: &AppHandle, logical: f64) {
    let st = app.state::<AppState>();
    let h = logical.clamp(st.settings.hud.pill_height, st.settings.hud.card_max_height);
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

/// Tray: show or hide the whole HUD. Hiding also collapses the card and ends Quick Type.
pub fn toggle_visible(app: &AppHandle) {
    let st = app.state::<AppState>();
    if st.visible.load(Ordering::Relaxed) {
        quick_type_end(app, None, true);
        mutate(app, |s| if s.card_open() { s.toggle_card() } else { false });
        st.visible.store(false, Ordering::Relaxed);
        windows::hide_hud(app);
    } else {
        st.visible.store(true, Ordering::Relaxed);
        let _ = windows::show_hud(app);
    }
}

pub fn toggle_mode(app: &AppHandle) {
    mutate(app, |s| s.toggle_mode());
}
