//! The words of the window in every language. The code has them in English, and `words.txt` has the others, so a new
//! language is one more column there.

use std::{
    collections::HashMap,
    sync::{
        LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
};

const COLUMNS: usize = 4;

/// The code of each column and how the language calls itself.
pub const LANGUAGES: [(&str, &str); COLUMNS] =
    [("en", "English"), ("tr", "Türkçe"), ("de", "Deutsch"), ("es", "Español")];

static WORDS: LazyLock<Vec<[&str; COLUMNS]>> = LazyLock::new(|| {
    let lines = include_str!("words.txt").lines().filter(|line| !line.is_empty() && !line.starts_with('#'));
    let split = |line: &'static str| {
        let columns: Vec<&str> = line.split(" | ").collect();
        columns.try_into().unwrap_or_else(|_| panic!("words.txt needs {COLUMNS} columns in: {line}"))
    };
    lines.map(split).collect()
});

static BY_ENGLISH: LazyLock<HashMap<&str, &[&str; COLUMNS]>> =
    LazyLock::new(|| WORDS.iter().map(|words| (words[0], words)).collect());

/// One for the whole program, because a person reads one language.
static CHOSEN: AtomicUsize = AtomicUsize::new(0);

fn chosen() -> usize {
    CHOSEN.load(Ordering::Relaxed)
}

/// None is the language of the system, or English when Downspout does not speak it.
pub fn choose(code: Option<&str>) {
    let system = sys_locale::get_locale();
    let code = code.or(system.as_deref()).unwrap_or("en").to_lowercase();
    let language = LANGUAGES.iter().position(|(known, _)| code.split(['-', '_']).next() == Some(known));
    let language = language.unwrap_or(0);
    CHOSEN.store(language, Ordering::Relaxed);
    gpui_kit::component::set_locale(LANGUAGES[language].0);
}

/// The word in the chosen language.
pub fn t(english: &'static str) -> &'static str {
    BY_ENGLISH.get(english).map_or(english, |words| words[chosen()])
}

/// The same with a value for each `{}`.
pub fn tf(english: &'static str, values: &[&dyn std::fmt::Display]) -> String {
    put(t(english), values)
}

fn put(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut pieces = text.split("{}");
    let mut filled = pieces.next().unwrap_or_default().to_owned();
    for (piece, value) in pieces.zip(values) {
        filled += &value.to_string();
        filled += piece;
    }
    filled
}

/// A sentence of the engine, which speaks English and knows nothing of the window. It is translated when it is shown,
/// so that a saved one follows the language too. An unknown one, such as from the system, stays.
pub fn say(english: &str) -> String {
    if chosen() == 0 {
        return english.to_owned();
    }
    if let Some(words) = BY_ENGLISH.get(english) {
        return words[chosen()].to_owned();
    }
    // Among those that fit, the one that says most by itself.
    let fitting = WORDS.iter().filter_map(|words| Some((words, values_in(words[0], english)?)));
    match fitting.max_by_key(|(words, _)| words[0].len()) {
        Some((words, values)) => {
            let values: Vec<&dyn std::fmt::Display> = values.iter().map(|value| value as _).collect();
            put(words[chosen()], &values)
        }
        None => english.to_owned(),
    }
}

/// What stands in the place of each `{}`, when the text is made from this pattern.
fn values_in<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut pieces = pattern.split("{}");
    let first = pieces.next()?;
    // Short ones such as "{} files" would fit the sentences of others.
    if first.len() < 5 {
        return None;
    }
    let mut rest = text.strip_prefix(first)?;
    let mut values = Vec::new();
    let mut pieces = pieces.peekable();
    while let Some(piece) = pieces.next() {
        let end = match pieces.peek() {
            Some(_) => rest.find(piece)?,
            None => rest.strip_suffix(piece)?.len(),
        };
        values.push(&rest[..end]);
        rest = &rest[end + piece.len()..];
    }
    (!values.is_empty()).then_some(values)
}

/// 1.5 in English and 1,5 in the others.
pub fn decimal(number: String) -> String {
    if chosen() == 0 { number } else { number.replace('.', ",") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not through `choose`: the other tests run at the same time and expect English.
    fn in_turkish(english: &str) -> String {
        BY_ENGLISH[english][1].to_owned()
    }

    #[test]
    fn every_language_has_every_word_once_and_the_same_gaps() {
        assert_eq!(BY_ENGLISH.len(), WORDS.len(), "a word is there twice");
        for words in WORDS.iter() {
            for word in words {
                assert_eq!(word.trim(), *word);
                assert_eq!(word.matches("{}").count(), words[0].matches("{}").count(), "{word}");
            }
        }
        assert_eq!(in_turkish("Settings"), "Ayarlar");
    }

    #[test]
    fn every_word_in_the_code_is_in_the_list() {
        let mut folders = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        let mut count = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ending| ending != "rs") || path.ends_with("language.rs") {
                    continue;
                }
                let code = std::fs::read_to_string(&path).unwrap();
                for call in [" t(", "(t(", "!t(", "&t(", "tf("] {
                    for rest in code.split(call).skip(1) {
                        let Some(rest) = rest.trim_start().strip_prefix('"') else { continue };
                        let word = rest[..rest.find('"').unwrap()].replace("\\\n", "\n");
                        // A line that goes on in the next one begins there after the spaces.
                        let word: String =
                            word.split('\n').enumerate().fold(String::new(), |all, (line, part)| {
                                all + if line == 0 { part } else { part.trim_start() }
                            });
                        assert!(BY_ENGLISH.contains_key(word.as_str()), "{word:?} of {}", path.display());
                        count += 1;
                    }
                }
            }
        }
        assert!(count > 80, "found only {count}");
    }

    #[test]
    fn sentences_of_the_engine_are_understood() {
        assert_eq!(
            values_in("The server does not have this file ({})", "The server does not have this file (404)"),
            Some(vec!["404"])
        );
        assert_eq!(
            values_in("Could not connect to {}: {}", "Could not connect to a.example: refused: twice"),
            Some(vec!["a.example", "refused: twice"])
        );
        assert_eq!(values_in("Could not connect to {}: {}", "Could not write"), None);
        assert_eq!(put("{} / {}", &[&"1", &2]), "1 / 2");
    }
}
