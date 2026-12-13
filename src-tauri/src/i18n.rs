//! Translations of backend messages (errors, install progress, console notes).
//!
//! The strings live in `src/locales/<code>.json`, the same files the UI uses.
//! build.rs embeds every file it finds there, so a new language is just a new file.
//! Placeholders look like `{name}`; a missing key falls back to English, then to the key itself.

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

pub const DEFAULT_LANGUAGE: &str = "en";

type Dict = HashMap<String, String>;

fn dicts() -> &'static HashMap<String, Dict> {
    static ALL: OnceLock<HashMap<String, Dict>> = OnceLock::new();
    ALL.get_or_init(|| {
        LOCALE_FILES
            .iter()
            .filter_map(|(code, text)| {
                let dict: Dict = serde_json::from_str(text)
                    .map_err(|e| eprintln!("locale {code}: {e}"))
                    .ok()?;
                Some((code.to_string(), dict))
            })
            .collect()
    })
}

static LANGUAGE: RwLock<String> = RwLock::new(String::new());

/// Switch the backend language; unknown or empty codes mean English.
pub fn set_language(code: Option<&str>) {
    let code = code
        .filter(|c| dicts().contains_key(*c))
        .unwrap_or(DEFAULT_LANGUAGE);
    *LANGUAGE.write().unwrap() = code.to_string();
}

/// Translate `key` into the current language and fill in `{placeholders}`.
pub fn tr(key: &str, args: &[(&str, String)]) -> String {
    let lang = LANGUAGE.read().unwrap().clone();
    let all = dicts();
    let text = all
        .get(&lang)
        .and_then(|d| d.get(key))
        .or_else(|| all.get(DEFAULT_LANGUAGE).and_then(|d| d.get(key)))
        .cloned()
        .unwrap_or_else(|| key.to_string());
    args.iter()
        .fold(text, |acc, (name, value)| acc.replace(&format!("{{{name}}}"), value))
}

/// `t!("key")` or `t!("key", name = value, ...)`: a translated message.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::tr($key, &[])
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::tr($key, &[$((stringify!($name), ($value).to_string())),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(s: &str) -> BTreeSet<String> {
        s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n.to_string()).collect()
    }

    /// Every language has every English key with the same placeholders, and nothing extra.
    #[test]
    fn locales_complete() {
        let all = dicts();
        assert_eq!(all.len(), LOCALE_FILES.len(), "a locale file failed to parse");
        let en = &all[DEFAULT_LANGUAGE];
        let mut problems = Vec::new();
        for (code, dict) in all {
            for (key, text) in en {
                match dict.get(key) {
                    None => problems.push(format!("{code}: missing {key}")),
                    Some(t) if placeholders(t) != placeholders(text) => {
                        problems.push(format!("{code}: placeholders differ in {key}"))
                    }
                    _ => {}
                }
            }
            for key in dict.keys().filter(|k| !en.contains_key(*k)) {
                problems.push(format!("{code}: unknown key {key}"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn fills_placeholders() {
        set_language(Some("en"));
        assert_eq!(tr("java.installed", &[("major", "21".into())]), "Java 21 installed");
        assert_eq!(tr("no.such.key", &[]), "no.such.key");
    }
}
