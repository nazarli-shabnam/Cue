//! Foreground-window handling for Quick Type: remember who had focus, take it, give it back.
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
};
use std::ffi::c_void;

/// Raw handle of the current foreground window (0 if none). Raw so it can cross threads.
pub fn foreground() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}

/// Bring `raw` to the foreground. Returns whether it is foreground afterwards.
/// Plain SetForegroundWindow first; if Windows refuses, briefly attach to the foreground thread's input queue.
pub fn activate(raw: isize) -> bool {
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut c_void);
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return false;
        }
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            return true;
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me {
            let _ = AttachThreadInput(me, fg_thread, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(me, fg_thread, false);
        }
        GetForegroundWindow() == hwnd
    }
}
