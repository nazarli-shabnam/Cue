//! Model providers the settings panel offers. Users pick a provider and paste a key; the endpoint and a sensible default
//! model come from here (both can be overridden under "Advanced"). Every entry speaks the OpenAI chat-completions API.

pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
    pub needs_key: bool,
}

pub const PRESETS: [Preset; 6] = [
    Preset { id: "gemini", label: "Google Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-3.5-flash-lite", needs_key: true },
    Preset { id: "openai", label: "OpenAI", base_url: "https://api.openai.com/v1", model: "gpt-4o-mini", needs_key: true },
    Preset { id: "openrouter", label: "OpenRouter", base_url: "https://openrouter.ai/api/v1", model: "openai/gpt-4o-mini", needs_key: true },
    Preset { id: "groq", label: "Groq", base_url: "https://api.groq.com/openai/v1", model: "llama-3.3-70b-versatile", needs_key: true },
    Preset { id: "ollama", label: "Ollama (Local)", base_url: "http://localhost:11434/v1", model: "llama3.2:3b", needs_key: false },
    Preset { id: "custom", label: "Custom", base_url: "", model: "", needs_key: true },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

pub fn is_local(url: &str) -> bool {
    ["://localhost", "://127.0.0.1", "://[::1]"].iter().any(|p| url.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_but_custom_has_an_endpoint_and_model() {
        for p in PRESETS.iter().filter(|p| p.id != "custom") {
            assert!(p.base_url.starts_with("http"), "{}", p.id);
            assert!(!p.model.is_empty(), "{}", p.id);
            assert!(!p.base_url.ends_with('/'), "{}: the client appends /chat/completions", p.id);
        }
        assert_eq!(PRESETS.len(), 6);
    }

    #[test]
    fn only_ollama_skips_the_key() {
        let free: Vec<_> = PRESETS.iter().filter(|p| !p.needs_key).map(|p| p.id).collect();
        assert_eq!(free, ["ollama"]);
    }

    #[test]
    fn lookup_and_local_detection() {
        assert_eq!(find("gemini").unwrap().label, "Google Gemini");
        assert!(find("nope").is_none());
        assert!(is_local(find("ollama").unwrap().base_url));
        assert!(!is_local(find("openai").unwrap().base_url));
        assert!(is_local("http://127.0.0.1:8080/v1"));
    }
}
