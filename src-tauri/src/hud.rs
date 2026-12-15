//! HUD state machine. Pure data + transitions (no Tauri/Win32) so it is unit-testable.
//! Rust owns this state; the webview only renders it.
use crate::settings::CompanionLook;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Pill,
    Card,
    QuickType,
    /// Provider / API key panel. Takes keyboard focus like Quick Type but does not close when focus moves away.
    Settings,
}

/// Asking by voice (hold right Ctrl+Alt): listening to the question, then working out the words.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Voice {
    #[default]
    Off,
    Listening,
    Working,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Code {
    pub lang: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Content {
    pub question: Option<String>,
    pub bullets: Vec<String>,
    pub code: Option<Code>,
    /// Asked, nothing back yet or still streaming.
    pub pending: bool,
    pub error: Option<String>,
    /// Button shown next to the error ("settings" opens the settings panel).
    pub error_action: Option<String>,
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
    pub fn as_str(self) -> &'static str {
        match self {
            Who::Me => "me",
            Who::Remote => "remote",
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
/// Retracted line ids remembered (the sidecar stops sending a retracted line soon after, so a few are plenty).
const MAX_RETRACTED: usize = 16;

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
    /// The step could not be found on screen: offer to plan the rest again.
    pub replan: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HudState {
    pub phase: Phase,
    pub listening: bool,
    pub transcript_line: String,
    pub lines: Vec<Line>,
    pub content: Content,
    /// Persistent problem (e.g. a hotkey another app already owns).
    pub warning: Option<String>,
    /// Short-lived confirmation ("Copied").
    pub toast: Option<String>,
    pub tutor: Option<TutorView>,
    /// Cursor companion on (a setting; shown as a switch in the settings panel).
    pub companion: bool,
    /// How the comet looks and moves (settings panel, "Cursor look").
    pub companion_look: CompanionLook,
    /// Voice questions on (a setting; switch in the settings panel).
    pub voice_ask: bool,
    pub voice: Voice,
    /// Seconds before a voice hold ends by itself; only set in its last seconds.
    pub voice_left: Option<u32>,
    #[serde(skip)]
    return_to: Phase,
    #[serde(skip)]
    pub listen: Listen,
    /// Id of the newest answer request; older streams are ignored.
    #[serde(skip)]
    answer_id: u64,
    #[serde(skip)]
    last_asked: Option<String>,
    /// Lines the sidecar took back (a mic line that turned out to be echo), newest last: a late interim must not bring one back.
    #[serde(skip)]
    retracted: Vec<(Who, u64)>,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            phase: Phase::Pill,
            listening: false,
            transcript_line: "Not listening yet".into(),
            lines: Vec::new(),
            content: Content::default(),
            warning: None,
            toast: None,
            tutor: None,
            companion: true,
            companion_look: CompanionLook::default(),
            voice_ask: true,
            voice: Voice::Off,
            voice_left: None,
            return_to: Phase::Pill,
            listen: Listen::Off,
            answer_id: 0,
            last_asked: None,
            retracted: Vec::new(),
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
            Phase::QuickType | Phase::Settings => return false,
        }
        true
    }

    /// Show the answer card (a voice question has no Quick Type box to open it). Leaves Quick Type and Settings alone.
    pub fn open_card(&mut self) -> bool {
        if self.phase != Phase::Pill {
            return false;
        }
        self.phase = Phase::Card;
        true
    }

    pub fn begin_quick_type(&mut self) -> bool {
        if matches!(self.phase, Phase::QuickType | Phase::Settings) {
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
            self.lines.clear(); // a new session starts with a clean transcript, and line ids start over
            self.retracted.clear();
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
    /// Empty text with `is_final` set is a retraction: the sidecar took back a mic line that turned out to be echo of the remote
    /// side. It removes the matching line only while that line is not final. Empty text in any other case (an empty interim, no
    /// matching line, a final line) changes nothing.
    pub fn apply_line(&mut self, who: Who, id: u64, text: &str, is_final: bool) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return is_final && self.retract_line(who, id);
        }
        if self.retracted.contains(&(who, id)) {
            return false; // a late interim of a line that was taken back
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

    fn retract_line(&mut self, who: Who, id: u64) -> bool {
        let Some(i) = self.lines.iter().position(|l| l.who == who && l.id == id && !l.is_final) else {
            return false;
        };
        self.lines.remove(i);
        self.retracted.push((who, id));
        if self.retracted.len() > MAX_RETRACTED {
            self.retracted.remove(0);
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

    /// Start a new answer: clears the card and returns the id the sidecar must echo back.
    pub fn begin_answer(&mut self, question: &str) -> u64 {
        self.answer_id += 1;
        self.last_asked = Some(question.to_string());
        self.content = Content { question: Some(question.to_string()), pending: true, ..Content::default() };
        self.answer_id
    }

    /// Whether `id` is still the newest answer request (a plan that finishes late must not start over a newer question).
    pub fn is_current_answer(&self, id: u64) -> bool {
        id == self.answer_id
    }

    /// Streamed update for answer `id`; stale ids are ignored. Returns whether the card changed.
    pub fn apply_answer(&mut self, id: u64, bullets: Vec<String>, code: Option<Code>, done: bool, error: Option<String>) -> bool {
        if id != self.answer_id {
            return false;
        }
        let new = Content { question: self.content.question.clone(), bullets, code, pending: !done, error, error_action: None };
        if new == self.content {
            return false;
        }
        self.content = new;
        true
    }

    /// What opening the card should ask: the newest finished line from the other side, unless already asked.
    /// What the comet shows: an answer being written beats live capture. Cue has no spoken output, so `speaking` is never used.
    pub fn companion_state(&self) -> &'static str {
        if self.content.pending || self.voice == Voice::Working {
            "thinking"
        } else if self.voice == Voice::Listening || self.listen == Listen::On {
            "listening"
        } else {
            "idle"
        }
    }

    pub fn pending_question(&self) -> Option<String> {
        let l = self.lines.iter().rev().find(|l| l.who == Who::Remote && l.is_final)?;
        (self.last_asked.as_deref() != Some(l.text.as_str())).then(|| l.text.clone())
    }

    /// Open the settings panel over whatever is showing; closing returns to it.
    pub fn begin_settings(&mut self) -> bool {
        if self.phase == Phase::Settings {
            return false;
        }
        self.return_to = if self.phase == Phase::QuickType { Phase::Card } else { self.phase };
        self.phase = Phase::Settings;
        true
    }

    pub fn end_settings(&mut self) -> bool {
        if self.phase != Phase::Settings {
            return false;
        }
        self.phase = self.return_to;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_question_shows_in_the_comet_and_opens_the_card() {
        let mut s = HudState::default();
        s.voice = Voice::Listening;
        assert_eq!(s.companion_state(), "listening");
        s.voice = Voice::Working;
        assert_eq!(s.companion_state(), "thinking");
        s.voice = Voice::Off;
        assert_eq!(s.companion_state(), "idle");
        assert!(s.open_card());
        assert_eq!(s.phase, Phase::Card);
        assert!(!s.open_card(), "already open");
        s.phase = Phase::QuickType;
        assert!(!s.open_card(), "Quick Type and Settings keep the HUD");
    }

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
    fn empty_text_retracts_a_non_final_line_and_a_late_interim_cannot_bring_it_back() {
        let mut s = HudState::default();
        s.apply_line(Who::Remote, 7, "so what is the capital of france", true);
        assert!(s.apply_line(Who::Me, 1, "so what is the capital of", false));
        assert!(s.apply_line(Who::Me, 1, "", true), "the line is removed");
        assert_eq!(s.lines.len(), 1);
        assert_eq!(s.transcript_line, "Remote: so what is the capital of france");
        assert!(!s.apply_line(Who::Me, 1, "so what is the capital of france", false), "late interim stays gone");
        assert!(!s.apply_line(Who::Me, 1, "so what is the capital of france", true), "so does a late final");
        assert_eq!(s.lines.len(), 1);
        assert!(s.apply_line(Who::Me, 2, "a new sentence", false), "other ids are unaffected");
        s.apply_audio("loading", None);
        assert!(s.apply_line(Who::Me, 1, "next session, same id", false), "a new session numbers its lines again");
    }

    #[test]
    fn retraction_with_no_matching_line_or_for_a_final_line_changes_nothing() {
        let mut s = HudState::default();
        assert!(!s.apply_line(Who::Me, 1, "", true), "no line at all");
        s.apply_line(Who::Me, 2, "my own words", true);
        s.apply_line(Who::Remote, 2, "their words", false);
        assert!(!s.apply_line(Who::Me, 2, "", true), "a final line is never retracted");
        assert!(!s.apply_line(Who::Me, 2, "  ", true), "whitespace is empty too, and still never removes a final line");
        s.apply_line(Who::Me, 5, "still speaking", false);
        assert!(!s.apply_line(Who::Me, 5, "", false), "an empty interim is not a retraction");
        assert_eq!(s.lines.len(), 3);
        assert!(s.apply_line(Who::Me, 5, "still speaking on", false), "and does not block the line either");
        assert!(s.apply_line(Who::Me, 5, "", true));
        assert!(!s.apply_line(Who::Me, 3, "", true), "no matching id");
        assert_eq!(s.lines.len(), 2);
        assert!(!s.apply_line(Who::Me, 1, "", true));
        assert!(s.apply_line(Who::Me, 1, "now arrives", false), "an empty text for an unknown line retracts nothing, so the id is still free");
        assert!(s.apply_line(Who::Remote, 2, "", true), "same id, other channel: only the matching channel is touched");
        assert_eq!(s.lines.len(), 2);
        assert_eq!(s.lines[0].text, "my own words");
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
    fn companion_state_follows_answer_and_listening_with_the_answer_first() {
        let mut s = HudState::default();
        assert_eq!(s.companion_state(), "idle");
        s.apply_audio("loading", None);
        assert_eq!(s.companion_state(), "idle", "still loading the speech model");
        s.apply_audio("listening", None);
        assert_eq!(s.companion_state(), "listening");
        s.begin_answer("Why?");
        assert_eq!(s.companion_state(), "thinking", "a pending answer beats listening");
        s.apply_audio("stopped", None);
        assert_eq!(s.companion_state(), "thinking");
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
    fn answers_stream_in_and_stale_ones_are_ignored() {
        let mut s = HudState::default();
        let a = s.begin_answer("what is a mutex?");
        assert!(s.content.pending && s.content.bullets.is_empty());
        assert!(s.apply_answer(a, vec!["A lock".into()], None, false, None));
        assert!(!s.apply_answer(a, vec!["A lock".into()], None, false, None), "unchanged");
        let b = s.begin_answer("and a semaphore?");
        assert!(!s.apply_answer(a, vec!["late".into()], None, true, None), "older request must not overwrite");
        assert!(s.apply_answer(b, vec!["A counter".into()], None, true, Some("oops".into())));
        assert!(!s.content.pending);
        assert_eq!(s.content.error.as_deref(), Some("oops"));
        assert_eq!(s.content.question.as_deref(), Some("and a semaphore?"));
    }

    #[test]
    fn card_asks_the_newest_finished_remote_line_once() {
        let mut s = HudState::default();
        assert_eq!(s.pending_question(), None);
        s.apply_line(Who::Me, 1, "my own words", true);
        s.apply_line(Who::Remote, 1, "how would you scale this", false);
        assert_eq!(s.pending_question(), None, "interim lines are not questions yet");
        s.apply_line(Who::Remote, 1, "How would you scale this?", true);
        assert_eq!(s.pending_question().as_deref(), Some("How would you scale this?"));
        s.begin_answer("How would you scale this?");
        assert_eq!(s.pending_question(), None, "already asked");
        s.apply_line(Who::Remote, 2, "And the database?", true);
        assert_eq!(s.pending_question().as_deref(), Some("And the database?"));
    }

    #[test]
    fn settings_opens_over_the_pill_or_card_and_returns() {
        let mut s = HudState::default();
        assert!(s.begin_settings());
        assert_eq!(s.phase, Phase::Settings);
        assert!(!s.begin_settings(), "already open");
        assert!(!s.toggle_card(), "the card hotkey is ignored while settings are open");
        assert!(!s.begin_quick_type(), "no Quick Type on top of settings");
        assert!(s.end_settings());
        assert_eq!(s.phase, Phase::Pill);

        s.toggle_card();
        s.begin_settings();
        s.end_settings();
        assert_eq!(s.phase, Phase::Card);
        assert!(!s.end_settings(), "nothing to close");
    }
}
