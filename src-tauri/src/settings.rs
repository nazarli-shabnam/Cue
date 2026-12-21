//! User settings (`%APPDATA%\dev.cue.app\settings.json`). Invalid file => defaults + a warning; never a crash.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    pub answer_toggle: String,
    pub quick_type: String,
    /// Show or hide the whole HUD. Claimed even while the HUD is hidden, so it can always bring it back.
    pub hud_toggle: String,
    pub scroll_up: String,
    pub scroll_down: String,
    pub copy_code: String,
    /// Start or stop live transcription.
    pub listen_toggle: String,
    /// Claimed only while a tutorial runs (unbound by default; the tutor line has buttons).
    pub tutor_next: String,
    pub tutor_back: String,
    pub tutor_stop: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            hud_toggle: "Ctrl+Space".into(),
            // everything else is a button on the HUD; type a chord here to bind one (empty = unbound)
            answer_toggle: String::new(),
            quick_type: String::new(),
            scroll_up: String::new(),
            scroll_down: String::new(),
            copy_code: String::new(),
            listen_toggle: String::new(),
            tutor_next: String::new(),
            tutor_back: String::new(),
            tutor_stop: String::new(),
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
        Self { top_offset: 12.0, pill_width: 440.0, pill_height: 44.0, card_width: 480.0, card_max_height: 340.0 }
    }
}

/// Which model service answers. `provider` is a preset id from `llm_presets` (the endpoint and default model come from
/// there); `base_url` is only used for "custom"; `model` overrides the preset's default when non-empty. Files written
/// before providers existed have no `provider`: they keep working (OpenAI if the URL is the OpenAI one, else custom).
/// The API key lives in Windows Credential Manager, never here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Llm {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub base_url: String,
    pub model: String,
}

impl Default for Llm {
    fn default() -> Self {
        Self { provider: None, base_url: String::new(), model: String::new() }
    }
}

/// What a request actually uses.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub needs_key: bool,
}

impl Resolved {
    /// Only the Ollama provider is started by Cue; a Custom service on localhost is left alone.
    pub fn is_ollama(&self) -> bool {
        self.provider == "ollama"
    }
}

impl Llm {
    pub fn resolve(&self) -> Resolved {
        use crate::llm_presets::{find, is_local};
        let openai = find("openai").expect("preset");
        let provider = match self.provider.as_deref() {
            Some(p) if find(p).is_some() => p,
            // old file: only base_url/model were stored
            _ if self.base_url.is_empty() || self.base_url == openai.base_url => "openai",
            _ => "custom",
        };
        let p = find(provider).expect("preset");
        let (base_url, preset_model) = if p.id == "custom" { (self.base_url.clone(), "") } else { (p.base_url.to_string(), p.model) };
        let model = if self.model.trim().is_empty() { preset_model.to_string() } else { self.model.trim().to_string() };
        let needs_key = p.needs_key && !is_local(&base_url);
        Resolved { provider: provider.to_string(), base_url, model, needs_key }
    }
}

pub const LOOK_COLORS: [&str; 4] = ["pink", "green", "blue", "yellow"];

/// How the comet looks and moves. Always run through `clamped()` before use: the file and the webview are not trusted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CompanionLook {
    pub color: String,
    /// Head size, px (8 to 22).
    pub size: u32,
    /// Position updates and redraws per second.
    pub hz: u32,
    /// Smoothing time constant, ms: lower follows the cursor tighter and costs more CPU.
    pub tau: u32,
}

impl Default for CompanionLook {
    fn default() -> Self {
        Self { color: "green".into(), size: 13, hz: 30, tau: 35 }
    }
}

impl CompanionLook {
    pub fn clamped(mut self) -> Self {
        if !LOOK_COLORS.contains(&self.color.as_str()) {
            self.color = Self::default().color;
        }
        self.size = self.size.clamp(8, 22);
        self.hz = self.hz.clamp(10, 120);
        self.tau = self.tau.clamp(10, 300);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub hotkeys: Hotkeys,
    pub hud: HudLayout,
    pub llm: Llm,
    /// The small guide that rests beside the cursor and shows where to click during a walkthrough.
    pub companion: bool,
    pub companion_look: CompanionLook,
    /// Hold right Ctrl + right Alt, speak, let go: the words are the question (microphone open only while held).
    pub voice_ask: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { hotkeys: Hotkeys::default(), hud: HudLayout::default(), llm: Llm::default(), companion: true, companion_look: CompanionLook::default(), voice_ask: true }
    }
}

impl Settings {
    /// Parse JSON text; on error return defaults and a human-readable warning.
    pub fn parse(text: &str) -> (Settings, Option<String>) {
        match serde_json::from_str::<Settings>(text) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(format!("settings.json ignored: {e}"))),
        }
    }

    /// Store the `llm` section in `dir/settings.json`, keeping every other key (including unknown ones) as it is.
    pub fn save_llm(dir: &std::path::Path, llm: &Llm) -> Result<(), String> {
        Self::save_key(dir, "llm", serde_json::to_value(llm).map_err(|e| e.to_string())?)
    }

    /// Set one top-level key of `dir/settings.json`, keeping every other key (including unknown ones) as it is.
    pub fn save_key(dir: &std::path::Path, key: &str, value: serde_json::Value) -> Result<(), String> {
        let path = dir.join("settings.json");
        let mut root: serde_json::Value = match std::fs::read_to_string(&path) {
            Ok(t) => serde_json::from_str(&t).unwrap_or_else(|_| serde_json::json!({})),
            Err(_) => serde_json::json!({}),
        };
        let obj = root.as_object_mut().ok_or("settings.json is not an object")?;
        obj.insert(key.into(), value);
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        std::fs::write(&path, serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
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
    fn only_the_ollama_provider_is_started_by_cue() {
        let llm = |p: &str, url: &str| Llm { provider: Some(p.into()), base_url: url.into(), model: String::new() };
        assert!(llm("ollama", "").resolve().is_ollama());
        assert!(!llm("custom", "http://127.0.0.1:8080/v1").resolve().is_ollama(), "a local Custom service is not Ollama");
        assert!(!llm("openai", "").resolve().is_ollama());
    }

    #[test]
    fn voice_questions_are_on_by_default_and_can_be_switched_off() {
        assert!(Settings::default().voice_ask);
        assert!(Settings::parse("{}").0.voice_ask);
        assert!(!Settings::parse(r#"{"voice_ask":false}"#).0.voice_ask);
    }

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
        assert_eq!(s.hotkeys.hud_toggle, "Ctrl+Space");
        assert_eq!(s.hud.card_max_height, 340.0);
    }

    #[test]
    fn llm_defaults_to_openai_preset() {
        let (s, _) = Settings::parse("{}");
        let r = s.llm.resolve();
        assert_eq!((r.provider.as_str(), r.base_url.as_str(), r.model.as_str()), ("openai", "https://api.openai.com/v1", "gpt-6-luna"));
        assert!(r.needs_key);
    }

    #[test]
    fn provider_presets_map_endpoint_and_model() {
        let (s, _) = Settings::parse(r#"{"llm":{"provider":"gemini"}}"#);
        let r = s.llm.resolve();
        assert_eq!(r.base_url, "https://generativelanguage.googleapis.com/v1beta/openai");
        assert_eq!(r.model, "gemini-3.5-flash-lite");
        let (s, _) = Settings::parse(r#"{"llm":{"provider":"ollama"}}"#);
        let r = s.llm.resolve();
        assert_eq!(r.base_url, "http://localhost:11434/v1");
        assert!(!r.needs_key);
        let (s, _) = Settings::parse(r#"{"llm":{"provider":"groq","model":"my-model"}}"#);
        assert_eq!(s.llm.resolve().model, "my-model", "an explicit model beats the preset default");
    }

    #[test]
    fn custom_uses_its_own_url_and_a_local_one_needs_no_key() {
        let (s, _) = Settings::parse(r#"{"llm":{"provider":"custom","base_url":"https://example.org/v1","model":"m"}}"#);
        let r = s.llm.resolve();
        assert_eq!((r.base_url.as_str(), r.model.as_str(), r.needs_key), ("https://example.org/v1", "m", true));
        let (s, _) = Settings::parse(r#"{"llm":{"provider":"custom","base_url":"http://localhost:1234/v1","model":"m"}}"#);
        assert!(!s.llm.resolve().needs_key);
    }

    #[test]
    fn files_from_before_providers_keep_working() {
        let (s, _) = Settings::parse(r#"{"llm":{"base_url":"https://api.openai.com/v1","model":"gpt-4o-mini"}}"#);
        assert_eq!(s.llm.resolve().provider, "openai");
        let (s, _) = Settings::parse(r#"{"llm":{"model":"llama3.2:3b","base_url":"http://localhost:11434/v1"}}"#);
        let r = s.llm.resolve();
        assert_eq!((r.provider.as_str(), r.model.as_str(), r.needs_key), ("custom", "llama3.2:3b", false));
        let (s, _) = Settings::parse(r#"{"llm":{"provider":"made-up"}}"#);
        assert_eq!(s.llm.resolve().provider, "openai", "unknown provider falls back instead of breaking");
    }

    #[test]
    fn save_llm_keeps_other_keys() {
        let d = std::env::temp_dir().join(format!("cue-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"hotkeys":{"quick_type":"Ctrl+Alt+K"},"future":{"x":1}}"#).unwrap();
        Settings::save_llm(&d, &Llm { provider: Some("groq".into()), base_url: String::new(), model: String::new() }).unwrap();
        let text = std::fs::read_to_string(d.join("settings.json")).unwrap();
        let (s, w) = Settings::parse(&text);
        assert!(w.is_none());
        assert_eq!(s.hotkeys.quick_type, "Ctrl+Alt+K");
        assert_eq!(s.llm.resolve().provider, "groq");
        assert!(text.contains("\"future\""), "unknown keys survive");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_one_hotkey_is_bound_by_default() {
        let h = Hotkeys::default();
        assert_eq!(h.hud_toggle, "Ctrl+Space");
        let bound = [&h.answer_toggle, &h.quick_type, &h.scroll_up, &h.scroll_down, &h.copy_code, &h.listen_toggle, &h.tutor_next, &h.tutor_back, &h.tutor_stop];
        assert!(bound.iter().all(|c| c.is_empty()));
    }

    #[test]
    fn a_settings_file_from_before_the_mode_switch_was_removed_still_loads() {
        let (s, warning) = Settings::parse(r#"{"hotkeys":{"mode_toggle":"Ctrl+Shift+T","listen_toggle":"Ctrl+Alt+L"}}"#);
        assert!(warning.is_none(), "{warning:?}");
        assert_eq!(s.hotkeys.listen_toggle, "Ctrl+Alt+L");
    }

    #[test]
    fn companion_is_on_by_default_and_can_be_switched_off() {
        assert!(Settings::default().companion);
        assert!(Settings::parse("{}").0.companion);
        assert!(!Settings::parse(r#"{"companion":false}"#).0.companion);
    }

    #[test]
    fn look_defaults_and_partial_files() {
        let d = CompanionLook::default();
        assert_eq!((d.color.as_str(), d.size, d.hz, d.tau), ("green", 13, 30, 35));
        let (s, w) = Settings::parse(r#"{"companion_look":{"color":"pink"}}"#);
        assert!(w.is_none());
        assert_eq!((s.companion_look.color.as_str(), s.companion_look.size, s.companion_look.tau), ("pink", 13, 35));
    }

    #[test]
    fn look_values_are_clamped_and_a_bad_color_falls_back() {
        let l = CompanionLook { color: "red".into(), size: 99, hz: 1000, tau: 1 }.clamped();
        assert_eq!((l.color.as_str(), l.size, l.hz, l.tau), ("green", 22, 120, 10));
        let l = CompanionLook { color: "blue".into(), size: 2, hz: 0, tau: 9999 }.clamped();
        assert_eq!((l.color.as_str(), l.size, l.hz, l.tau), ("blue", 8, 10, 300));
    }

    #[test]
    fn look_is_saved_without_touching_other_keys() {
        let d = std::env::temp_dir().join(format!("cue-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"companion":false,"future":{"x":1}}"#).unwrap();
        let look = CompanionLook { color: "yellow".into(), size: 18, hz: 60, tau: 50 };
        Settings::save_key(&d, "companion_look", serde_json::to_value(&look).unwrap()).unwrap();
        let (s, w) = Settings::load(d.clone());
        assert!(w.is_none());
        assert_eq!(s.companion_look, look);
        assert!(!s.companion);
        assert!(std::fs::read_to_string(d.join("settings.json")).unwrap().contains("\"future\""));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_key_keeps_other_keys() {
        let d = std::env::temp_dir().join(format!("cue-savekey-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), r#"{"hotkeys":{"quick_type":"Ctrl+Alt+K"},"future":{"x":1}}"#).unwrap();
        Settings::save_key(&d, "companion", serde_json::json!(false)).unwrap();
        let (s, _) = Settings::load(d.clone());
        assert!(!s.companion);
        assert_eq!(s.hotkeys.quick_type, "Ctrl+Alt+K");
        assert!(std::fs::read_to_string(d.join("settings.json")).unwrap().contains("\"future\""));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn invalid_json_falls_back_with_warning() {
        let (s, w) = Settings::parse("{ not json");
        assert_eq!(s, Settings::default());
        assert!(w.unwrap().contains("settings.json ignored"));
    }
}
