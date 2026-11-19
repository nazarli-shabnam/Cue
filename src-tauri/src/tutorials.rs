//! Where tutorials come from: one embedded sample plus `*.json` files in the user's `tutorials` folder.
//! A bad file becomes a readable warning; it never crashes the app or hides the good ones.
use crate::tutor::Tutorial;
use std::path::Path;

pub const MAX_LISTED: usize = 8;
const BUILTIN_ID: &str = "builtin:notepad-basics";
const NOTEPAD: &str = include_str!("../tutorials/notepad-basics.json");

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// `builtin:<name>` or `file:<file name>`.
    pub id: String,
    pub title: String,
}

/// Embedded sample first, then valid user files (sorted by name), at most `MAX_LISTED`. Second value = warnings.
pub fn list(dir: &Path) -> (Vec<Entry>, Vec<String>) {
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    if let Ok(t) = Tutorial::parse(NOTEPAD) {
        entries.push(Entry { id: BUILTIN_ID.into(), title: t.title });
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.to_ascii_lowercase().ends_with(".json"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for name in names {
        match load_file(&dir.join(&name)) {
            Ok(t) if entries.len() < MAX_LISTED => entries.push(Entry { id: format!("file:{name}"), title: t.title }),
            Ok(_) => {}
            Err(e) => warnings.push(format!("{name}: {e}")),
        }
    }
    (entries, warnings)
}

pub fn load(dir: &Path, id: &str) -> Result<Tutorial, String> {
    if id == BUILTIN_ID {
        return Tutorial::parse(NOTEPAD);
    }
    let name = id.strip_prefix("file:").ok_or_else(|| format!("unknown tutorial '{id}'"))?;
    if name.contains(['/', '\\']) || name.contains("..") {
        return Err(format!("unknown tutorial '{id}'")); // ids come from the tray; never walk out of the folder
    }
    load_file(&dir.join(name))
}

pub fn load_file(path: &Path) -> Result<Tutorial, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read tutorial: {e}"))?;
    Tutorial::parse(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("cue-tutorials-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn embedded_sample_is_valid() {
        assert!(Tutorial::parse(NOTEPAD).is_ok());
    }

    #[test]
    fn missing_folder_lists_only_the_sample() {
        let (e, w) = list(Path::new("definitely/not/here"));
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].id, BUILTIN_ID);
        assert!(w.is_empty());
    }

    #[test]
    fn bad_file_is_a_warning_and_good_files_still_list() {
        let d = temp_dir("mix");
        std::fs::write(d.join("bad.json"), "{ nope").unwrap();
        std::fs::write(d.join("good.json"), NOTEPAD.replace("Notepad basics", "Mine")).unwrap();
        std::fs::write(d.join("notes.txt"), "ignored").unwrap();
        let (e, w) = list(&d);
        assert_eq!(e.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Notepad basics", "Mine"]);
        assert_eq!(w.len(), 1);
        assert!(w[0].starts_with("bad.json"));
        assert_eq!(load(&d, "file:good.json").unwrap().title, "Mine");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn list_is_capped() {
        let d = temp_dir("cap");
        for i in 0..12 {
            std::fs::write(d.join(format!("t{i:02}.json")), NOTEPAD).unwrap();
        }
        assert_eq!(list(&d).0.len(), MAX_LISTED);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ids_cannot_escape_the_folder() {
        let d = temp_dir("esc");
        assert!(load(&d, "file:../secret.json").is_err());
        assert!(load(&d, "file:a\\b.json").is_err());
        assert!(load(&d, "nonsense").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
