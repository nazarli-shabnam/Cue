//! Window creation, placement and the stealth flags. HUD = one small window resized to its content;
//! canvas = lazy per-monitor click-through overlay (Tutor mode).
use crate::ctl::AppState;
use crate::hud::Phase;
use crate::win32::{dpi, focus, stealth};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::OnceLock;
use std::thread::ThreadId;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use windows::Win32::Foundation::HWND;

/// The pill carries buttons now; an older settings.json with a narrow pill_width must not squeeze them.
const MIN_PILL_WIDTH: f64 = 440.0;

static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();

pub fn mark_main_thread() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
}

/// Run `f` on the UI thread and return its result (direct call when already there).
pub fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    if MAIN_THREAD.get() == Some(&std::thread::current().id()) {
        return Ok(f());
    }
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())
}

fn raw_hwnd(app: &AppHandle, label: &str) -> Result<isize, String> {
    let w = app.get_webview_window(label).ok_or(format!("no window {label}"))?;
    Ok(w.hwnd().map_err(|e| e.to_string())?.0 as isize) // HWND is !Send; carry it as an integer
}

/// A raw handle carried as an integer (`HWND` is `!Send`) back to an `HWND`.
pub fn hwnd_from(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

pub fn hud_raw(app: &AppHandle) -> Option<isize> {
    raw_hwnd(app, "hud").ok()
}

/// Capture protection is always on in the product. Debug builds only: `CUE_UNPROTECTED=1` turns it off so
/// screenshots can be taken for design review (the HUD is otherwise invisible to every capture API).
fn protect() -> bool {
    !(cfg!(debug_assertions) && std::env::var_os("CUE_UNPROTECTED").is_some())
}

fn apply_flags(app: &AppHandle, label: &str, show: bool) -> Result<(), String> {
    let raw = raw_hwnd(app, label)?;
    let p = protect();
    let is_hud = label == "hud";
    on_main(app, move || {
        let hwnd = HWND(raw as *mut c_void);
        if is_hud {
            stealth::watch_dpi(hwnd);
        }
        if show { stealth::show_no_activate(hwnd, p) } else { stealth::apply(hwnd, p) }
    })??;
    Ok(())
}

pub fn create_hud(app: &AppHandle) -> Result<(), String> {
    let win = WebviewWindowBuilder::new(app, "hud", WebviewUrl::App("hud.html".into()))
        .title("Cue")
        .inner_size(400.0, 44.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .resizable(false)
        .focusable(false) // tao tracks this itself, so its style rewrites keep WS_EX_NOACTIVATE
        .content_protected(protect())
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    // Clickable (buttons, wheel) but never activated: WS_EX_NOACTIVATE + MA_NOACTIVATE keep focus on the user's app.
    // The window is sized to its content, so it never covers clickable area it is not drawing.
    win.set_ignore_cursor_events(false).map_err(|e| e.to_string())?;
    layout(app, Phase::Pill);
    show_hud(app)
}

/// Rule for every window here: any tao call that changes a window flag (show/hide, focusable, cursor events)
/// makes tao rewrite the whole style, so our Win32 flags are applied LAST.
pub fn show_hud(app: &AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("hud") {
        w.show().map_err(|e| e.to_string())?; // keeps tao's own "visible" flag truthful
    }
    apply_flags(app, "hud", false)
}

/// Re-assert the HUD's flags and topmost position (cheap; idempotent).
pub fn raise_hud(app: &AppHandle) {
    let _ = apply_flags(app, "hud", false);
}

pub fn hide_hud(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("hud") {
        let _ = w.hide();
    }
}

/// Re-assert stealth flags on every window we own (after hide/show, display or DPI change).
pub fn reassert(app: &AppHandle) {
    for label in app.webview_windows().keys() {
        let _ = apply_flags(app, label, false);
    }
}

/// Size + anchor the HUD for `phase` on the primary monitor, top-center. Physical pixels.
pub fn layout(app: &AppHandle, phase: Phase) {
    let st = app.state::<AppState>();
    let cfg = &st.settings.hud;
    let (w, h) = match phase {
        Phase::Pill => (cfg.pill_width.max(MIN_PILL_WIDTH), cfg.pill_height),
        Phase::Card | Phase::QuickType | Phase::Settings => (cfg.card_width, *st.card_height.lock().unwrap()),
    };
    let mons = dpi::monitors();
    let Some(m) = mons.iter().find(|m| m.primary).or(mons.first()) else { return };
    let (pw, ph) = ((w * m.scale).round() as i32, (h * m.scale).round() as i32);
    let x = m.x + (m.w - pw) / 2;
    let y = m.y + (cfg.top_offset * m.scale).round() as i32;
    let Some(win) = app.get_webview_window("hud") else { return };
    for _ in 0..2 {
        // twice: the scale factor can change after the first move on mixed-DPI setups
        let _ = win.set_position(PhysicalPosition::new(x, y));
        let _ = win.set_size(PhysicalSize::new(pw.max(1) as u32, ph.max(1) as u32));
    }
}

/// Collapses a burst of display messages into one action. Windows sends several while a display reconfigures, and a DPI
/// message can arrive more than once per change: each message takes a ticket and only the newest ticket may act, once
/// the burst has settled.
pub struct Settle(AtomicU64);

impl Settle {
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }
    /// Note a message; the returned ticket is current until the next message.
    pub fn ticket(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }
    pub fn is_latest(&self, ticket: u64) -> bool {
        self.0.load(Ordering::SeqCst) == ticket
    }
}

pub fn on_display_change(app: &AppHandle) {
    let phase = app.state::<AppState>().hud.lock().unwrap().phase;
    layout(app, phase);
    reassert(app);
}

/// Typing on/off (Quick Type, settings): make the HUD focusable (on) or never-activated again (off). Clicks work either way.
pub fn set_interactive(app: &AppHandle, on: bool) {
    if let Some(w) = app.get_webview_window("hud") {
        // tao first (each call rewrites the window style), our flags last
        let _ = w.set_focusable(on);
    }
    if let Ok(raw) = raw_hwnd(app, "hud") {
        let _ = on_main(app, move || stealth::set_interactive(HWND(raw as *mut c_void), on));
    }
}

pub fn activate_hud(app: &AppHandle) {
    if let Some(raw) = hud_raw(app) {
        focus::activate(raw);
    }
    if let Some(w) = app.get_webview_window("hud") {
        let _ = w.set_focus();
    }
}

// ---- canvas (Tutor mode) -------------------------------------------------------------------------------------

fn canvas_labels(app: &AppHandle) -> Vec<String> {
    app.webview_windows().keys().filter(|l| l.starts_with("canvas-")).cloned().collect()
}

fn canvas_label(monitor_id: usize) -> String {
    format!("canvas-{monitor_id}")
}

/// The monitors (by id) that do not have a canvas yet.
fn monitors_needing_canvas(existing: &[String], monitor_ids: &[usize]) -> Vec<usize> {
    monitor_ids.iter().copied().filter(|id| !existing.contains(&canvas_label(*id))).collect()
}

fn destroy_window(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = w.destroy();
    }
}

fn build_canvas(app: &AppHandle, m: &dpi::Monitor, label: &str) -> Result<(), String> {
    let url = format!("canvas.html?ox={}&oy={}", m.x, m.y);
    let w = WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
        .title("Cue Canvas")
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .resizable(false)
        .focusable(false)
        .content_protected(protect())
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    for _ in 0..2 {
        let _ = w.set_position(PhysicalPosition::new(m.x, m.y));
        let _ = w.set_size(PhysicalSize::new(m.w as u32, m.h as u32));
    }
    w.set_ignore_cursor_events(true).map_err(|e| e.to_string())?;
    w.show().map_err(|e| e.to_string())?;
    apply_flags(app, label, false)
}

/// Make sure every monitor has a canvas. All or nothing: if one cannot be built, the ones this call built are destroyed again
/// and the error is returned, so the next call starts clean instead of finding a partial set and treating it as done.
/// Must run off the main thread (building a window from a main-thread callback deadlocks on Windows).
pub async fn show_canvas(app: AppHandle) -> Result<(), String> {
    let monitors = dpi::monitors();
    let ids: Vec<usize> = monitors.iter().map(|m| m.id).collect();
    let needed = monitors_needing_canvas(&canvas_labels(&app), &ids);
    let mut built: Vec<String> = Vec::new();
    for m in monitors.iter().filter(|m| needed.contains(&m.id)) {
        let label = canvas_label(m.id);
        if let Err(e) = build_canvas(&app, m, &label) {
            destroy_window(&app, &label);
            for l in &built {
                destroy_window(&app, l);
            }
            return Err(e);
        }
        built.push(label);
    }
    Ok(())
}

/// One canvas change at a time: a stop and a start can follow each other quickly (a replaced tutorial), and two tasks
/// building and destroying the same windows would leave the canvas out of step with the tutorial.
static CANVAS_WORK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The canvases exist while a tutorial is running, and not otherwise. Each task reads the state again once it holds the
/// turn, so the last one to run always leaves the windows matching the tutorial as it is then.
pub fn sync_canvas(app: &AppHandle) {
    let a = app.clone();
    // never build/destroy windows from the main thread (deadlock on Windows)
    tauri::async_runtime::spawn(async move {
        let _turn = CANVAS_WORK.lock().await;
        if a.state::<AppState>().hud.lock().unwrap().tutor.is_some() {
            let _ = show_canvas(a).await;
        } else {
            hide_canvas(&a);
        }
    });
}

// ---- companion (the small guide beside the cursor, outside tutorials) --------------------------------------------

/// Logical size of the companion window: big enough for the comet and its tail. Rust moves it with the cursor (moving a window costs no repaint), unlike
/// a full-screen overlay (which cost about half a core while the mouse moved).
pub const COMPANION_SIZE: f64 = 200.0;
const COMPANION: &str = "companion";

pub fn companion_raw(app: &AppHandle) -> Option<isize> {
    raw_hwnd(app, COMPANION).ok()
}

/// Create (first time) or show the companion window at `at` (physical px, top-left). Must run off the main thread.
pub async fn show_companion(app: AppHandle, at: (i32, i32), physical_size: u32) -> Result<(), String> {
    if app.get_webview_window(COMPANION).is_none() {
        WebviewWindowBuilder::new(&app, COMPANION, WebviewUrl::App("companion.html".into()))
            .title("Cue Companion")
            .inner_size(COMPANION_SIZE, COMPANION_SIZE)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .resizable(false)
            .focusable(false)
            .content_protected(protect())
            .focused(false)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
    }
    let w = app.get_webview_window(COMPANION).ok_or("no companion window")?;
    for _ in 0..2 {
        let _ = w.set_position(PhysicalPosition::new(at.0, at.1));
        let _ = w.set_size(PhysicalSize::new(physical_size, physical_size));
    }
    w.set_ignore_cursor_events(true).map_err(|e| e.to_string())?;
    w.show().map_err(|e| e.to_string())?;
    apply_flags(&app, COMPANION, false)
}

pub fn hide_companion(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(COMPANION) {
        let _ = w.hide();
    }
}

pub fn hide_canvas(app: &AppHandle) {
    for l in canvas_labels(app) {
        destroy_window(app, &l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_monitors_without_a_canvas_are_built() {
        let have = |ids: &[usize]| ids.iter().map(|i| format!("canvas-{i}")).collect::<Vec<_>>();
        assert_eq!(monitors_needing_canvas(&[], &[0, 1]), vec![0, 1]);
        assert_eq!(monitors_needing_canvas(&have(&[0]), &[0, 1]), vec![1], "a partial set is completed, not taken as done");
        assert!(monitors_needing_canvas(&have(&[0, 1]), &[0, 1]).is_empty());
        assert_eq!(monitors_needing_canvas(&["hud".to_string()], &[0]), vec![0], "other windows do not count");
    }

    #[test]
    fn a_burst_of_messages_leaves_one_action() {
        let s = Settle::new();
        let tickets: Vec<u64> = (0..5).map(|_| s.ticket()).collect();
        let acting: Vec<bool> = tickets.iter().map(|&t| s.is_latest(t)).collect();
        assert_eq!(acting, [false, false, false, false, true]);
    }

    #[test]
    fn a_later_burst_acts_again() {
        let s = Settle::new();
        let first = s.ticket();
        assert!(s.is_latest(first));
        let second = s.ticket();
        assert!(!s.is_latest(first));
        assert!(s.is_latest(second));
    }
}
