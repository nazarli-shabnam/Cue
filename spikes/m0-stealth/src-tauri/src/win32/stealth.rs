//! Capture-invisible, non-activating window flags. Idempotent: call after create AND after every show.
use serde::Serialize;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowLongPtrW, SetWindowDisplayAffinity, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, MA_NOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WM_MOUSEACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

/// WDA_EXCLUDEFROMCAPTURE requires Windows 10 version 2004.
pub const MIN_BUILD: u32 = 19041;
const SUBCLASS_ID: usize = 0xC0E0_0001;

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

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// Must run on the thread that owns `hwnd` (SetWindowSubclass requirement).
pub fn apply(hwnd: HWND, protect: bool) -> Result<State, String> {
    if os_build() < MIN_BUILD {
        return Err(format!("unsupported OS build {} (< {MIN_BUILD})", os_build()));
    }
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = ex | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize;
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

/// Show without activation, then re-assert (the toolkit may reset styles on show).
pub fn show_no_activate(hwnd: HWND, protect: bool) -> Result<State, String> {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    apply(hwnd, protect)
}
