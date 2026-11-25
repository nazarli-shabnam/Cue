//! Global hotkeys. Only three are bound by default (answer, Quick Type, show/hide HUD); everything else is a HUD button, and extra chords
//! can be added in settings.json. Scroll/copy chords are claimed only while the card is open so they never
//! take keys from your IDE the rest of the time. Conflicts with other apps are reported, never fatal.
use crate::settings::Hotkeys;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Wry};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    AnswerToggle,
    QuickType,
    HudToggle,
    ModeToggle,
    ScrollUp,
    ScrollDown,
    CopyCode,
    ListenToggle,
    TutorNext,
    TutorBack,
    TutorStop,
}

const ALWAYS_ON: [Action; 5] = [Action::AnswerToggle, Action::QuickType, Action::HudToggle, Action::ModeToggle, Action::ListenToggle];

pub struct Keymap {
    entries: Vec<(Action, Shortcut, String)>,
    registered: Mutex<Vec<Action>>,
    failures: Mutex<Vec<(Action, String)>>,
}

impl Keymap {
    /// Returns the keymap plus warnings for chords that failed to parse (those actions are simply unbound).
    pub fn from_settings(h: &Hotkeys) -> (Keymap, Vec<String>) {
        let pairs = [
            (Action::AnswerToggle, &h.answer_toggle),
            (Action::QuickType, &h.quick_type),
            (Action::HudToggle, &h.hud_toggle),
            (Action::ModeToggle, &h.mode_toggle),
            (Action::ScrollUp, &h.scroll_up),
            (Action::ScrollDown, &h.scroll_down),
            (Action::CopyCode, &h.copy_code),
            (Action::ListenToggle, &h.listen_toggle),
            (Action::TutorNext, &h.tutor_next),
            (Action::TutorBack, &h.tutor_back),
            (Action::TutorStop, &h.tutor_stop),
        ];
        let mut entries = Vec::new();
        let mut warnings = Vec::new();
        for (action, text) in pairs {
            if text.trim().is_empty() {
                continue; // unbound on purpose (the HUD has a button for it)
            }
            match Shortcut::from_str(text) {
                Ok(sc) => entries.push((action, sc, text.clone())),
                Err(e) => warnings.push(format!("Hotkey '{text}' is invalid: {e}")),
            }
        }
        let km = Keymap { entries, registered: Mutex::new(vec![]), failures: Mutex::new(vec![]) };
        (km, warnings)
    }

    fn entry(&self, a: Action) -> Option<&(Action, Shortcut, String)> {
        self.entries.iter().find(|e| e.0 == a)
    }

    pub fn action_for(&self, sc: &Shortcut) -> Option<Action> {
        self.entries.iter().find(|e| &e.1 == sc).map(|e| e.0)
    }

    /// Human-readable list of hotkeys another app already owns.
    pub fn failure_text(&self) -> Option<String> {
        let f = self.failures.lock().unwrap();
        if f.is_empty() {
            None
        } else {
            Some(f.iter().map(|(_, m)| m.clone()).collect::<Vec<_>>().join("; "))
        }
    }

    fn register(&self, app: &AppHandle, a: Action) {
        let Some((_, sc, text)) = self.entry(a) else { return };
        let mut reg = self.registered.lock().unwrap();
        if reg.contains(&a) {
            return;
        }
        match app.global_shortcut().register(*sc) {
            Ok(()) => {
                reg.push(a);
                self.failures.lock().unwrap().retain(|(x, _)| *x != a);
            }
            Err(_) => {
                let mut f = self.failures.lock().unwrap();
                if !f.iter().any(|(x, _)| *x == a) {
                    f.push((a, format!("{text} is used by another app")));
                }
            }
        }
    }

    fn unregister(&self, app: &AppHandle, a: Action) {
        let Some((_, sc, _)) = self.entry(a) else { return };
        let mut reg = self.registered.lock().unwrap();
        if let Some(i) = reg.iter().position(|x| *x == a) {
            let _ = app.global_shortcut().unregister(*sc);
            reg.remove(i);
        }
        self.failures.lock().unwrap().retain(|(x, _)| *x != a);
    }

    pub fn register_always(&self, app: &AppHandle) {
        for a in ALWAYS_ON {
            self.register(app, a);
        }
    }

    /// Claim scroll (+ copy when a code block is showing) only while the card is open.
    pub fn sync_card_keys(&self, app: &AppHandle, card_open: bool, has_code: bool) {
        for (a, want) in [
            (Action::ScrollUp, card_open),
            (Action::ScrollDown, card_open),
            (Action::CopyCode, card_open && has_code),
        ] {
            if want {
                self.register(app, a);
            } else {
                self.unregister(app, a);
            }
        }
    }

    /// Claim skip/back/stop only while a tutorial runs.
    pub fn sync_tutor_keys(&self, app: &AppHandle, active: bool) {
        for a in [Action::TutorNext, Action::TutorBack, Action::TutorStop] {
            if active {
                self.register(app, a);
            } else {
                self.unregister(app, a);
            }
        }
    }
}

pub fn plugin(keymap: Arc<Keymap>) -> tauri::plugin::TauriPlugin<Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(move |app, shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                if let Some(action) = keymap.action_for(shortcut) {
                    crate::ctl::dispatch(app, action);
                }
            }
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hotkeys_all_parse() {
        let (km, warnings) = Keymap::from_settings(&Hotkeys::default());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(km.entries.len(), 3, "only the three core shortcuts are bound by default");
    }

    #[test]
    fn extra_chords_can_still_be_bound_and_empty_ones_are_skipped_silently() {
        let h = Hotkeys { listen_toggle: "Ctrl+Alt+L".into(), ..Hotkeys::default() };
        let (km, warnings) = Keymap::from_settings(&h);
        assert!(warnings.is_empty());
        assert!(km.entry(Action::ListenToggle).is_some());
        assert!(km.entry(Action::ModeToggle).is_none());
    }

    #[test]
    fn invalid_chord_is_reported_and_unbound() {
        let h = Hotkeys { quick_type: "Ctrl+Nonsense".into(), ..Hotkeys::default() };
        let (km, warnings) = Keymap::from_settings(&h);
        assert_eq!(warnings.len(), 1);
        assert!(km.entry(Action::QuickType).is_none());
        assert!(km.entry(Action::AnswerToggle).is_some());
    }

    #[test]
    fn action_lookup_matches_the_parsed_shortcut() {
        let (km, _) = Keymap::from_settings(&Hotkeys::default());
        let sc = Shortcut::from_str("Ctrl+Alt+Space").unwrap();
        assert_eq!(km.action_for(&sc), Some(Action::AnswerToggle));
        let hide = Shortcut::from_str("Ctrl+Alt+Backspace").unwrap();
        assert_eq!(km.action_for(&hide), Some(Action::HudToggle));
    }
}
