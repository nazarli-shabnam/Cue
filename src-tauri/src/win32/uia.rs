//! UI Automation: list the named, on-screen elements of a window with their physical-pixel rects.
//! Ranking against an instruction lives in `uia_match` (pure). One cached FindAll per call keeps it to a few
//! cross-process round trips instead of one per property.
use crate::tutor::Rect;
use crate::uia_match::Element;
use std::ffi::c_void;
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

/// Named, non-offscreen descendants of `raw` (a top-level HWND carried as an integer), in tree order.
pub fn elements(raw: isize) -> Result<Vec<Element>, String> {
    unsafe {
        // Already initialised (maybe as STA by tao) is fine: UIA works from either apartment.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("create: {}", e.message()))?;
        let cache = uia.CreateCacheRequest().map_err(|e| e.message())?;
        for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UIA_IsEnabledPropertyId] {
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
            // An unreadable state counts as disabled: better to miss a control than to verify a greyed-out one.
            let enabled = e.CachedIsEnabled().map(|b| b.as_bool()).unwrap_or(false);
            out.push(Element { name, role: role(ct), rect: Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top), enabled });
        }
        Ok(out)
    }
}
