//! Names that no Character may newly take, naming policy revision 2: staff-like words and
//! offensive words (`CHARACTER_AUTHORITY_PLATFORM_BOUNDARY.md` §6.1).
//!
//! This is a check for new names only. `CharacterName::parse` stays grammar only, so a name that
//! a Character already holds is always read, delivered, restored and transferred.
use super::character_name::CharacterName;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRefusal {
    Reserved,
    Blocked,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    #[serde(rename = "schema")]
    _schema: String,
    #[serde(rename = "naming_policy_revision")]
    _revision: u16,
    reserved: Reserved,
    blocked: Blocked,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reserved {
    words: Vec<String>,
    prefixes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Blocked {
    anywhere: Vec<String>,
    words: Vec<String>,
}

static POLICY: LazyLock<Option<Policy>> =
    LazyLock::new(|| serde_json::from_str(include_str!("policy.json")).ok());

/// Whether a Character may newly take this name. An unreadable policy refuses every name.
pub fn check_new_name(name: &CharacterName) -> Result<(), NameRefusal> {
    check(POLICY.as_ref(), name.as_str())
}

/// One letter and how often it repeats in a row.
type Run = (u8, usize);

fn runs(text: &str) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::with_capacity(text.len());
    for letter in text.bytes() {
        match out.last_mut() {
            Some((last, count)) if *last == letter => *count += 1,
            _ => out.push((letter, 1)),
        }
    }
    out
}

/// Every run of the entry is there, as long or longer. An entry with a double letter does not
/// match a name with a single one.
fn stretched(name: &[Run], entry: &[Run]) -> bool {
    name.len() == entry.len()
        && name
            .iter()
            .zip(entry)
            .all(|(have, want)| have.0 == want.0 && have.1 >= want.1)
}

/// In a short word a double letter is ordinary spelling, so only three or more in a row count as
/// stretching.
fn same_word(name: &[Run], entry: &[Run]) -> bool {
    stretched(name, entry)
        && name
            .iter()
            .zip(entry)
            .all(|(have, want)| have.1 == want.1 || have.1 >= 3)
}

/// `name` already satisfies the grammar. Blocked wins over reserved.
fn check(policy: Option<&Policy>, name: &str) -> Result<(), NameRefusal> {
    let policy = policy.ok_or(NameRefusal::Reserved)?;
    let lower = name.to_ascii_lowercase();
    let words: Vec<&str> = lower.split(' ').collect();
    // Each word and each group of neighbouring words, so a word split by spaces reads as one.
    let groups: Vec<String> = (0..words.len())
        .flat_map(|from| (from + 1..=words.len()).map(move |to| (from, to)))
        .filter_map(|(from, to)| words.get(from..to).map(<[&str]>::concat))
        .collect();
    let word_runs: Vec<Vec<Run>> = words.iter().map(|word| runs(word)).collect();
    let group_runs: Vec<Vec<Run>> = groups.iter().map(|group| runs(group)).collect();
    let anywhere = policy.blocked.anywhere.iter().any(|entry| {
        let entry = runs(entry);
        // Inside one word, or exactly a group: never across a part of a word.
        !entry.is_empty()
            && (word_runs.iter().any(|word| {
                word.windows(entry.len())
                    .any(|part| stretched(part, &entry))
            }) || group_runs.iter().any(|group| stretched(group, &entry)))
    });
    let word = policy.blocked.words.iter().any(|entry| {
        let entry = runs(entry);
        group_runs.iter().any(|group| same_word(group, &entry))
    });
    if anywhere || word {
        return Err(NameRefusal::Blocked);
    }
    let joined = words.concat();
    let reserved = &policy.reserved;
    if groups.iter().any(|group| reserved.words.contains(group))
        || reserved
            .prefixes
            .iter()
            .any(|prefix| joined.starts_with(prefix.as_str()))
    {
        return Err(NameRefusal::Reserved);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
