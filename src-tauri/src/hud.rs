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
    pub content: Content,
    /// Persistent problem (e.g. a hotkey another app already owns).
    pub warning: Option<String>,
    /// Short-lived confirmation ("Copied").
    pub toast: Option<String>,
    pub tutor: Option<TutorView>,
    #[serde(skip)]
    return_to: Phase,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            phase: Phase::Pill,
            mode: Mode::Copilot,
            listening: false,
            transcript_line: "Not listening yet".into(),
            content: Content::default(),
            warning: None,
            toast: None,
            tutor: None,
            return_to: Phase::Pill,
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
    fn mode_toggle_flips() {
        let mut s = HudState::default();
        s.toggle_mode();
        assert_eq!(s.mode, Mode::Tutor);
        s.toggle_mode();
        assert_eq!(s.mode, Mode::Copilot);
    }
}
