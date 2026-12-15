//! UI Automation: list the named, on-screen elements of a window with their physical-pixel rects.
//! Ranking against an instruction lives in `uia_match` (pure). One cached FindAll per call keeps it to a few
//! cross-process round trips instead of one per property.
use crate::tutor::Rect;
use crate::uia_match::Element;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;

#[allow(non_upper_case_globals)] // the windows crate names these constants in its own style
fn role(id: UIA_CONTROLTYPE_ID) -> &'static str {
    match id {
        UIA_ButtonControlTypeId => "Button",
        UIA_MenuItemControlTypeId => "MenuItem",
        UIA_TabItemControlTypeId => "TabItem",
        UIA_HyperlinkControlTypeId => "Hyperlink",
        UIA_CheckBoxControlTypeId => "CheckBox",
        UIA_RadioButtonControlTypeId => "RadioButton",
        UIA_ListItemControlTypeId => "ListItem",
        UIA_EditControlTypeId => "Edit",
        UIA_ComboBoxControlTypeId => "ComboBox",
        UIA_SplitButtonControlTypeId => "SplitButton",
        _ => "Other",
    }
}

/// How long a caller waits for the tree. A browser page or Electron app can hold thousands of elements and the walk takes many
/// seconds (the UIA transaction timeouts do not bound a single FindAll), so a slow window is reported as an error and the
/// caller falls back to the visual path.
const BUDGET: Duration = Duration::from_millis(1500);
static WALKING: AtomicBool = AtomicBool::new(false);

/// Run `f` on its own thread and wait at most `budget` for it. A COM call cannot be cancelled, so a walk that ran out of time
/// keeps going in the background; `busy` stays set until it ends and refuses a new one meanwhile, so slow windows cannot pile up
/// threads.
fn within<T: Send + 'static>(budget: Duration, busy: &'static AtomicBool, f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    if busy.swap(true, Ordering::SeqCst) {
        return Err("UI Automation is still reading a previous window".into());
    }
    struct Release(&'static AtomicBool);
    impl Drop for Release {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let (tx, rx) = mpsc::channel();
    let release = Release(busy);
    // `release` moves into the thread and clears the flag when the work ends (also on panic). It is cleared before the result is
    // sent, so a caller that gets its result can start the next walk at once.
    std::thread::Builder::new()
        .name("uia-walk".into())
        .spawn(move || {
            let out = f();
            drop(release);
            let _ = tx.send(out);
        })
        .map_err(|e| format!("cannot start the UI Automation thread: {e}"))?;
    rx.recv_timeout(budget).map_err(|_| "UI Automation took too long".to_string())
}

/// Named, non-offscreen descendants of `raw` (a top-level HWND carried as an integer), in tree order. Gives up after `BUDGET`.
pub fn elements(raw: isize) -> Result<Vec<Element>, String> {
    within(BUDGET, &WALKING, move || walk(raw))?
}

fn walk(raw: isize) -> Result<Vec<Element>, String> {
    unsafe {
        // Already initialised (maybe as STA by tao) is fine: UIA works from either apartment.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("create: {}", e.message()))?;
        let cache = uia.CreateCacheRequest().map_err(|e| e.message())?;
        for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId] {
            cache.AddProperty(p).map_err(|e| e.message())?;
        }
        let root = uia.ElementFromHandle(HWND(raw as *mut c_void)).map_err(|e| format!("from handle: {}", e.message()))?;
        let all = root
            .FindAllBuildCache(TreeScope_Descendants, &uia.CreateTrueCondition().map_err(|e| e.message())?, &cache)
            .map_err(|e| format!("find all: {}", e.message()))?;
        let mut out = Vec::new();
        for i in 0..all.Length().map_err(|e| e.message())? {
            let Ok(e) = all.GetElement(i) else { continue };
            if e.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(true) {
                continue;
            }
            let name = e.CachedName().map(|b| b.to_string()).unwrap_or_default();
            let Ok(r) = e.CachedBoundingRectangle() else { continue };
            if name.is_empty() || r.right - r.left < 1 || r.bottom - r.top < 1 {
                continue;
            }
            let ct = e.CachedControlType().unwrap_or(UIA_CONTROLTYPE_ID(0));
            out.push(Element { name, role: role(ct), rect: Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top) });
        }
        Ok(out)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    fn wait_until_free(busy: &AtomicBool) {
        for _ in 0..200 {
            if !busy.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(MS(10));
        }
        panic!("the walk never released");
    }

    #[test]
    fn a_fast_walk_returns_its_result() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        assert_eq!(within(MS(500), &BUSY, || 7), Ok(7));
        assert!(!BUSY.load(Ordering::SeqCst), "free as soon as the result is back");
        assert_eq!(within(MS(500), &BUSY, || 8), Ok(8), "so an immediate second walk is not refused");
    }

    #[test]
    fn a_slow_walk_times_out_and_blocks_new_ones_until_it_ends() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        let (release, wait) = channel::<()>();
        let slow = within(MS(50), &BUSY, move || {
            let _ = wait.recv();
            1
        });
        assert_eq!(slow, Err("UI Automation took too long".to_string()));
        assert!(within(MS(50), &BUSY, || 2).unwrap_err().contains("still reading"), "no second walk while one is running");
        release.send(()).unwrap();
        wait_until_free(&BUSY);
        assert_eq!(within(MS(500), &BUSY, || 3), Ok(3), "free again once the slow walk ended");
    }

    #[test]
    fn a_panicking_walk_still_releases() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        assert!(within(MS(500), &BUSY, || -> i32 { panic!("boom") }).is_err());
        wait_until_free(&BUSY);
        assert_eq!(within(MS(500), &BUSY, || 4), Ok(4));
    }
}
