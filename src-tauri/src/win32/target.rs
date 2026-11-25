//! Finding the window a tutorial step points at, and what is under the cursor. Physical pixels throughout.
use crate::tutor::{Rect, WindowMatch};
use std::ffi::c_void;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, WindowFromPoint, GA_ROOT,
};

fn exe_name(h: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(proc);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().map(str::to_string)
    }
}

fn title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

struct Search<'a> {
    m: &'a WindowMatch,
    own_pid: u32,
    found: isize,
}

unsafe extern "system" fn visit(h: HWND, lp: LPARAM) -> BOOL {
    let s = &mut *(lp.0 as *mut Search);
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return BOOL::from(true);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == s.own_pid || title(h).is_empty() {
        return BOOL::from(true); // skip our own overlays and untitled helper windows
    }
    let exe_ok = s.m.exe.as_ref().is_none_or(|e| exe_name(h).is_some_and(|n| n.eq_ignore_ascii_case(e)));
    let title_ok = s.m.title.as_ref().is_none_or(|t| title(h).to_lowercase().contains(&t.to_lowercase()));
    if exe_ok && title_ok {
        s.found = h.0 as isize;
        return BOOL::from(false); // EnumWindows walks top-down in z-order: first hit is the frontmost
    }
    BOOL::from(true)
}

/// Frontmost visible, non-minimised, non-Cue top-level window matching `m` (raw HWND).
pub fn find_window(m: &WindowMatch) -> Option<isize> {
    let mut s = Search { m, own_pid: std::process::id(), found: 0 };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut s as *mut _ as isize));
    }
    (s.found != 0).then_some(s.found)
}

/// The top-level window that `raw` belongs to and its exe name; None when it is gone, has no exe, or is one of Cue's own windows.
pub fn app_of(raw: isize) -> Option<(isize, String)> {
    let h = HWND(raw as *mut c_void);
    unsafe {
        if raw == 0 || !IsWindow(Some(h)).as_bool() {
            return None;
        }
        let root = GetAncestor(h, GA_ROOT);
        let root = if root.0.is_null() { h } else { root };
        let mut pid = 0u32;
        GetWindowThreadProcessId(root, Some(&mut pid));
        if pid == std::process::id() {
            return None;
        }
        exe_name(root).map(|n| (root.0 as isize, n))
    }
}

/// The user's foreground app (Cue's own windows never count).
pub fn foreground_app() -> Option<(isize, String)> {
    app_of(unsafe { GetForegroundWindow() }.0 as isize)
}

/// Still a window we can point at: exists, visible and not minimised.
pub fn is_usable(raw: isize) -> bool {
    let h = HWND(raw as *mut c_void);
    unsafe { IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
}

/// Visible frame (without the invisible resize border) and DPI of a window.
pub fn frame(raw: isize) -> Option<(Rect, u32)> {
    let h = HWND(raw as *mut c_void); // HWND is !Send; callers carry it as an integer
    let mut r = RECT::default();
    unsafe {
        let dwm = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as *mut c_void,
            size_of::<RECT>() as u32,
        );
        if dwm.is_err() {
            GetWindowRect(h, &mut r).ok()?;
        }
        let dpi = GetDpiForWindow(h);
        Some((Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top), if dpi == 0 { 96 } else { dpi }))
    }
}

/// The cursor in physical pixels (virtual-desktop space).
pub fn cursor_pos() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).ok()? };
    Some((p.x, p.y))
}

/// Top-level window under a physical-pixel point. Our own transparent overlays are click-through
/// (WS_EX_TRANSPARENT), so WindowFromPoint already looks past them.
pub fn root_window_at(x: i32, y: i32) -> Option<isize> {
    unsafe {
        let h = WindowFromPoint(POINT { x, y });
        if h.0.is_null() {
            return None;
        }
        let root = GetAncestor(h, GA_ROOT);
        Some(if root.0.is_null() { h.0 as isize } else { root.0 as isize })
    }
}
