//! Literal greetings for the closed set of batch-2 native quest NPC callers.
//! Crystal201189f source paths and lines travel with every generated message.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

const PIN: &str = "201189f871d23597b82caf88fd611454a2ddefb8";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    repository: String,
    revision: String,
    path: String,
    line: u32,
    sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub text: String,
    source: Source,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Greeting {
    pub npc: String,
    pub greet: Message,
    pub farewell: Message,
    pub walkaway: Message,
    pub variants: BTreeMap<String, Message>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    source_revision: String,
    npcs: Vec<Greeting>,
    placeholder_source: Source,
}

fn valid_source(source: &Source) -> bool {
    source.repository == "zimbadev/crystalserver"
        && source.revision == PIN
        && source.line > 0
        && source.sha256.len() == 64
        && source.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        && (source.path.starts_with("data-global/npc/")
            || source.path == "data/npclib/npc_system/npc_handler.lua")
        && !source.path.contains("..")
}

fn parse(text: &str) -> Option<Vec<Greeting>> {
    let data: Document = serde_json::from_str(text).ok()?;
    if data.schema != 1
        || data.source_revision != PIN
        || data.npcs.len() != 23
        || !valid_source(&data.placeholder_source)
    {
        return None;
    }
    let mut keys = BTreeSet::new();
    for entry in &data.npcs {
        if !entry.npc.starts_with("oteryn:npc.")
            || !keys.insert(&entry.npc)
            || entry.variants.len() > 1
            || [&entry.greet, &entry.farewell, &entry.walkaway]
                .into_iter()
                .chain(entry.variants.values())
                .any(|message| {
                    message.text.is_empty()
                        || message.text.len() > 1024
                        || message.text.contains(['\0', '\r', '\n'])
                        || !valid_source(&message.source)
                })
        {
            return None;
        }
    }
    Some(data.npcs)
}

fn data() -> Option<&'static [Greeting]> {
    static DATA: LazyLock<Option<Vec<Greeting>>> = LazyLock::new(|| {
        parse(include_str!(
            "../../../../content/dialogues/quests-2/npc-greetings.json"
        ))
    });
    DATA.as_deref()
}

pub(crate) fn check() -> Result<(), &'static str> {
    data().map(|_| ()).ok_or("npc-greetings.json is invalid")
}

pub fn get(npc: &str) -> Option<&'static Greeting> {
    data()?.iter().find(|entry| entry.npc == npc)
}

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/npcs/arito-focus.json"),
    greeting: Key,
    farewell: Key,
);

#[test]
fn loads_arito_focus() -> Result<(), serde_json::Error> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../../content/npcs/arito-focus.json"))?;
    assert_eq!(
        json,
        serde_json::json!({
            "greeting": PROFILE.greeting,
            "farewell": PROFILE.farewell,
        })
    );
    Ok(())
}

pub(crate) const ARITO_GREETING: &str = PROFILE.greeting;
pub(crate) const ARITO_FAREWELL: &str = PROFILE.farewell;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    #[serde(borrow)]
    tracks: [&'a str; 3],
    #[serde(borrow)]
    npcs: [&'a str; 3],
    excluded: &'a str,
    dragon_stage: i64,
    jack_minimum: i64,
    arito_stage: i64,
    arito_message: &'a str,
    dragon_variant: &'a str,
    jack_variant: &'a str,
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/dialogues/quests-2/conditional-greetings.json"
    ))
    .expect("invalid embedded conditional-greetings")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.tracks.len(), 3);
    assert!(
        DATA.tracks
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.tracks[..i].iter().any(|other| other == row))
    );
    assert!(DATA.npcs.windows(2).all(|w| w[0] < w[1]));
}
pub static CONDITIONAL_QUEST_TRACKS: std::sync::LazyLock<[&'static str; 3]> =
    std::sync::LazyLock::new(|| DATA.tracks);

pub fn uses_quest_progress(npc: &str) -> bool {
    DATA.npcs.binary_search(&npc).is_ok()
}

/// `None` cache is unreadable, not a new character. A readable copy with an
/// absent track selects the source's default branch; neither guard treats -1 as started.
pub fn select(npc: &str, tracks: Option<&BTreeMap<String, i64>>) -> Option<&'static str> {
    if npc == DATA.npcs[1] {
        return Some(if tracks?.get(DATA.tracks[2]) == Some(&DATA.arito_stage) {
            DATA.arito_message
        } else {
            ARITO_GREETING
        });
    }
    let source = get(npc)?;
    let variant = match npc {
        key if key == DATA.npcs[0] => (tracks?.get(CONDITIONAL_QUEST_TRACKS[0]).copied()
            == Some(DATA.dragon_stage))
        .then_some(DATA.dragon_variant),
        key if key == DATA.npcs[2] => tracks?
            .get(CONDITIONAL_QUEST_TRACKS[1])
            .is_some_and(|value| *value >= DATA.jack_minimum)
            .then_some(DATA.jack_variant),
        // Sea of Light is not a batch-2 track and grants no greeting authority here.
        key if key == DATA.excluded => return None,
        _ => None,
    };
    Some(match variant {
        Some(key) => source.variants.get(key)?.text.as_str(),
        None => source.greet.text.as_str(),
    })
}

/// The source distinguishes an explicit farewell from leaving the talk radius.
pub fn walkaway(npc: &str) -> Option<&'static str> {
    if npc == DATA.npcs[1] {
        return Some(ARITO_FAREWELL);
    }
    if npc == DATA.excluded {
        return None;
    }
    Some(get(npc)?.walkaway.text.as_str())
}

/// Crystal npc_handler.lua:383-391, :407-410 and :546-551. The caller supplies the
/// admitted character name, never a name parsed from the player's message.
pub fn render_player_name(text: &str, name: &str) -> String {
    text.replace("|PLAYERNAME|", name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_document_is_refused() {
        assert_eq!(check(), Ok(()));
        assert!(parse("{").is_none());
        assert!(parse("{}").is_none());
    }

    #[test]
    fn source_player_name_tag_uses_the_admitted_name_only() {
        assert_eq!(
            render_player_name("Welcome, |PLAYERNAME|!", "Ada"),
            "Welcome, Ada!"
        );
        assert_eq!(
            render_player_name("|PLAYERNAME| / |PLAYERNAME|", "A&B"),
            "A&B / A&B"
        );
        assert_eq!(render_player_name("|ITEMCOUNT|", "Ada"), "|ITEMCOUNT|");
    }

    #[test]
    fn native_quest_greetings_keep_source_variants_without_admitting_keywords() -> Result<(), String>
    {
        let dragon = get("oteryn:npc.a_sleeping_dragon").ok_or("dragon")?;
        assert_eq!(dragon.greet.text, "Greetings, {wayfarer}.");
        assert_eq!(
            dragon.variants.get("dream").ok_or("dream")?.text,
            "ZzzzZzzZz...chrrr..."
        );
        assert!(get("oteryn:npc.a_sleeping_dragon_fake").is_none());
        assert!(
            get("oteryn:npc.jack_springer")
                .ok_or("Jack")?
                .variants
                .contains_key("started")
        );
        Ok(())
    }
}
