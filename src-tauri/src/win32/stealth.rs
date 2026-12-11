//! Capture-invisible, non-activating window flags. Idempotent: call after create AND after every show.
//! `apply`/`set_interactive` must run on the thread that owns the window (SetWindowSubclass requirement).
use serde::Serialize;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, MA_NOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_ASYNCWINDOWPOS, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_MOUSEACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

/// WDA_EXCLUDEFROMCAPTURE requires Windows 10 version 2004.
pub const MIN_BUILD: u32 = 19041;
const SUBCLASS_ID: usize = 0xC0E0_0001;

/// The one window (if any) currently allowed to be activated (Quick Type). 0 = none.
static INTERACTIVE_HWND: AtomicIsize = AtomicIsize::new(0);
static DISPLAY_HOOK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Register a callback fired (on the UI thread, inside the window proc) on display / DPI changes.
pub fn set_display_hook(f: impl Fn() + Send + Sync + 'static) {
    let _ = DISPLAY_HOOK.set(Box::new(f));
}

#[derive(Debug, Serialize, Clone)]
pub struct State {
    pub affinity: u32,
    pub ex_style: u32,
    pub topmost: bool,
    pub noactivate: bool,
    pub toolwindow: bool,
}

pub fn os_build() -> u32 {
    let mut v = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = RtlGetVersion(&mut v);
    }
    v.dwBuildNumber
}

fn is_interactive(hwnd: HWND) -> bool {
    INTERACTIVE_HWND.load(Ordering::Relaxed) == hwnd.0 as isize
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE if !is_interactive(hwnd) => return LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            if let Some(hook) = DISPLAY_HOOK.get() {
                hook();
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub fn apply(hwnd: HWND, protect: bool) -> Result<State, String> {
    if os_build() < MIN_BUILD {
        return Err(format!("unsupported OS build {} (< {MIN_BUILD})", os_build()));
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let base = ex | (WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
        let want = if is_interactive(hwnd) {
            base & !(WS_EX_NOACTIVATE.0 as isize)
        } else {
            base | WS_EX_NOACTIVATE.0 as isize
        };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
        )
        .map_err(|e| format!("SetWindowPos: {e}"))?;
        if !SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, 0).as_bool() {
            return Err("SetWindowSubclass failed".into());
        }
    }
    set_protection(hwnd, protect)?;
    read(hwnd)
}

/// Quick Type: allow this window to take focus (true) or return it to read-only/non-activating (false).
/// Capture protection is preserved either way.
pub fn set_interactive(hwnd: HWND, on: bool) -> Result<State, String> {
    if on {
        INTERACTIVE_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    } else if is_interactive(hwnd) {
        INTERACTIVE_HWND.store(0, Ordering::Relaxed);
    }
    let protected = read(hwnd)?.affinity == WDA_EXCLUDEFROMCAPTURE.0;
    apply(hwnd, protected)
}

pub fn set_protection(hwnd: HWND, protect: bool) -> Result<(), String> {
    let flag = if protect { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
    unsafe { SetWindowDisplayAffinity(hwnd, flag) }.map_err(|e| format!("SetWindowDisplayAffinity: {e}"))
}

pub fn read(hwnd: HWND) -> Result<State, String> {
    let mut affinity = 0u32;
    unsafe {
        GetWindowDisplayAffinity(hwnd, &mut affinity).map_err(|e| format!("GetWindowDisplayAffinity: {e}"))?;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        Ok(State {
            affinity,
            ex_style: ex,
            topmost: ex & WS_EX_TOPMOST.0 != 0,
            noactivate: ex & WS_EX_NOACTIVATE.0 != 0,
            toolwindow: ex & WS_EX_TOOLWINDOW.0 != 0,
        })
    }
}

/// Move a window's top-left to a physical-pixel point without activating, resizing or re-stacking it. Asynchronous, so the
/// caller never waits on the window's thread (the companion follows the cursor from its own thread).
pub fn move_to(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

/// Show without activation, then re-assert (the toolkit may reset styles on show).
pub fn show_no_activate(hwnd: HWND, protect: bool) -> Result<State, String> {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    apply(hwnd, protect)
}
