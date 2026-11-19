//! Tutorial model + the pure logic behind step verification (no Win32, no Tauri, so it is unit-testable).
//! A tutorial is a list of steps; each step highlights a target and expects a click or a hotkey.
use serde::{Deserialize, Serialize};

pub const MAX_STEPS: usize = 200;
pub const MAX_TEXT: usize = 300;
pub const MAX_TITLE: usize = 80;

// ---- geometry ------------------------------------------------------------------------------------------------

/// Physical-pixel rectangle in virtual-desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// Half-open: the left/top edge is inside, the right/bottom edge is not.
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

/// Turn a window-relative target (DIPs, offset of the rect's top-left from the anchor point) into physical pixels.
/// `window` is the window's visible frame; `dpi` is that window's DPI (96 = 100 %).
pub fn resolve_rect(window: Rect, dpi: u32, anchor: Anchor, rect: [f64; 4]) -> Rect {
    let s = dpi as f64 / 96.0;
    let (ax, ay) = match anchor {
        Anchor::TopLeft => (window.x, window.y),
        Anchor::TopRight => (window.x + window.w, window.y),
        Anchor::BottomLeft => (window.x, window.y + window.h),
        Anchor::BottomRight => (window.x + window.w, window.y + window.h),
        Anchor::Center => (window.x + window.w / 2, window.y + window.h / 2),
    };
    Rect::new(
        ax + (rect[0] * s).round() as i32,
        ay + (rect[1] * s).round() as i32,
        (rect[2] * s).round() as i32,
        (rect[3] * s).round() as i32,
    )
}

// ---- tutorial model ------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WindowMatch {
    /// Executable file name, case-insensitive (e.g. `notepad.exe`).
    pub exe: Option<String>,
    /// Case-insensitive substring of the window title.
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Target {
    /// Present: `rect` is relative to this window (DIPs, from `anchor`). Absent: `rect` is absolute physical px.
    #[serde(default)]
    pub window: Option<WindowMatch>,
    #[serde(default)]
    pub anchor: Anchor,
    /// `[x, y, w, h]`
    pub rect: [f64; 4],
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Expect {
    Click {
        #[serde(default)]
        button: Button,
    },
    Hotkey {
        keys: String,
    },
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Step {
    pub instruction: String,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub target: Option<Target>,
    pub expect: Expect,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tutorial {
    pub version: u32,
    pub title: String,
    pub steps: Vec<Step>,
}

impl Tutorial {
    /// Parse and validate JSON. Errors are readable strings (shown in the HUD), never panics.
    pub fn parse(json: &str) -> Result<Tutorial, String> {
        // Windows editors and PowerShell often save UTF-8 with a BOM, which serde_json rejects.
        let t: Tutorial = serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| format!("invalid tutorial: {e}"))?;
        t.validate()?;
        Ok(t)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("unsupported tutorial version {} (expected 1)", self.version));
        }
        if self.title.trim().is_empty() || self.title.len() > MAX_TITLE {
            return Err(format!("title must be 1-{MAX_TITLE} characters"));
        }
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(format!("a tutorial needs 1-{MAX_STEPS} steps (has {})", self.steps.len()));
        }
        for (i, s) in self.steps.iter().enumerate() {
            let n = i + 1;
            if s.instruction.trim().is_empty() || s.instruction.len() > MAX_TEXT {
                return Err(format!("step {n}: instruction must be 1-{MAX_TEXT} characters"));
            }
            if s.hint.as_ref().is_some_and(|h| h.len() > MAX_TEXT) {
                return Err(format!("step {n}: hint is longer than {MAX_TEXT} characters"));
            }
            if let Some(t) = &s.target {
                if t.rect.iter().any(|v| !v.is_finite()) || t.rect[2] <= 0.0 || t.rect[3] <= 0.0 {
                    return Err(format!("step {n}: target rect needs finite numbers and positive width/height"));
                }
                if let Some(w) = &t.window {
                    if w.exe.is_none() && w.title.is_none() {
                        return Err(format!("step {n}: window needs an exe or a title"));
                    }
                }
            }
            match &s.expect {
                Expect::Click { .. } if s.target.is_none() => {
                    return Err(format!("step {n}: a click step needs a target"));
                }
                Expect::Hotkey { keys } => {
                    parse_chord(keys).map_err(|e| format!("step {n}: {e}"))?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

// ---- session -------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub tutorial: Tutorial,
    index: usize,
    done: bool,
}

impl Session {
    pub fn new(tutorial: Tutorial) -> Self {
        Self { tutorial, index: 0, done: false }
    }

    pub fn current(&self) -> Option<&Step> {
        if self.done {
            None
        } else {
            self.tutorial.steps.get(self.index)
        }
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn total(&self) -> usize {
        self.tutorial.steps.len()
    }

    #[cfg(test)]
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Move to the next step; returns true when that finished the tutorial.
    pub fn advance(&mut self) -> bool {
        if self.done {
            return true;
        }
        if self.index + 1 >= self.total() {
            self.done = true;
        } else {
            self.index += 1;
        }
        self.done
    }

    /// Go back one step (no-op at the first step).
    pub fn back(&mut self) -> bool {
        if self.done || self.index == 0 {
            return false;
        }
        self.index -= 1;
        true
    }
}

// ---- click verification --------------------------------------------------------------------------------------

/// A click counts only when the button goes down AND up inside the target (a drag out of it does not count).
#[derive(Debug, Default)]
pub struct ClickTracker {
    down_inside: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Down,
    Up,
}

impl ClickTracker {
    /// Feed one mouse button event. `inside` = inside the target (and over the target window, if one is named).
    /// Returns true exactly when this event completes a valid click.
    pub fn on_event(&mut self, edge: Edge, button: Button, expected: Button, inside: bool) -> bool {
        if button != expected {
            return false; // other buttons are ignored and never disturb a click in progress
        }
        match edge {
            Edge::Down => {
                self.down_inside = inside;
                false
            }
            Edge::Up => {
                let ok = self.down_inside && inside;
                self.down_inside = false;
                ok
            }
        }
    }

    pub fn reset(&mut self) {
        self.down_inside = false;
    }

    /// A valid click is in progress (button went down inside the target).
    pub fn is_pressed(&self) -> bool {
        self.down_inside
    }
}

// ---- hotkey verification -------------------------------------------------------------------------------------

pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_WIN: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub mods: u8,
    pub vk: u32,
}

impl Chord {
    /// Exact modifiers + key. `Ctrl+S` does not match `Ctrl+Shift+S`.
    pub fn matches(&self, mods_now: u8, vk: u32) -> bool {
        vk == self.vk && mods_now == self.mods
    }

    /// Pack into one word so the keyboard hook can read it without locking (0 = none).
    pub fn pack(self) -> u32 {
        ((self.mods as u32) << 16) | self.vk
    }

    pub fn unpack(v: u32) -> Option<Chord> {
        if v == 0 {
            None
        } else {
            Some(Chord { mods: (v >> 16) as u8, vk: v & 0xFFFF })
        }
    }
}

fn key_vk(name: &str) -> Option<u32> {
    let n = name.to_ascii_lowercase();
    Some(match n.as_str() {
        "space" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_lowercase() => s.as_bytes()[0].to_ascii_uppercase() as u32,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => s.as_bytes()[0] as u32,
        s if s.starts_with('f') => {
            let k: u32 = s[1..].parse().ok()?;
            if (1..=24).contains(&k) {
                0x70 + k - 1
            } else {
                return None;
            }
        }
        _ => return None,
    })
}

/// Parse `Ctrl+Shift+F9`-style chords: any modifiers (Ctrl, Shift, Alt, Win) plus exactly one key.
pub fn parse_chord(text: &str) -> Result<Chord, String> {
    let mut mods = 0u8;
    let mut vk = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CTRL,
            "shift" => mods |= MOD_SHIFT,
            "alt" => mods |= MOD_ALT,
            "win" | "super" | "meta" => mods |= MOD_WIN,
            _ => {
                if vk.is_some() {
                    return Err(format!("hotkey '{text}' has more than one key"));
                }
                vk = Some(key_vk(part).ok_or_else(|| format!("hotkey '{text}': unknown key '{part}'"))?);
            }
        }
    }
    let vk = vk.ok_or_else(|| format!("hotkey '{text}' has no key"))?;
    Ok(Chord { mods, vk })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "version": 1, "title": "Demo",
      "steps": [
        { "instruction": "Click File", "hint": "top-left",
          "target": { "window": { "exe": "notepad.exe" }, "rect": [8, 34, 44, 28] },
          "expect": { "kind": "click", "button": "left" } },
        { "instruction": "Press Ctrl+S", "expect": { "kind": "hotkey", "keys": "Ctrl+S" } }
      ] }"#;

    #[test]
    fn parse_accepts_a_utf8_bom() {
        assert!(Tutorial::parse(&format!("\u{feff}{SAMPLE}")).is_ok());
    }

    // ---- resolve_rect ----
    #[test]
    fn resolve_top_left_scales_by_dpi() {
        let r = resolve_rect(Rect::new(100, 200, 800, 600), 144, Anchor::TopLeft, [10.0, 20.0, 30.0, 40.0]);
        assert_eq!(r, Rect::new(115, 230, 45, 60));
    }

    #[test]
    fn resolve_other_anchors() {
        let w = Rect::new(100, 200, 800, 600);
        assert_eq!(resolve_rect(w, 96, Anchor::TopRight, [-50.0, 10.0, 40.0, 20.0]), Rect::new(850, 210, 40, 20));
        assert_eq!(resolve_rect(w, 96, Anchor::BottomLeft, [5.0, -30.0, 40.0, 20.0]), Rect::new(105, 770, 40, 20));
        assert_eq!(resolve_rect(w, 96, Anchor::BottomRight, [-60.0, -40.0, 50.0, 30.0]), Rect::new(840, 760, 50, 30));
        assert_eq!(resolve_rect(w, 96, Anchor::Center, [-10.0, -10.0, 20.0, 20.0]), Rect::new(490, 490, 20, 20));
    }

    #[test]
    fn resolve_follows_a_moved_window() {
        let rect = [8.0, 34.0, 44.0, 28.0];
        let a = resolve_rect(Rect::new(0, 0, 900, 700), 144, Anchor::TopLeft, rect);
        let b = resolve_rect(Rect::new(300, 150, 900, 700), 144, Anchor::TopLeft, rect);
        assert_eq!((b.x - a.x, b.y - a.y, b.w, b.h), (300, 150, a.w, a.h));
    }

    // ---- Rect ----
    #[test]
    fn contains_is_half_open() {
        let r = Rect::new(10, 10, 20, 20);
        assert!(r.contains(10, 10) && r.contains(29, 29));
        assert!(!r.contains(30, 20) && !r.contains(20, 30) && !r.contains(9, 15));
    }

    // ---- ClickTracker ----
    #[test]
    fn click_needs_down_and_up_inside() {
        let mut t = ClickTracker::default();
        assert!(!t.on_event(Edge::Down, Button::Left, Button::Left, true));
        assert!(t.on_event(Edge::Up, Button::Left, Button::Left, true));
    }

    #[test]
    fn drag_out_or_in_does_not_count() {
        let mut t = ClickTracker::default();
        t.on_event(Edge::Down, Button::Left, Button::Left, true);
        assert!(!t.on_event(Edge::Up, Button::Left, Button::Left, false), "down inside, up outside");
        t.on_event(Edge::Down, Button::Left, Button::Left, false);
        assert!(!t.on_event(Edge::Up, Button::Left, Button::Left, true), "down outside, up inside");
    }

    #[test]
    fn wrong_button_is_ignored_and_does_not_break_a_click() {
        let mut t = ClickTracker::default();
        t.on_event(Edge::Down, Button::Left, Button::Left, true);
        assert!(!t.on_event(Edge::Down, Button::Right, Button::Left, true));
        assert!(!t.on_event(Edge::Up, Button::Right, Button::Left, true));
        assert!(t.on_event(Edge::Up, Button::Left, Button::Left, true));
    }

    #[test]
    fn up_without_matching_down_never_counts() {
        let mut t = ClickTracker::default();
        assert!(!t.on_event(Edge::Up, Button::Left, Button::Left, true));
    }

    #[test]
    fn is_pressed_tracks_a_click_in_progress() {
        let mut t = ClickTracker::default();
        assert!(!t.is_pressed());
        t.on_event(Edge::Down, Button::Left, Button::Left, true);
        assert!(t.is_pressed());
        t.on_event(Edge::Up, Button::Left, Button::Left, true);
        assert!(!t.is_pressed());
    }

    #[test]
    fn reset_clears_a_pending_down() {
        let mut t = ClickTracker::default();
        t.on_event(Edge::Down, Button::Left, Button::Left, true);
        t.reset();
        assert!(!t.on_event(Edge::Up, Button::Left, Button::Left, true));
    }

    // ---- chords ----
    #[test]
    fn parse_and_match_chords() {
        let c = parse_chord("Ctrl+Shift+F9").unwrap();
        assert_eq!(c, Chord { mods: MOD_CTRL | MOD_SHIFT, vk: 0x78 });
        assert!(c.matches(MOD_CTRL | MOD_SHIFT, 0x78));
        assert!(!c.matches(MOD_CTRL, 0x78), "missing modifier");
        assert!(!c.matches(MOD_CTRL | MOD_SHIFT | MOD_ALT, 0x78), "extra modifier");
        assert!(!c.matches(MOD_CTRL | MOD_SHIFT, 0x79), "wrong key");
        assert_eq!(parse_chord("ctrl+s").unwrap(), Chord { mods: MOD_CTRL, vk: 0x53 });
        assert_eq!(parse_chord("Alt+Right").unwrap().vk, 0x27);
        assert_eq!(parse_chord("Ctrl+5").unwrap().vk, 0x35);
    }

    #[test]
    fn bad_chords_are_rejected() {
        assert!(parse_chord("Ctrl+").is_err());
        assert!(parse_chord("Ctrl+A+B").is_err());
        assert!(parse_chord("Ctrl+Banana").is_err());
        assert!(parse_chord("Ctrl+F25").is_err());
        assert!(parse_chord("").is_err());
    }

    #[test]
    fn chord_pack_round_trips() {
        let c = parse_chord("Ctrl+Alt+F11").unwrap();
        assert_eq!(Chord::unpack(c.pack()), Some(c));
        assert_eq!(Chord::unpack(0), None);
    }

    // ---- tutorial parsing / validation ----
    #[test]
    fn sample_parses() {
        let t = Tutorial::parse(SAMPLE).unwrap();
        assert_eq!(t.steps.len(), 2);
        assert!(matches!(t.steps[0].expect, Expect::Click { button: Button::Left }));
        assert!(matches!(&t.steps[1].expect, Expect::Hotkey { keys } if keys == "Ctrl+S"));
    }

    #[test]
    fn validation_rejects_bad_tutorials() {
        let bad = |json: &str| Tutorial::parse(json).unwrap_err();
        assert!(bad(r#"{"version":2,"title":"x","steps":[]}"#).contains("version"));
        assert!(bad(r#"{"version":1,"title":"x","steps":[]}"#).contains("1-200"));
        assert!(bad(r#"{"version":1,"title":"","steps":[{"instruction":"a","expect":{"kind":"hotkey","keys":"Ctrl+S"}}]}"#)
            .contains("title"));
        assert!(bad(r#"{"version":1,"title":"x","steps":[{"instruction":"a","expect":{"kind":"click"}}]}"#)
            .contains("needs a target"));
        assert!(bad(r#"{"version":1,"title":"x","steps":[{"instruction":"a","expect":{"kind":"hotkey","keys":"Ctrl+Banana"}}]}"#)
            .contains("unknown key"));
        assert!(bad(r#"{"version":1,"title":"x","steps":[{"instruction":"a","target":{"rect":[0,0,0,10]},"expect":{"kind":"click"}}]}"#)
            .contains("positive"));
        assert!(bad(r#"{"version":1,"title":"x","steps":[{"instruction":"a","target":{"window":{},"rect":[0,0,5,5]},"expect":{"kind":"click"}}]}"#)
            .contains("exe or a title"));
        assert!(bad("{ nope").contains("invalid tutorial"));
    }

    #[test]
    fn too_many_steps_rejected() {
        let step = r#"{"instruction":"a","expect":{"kind":"hotkey","keys":"Ctrl+S"}}"#;
        let steps = vec![step; MAX_STEPS + 1].join(",");
        let json = format!(r#"{{"version":1,"title":"x","steps":[{steps}]}}"#);
        assert!(Tutorial::parse(&json).is_err());
    }

    // ---- session ----
    #[test]
    fn session_advances_to_done_and_goes_back() {
        let mut s = Session::new(Tutorial::parse(SAMPLE).unwrap());
        assert_eq!((s.index(), s.total()), (0, 2));
        assert!(!s.back(), "no-op at the first step");
        assert!(!s.advance());
        assert_eq!(s.index(), 1);
        assert!(s.back());
        assert_eq!(s.index(), 0);
        s.advance();
        assert!(s.advance(), "finishing the last step completes the tutorial");
        assert!(s.is_done() && s.current().is_none());
        assert!(!s.back(), "cannot go back after completion");
    }
}
