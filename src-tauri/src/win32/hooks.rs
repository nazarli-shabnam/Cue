//! Global input hooks for step verification. Callbacks only timestamp + enqueue + `CallNextHookEx`; they never
//! swallow input and all hit-testing happens on the consumer side. The mouse hook lives for a whole session;
//! the keyboard hook exists only while a hotkey step is active and enqueues only the expected chord.
use crate::tutor::{Button, Chord, Edge, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread::JoinHandle;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_QUIT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SYSKEYDOWN,
};

#[derive(Debug, Clone, Copy)]
pub enum InputEvent {
    Mouse { edge: Edge, button: Button, x: i32, y: i32, qpc: i64 },
    /// The expected chord was pressed (key-down, exact modifiers).
    Chord { qpc: i64 },
}

const CMD_KEYBOARD_ON: u32 = WM_APP + 1;
const CMD_KEYBOARD_OFF: u32 = WM_APP + 2;
const CMD_MOUSE_REINSTALL: u32 = WM_APP + 3;

static TX: Mutex<Option<Sender<InputEvent>>> = Mutex::new(None);
/// Packed `Chord` the keyboard hook compares against (0 = none).
static EXPECTED: AtomicU32 = AtomicU32::new(0);
/// Slowest hook callback seen, microseconds (debug check: Windows drops hooks that are too slow).
static MAX_CB_US: AtomicU64 = AtomicU64::new(0);

pub fn qpc_now() -> i64 {
    let mut v = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut v);
    }
    v
}

pub fn qpc_to_us(delta: i64) -> u64 {
    let mut f = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut f);
    }
    if f <= 0 { 0 } else { (delta.max(0) as u128 * 1_000_000 / f as u128) as u64 }
}

/// Slowest callback since the last call, microseconds.
pub fn take_max_callback_us() -> u64 {
    MAX_CB_US.swap(0, Ordering::Relaxed)
}

fn record(start: i64) {
    MAX_CB_US.fetch_max(qpc_to_us(qpc_now() - start), Ordering::Relaxed);
}

fn send(ev: InputEvent) {
    if let Ok(g) = TX.try_lock() {
        if let Some(tx) = g.as_ref() {
            let _ = tx.send(ev);
        }
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        let start = qpc_now();
        let m = wp.0 as u32;
        let hit = match m {
            WM_LBUTTONDOWN => Some((Edge::Down, Button::Left)),
            WM_LBUTTONUP => Some((Edge::Up, Button::Left)),
            WM_RBUTTONDOWN => Some((Edge::Down, Button::Right)),
            WM_RBUTTONUP => Some((Edge::Up, Button::Right)),
            WM_MBUTTONDOWN => Some((Edge::Down, Button::Middle)),
            WM_MBUTTONUP => Some((Edge::Up, Button::Middle)),
            _ => None,
        };
        if let Some((edge, button)) = hit {
            let info = &*(lp.0 as *const MSLLHOOKSTRUCT);
            send(InputEvent::Mouse { edge, button, x: info.pt.x, y: info.pt.y, qpc: start });
        }
        record(start);
    }
    CallNextHookEx(None, code, wp, lp)
}

fn held(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        let start = qpc_now();
        if let Some(chord) = Chord::unpack(EXPECTED.load(Ordering::Relaxed)) {
            // Only the expected chord is looked at; every other key is dropped on the floor, never stored or logged.
            let vk = (*(lp.0 as *const KBDLLHOOKSTRUCT)).vkCode;
            if vk == chord.vk {
                let mut mods = 0u8;
                if held(VK_CONTROL) {
                    mods |= MOD_CTRL;
                }
                if held(VK_SHIFT) {
                    mods |= MOD_SHIFT;
                }
                if held(VK_MENU) {
                    mods |= MOD_ALT;
                }
                if held(VK_LWIN) || held(VK_RWIN) {
                    mods |= MOD_WIN;
                }
                if chord.matches(mods, vk) {
                    send(InputEvent::Chord { qpc: start });
                }
            }
        }
        record(start);
    }
    CallNextHookEx(None, code, wp, lp)
}

fn install(id: i32, proc: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT) -> Option<HHOOK> {
    unsafe { SetWindowsHookExW(windows::Win32::UI::WindowsAndMessaging::WINDOWS_HOOK_ID(id), Some(proc), None, 0).ok() }
}

fn unhook(h: &mut Option<HHOOK>) {
    if let Some(h) = h.take() {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

/// Owns the hook thread. Dropping it unhooks everything and stops the thread.
pub struct Hooks {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl Hooks {
    /// Install the mouse hook on a dedicated thread; events arrive on the returned receiver.
    pub fn start() -> Result<(Hooks, mpsc::Receiver<InputEvent>), String> {
        let (tx, rx) = mpsc::channel();
        *TX.lock().unwrap() = Some(tx);
        EXPECTED.store(0, Ordering::Relaxed);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<u32, String>>();
        let join = std::thread::spawn(move || unsafe {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE); // create this thread's message queue
            let mut mouse = install(WH_MOUSE_LL.0, mouse_proc);
            if mouse.is_none() {
                let _ = ready_tx.send(Err("could not install the mouse hook".into()));
                return;
            }
            let _ = ready_tx.send(Ok(GetCurrentThreadId()));
            let mut kb: Option<HHOOK> = None;
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                match msg.message {
                    CMD_KEYBOARD_ON if kb.is_none() => {
                        kb = install(WH_KEYBOARD_LL.0, keyboard_proc);
                        #[cfg(debug_assertions)]
                        eprintln!("[cue] keyboard hook on");
                    }
                    CMD_KEYBOARD_OFF => {
                        if kb.is_some() {
                            #[cfg(debug_assertions)]
                            eprintln!("[cue] keyboard hook off");
                        }
                        unhook(&mut kb);
                    }
                    CMD_MOUSE_REINSTALL => {
                        unhook(&mut mouse);
                        mouse = install(WH_MOUSE_LL.0, mouse_proc);
                    }
                    _ => {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            unhook(&mut kb);
            unhook(&mut mouse);
        });
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok((Hooks { thread_id, join: Some(join) }, rx)),
            Ok(Err(e)) => {
                *TX.lock().unwrap() = None;
                Err(e)
            }
            Err(e) => {
                *TX.lock().unwrap() = None;
                Err(e.to_string())
            }
        }
    }

    fn post(&self, msg: u32) {
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, msg, WPARAM(0), LPARAM(0));
        }
    }

    /// Watch for exactly this chord (installs the keyboard hook), or `None` to remove the keyboard hook.
    pub fn expect_chord(&self, chord: Option<Chord>) {
        EXPECTED.store(chord.map_or(0, Chord::pack), Ordering::Relaxed);
        self.post(if chord.is_some() { CMD_KEYBOARD_ON } else { CMD_KEYBOARD_OFF });
    }

    /// Windows silently drops a hook that ever times out; reinstalling is cheap insurance (step start, resume).
    pub fn reinstall_mouse(&self) {
        self.post(CMD_MOUSE_REINSTALL);
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        EXPECTED.store(0, Ordering::Relaxed);
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        *TX.lock().unwrap() = None;
    }
}
