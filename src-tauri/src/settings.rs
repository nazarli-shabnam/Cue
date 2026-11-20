//! User settings (`%APPDATA%\dev.cue.app\settings.json`). Invalid file => defaults + a warning; never a crash.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    pub answer_toggle: String,
    pub quick_type: String,
    pub mode_toggle: String,
    pub scroll_up: String,
    pub scroll_down: String,
    pub copy_code: String,
    /// Start or stop live transcription.
    pub listen_toggle: String,
    /// Claimed only while a tutorial runs.
    pub tutor_next: String,
    pub tutor_back: String,
    pub tutor_stop: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            answer_toggle: "Ctrl+Shift+Space".into(),
            quick_type: "Ctrl+Shift+K".into(),
            mode_toggle: "Ctrl+Shift+T".into(),
            scroll_up: "Ctrl+Alt+Up".into(),
            scroll_down: "Ctrl+Alt+Down".into(),
            copy_code: "Ctrl+Shift+C".into(),
            listen_toggle: "Ctrl+Alt+L".into(),
            tutor_next: "Ctrl+Alt+Right".into(),
            tutor_back: "Ctrl+Alt+Left".into(),
            tutor_stop: "Ctrl+Alt+Backspace".into(),
        }
    }
}

/// Sizes in logical (DPI-independent) pixels.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HudLayout {
    pub top_offset: f64,
    pub pill_width: f64,
    pub pill_height: f64,
    pub card_width: f64,
    pub card_max_height: f64,
}

impl Default for HudLayout {
    fn default() -> Self {
        Self { top_offset: 12.0, pill_width: 400.0, pill_height: 44.0, card_width: 480.0, card_max_height: 340.0 }
    }
}

/// Any OpenAI-compatible chat endpoint (OpenAI by default; Ollama is `http://localhost:11434/v1`). The API key lives
/// in Windows Credential Manager, never here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Llm {
    pub base_url: String,
    pub model: String,
}

impl Default for Llm {
    fn default() -> Self {
        Self { base_url: "https://api.openai.com/v1".into(), model: "gpt-4o-mini".into() }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub hotkeys: Hotkeys,
    pub hud: HudLayout,
    pub llm: Llm,
}

impl Settings {
    /// Parse JSON text; on error return defaults and a human-readable warning.
    pub fn parse(text: &str) -> (Settings, Option<String>) {
        match serde_json::from_str::<Settings>(text) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(format!("settings.json ignored: {e}"))),
        }
    }

    /// Load from `dir/settings.json`. A missing file is created with defaults so it can be edited.
    pub fn load(dir: PathBuf) -> (Settings, Option<String>) {
        let path = dir.join("settings.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => Settings::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let s = Settings::default();
                let _ = std::fs::create_dir_all(&dir);
                if let Ok(json) = serde_json::to_string_pretty(&s) {
                    let _ = std::fs::write(&path, json);
                }
                (s, None)
            }
            Err(e) => (Settings::default(), Some(format!("settings.json unreadable: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_object_gives_defaults() {
        let (s, w) = Settings::parse("{}");
        assert_eq!(s, Settings::default());
        assert!(w.is_none());
    }

    #[test]
    fn partial_override_keeps_other_defaults() {
        let (s, w) = Settings::parse(r#"{"hotkeys":{"quick_type":"Ctrl+Alt+K"}}"#);
        assert!(w.is_none());
        assert_eq!(s.hotkeys.quick_type, "Ctrl+Alt+K");
        assert_eq!(s.hotkeys.answer_toggle, "Ctrl+Shift+Space");
        assert_eq!(s.hud.card_max_height, 340.0);
    }

    #[test]
    fn llm_defaults_and_override() {
        let (s, _) = Settings::parse("{}");
        assert_eq!((s.llm.base_url.as_str(), s.llm.model.as_str()), ("https://api.openai.com/v1", "gpt-4o-mini"));
        let (s, w) = Settings::parse(r#"{"llm":{"model":"llama3.2:3b","base_url":"http://localhost:11434/v1"}}"#);
        assert!(w.is_none());
        assert_eq!(s.llm.model, "llama3.2:3b");
    }

    #[test]
    fn invalid_json_falls_back_with_warning() {
        let (s, w) = Settings::parse("{ not json");
        assert_eq!(s, Settings::default());
        assert!(w.unwrap().contains("settings.json ignored"));
    }
}
