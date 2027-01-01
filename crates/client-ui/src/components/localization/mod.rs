//! Typed locale selection; only source templates are translated, never formatted player data.
use std::{
    cell::Cell,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    #[default]
    En,
    De,
    Es,
    Pl,
    Pt,
    Sv,
}
impl Language {
    pub const ALL: [Self; 6] = [Self::En, Self::De, Self::Es, Self::Pl, Self::Pt, Self::Sv];
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
            Self::Es => "es",
            Self::Pl => "pl",
            Self::Pt => "pt",
            Self::Sv => "sv",
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::De => "Deutsch",
            Self::Es => "Español",
            Self::Pl => "Polski",
            Self::Pt => "Português",
            Self::Sv => "Svenska",
        }
    }
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }
}
static DEFAULT_LANGUAGE: AtomicU8 = AtomicU8::new(0);
thread_local! { static OVERRIDE: Cell<Option<Language>> = const { Cell::new(None) }; }
pub fn current() -> Language {
    OVERRIDE.with(Cell::get).unwrap_or_else(|| {
        Language::ALL
            .get(usize::from(DEFAULT_LANGUAGE.load(Ordering::Relaxed)))
            .copied()
            .unwrap_or_default()
    })
}
pub fn set_default(language: Language) {
    DEFAULT_LANGUAGE.store(language as u8, Ordering::Relaxed);
}
pub fn with_language<T>(language: Language, render: impl FnOnce() -> T) -> T {
    struct Restore(Option<Language>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.set(self.0);
        }
    }
    let _restore = Restore(OVERRIDE.replace(Some(language)));
    render()
}
pub fn translate(language: Language, source: &'static str) -> &'static str {
    CATALOG
        .binary_search_by_key(&source, |(entry, _)| *entry)
        .map_or(source, |index| CATALOG[index].1[language as usize])
}
/// The catalogue's own copy of a source text that comes from an interface file.
pub fn known(source: &str) -> Option<&'static str> {
    CATALOG
        .binary_search_by_key(&source, |(entry, _)| *entry)
        .ok()
        .map(|index| CATALOG[index].0)
}
pub fn tr(source: &'static str) -> &'static str {
    translate(current(), source)
}
/// The current language's words for a text built at run time, when the catalog knows it.
pub fn known(source: &str) -> Option<&'static str> {
    CATALOG
        .binary_search_by_key(&source, |(entry, _)| *entry)
        .ok()
        .map(|index| CATALOG[index].1[current() as usize])
}
/// What an action answered: a known text, or `action: outcome`, `action refused` and
/// `action unavailable` with known parts. Anything else, such as the server's words, stays.
pub fn feedback(text: &str) -> String {
    if let Some(whole) = known(text) {
        return whole.to_owned();
    }
    let parts = text
        .split_once(": ")
        .and_then(|(action, outcome)| Some(format!("{}: {}", known(action)?, known(outcome)?)));
    let refused = || Some(lfmt!("{} refused", known(text.strip_suffix(" refused")?)?));
    let unavailable = || {
        Some(lfmt!(
            "{} unavailable",
            known(text.strip_suffix(" unavailable")?)?
        ))
    };
    parts
        .or_else(refused)
        .or_else(unavailable)
        .unwrap_or_else(|| text.to_owned())
}

include!(concat!(env!("OUT_DIR"), "/localized_messages.rs"));

#[cfg(test)]
#[test]
fn every_catalog_text_is_found_in_every_language() {
    for (source, targets) in &CATALOG {
        for (language, target) in Language::ALL.into_iter().zip(targets) {
            assert_eq!(translate(language, source), *target, "{source}");
        }
    }
    assert_eq!(translate(Language::Pl, "no such text"), "no such text");
}

#[cfg(test)]
#[test]
fn raw_xp_labels_describe_experience_before_bonuses() {
    for (language, raw) in [
        (Language::De, "Basis-EP"),
        (Language::Es, "XP base"),
        (Language::Pl, "Bazowe PD"),
        (Language::Pt, "XP base"),
        (Language::Sv, "Grund-XP"),
    ] {
        assert_eq!(translate(language, "Raw XP"), raw);
        assert!(translate(language, "Raw XP/h: {}").starts_with(raw));
    }
}

#[cfg(test)]
#[test]
fn a_polish_player_reads_what_an_action_answered_in_polish() {
    let polish = |text: &str| with_language(Language::Pl, || feedback(text));
    assert_eq!(
        polish("Use with: nothing to use here"),
        "Użyj na: nie ma tu czego użyć"
    );
    assert_eq!(polish("Use refused"), "Użyj: odmowa");
    assert_eq!(polish("Bed unavailable"), "Łóżko: niedostępne");
    assert_eq!(polish("You are exhausted."), "Musisz chwilę odczekać.");
    // The server's own words and the English client stay as they were.
    assert_eq!(polish("Use: Ferumbras said so"), "Use: Ferumbras said so");
    for text in ["Use with: nothing to use here", "Use refused", ""] {
        assert_eq!(with_language(Language::En, || feedback(text)), text);
    }
}
