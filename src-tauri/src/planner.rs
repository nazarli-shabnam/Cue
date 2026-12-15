//! Walkthrough planner: ask the model for a tutorial that answers a question about the app in front, then run it.
//! What leaves the machine: the app's exe name and the labels of its visible buttons, menu items, check boxes and combo boxes
//! (roles listed in `SHARED_ROLES`). Never window titles, tab or list-item names (they carry document and file names), text fields
//! (their names can hold what was typed), values or screenshots. Browsers send the exe name only: UI Automation exposes web page
//! content (links, mail subjects, ...) as controls, which cannot be told apart from the browser's own chrome.
//! The sidecar's `plan` reply is parsed by `Tutorial::parse`, which stays the authority on what may run.
use crate::ctl::{self, AppState};
use crate::tutor::Tutorial;
use crate::uia_match::Element;
use crate::win32::{target, uia};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

const MAX_CONTROLS: usize = 150;
const NAME_MAX: usize = 60;
/// UIA roles whose names are control labels. Tab and list items are left out on purpose: they are document and file names.
const SHARED_ROLES: [&str; 6] = ["Button", "MenuItem", "CheckBox", "RadioButton", "ComboBox", "SplitButton"];
/// Apps that render web content: no control labels are shared from them.
const BROWSERS: [&str; 9] = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe", "iexplore.exe", "chromium.exe"];
/// Quick Type text that asks for a walkthrough instead of a text answer.
const PREFIXES: [&str; 6] = ["walk me through", "walk me thru", "show me how to", "show me how", "guide me through", "guide me"];

/// The question if `text` asks for a walkthrough ("Walk me through saving a file"), else None. The whole text is kept.
pub fn walkthrough_question(text: &str) -> Option<String> {
    let t = text.trim();
    let lower = t.to_lowercase();
    PREFIXES
        .iter()
        .find(|p| lower.strip_prefix(*p).is_some_and(|rest| rest.chars().any(char::is_alphanumeric)))
        .map(|_| t.to_string())
}

/// Labels and roles the model may see: named controls of the shared roles, one line, trimmed, de-duplicated, capped.
pub fn summarise_controls(elements: &[Element]) -> Vec<Value> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for e in elements {
        if !SHARED_ROLES.contains(&e.role) {
            continue;
        }
        let name: String = e.name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect();
        if name.is_empty() || !seen.insert((name.to_lowercase(), e.role)) {
            continue;
        }
        out.push(json!({"name": name, "role": e.role}));
        if out.len() >= MAX_CONTROLS {
            break;
        }
    }
    out
}

fn is_browser(exe: &str) -> bool {
    BROWSERS.iter().any(|b| exe.eq_ignore_ascii_case(b))
}

/// The control list that may be shared for `exe`: empty for browsers, else `summarise_controls`.
pub fn shareable_controls(exe: &str, elements: &[Element]) -> Vec<Value> {
    if is_browser(exe) {
        return Vec::new();
    }
    summarise_controls(elements)
}

/// What a re-plan adds: the steps the user already completed.
pub struct Replan {
    pub done: Vec<String>,
    /// The tutorial this makes was planned after an automatic re-plan, so it will not trigger another one.
    pub auto_replanned: bool,
}

/// Plan a walkthrough for `question`. `prev` is the window that was in front when the question was typed (0 = whatever is in
/// front now). The card shows the usual "thinking" state meanwhile and a newer question wins.
pub fn plan(app: &AppHandle, question: &str, prev: isize, replan: Option<Replan>) {
    let question = question.trim().to_string();
    if question.is_empty() {
        return;
    }
    let target = ctl::llm_target(app);
    let mut id = 0;
    ctl::mutate(app, |s| {
        id = s.begin_answer(&question);
        true
    });
    if target.key.is_none() && target.needs_key && !crate::llm_presets::is_local(&target.base_url) {
        ctl::mutate(app, |s| {
            s.apply_answer(id, vec![], None, true, Some("Add an API key to get walkthroughs.".into()));
            s.content.error_action = Some("settings".into());
            true
        });
        return;
    }
    let (done, auto_replanned) = replan.map(|r| (r.done, r.auto_replanned)).unwrap_or_default();
    let handle = app.state::<crate::sidecar::Handle>().inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let fail = |msg: &str| {
            let msg = msg.to_string();
            #[cfg(debug_assertions)]
            eprintln!("[cue] plan failed: {msg}"); // fixed messages only, never the question or the plan
            ctl::mutate(&app, |s| s.apply_answer(id, vec![], None, true, Some(msg.clone())));
        };
        // An automatic re-plan reads only the tutorial's own window: if that is gone it stops (the "Re-plan" pill remains)
        // and never looks at whatever is in front.
        let found = if prev != 0 { target::app_of(prev) } else { None };
        let found = if auto_replanned { found } else { found.or_else(target::foreground_app) };
        let Some((hwnd, exe)) = found else {
            if auto_replanned {
                return fail("The app window closed, so the walkthrough was not re-planned.");
            }
            return fail("Click the app you want help with, then ask again.");
        };
        let shared_exe = exe.clone();
        // Browsers share no controls, so their (very large) accessibility tree is never read.
        let controls = if is_browser(&shared_exe) {
            Vec::new()
        } else {
            tauri::async_runtime::spawn_blocking(move || uia::elements(hwnd).map(|e| shareable_controls(&shared_exe, &e)))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default()
        };
        let payload = json!({
            "question": question, "exe": exe, "controls": controls, "done": done,
            "base_url": target.base_url, "model": target.model, "key": target.key,
        });
        let reply = handle.request("plan", payload).await;
        let tutorial = match reply {
            crate::sidecar::Reply::Result(v) if v["ok"].as_bool() == Some(true) => Tutorial::parse(&v["tutorial"].to_string()),
            crate::sidecar::Reply::Result(v) => Err(v["error"].as_str().unwrap_or("The plan could not be made").to_string()),
            crate::sidecar::Reply::Error(e) => Err(format!("The assistant is not available: {e}")),
            crate::sidecar::Reply::Cancelled => return,
        };
        match tutorial {
            Ok(t) => {
                if !app.state::<AppState>().hud.lock().unwrap().is_current_answer(id) {
                    return; // a newer question replaced this one while the model was thinking
                }
                let line = format!("Walkthrough ready: {} ({} steps)", t.title, t.steps.len());
                #[cfg(debug_assertions)]
                eprintln!("[cue] plan ready: {} steps", t.steps.len());
                crate::runner::start_tutorial(&app, t, Some(question), auto_replanned);
                ctl::mutate(&app, |s| s.apply_answer(id, vec![line.clone()], None, true, None));
            }
            Err(e) => fail(&e),
        }
    });
}

/// "Walk me through it" on an answer card: plan for the question the card shows.
pub fn plan_from_card(app: &AppHandle) {
    let q = app.state::<AppState>().hud.lock().unwrap().content.question.clone();
    if let Some(q) = q {
        plan(app, &q, 0, None);
    }
}

/// "Re-plan" on the pill: plan again from the visible controls, telling the model what is already done.
pub fn replan(app: &AppHandle) {
    if let Some((question, done)) = crate::runner::replan_info(app) {
        plan(app, &question, 0, Some(Replan { done, auto_replanned: false }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tutor::Rect;

    fn el(name: &str, role: &'static str) -> Element {
        Element { name: name.into(), role, rect: Rect::new(0, 0, 10, 10) }
    }

    #[test]
    fn only_explicit_walkthrough_prefixes_route_to_the_planner() {
        for t in ["Walk me through saving a file", "walk me thru it all", "  Show me how to print  ", "guide me through the settings", "Guide me: export"] {
            assert_eq!(walkthrough_question(t).as_deref(), Some(t.trim()), "{t}");
        }
        for t in ["how do I save a file", "how does TCP work", "walk me through", "show me how ", "explain walk me through", ""] {
            assert_eq!(walkthrough_question(t), None, "{t}");
        }
    }

    #[test]
    fn controls_keep_label_roles_only_and_drop_document_and_file_names() {
        let els = [
            el("File", "MenuItem"),
            el("Save", "Button"),
            el("Quarterly secrets.docx", "TabItem"),
            el("passwords.txt", "ListItem"),
            el("https://example.com/private", "Hyperlink"),
            el("Search: my medical question", "Edit"),
            el("Mystery", "Other"),
        ];
        let names: Vec<_> = summarise_controls(&els).iter().map(|v| v["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["File", "Save"]);
    }

    #[test]
    fn browsers_share_no_control_labels_at_all() {
        let els = [el("Inbox (3)", "Button"), el("Reply", "Button")];
        assert!(shareable_controls("chrome.exe", &els).is_empty());
        assert!(shareable_controls("MSEdge.EXE", &els).is_empty());
        assert_eq!(shareable_controls("notepad.exe", &els).len(), 2);
    }

    #[test]
    fn controls_are_one_line_trimmed_deduped_and_capped() {
        let mut els = vec![el("  Save\n  as ", "Button"), el("save as", "Button"), el("Save as", "MenuItem"), el("", "Button")];
        els.extend((0..400).map(|i| el(&format!("Item {i}"), "Button")));
        let out = summarise_controls(&els);
        assert_eq!(out[0]["name"], "Save as");
        assert_eq!(out[1]["role"], "MenuItem", "same label, other role, is kept");
        assert_eq!(out.len(), MAX_CONTROLS);
        assert!(summarise_controls(&[el(&"x".repeat(200), "Button")])[0]["name"].as_str().unwrap().len() == NAME_MAX);
    }

    #[test]
    fn a_planned_tutorial_passes_the_authoritative_parser() {
        let json = r#"{"version":1,"title":"Save a file","steps":[
            {"instruction":"Open the File menu","target":{"window":{"exe":"notepad.exe"},"find":"File"},"expect":{"kind":"click","button":"left"}},
            {"instruction":"Press Ctrl+S","expect":{"kind":"hotkey","keys":"Ctrl+S"}}]}"#;
        let t = Tutorial::parse(json).unwrap();
        assert_eq!(t.steps.len(), 2);
        assert_eq!(t.steps[0].target.as_ref().unwrap().find.as_deref(), Some("File"));
        // a model that forgot the window is rejected, not run against the wrong app
        assert!(Tutorial::parse(&json.replace(r#""window":{"exe":"notepad.exe"},"#, "")).is_err());
    }
}
