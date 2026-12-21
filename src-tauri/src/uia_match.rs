//! Pure ranking of UI Automation elements against an instruction ("Click the File menu"). No FFI here.
//! Order: exact name > prefix > contains > token overlap; ties keep tree order. Mirrors eval/methods/uia.py.
use crate::tutor::Rect;

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub role: &'static str,
    /// Physical pixels, screen coordinates.
    pub rect: Rect,
    /// UIA `IsEnabled`. A greyed-out control is never ranked, so it cannot be ringed or verified.
    pub enabled: bool,
}

const FILLER: [&str; 11] = ["click", "press", "open", "the", "a", "an", "on", "button", "menu", "item", "tab"];

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty() && !FILLER.contains(t) && *t != "to" && *t != "select")
        .map(str::to_string)
        .collect()
}

pub fn score(query: &str, name: &str) -> f32 {
    let (q, n) = (tokens(query), tokens(name));
    if q.is_empty() || n.is_empty() {
        return 0.0;
    }
    let (qs, ns) = (q.join(" "), n.join(" "));
    if qs == ns {
        return 1.0;
    }
    if ns.starts_with(&qs) || qs.starts_with(&ns) {
        return 0.8;
    }
    if ns.contains(&qs) || qs.contains(&ns) {
        return 0.6;
    }
    let inter = q.iter().filter(|t| n.contains(t)).count() as f32;
    let union = (q.len() + n.len()) as f32 - inter;
    0.5 * inter / union
}

pub const MIN_SCORE: f32 = 0.3;

/// Enabled elements scoring at least `MIN_SCORE`, best first. Disabled elements are skipped entirely.
pub fn rank<'a>(query: &str, elements: &'a [Element]) -> Vec<(&'a Element, f32)> {
    let mut v: Vec<_> = elements
        .iter()
        .filter(|e| e.enabled)
        .map(|e| (e, score(query, &e.name)))
        .filter(|(_, s)| *s >= MIN_SCORE)
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1)); // stable: equal scores keep tree order
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str) -> Element {
        Element { name: name.into(), role: "Button", rect: Rect::new(0, 0, 10, 10), enabled: true }
    }

    fn disabled(name: &str) -> Element {
        Element { enabled: false, ..el(name) }
    }

    #[test]
    fn rank_skips_disabled_elements() {
        // A greyed-out exact match must not win over an enabled partial match.
        let els = [disabled("Paste"), el("Paste as plain text")];
        let r = rank("Click Paste", &els);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0.name, "Paste as plain text");
        // Only disabled candidates: nothing to ring.
        assert!(rank("Click Paste", &[disabled("Paste")]).is_empty());
    }

    #[test]
    fn exact_beats_prefix_beats_contains() {
        let els = [el("Save As..."), el("File"), el("Open file location"), el("Edit")];
        let r = rank("Click the File menu", &els);
        assert_eq!(r[0].0.name, "File");
        assert!(r[0].1 > r[1].1);
    }

    #[test]
    fn filler_words_do_not_count() {
        assert_eq!(score("Click the Edit button", "Edit"), 1.0);
    }

    #[test]
    fn unrelated_or_empty_has_no_match() {
        let els = [el("File"), el("Edit")];
        assert!(rank("Zoom slider", &els).is_empty());
        assert!(rank("Click the button", &els).is_empty());
        assert!(rank("File", &[el("")]).is_empty());
    }

    #[test]
    fn ties_keep_tree_order() {
        let els = [el("Settings one"), el("Settings two")];
        let r = rank("Settings", &els);
        assert_eq!(r[0].0.name, "Settings one");
    }
}
