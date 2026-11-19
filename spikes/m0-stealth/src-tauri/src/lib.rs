mod win32;

use serde::Serialize;
use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use win32::{dpi, stealth};
use windows::Win32::Foundation::HWND;

static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();
static PROTECT: Mutex<bool> = Mutex::new(true);
/// Spike-only test control port (loopback, throwaway). Lets verify scripts drive the app without UI clicks.
const CONTROL_ADDR: &str = "127.0.0.1:47831";

fn protect() -> bool {
    *PROTECT.lock().unwrap()
}

/// Run `f` on the main (UI) thread and return its result. Direct call if already there.
fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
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

fn canvas_labels(app: &AppHandle) -> Vec<String> {
    app.webview_windows().keys().filter(|l| l.starts_with("canvas-")).cloned().collect()
}

fn apply_to(app: &AppHandle, label: &str, show: bool) -> Result<stealth::State, String> {
    let w = app.get_webview_window(label).ok_or(format!("no window {label}"))?;
    let raw = w.hwnd().map_err(|e| e.to_string())?.0 as isize; // HWND is !Send; pass as integer
    let p = protect();
    on_main(app, move || {
        let hwnd = HWND(raw as *mut c_void);
        if show { stealth::show_no_activate(hwnd, p) } else { stealth::apply(hwnd, p) }
    })?
}

fn create_hud(app: &AppHandle) -> Result<(), String> {
    WebviewWindowBuilder::new(app, "hud", WebviewUrl::App("hud.html".into()))
        .title("Cue HUD")
        .inner_size(420.0, 260.0)
        .position(40.0, 40.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .build()
        .map_err(|e| e.to_string())?;
    apply_to(app, "hud", true).map(|_| ())
}

#[derive(Serialize)]
struct Info {
    os_build: u32,
    per_monitor_v2: bool,
    protect: bool,
    monitors: Vec<dpi::Monitor>,
    windows: Vec<(String, Option<stealth::State>, Option<(i32, i32, u32, u32)>)>,
}

fn info(app: &AppHandle) -> Result<Info, String> {
    let a = app.clone();
    let (v2, os) = on_main(app, || (dpi::is_per_monitor_v2(), stealth::os_build()))?;
    let mut windows = vec![];
    for (label, w) in a.webview_windows() {
        let st = w.hwnd().ok().and_then(|h| stealth::read(h).ok());
        let geo = match (w.outer_position(), w.inner_size()) {
            (Ok(p), Ok(s)) => Some((p.x, p.y, s.width, s.height)),
            _ => None,
        };
        windows.push((label, st, geo));
    }
    Ok(Info { os_build: os, per_monitor_v2: v2, protect: protect(), monitors: dpi::monitors(), windows })
}

async fn show_canvas(app: AppHandle) -> Result<(), String> {
    if !canvas_labels(&app).is_empty() {
        return Ok(());
    }
    for m in dpi::monitors() {
        let label = format!("canvas-{}", m.id);
        let url = format!("canvas.html?ox={}&oy={}", m.x, m.y);
        let w = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url.into()))
            .title("Cue Canvas")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
        // Builder sizes are logical; place in PHYSICAL px, twice (scale factor can change after the move).
        for _ in 0..2 {
            w.set_position(PhysicalPosition::new(m.x, m.y)).map_err(|e| e.to_string())?;
            w.set_size(PhysicalSize::new(m.w as u32, m.h as u32)).map_err(|e| e.to_string())?;
        }
        w.set_ignore_cursor_events(true).map_err(|e| e.to_string())?;
        apply_to(&app, &label, true)?;
    }
    Ok(())
}

fn hide_canvas(app: &AppHandle) -> Result<(), String> {
    for l in canvas_labels(app) {
        if let Some(w) = app.get_webview_window(&l) {
            w.destroy().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn draw_ring(app: &AppHandle, x: i32, y: i32, w: i32, h: i32) -> Result<(), String> {
    for l in canvas_labels(app) {
        app.emit_to(l, "render-target", serde_json::json!({"x": x, "y": y, "w": w, "h": h}))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn ring_center(app: &AppHandle) -> Result<(), String> {
    let m = dpi::monitors().into_iter().next().ok_or("no monitor")?;
    draw_ring(app, m.x + m.w / 2 - 100, m.y + m.h / 2 - 100, 200, 200)
}

fn set_protection(app: &AppHandle, on: bool) -> Result<(), String> {
    *PROTECT.lock().unwrap() = on;
    for w in app.webview_windows().values() {
        let raw = w.hwnd().map_err(|e| e.to_string())?.0 as isize;
        on_main(app, move || stealth::set_protection(HWND(raw as *mut c_void), on))??;
    }
    Ok(())
}

fn reassert(app: &AppHandle) -> Result<(), String> {
    for label in app.webview_windows().keys() {
        apply_to(app, label, false)?;
    }
    Ok(())
}

fn hud_visible(app: &AppHandle, visible: bool) -> Result<(), String> {
    let w = app.get_webview_window("hud").ok_or("no hud")?;
    if visible {
        apply_to(app, "hud", true).map(|_| ())
    } else {
        w.hide().map_err(|e| e.to_string())
    }
}

fn js<T: Serialize>(r: Result<T, String>) -> Result<serde_json::Value, String> {
    r.map(|v| serde_json::to_value(v).unwrap_or_default())
}

#[tauri::command]
async fn show_canvas_cmd(app: AppHandle) -> Result<serde_json::Value, String> {
    show_canvas(app.clone()).await?;
    js(info(&app))
}
#[tauri::command]
async fn hide_canvas_cmd(app: AppHandle) -> Result<(), String> {
    hide_canvas(&app)
}
#[tauri::command]
async fn ring_center_cmd(app: AppHandle) -> Result<(), String> {
    ring_center(&app)
}
#[tauri::command]
async fn set_protection_cmd(app: AppHandle, on: bool) -> Result<(), String> {
    set_protection(&app, on)
}
#[tauri::command]
async fn reassert_cmd(app: AppHandle) -> Result<serde_json::Value, String> {
    reassert(&app)?;
    js(info(&app))
}
#[tauri::command]
async fn info_cmd(app: AppHandle) -> Result<serde_json::Value, String> {
    js(info(&app))
}

/// Line protocol: `info | canvas on|off | ring X Y W H | clear | protect on|off | reassert | hud show|hide`.
fn handle(app: &AppHandle, line: &str) -> Result<serde_json::Value, String> {
    let p: Vec<&str> = line.split_whitespace().collect();
    let n = |i: usize| p.get(i).and_then(|s| s.parse::<i32>().ok()).ok_or(format!("bad arg {i}"));
    match p.as_slice() {
        ["info"] => js(info(app)),
        ["canvas", "on"] => {
            tauri::async_runtime::block_on(show_canvas(app.clone()))?;
            js(info(app))
        }
        ["canvas", "off"] => hide_canvas(app).map(|_| "ok".into()),
        ["ring", ..] => draw_ring(app, n(1)?, n(2)?, n(3)?, n(4)?).map(|_| "ok".into()),
        ["clear"] => app.emit("clear-target", ()).map(|_| "ok".into()).map_err(|e| e.to_string()),
        ["protect", v] => set_protection(app, *v == "on").map(|_| "ok".into()),
        ["reassert"] => {
            reassert(app)?;
            js(info(app))
        }
        ["hud", v] => hud_visible(app, *v == "show").map(|_| "ok".into()),
        _ => Err(format!("unknown command: {line}")),
    }
}

fn spawn_control(app: AppHandle) {
    // Opt-in only: no token in the environment means no listener at all.
    let token = match std::env::var("CUE_M0_CONTROL_TOKEN") {
        Ok(t) if t.len() >= 16 => t,
        _ => return,
    };
    std::thread::spawn(move || {
        let Ok(listener) = TcpListener::bind(CONTROL_ADDR) else { return };
        for stream in listener.incoming().flatten() {
            let mut out = stream.try_clone().unwrap();
            let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
            // First line must be the token; anything else (e.g. a browser's HTTP request line) is dropped.
            if lines.next().as_deref() != Some(token.as_str()) {
                continue;
            }
            for line in lines {
                let reply = match handle(&app, line.trim()) {
                    Ok(v) => serde_json::json!({"ok": v}),
                    Err(e) => serde_json::json!({"err": e}),
                };
                let _ = writeln!(out, "{reply}");
            }
        }
    });
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            show_canvas_cmd,
            hide_canvas_cmd,
            ring_center_cmd,
            set_protection_cmd,
            reassert_cmd,
            info_cmd
        ])
        .setup(|app| {
            let _ = MAIN_THREAD.set(std::thread::current().id());
            create_hud(app.handle())?;
            spawn_control(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running cue m0");
}
