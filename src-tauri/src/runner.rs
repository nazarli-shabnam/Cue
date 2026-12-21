//! Runs a tutorial: global hooks feed events to one consumer thread, which hit-tests them against the current
//! step, advances the session and tells the canvas and HUD. Hooks never block or swallow input (see win32/hooks.rs).
use crate::ctl::{self, AppState};
use crate::hotkeys::Keymap;
use crate::hud::TutorView;
use crate::tutor::{parse_chord, resolve_rect, ClickTracker, Edge, Expect, Lookup, Rect, Session, Step, Target, WindowMatch};
use crate::tutorials;
use crate::win32::hooks::{self, Hooks, InputEvent};
use crate::win32::target;
use serde::Serialize;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const NOT_QUITE: &str = "Not quite, click inside the ring";
const LOOKING: &str = "Looking for the control...";
const NOT_FOUND: &str = "Couldn't find it on screen. Click to try again";

pub struct Active {
    session: Session,
    hooks: Hooks,
    tracker: ClickTracker,
    /// The target window is missing (closed/minimised); the ring is hidden until it returns.
    waiting: bool,
    /// Last ring sent to the canvas, to re-sync only when the window moved.
    last: Option<Rect>,
    /// Target window found for this step; a full window search runs only when it is gone.
    hwnd: Option<(WindowMatch, isize)>,
    /// Feedback line for the pill (cleared at each step start).
    status: Option<String>,
    /// Run-time lookup of the current step's `find` target.
    lookup: Lookup,
    /// The question this tutorial was planned for (None for hand-written tutorials): what "Re-plan" asks again.
    question: Option<String>,
    /// An automatic re-plan was already made for this tutorial (or is running): a second failure waits for the user's "Re-plan".
    auto_replanned: bool,
}

/// Physical-pixel ring + step number, as the canvas draws it.
#[derive(Debug, Clone, Serialize, PartialEq)]
struct Marker {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    step: usize,
    total: usize,
    /// Shown in the companion's bubble next to the target.
    instruction: String,
}

/// Latest marker, re-sent when a canvas finishes loading (it may be created after the first emit).
/// Debug: QPC stamp of the hook event being verified, consumed when the next ring is emitted (0 = none).
#[cfg(debug_assertions)]
static VERIFY_QPC: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

static MARKER: Mutex<Option<Marker>> = Mutex::new(None);

enum Resolved {
    Ready(Rect, Option<isize>),
    /// No ring; the string is the pill's status line.
    Waiting(String),
}

/// The step's target window (frontmost match, remembered while it stays usable): handle, visible frame and DPI.
fn window_for(m: &WindowMatch, cache: &mut Option<(WindowMatch, isize)>) -> Option<(isize, (Rect, u32))> {
    let cached = cache
        .as_ref()
        .filter(|(cm, h)| cm == m && target::is_usable(*h))
        .and_then(|(_, h)| target::frame(*h).map(|f| (*h, f)));
    let found = cached.or_else(|| target::find_window(m).and_then(|h| target::frame(h).map(|f| (h, f))));
    *cache = found.map(|(h, _)| (m.clone(), h));
    found
}

fn resolve(t: &Target, cache: &mut Option<(WindowMatch, isize)>, lookup: &Lookup) -> Resolved {
    let rect = t.rect.unwrap_or_default();
    let Some(m) = &t.window else {
        return Resolved::Ready(Rect::new(rect[0] as i32, rect[1] as i32, rect[2] as i32, rect[3] as i32), None);
    };
    let Some((h, (frame, dpi))) = window_for(m, cache) else {
        return Resolved::Waiting(format!("Waiting for {}", m.exe.clone().or_else(|| m.title.clone()).unwrap_or_default()));
    };
    if t.find.is_none() {
        return Resolved::Ready(resolve_rect(frame, dpi, t.anchor, rect), Some(h));
    }
    match lookup.rect(frame) {
        Some(r) => Resolved::Ready(r, Some(h)),
        None if lookup.is_failed() => Resolved::Waiting(NOT_FOUND.into()),
        None => Resolved::Waiting(LOOKING.into()), // pending, or the window was resized and ensure_ground looks again
    }
}

/// Start looking for the current step's `find` target once its window exists (and again after the window was resized or the
/// user asked to retry). The lookup takes seconds, so it runs off the tutor lock and its answer is dropped if the step changed.
fn ensure_ground(app: &AppHandle, a: &mut Active) {
    let (m, query) = match a.session.current().and_then(|s| s.target.as_ref()) {
        Some(Target { window: Some(m), find: Some(q), .. }) => (m.clone(), q.clone()),
        _ => return,
    };
    let Some((h, (frame, _))) = window_for(&m, &mut a.hwnd) else { return };
    let Some(epoch) = a.lookup.start(frame) else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let sidecar = app.state::<crate::sidecar::Handle>().inner().clone();
        let found = crate::ground::find(&sidecar, h, &query).await;
        let st = app.state::<AppState>();
        let mut g = st.tutor.lock().unwrap();
        let Some(a) = g.as_mut() else { return };
        let rect = found.as_ref().ok().and_then(|h| h.as_ref()).map(|h| h.rect);
        if !a.lookup.finish(epoch, rect, frame) {
            return; // the step changed while we were looking
        }
        #[cfg(debug_assertions)]
        match &found {
            Ok(Some(hit)) => {
                let r = hit.rect;
                eprintln!("[cue] found '{query}' via {} in {} ms rect=[{},{},{},{}]", hit.stage, hit.ms, r.x, r.y, r.w, r.h)
            }
            Ok(None) => eprintln!("[cue] could not find '{query}'"),
            Err(e) => eprintln!("[cue] find '{query}' failed: {e}"),
        }
        a.last = None;
        show(&app, a);
        // The planner guesses the labels of controls that are not on screen yet: the first miss is retried once by itself.
        let parts = if should_auto_replan(a.lookup.is_failed(), a.question.is_some(), a.auto_replanned) {
            a.auto_replanned = true; // also stops a second trigger while the model is thinking
            // Only the tutorial's own window may be read: this runs without the user asking, so never whatever is in front now.
            a.hwnd.as_ref().map(|(_, h)| *h).zip(replan_parts(a))
        } else {
            None
        };
        drop(g);
        if let Some((window, (question, done))) = parts {
            #[cfg(debug_assertions)]
            eprintln!("[cue] step target not found: re-planning once automatically");
            crate::planner::plan(&app, &question, window, Some(crate::planner::Replan { done, auto_replanned: true }));
        }
    });
}

/// Pure rule: re-plan by itself only for a planned tutorial whose lookup failed, and only once.
fn should_auto_replan(lookup_failed: bool, planned: bool, already: bool) -> bool {
    lookup_failed && planned && !already
}

fn set_marker(app: &AppHandle, m: Option<Marker>) {
    *MARKER.lock().unwrap() = m.clone();
    match m {
        Some(m) => {
            let _ = app.emit("render-target", m);
            #[cfg(debug_assertions)]
            {
                let q = VERIFY_QPC.swap(0, std::sync::atomic::Ordering::Relaxed);
                if q != 0 {
                    eprintln!("[cue] hook->emit {} us", hooks::qpc_to_us(hooks::qpc_now() - q));
                }
            }
        }
        None => {
            #[cfg(debug_assertions)]
            VERIFY_QPC.store(0, std::sync::atomic::Ordering::Relaxed);
            let _ = app.emit("clear-target", ());
        }
    }
}

/// Canvas finished loading: give it the current ring.
pub fn resend_marker(app: &AppHandle) {
    let m = MARKER.lock().unwrap().clone();
    if let Some(m) = m {
        let _ = app.emit("render-target", m);
    }
}

/// Resolve the current step's target, update the ring and the pill. The status line is replaced by "Waiting for ..." while the target is missing.
fn show(app: &AppHandle, a: &mut Active) {
    ensure_ground(app, a);
    let Some(step) = a.session.current() else { return };
    let (instruction, step_no, total) = (step.instruction.clone(), a.session.index() + 1, a.session.total());
    let mut status = a.status.clone();
    match step.target.as_ref().map(|t| resolve(t, &mut a.hwnd, &a.lookup)) {
        Some(Resolved::Ready(r, _)) => {
            #[cfg(debug_assertions)]
            if a.waiting {
                eprintln!("[cue] resumed");
            }
            a.waiting = false;
            if a.last != Some(r) {
                a.last = Some(r);
                set_marker(app, Some(Marker { x: r.x, y: r.y, w: r.w, h: r.h, step: step_no, total, instruction: instruction.clone() }));
            }
        }
        Some(Resolved::Waiting(line)) => {
            #[cfg(debug_assertions)]
            if !a.waiting {
                eprintln!("[cue] {line}");
            }
            a.waiting = true;
            a.last = None;
            set_marker(app, None);
            status = Some(line);
        }
        None => {
            a.waiting = false;
            a.last = None;
            set_marker(app, None);
        }
    }
    let replan = a.lookup.is_failed() && a.question.is_some();
    let view = Some(TutorView { step: step_no, total, instruction, status, replan });
    ctl::mutate(app, |s| {
        if s.tutor == view {
            return false;
        }
        s.tutor = view;
        true
    });
}

/// Arm the hooks for the current step, then show it. The mouse hook is reinstalled each step because Windows
/// silently drops a hook that ever times out.
fn begin_step(app: &AppHandle, a: &mut Active) {
    a.hooks.reinstall_mouse();
    a.tracker.reset();
    let chord = match a.session.current().map(|s| &s.expect) {
        Some(Expect::Hotkey { keys }) => parse_chord(keys).ok(),
        _ => None,
    };
    a.hooks.expect_chord(chord);
    a.last = None;
    a.status = None;
    a.lookup.reset();
    show(app, a);
    #[cfg(debug_assertions)]
    eprintln!("[cue] step {}/{}", a.session.index() + 1, a.session.total()); // after the ring: logging costs ms
}

fn click_inside(step: &Step, cache: &mut Option<(WindowMatch, isize)>, lookup: &Lookup, x: i32, y: i32) -> bool {
    let Some(t) = &step.target else { return false };
    match resolve(t, cache, lookup) {
        Resolved::Ready(r, win) => {
            r.contains(x, y) && win.is_none_or(|w| target::root_window_at(x, y) == Some(w))
        }
        Resolved::Waiting(_) => false,
    }
}

/// True when the tutorial just finished.
fn advance(app: &AppHandle, a: &mut Active) -> bool {
    let marker = MARKER.lock().unwrap().clone();
    if let Some(m) = marker {
        let _ = app.emit("step-verified", m);
    }
    if a.session.advance() {
        return true;
    }
    begin_step(app, a);
    false
}

/// Debug latency probe: remember when the verifying input hit the hook.
fn note_verified(_qpc: i64) {
    #[cfg(debug_assertions)]
    VERIFY_QPC.store(_qpc, std::sync::atomic::Ordering::Relaxed);
}

fn on_event(app: &AppHandle, a: &mut Active, ev: InputEvent) -> bool {
    match ev {
        InputEvent::Mouse { edge, button, x, y, qpc } => {
            let Some(step) = a.session.current().cloned() else { return false };
            let Expect::Click { button: want } = step.expect else { return false };
            let inside = click_inside(&step, &mut a.hwnd, &a.lookup, x, y);
            let ok = a.tracker.on_event(edge, button, want, inside);
            if ok {
                note_verified(qpc);
                return advance(app, a);
            }
            if edge == Edge::Up && button == want {
                a.last = None; // re-resolve: the window may have moved
                a.lookup.retry(); // a click after "couldn't find it" asks for another look
                a.status = Some(NOT_QUITE.into());
                show(app, a);
            }
            false
        }
        InputEvent::Chord { qpc } => {
            if !matches!(a.session.current().map(|s| &s.expect), Some(Expect::Hotkey { .. })) {
                return false;
            }
            note_verified(qpc);
            advance(app, a)
        }
    }
}

/// Ticks (500 ms each) between hook re-installs; covers resume from sleep and silently dropped hooks.
const WATCHDOG_TICKS: u32 = 60;

fn consume(app: AppHandle, rx: Receiver<InputEvent>) {
    let mut idle_ticks = 0u32;
    loop {
        let ev = rx.recv_timeout(Duration::from_millis(500));
        if matches!(ev, Err(RecvTimeoutError::Disconnected)) {
            break; // session stopped: Hooks dropped
        }
        let finished = {
            let st = app.state::<AppState>();
            let mut g = st.tutor.lock().unwrap();
            let Some(a) = g.as_mut() else { break };
            match ev {
                Ok(e) => on_event(&app, a, e),
                Err(_) => {
                    // tick: notice the target window closing/returning/moving
                    idle_ticks += 1;
                    if idle_ticks >= WATCHDOG_TICKS && !a.tracker.is_pressed() {
                        idle_ticks = 0;
                        a.hooks.reinstall_mouse();
                    }
                    let has_target = a.session.current().is_some_and(|s| s.target.is_some());
                    if has_target {
                        show(&app, a);
                    }
                    false
                }
            }
        };
        if finished {
            stop(&app, Some("Tutorial complete"));
            break;
        }
    }
}

fn tutorials_dir(app: &AppHandle) -> std::path::PathBuf {
    app.state::<crate::ctl::AppState>().config_dir.join("tutorials")
}

pub fn list(app: &AppHandle) -> (Vec<tutorials::Entry>, Vec<String>) {
    tutorials::list(&tutorials_dir(app))
}

pub fn start(app: &AppHandle, id: &str) {
    let loaded = tutorials::load(&tutorials_dir(app), id);
    start_loaded(app, loaded, None, false);
}

/// Debug only: `CUE_TUTORIAL=<path>`.
pub fn start_file(app: &AppHandle, path: &std::path::Path) {
    start_loaded(app, tutorials::load_file(path), None, false);
}

/// Run a tutorial the planner produced, replacing any running one.
pub fn start_tutorial(app: &AppHandle, tutorial: crate::tutor::Tutorial, question: Option<String>, auto_replanned: bool) {
    start_loaded(app, Ok(tutorial), question, auto_replanned);
}

/// For "Re-plan": the question this tutorial answers and the instructions of the steps already completed.
pub fn replan_info(app: &AppHandle) -> Option<(String, Vec<String>)> {
    let st = app.state::<AppState>();
    let g = st.tutor.lock().unwrap();
    replan_parts(g.as_ref()?)
}

fn replan_parts(a: &Active) -> Option<(String, Vec<String>)> {
    let done = a.session.tutorial.steps[..a.session.index()].iter().map(|s| s.instruction.clone()).collect();
    Some((a.question.clone()?, done))
}

fn start_loaded(app: &AppHandle, loaded: Result<crate::tutor::Tutorial, String>, question: Option<String>, auto_replanned: bool) {
    stop(app, None); // fully release the previous session's hooks first
    let tutorial = match loaded {
        Ok(t) => t,
        Err(e) => {
            #[cfg(debug_assertions)]
            eprintln!("[cue] tutorial not started: {e}");
            return ctl::flash(app, &e);
        }
    };
    let keymap = app.state::<Arc<Keymap>>();
    let conflict = tutorial.steps.iter().find_map(|s| match &s.expect {
        Expect::Hotkey { keys } => keymap.tutorial_conflict(keys),
        _ => None,
    });
    if let Some(e) = conflict {
        return ctl::flash(app, &e);
    }
    let (hooks, rx) = match Hooks::start() {
        Ok(v) => v,
        Err(e) => return ctl::flash(app, &e),
    };
    let st = app.state::<AppState>();
    {
        let mut g = st.tutor.lock().unwrap();
        let mut a = Active { session: Session::new(tutorial), hooks, tracker: ClickTracker::default(), waiting: false, last: None, hwnd: None, status: None, lookup: Lookup::default(), question, auto_replanned };
        begin_step(app, &mut a);
        *g = Some(a);
    }
    app.state::<Arc<Keymap>>().sync_tutor_keys(app, true);
    let a2 = app.clone();
    std::thread::spawn(move || consume(a2, rx));
}

/// End the session (no-op when none). Tutor mode stays on.
pub fn stop(app: &AppHandle, message: Option<&str>) {
    let active = app.state::<AppState>().tutor.lock().unwrap().take();
    let Some(active) = active else { return };
    drop(active); // unhooks both hooks and joins the hook thread, outside the lock
    #[cfg(debug_assertions)]
    eprintln!("[cue] tutorial stopped; slowest hook callback {} us", hooks::take_max_callback_us());
    set_marker(app, None);
    ctl::mutate(app, |s| s.tutor.take().is_some());
    app.state::<Arc<Keymap>>().sync_tutor_keys(app, false);
    if let Some(m) = message {
        ctl::flash(app, m);
    }
}

/// Skip (forward) or go back one step.
pub fn navigate(app: &AppHandle, forward: bool) {
    let finished = {
        let st = app.state::<AppState>();
        let mut g = st.tutor.lock().unwrap();
        let Some(a) = g.as_mut() else { return };
        let done = if forward {
            a.session.advance()
        } else {
            a.session.back();
            false
        };
        if !done {
            begin_step(app, a);
        }
        done
    };
    if finished {
        stop(app, Some("Tutorial complete"));
    }
}

#[cfg(test)]
mod tests {
    use super::should_auto_replan;

    #[test]
    fn auto_replan_only_for_a_planned_tutorial_whose_lookup_failed_and_only_once() {
        assert!(should_auto_replan(true, true, false));
        assert!(!should_auto_replan(false, true, false), "lookup has not failed");
        assert!(!should_auto_replan(true, false, false), "hand-written tutorial has no question to ask again");
        assert!(!should_auto_replan(true, true, true), "already used once: the pill takes over");
    }
}
