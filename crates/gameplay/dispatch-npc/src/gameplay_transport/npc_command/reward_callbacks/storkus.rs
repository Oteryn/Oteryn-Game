//! Storkus's default callback checks mission, unlocked tokens, then yes.
use super::*;
use oteryn_gameplay_quests::quest::classic_talk;

pub(super) fn track<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    key: &str,
) -> Option<i64> {
    admission
        .host
        .quest_sessions()
        .lock()
        .ok()?
        .get(&command.game_session_id)?
        .copy
        .as_ref()?
        .tracks()
        .get(key)
        .copied()
        .or_else(|| {
            admission
                .quest_catalogue
                .as_deref()?
                .track(key)
                .map(|track| track.initial)
        })
}

pub(super) fn keyword<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    command: UseCommand,
    text: &str,
) -> Option<&'static str> {
    if focus_intercepts(text) {
        return None;
    }
    [
        DUST_COLLECTION.mission,
        DUST_COLLECTION.token,
        DUST_COLLECTION.confirm,
    ]
    .into_iter()
    .find(|word| {
        classic_talk::contains(text, word)
            && (*word != DUST_COLLECTION.token
                || track(admission, command, DUST_COLLECTION.questline)
                    .is_some_and(|value| value >= DUST_COLLECTION.stage))
    })
}

// Crystal's FocusModule handles these before CALLBACK_MESSAGE_DEFAULT.
// modules.lua:379-387 rejects a focus word if any occurrence touches [%w+].
fn focus_intercepts(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let touches_word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'+';
    ["hi", "hello", "bye", "farewell", "trade", "offers"]
        .into_iter()
        .any(|word| {
            let mut found = false;
            for (start, _) in text.match_indices(word) {
                let end = start + word.len();
                if (start > 0 && touches_word(bytes[start - 1]))
                    || (end < bytes.len() && touches_word(bytes[end]))
                {
                    return false;
                }
                found = true;
            }
            found
        })
}

pub(super) fn collection_prompt(
    lines: &[String],
    facts: &super::super::reward_facts::RewardFacts,
) -> Vec<String> {
    let count = facts
        .quantities
        .get(DUST_COLLECTION.dust_item)
        .copied()
        .unwrap_or(0)
        .to_string();
    lines
        .iter()
        .map(|line| line.replace("{carried_dust}", &count))
        .collect()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DustCollection<'a> {
    pub(super) npc: &'a str,
    pub(super) questline: &'a str,
    pub(super) dust: &'a str,
    pub(super) collection_topic: u16,
    pub(super) collection_stage: i64,
    pub(super) minimum_saved: i64,
    pub(super) maximum_saved: i64,
    dust_item: &'a str,
    pub(super) mission: &'a str,
    token: &'a str,
    confirm: &'a str,
    stage: i64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub(super) static DUST_COLLECTION: std::sync::LazyLock<DustCollection<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../../content/npcs/storkus-collection.json"
        ))
        .expect("invalid storkus-collection content")
    });

#[test]
fn loads_dust_collection() {
    assert!(!DUST_COLLECTION.token.is_empty());
    assert!(DUST_COLLECTION.minimum_saved <= DUST_COLLECTION.maximum_saved);
}
