//! Official T174 owner unlock list (2026-11-09), read from the existing quest owner.
use crate::durability::quest_state::QuestStateCopy;

pub(super) fn powerful(family: u8, copy: &QuestStateCopy) -> bool {
    let Some(rule) = BY_FAMILY[usize::from(family)] else {
        return false;
    };
    rule.quest.is_some_and(|quest| {
        copy.states()
            .get(quest)
            .is_some_and(|state| state.completed)
    }) || copy.tracks().get(rule.track).copied().unwrap_or(0) > 0
}

pub(super) fn shrine_track() -> &'static str {
    KNOWLEDGE.shrine_track
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Unlock {
    families: Vec<u8>,
    track: &'static str,
    quest: Option<&'static str>,
}

static BY_FAMILY: std::sync::LazyLock<[Option<&Unlock>; 256]> = std::sync::LazyLock::new(|| {
    let mut index = [None; 256];
    for rule in &KNOWLEDGE.rules {
        for &family in &rule.families {
            assert!(index[usize::from(family)].replace(rule).is_none());
        }
    }
    index
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KnowledgeContent {
    shrine_track: &'static str,
    rules: Vec<Unlock>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static KNOWLEDGE: std::sync::LazyLock<KnowledgeContent> = std::sync::LazyLock::new(|| {
    let content: KnowledgeContent = serde_json::from_str(include_str!(
        "../../../../../content/quests/imbuement-unlocks.json"
    ))
    .expect("invalid quests/imbuement-unlocks content");

    content
});

#[test]
fn load_knowledge_content() {
    assert!(
        BY_FAMILY
            .iter()
            .flatten()
            .all(|rule| !rule.track.is_empty())
            && !KNOWLEDGE.rules.is_empty()
    );
}
