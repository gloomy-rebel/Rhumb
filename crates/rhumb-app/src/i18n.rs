//! The words of the interface, in the language of the system when Rhumb knows it.
//!
//! Messages live in Fluent files under `locales`, one per language. A message that a
//! translation lacks is taken from English.

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::{FluentArgs, FluentResource, FluentValue};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub use fluent_bundle::FluentValue as Value;

/// Languages with a translation, and their messages.
const LANGUAGES: [(&str, &str); 3] = [
    ("en", include_str!("../locales/en.ftl")),
    ("de", include_str!("../locales/de.ftl")),
    ("fr", include_str!("../locales/fr.ftl")),
];

struct Words {
    language: &'static str,
    chosen: FluentBundle<FluentResource>,
    english: FluentBundle<FluentResource>,
    /// Messages without values, kept for the rest of the run.
    fixed: Mutex<HashMap<&'static str, &'static str>>,
}

static WORDS: OnceLock<Words> = OnceLock::new();

/// Chooses the language for a locale such as `de-AT` or `fr_FR.UTF-8`. Only the first call
/// counts; without one, the interface is in English.
pub fn init(locale: &str) {
    WORDS.get_or_init(|| Words::new(language_of(locale)));
}

/// The two-letter code of the language in use.
pub fn language() -> &'static str {
    words().language
}

fn words() -> &'static Words {
    WORDS.get_or_init(|| Words::new("en"))
}

fn language_of(locale: &str) -> &'static str {
    let code = locale.split(['-', '_', '.']).next().unwrap_or_default();
    LANGUAGES
        .iter()
        .map(|(language, _)| *language)
        .find(|language| language.eq_ignore_ascii_case(code))
        .unwrap_or("en")
}

fn bundle(language: &str) -> FluentBundle<FluentResource> {
    let (_, source) = LANGUAGES
        .iter()
        .find(|(code, _)| *code == language)
        .unwrap_or(&LANGUAGES[0]);
    let resource =
        FluentResource::try_new((*source).to_owned()).unwrap_or_else(|(resource, errors)| {
            tracing::warn!(language, ?errors, "some messages could not be read");
            resource
        });
    let id = language.parse().unwrap_or_default();
    let mut bundle = FluentBundle::new_concurrent(vec![id]);
    // Marks around values would show up as boxes in some fonts.
    bundle.set_use_isolating(false);
    if let Err(errors) = bundle.add_resource(resource) {
        tracing::warn!(language, ?errors, "some messages appear twice");
    }
    bundle
}

impl Words {
    fn new(language: &'static str) -> Self {
        Self {
            language,
            chosen: bundle(language),
            english: bundle("en"),
            fixed: Mutex::new(HashMap::new()),
        }
    }

    fn format(&self, id: &str, args: Option<&FluentArgs>) -> String {
        for bundle in [&self.chosen, &self.english] {
            let Some(pattern) = bundle.get_message(id).and_then(|message| message.value()) else {
                continue;
            };
            let mut errors = Vec::new();
            let text = bundle.format_pattern(pattern, args, &mut errors);
            if !errors.is_empty() {
                tracing::warn!(id, ?errors, "a message is missing a value");
            }
            return text.into_owned();
        }
        tracing::warn!(id, "a message is missing");
        id.to_owned()
    }
}

/// A message without values.
pub fn text(id: &'static str) -> &'static str {
    let words = words();
    let mut fixed = words
        .fixed
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Each message is kept once, and there are only so many.
    fixed
        .entry(id)
        .or_insert_with(|| Box::leak(words.format(id, None).into_boxed_str()))
}

/// A message with values, such as `{ $name }`.
pub fn with(id: &str, values: Vec<(&'static str, FluentValue<'_>)>) -> String {
    let mut args = FluentArgs::new();
    for (name, value) in values {
        args.set(name, value);
    }
    words().format(id, Some(&args))
}

/// Writes the decimal point as the language does.
pub fn decimals(text: String) -> String {
    match language() {
        "en" => text,
        _ => text.replace('.', ","),
    }
}

/// Lengths and heights in the units of the region, written in the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Units(pub rhumb_geo::Units);

impl Units {
    pub fn distance(self, metres: f64) -> String {
        decimals(self.0.distance(metres))
    }

    pub fn height(self, metres: f64) -> String {
        decimals(self.0.height(metres))
    }
}

/// `tr!("id")` gives a message; `tr!("id", name = value, …)` one with values, which may be
/// text or numbers. Numbers choose plural forms.
#[macro_export]
macro_rules! tr {
    ($id:literal) => {
        $crate::i18n::text($id)
    };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::with(
            $id,
            vec![$((stringify!($name), $crate::i18n::Value::from($value))),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn locales_choose_languages() {
        assert_eq!(language_of("de-AT"), "de");
        assert_eq!(language_of("fr_FR.UTF-8"), "fr");
        assert_eq!(language_of("FR"), "fr");
        assert_eq!(language_of("ja-JP"), "en");
        assert_eq!(language_of(""), "en");
    }

    /// The ids of a file's messages, each with the names of its values. Lines that start
    /// with a space continue the message above.
    fn messages(source: &str) -> Vec<(String, BTreeSet<String>)> {
        let mut found: Vec<(String, BTreeSet<String>)> = Vec::new();
        for line in source.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let rest = if line.starts_with(' ') {
                line
            } else {
                let (id, rest) = line.split_once(" =").expect("a message starts with its id");
                found.push((id.to_owned(), BTreeSet::new()));
                rest
            };
            let names = &mut found.last_mut().expect("a message comes first").1;
            for part in rest.split('$').skip(1) {
                let name: String = part
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                names.insert(name);
            }
        }
        found
    }

    #[test]
    fn translations_have_every_message_with_the_same_values() {
        let english = messages(LANGUAGES[0].1);
        let ids: BTreeSet<_> = english.iter().map(|(id, _)| id.clone()).collect();
        assert_eq!(ids.len(), english.len(), "English has a message twice");
        for (language, source) in &LANGUAGES[1..] {
            let translated = messages(source);
            let found: BTreeSet<_> = translated.iter().map(|(id, _)| id.clone()).collect();
            assert_eq!(
                found.len(),
                translated.len(),
                "{language} has a message twice"
            );
            let missing: Vec<_> = ids.difference(&found).collect();
            let extra: Vec<_> = found.difference(&ids).collect();
            assert!(missing.is_empty(), "{language} lacks {missing:?}");
            assert!(extra.is_empty(), "{language} has unknown {extra:?}");
            for (id, names) in &translated {
                let (_, wanted) = english.iter().find(|(english, _)| english == id).unwrap();
                assert_eq!(names, wanted, "{language} {id} takes other values");
            }
        }
    }

    #[test]
    fn every_message_in_the_code_exists() {
        let ids: BTreeSet<_> = messages(LANGUAGES[0].1)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut used = BTreeSet::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            if path.ends_with("i18n.rs") {
                continue;
            }
            let code = std::fs::read_to_string(path).unwrap();
            for part in code.split("tr!(").skip(1) {
                if let Some(rest) = part.trim_start().strip_prefix('"') {
                    used.insert(rest.split('"').next().unwrap().to_owned());
                }
            }
        }
        let missing: Vec<_> = used.difference(&ids).collect();
        assert!(missing.is_empty(), "no message for {missing:?}");
        let unused: Vec<_> = ids.difference(&used).collect();
        assert!(unused.is_empty(), "unused messages {unused:?}");
    }
}
