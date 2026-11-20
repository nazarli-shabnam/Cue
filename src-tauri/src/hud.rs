//! HUD state machine. Pure data + transitions (no Tauri/Win32) so it is unit-testable.
//! Rust owns this state; the webview only renders it.
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Pill,
    Card,
    QuickType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Copilot,
    Tutor,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Code {
    pub lang: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Content {
    pub question: Option<String>,
    pub bullets: Vec<String>,
    pub code: Option<Code>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    Me,
    Remote,
}

impl Who {
    pub fn parse(s: &str) -> Option<Who> {
        match s {
            "me" => Some(Who::Me),
            "remote" => Some(Who::Remote),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Who::Me => "Me",
            Who::Remote => "Remote",
        }
    }
}

/// One transcribed utterance; interim text is replaced in place until it is final.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub who: Who,
    pub text: String,
    pub is_final: bool,
    #[serde(skip)]
    id: u64,
}

/// Lines kept for the card.
pub const MAX_LINES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listen {
    Off,
    Loading,
    On,
}

/// What the pill shows while a tutorial runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TutorView {
    /// 1-based step number.
    pub step: usize,
    pub total: usize,
    pub instruction: String,
    /// Feedback such as "Not quite, click inside the ring" or "Waiting for notepad.exe".
    pub status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HudState {
    pub phase: Phase,
    pub mode: Mode,
    pub listening: bool,
    pub transcript_line: String,
    pub lines: Vec<Line>,
    pub content: Content,
    /// Persistent problem (e.g. a hotkey another app already owns).
    pub warning: Option<String>,
    /// Short-lived confirmation ("Copied").
    pub toast: Option<String>,
    pub tutor: Option<TutorView>,
    #[serde(skip)]
    return_to: Phase,
    #[serde(skip)]
    pub listen: Listen,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            phase: Phase::Pill,
            mode: Mode::Copilot,
            listening: false,
            transcript_line: "Not listening yet".into(),
            lines: Vec::new(),
            content: Content::default(),
            warning: None,
            toast: None,
            tutor: None,
            return_to: Phase::Pill,
            listen: Listen::Off,
        }
    }
}

impl HudState {
    pub fn card_open(&self) -> bool {
        self.phase == Phase::Card
    }

    pub fn has_code(&self) -> bool {
        self.content.code.is_some()
    }

    /// Pill <-> Card. Ignored while Quick Type owns the HUD.
    pub fn toggle_card(&mut self) -> bool {
        match self.phase {
            Phase::Pill => self.phase = Phase::Card,
            Phase::Card => self.phase = Phase::Pill,
            Phase::QuickType => return false,
        }
        true
    }

    pub fn begin_quick_type(&mut self) -> bool {
        if self.phase == Phase::QuickType {
            return false;
        }
        self.return_to = self.phase;
        self.phase = Phase::QuickType;
        true
    }

    /// `Some(text)` submits the typed question and shows the card; `None` cancels back to the previous phase.
    pub fn end_quick_type(&mut self, submitted: Option<String>) -> bool {
        if self.phase != Phase::QuickType {
            return false;
        }
        match submitted {
            Some(q) => {
                self.content = Content { question: Some(q), ..Content::default() };
                self.phase = Phase::Card;
            }
            None => self.phase = self.return_to,
        }
        true
    }

    /// Apply a sidecar `audio_status`. `state` is loading | listening | stopped | error.
    pub fn apply_audio(&mut self, state: &str, message: Option<&str>) -> bool {
        let listen = match state {
            "loading" => Listen::Loading,
            "listening" => Listen::On,
            "stopped" | "error" => Listen::Off,
            _ => return false,
        };
        if listen == Listen::Loading {
            self.lines.clear(); // a new session starts with a clean transcript
        }
        self.listen = listen;
        self.listening = listen == Listen::On;
        self.transcript_line = match (state, message) {
            ("error", Some(m)) => format!("Audio problem: {m}"),
            ("error", None) => "Audio problem".into(),
            _ => self.line_text(),
        };
        true
    }

    /// Insert or update the line `(who, id)`; a line that is already final never changes.
    pub fn apply_line(&mut self, who: Who, id: u64, text: &str, is_final: bool) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        match self.lines.iter_mut().find(|l| l.who == who && l.id == id) {
            Some(l) if l.is_final || (l.text == text && l.is_final == is_final) => return false,
            Some(l) => {
                l.text = text.to_string();
                l.is_final = is_final;
            }
            None => {
                self.lines.push(Line { who, text: text.to_string(), is_final, id });
                if self.lines.len() > MAX_LINES {
                    self.lines.remove(0);
                }
            }
        }
        self.transcript_line = self.line_text();
        true
    }

    fn line_text(&self) -> String {
        match (self.lines.last(), self.listen) {
            (Some(l), _) => format!("{}: {}", l.who.label(), l.text),
            (None, Listen::Loading) => "Loading speech model…".into(),
            (None, Listen::On) => "Listening…".into(),
            (None, Listen::Off) => "Not listening yet".into(),
        }
    }

    pub fn toggle_mode(&mut self) -> bool {
        self.mode = match self.mode {
            Mode::Copilot => Mode::Tutor,
            Mode::Tutor => Mode::Copilot,
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_card_round_trips() {
        let mut s = HudState::default();
        assert!(s.toggle_card());
        assert_eq!(s.phase, Phase::Card);
        assert!(s.toggle_card());
        assert_eq!(s.phase, Phase::Pill);
    }

    #[test]
    fn quick_type_blocks_toggle_and_returns_to_previous_phase() {
        let mut s = HudState::default();
        s.toggle_card();
        assert!(s.begin_quick_type());
        assert!(!s.begin_quick_type(), "cannot nest");
        assert!(!s.toggle_card(), "toggle ignored during quick type");
        assert!(s.end_quick_type(None));
        assert_eq!(s.phase, Phase::Card);

        let mut p = HudState::default();
        p.begin_quick_type();
        p.end_quick_type(None);
        assert_eq!(p.phase, Phase::Pill);
    }

    #[test]
    fn quick_type_submit_shows_card_with_question_and_clears_old_answer() {
        let mut s = HudState::default();
        s.content.bullets = vec!["old".into()];
        s.content.code = Some(Code { lang: "py".into(), text: "x".into() });
        s.begin_quick_type();
        assert!(s.end_quick_type(Some("what is a mutex?".into())));
        assert_eq!(s.phase, Phase::Card);
        assert_eq!(s.content.question.as_deref(), Some("what is a mutex?"));
        assert!(s.content.bullets.is_empty() && !s.has_code());
    }

    #[test]
    fn end_quick_type_outside_quick_type_is_noop() {
        let mut s = HudState::default();
        assert!(!s.end_quick_type(Some("x".into())));
        assert_eq!(s.phase, Phase::Pill);
    }

    #[test]
    fn interim_line_is_replaced_then_frozen_when_final() {
        let mut s = HudState::default();
        assert!(s.apply_line(Who::Remote, 1, "so how would", false));
        assert!(s.apply_line(Who::Remote, 1, "so how would you scale", false));
        assert!(!s.apply_line(Who::Remote, 1, "so how would you scale", false), "no change, no redraw");
        assert!(s.apply_line(Who::Remote, 1, "So how would you scale it?", true));
        assert!(!s.apply_line(Who::Remote, 1, "late interim", false), "final lines never change");
        assert_eq!(s.lines.len(), 1);
        assert_eq!(s.transcript_line, "Remote: So how would you scale it?");
    }

    #[test]
    fn same_id_on_different_channels_are_different_lines_and_old_ones_drop() {
        let mut s = HudState::default();
        s.apply_line(Who::Me, 1, "hello", true);
        s.apply_line(Who::Remote, 1, "hi", true);
        assert_eq!(s.lines.len(), 2);
        for i in 2..20 {
            s.apply_line(Who::Me, i, &format!("line {i}"), true);
        }
        assert_eq!(s.lines.len(), MAX_LINES);
        assert_eq!(s.lines.last().unwrap().text, "line 19");
    }

    #[test]
    fn audio_status_drives_the_pill_text_and_dot() {
        let mut s = HudState::default();
        assert!(s.apply_audio("loading", None));
        assert_eq!((s.listening, s.transcript_line.as_str()), (false, "Loading speech model…"));
        assert!(s.apply_audio("listening", None));
        assert_eq!((s.listening, s.transcript_line.as_str()), (true, "Listening…"));
        s.apply_line(Who::Me, 1, "testing", false);
        s.apply_audio("stopped", None);
        assert!(!s.listening);
        assert_eq!(s.transcript_line, "Me: testing", "last words stay visible after stopping");
        s.apply_audio("loading", None);
        assert!(s.lines.is_empty(), "a new session clears the transcript");
        s.apply_audio("error", Some("No loopback device"));
        assert_eq!(s.transcript_line, "Audio problem: No loopback device");
        assert!(!s.apply_audio("bogus", None));
    }

    #[test]
    fn mode_toggle_flips() {
        let mut s = HudState::default();
        s.toggle_mode();
        assert_eq!(s.mode, Mode::Tutor);
        s.toggle_mode();
        assert_eq!(s.mode, Mode::Copilot);
    }
}
