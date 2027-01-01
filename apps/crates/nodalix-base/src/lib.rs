//! What every native Nodalix app shares whatever it draws with: the language it speaks, the
//! choices it remembers, dates in words and how a long text is cut into pages. No GTK and no
//! Nodalia UI, so both kinds of app use it.

use std::sync::OnceLock;

pub mod dates;
mod i18n;
mod pages;
mod settings;
mod time;

pub use i18n::{lacking, redundant, untranslated, COMMON_ES};
pub use pages::page_breaks;
pub use settings::Settings;
pub use time::{format_time, parse_time, COLORS};

/// `number`, formatted with a point, with the decimal mark of the language: `1,5` in Spanish.
pub fn decimals(number: String, comma: bool) -> String {
    if comma {
        number.replace('.', ",")
    } else {
        number
    }
}

/// An app's translation function.
pub type Tr = fn(&'static str) -> &'static str;

/// One block of the shortcut list: its title, then each action with its accelerator.
pub type Section = (&'static str, &'static [(&'static str, &'static str)]);

/// Every text a list of sections shows, for the apps' translation tests.
pub fn texts(sections: &[Section]) -> Vec<&'static str> {
    sections
        .iter()
        .flat_map(|(title, items)| std::iter::once(*title).chain(items.iter().map(|(n, _)| *n)))
        .collect()
}

/// Whether the user's language is Spanish, chosen the way gettext chooses it.
pub fn spanish() -> bool {
    static ES: OnceLock<bool> = OnceLock::new();
    *ES.get_or_init(|| {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let locale = var("LC_ALL")
            .or_else(|| var("LC_MESSAGES"))
            .or_else(|| var("LANG"));
        language_is_spanish(var("LANGUAGE").as_deref(), locale.as_deref())
    })
}

/// `language` is the `LANGUAGE` preference list (`es:en`), `locale` the first of `LC_ALL`,
/// `LC_MESSAGES` and `LANG` that is set. In the C and POSIX locales translations are off and
/// `LANGUAGE` is ignored; otherwise its first entry that is English or Spanish wins over the
/// locale, which only decides when the list names neither.
fn language_is_spanish(language: Option<&str>, locale: Option<&str>) -> bool {
    if locale.is_none_or(|l| l == "C" || l == "POSIX" || l.starts_with("C.")) {
        return false;
    }
    let listed = language
        .unwrap_or("")
        .split(':')
        .find_map(|entry| match entry {
            e if e.starts_with("es") => Some(true),
            e if e.starts_with("en") => Some(false),
            _ => None,
        });
    listed.unwrap_or_else(|| locale.is_some_and(|l| l.starts_with("es")))
}

/// A tiny catalog: English is the source text and `es` lists its Spanish translations as
/// `(english, spanish)`; what several apps say (About, Close, Zoom in…) is in [`COMMON_ES`]. The OS handles locales for the rest of the desktop; an app only needs
/// its own few dozen strings.
pub fn translate(text: &'static str, es: &[(&'static str, &'static str)]) -> &'static str {
    if !spanish() {
        return text;
    }
    i18n::lookup(text, es).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_locales() {
        assert!(language_is_spanish(None, Some("es_ES.UTF-8")));
        assert!(language_is_spanish(None, Some("es")));
        assert!(!language_is_spanish(None, Some("en_US.UTF-8")));
        assert!(!language_is_spanish(None, None));
    }

    #[test]
    fn language_beats_the_locale_except_in_c() {
        // LC_MESSAGES=en_US with LANGUAGE=es: gettext picks Spanish.
        assert!(language_is_spanish(Some("es"), Some("en_US.UTF-8")));
        assert!(!language_is_spanish(Some("en:es"), Some("es_ES.UTF-8")));
        // A list that names neither falls back to the locale.
        assert!(language_is_spanish(Some("fr:de"), Some("es_ES.UTF-8")));
        assert!(language_is_spanish(Some("fr:es"), Some("en_US.UTF-8")));
        // In the C locale LANGUAGE is ignored.
        assert!(!language_is_spanish(Some("es"), Some("C")));
        assert!(!language_is_spanish(Some("es"), Some("POSIX")));
        assert!(!language_is_spanish(Some("es"), None));
    }

    #[test]
    fn decimals_follow_the_language() {
        assert_eq!(decimals("804.4".into(), true), "804,4");
        assert_eq!(decimals("804.4".into(), false), "804.4");
    }

    #[test]
    fn an_untranslated_string_comes_back_as_it_is() {
        assert_eq!(translate("Hello", &[("Other", "Otro")]), "Hello");
    }
}
