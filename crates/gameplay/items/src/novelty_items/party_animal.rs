use super::{AchievementProgress, rule_for_key};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PartyAnimal<'a> {
    trumpet: u32,
    hat: &'a str,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static PARTY_ANIMAL: std::sync::LazyLock<PartyAnimal<'static>> = std::sync::LazyLock::new(|| {
    let data: PartyAnimal = serde_json::from_str(include_str!(
        "../../../../../content/items/party-animal.json"
    ))
    .expect("invalid party-animal content");
    assert!(data.trumpet > 0 && !data.hat.is_empty());
    data
});

#[test]
fn loads_party_animal() {
    std::sync::LazyLock::force(&PARTY_ANIMAL);
}

pub(super) fn trumpet_progress(item_id: u32) -> Option<AchievementProgress> {
    if item_id != PARTY_ANIMAL.trumpet {
        return None;
    }
    // TibiaWiki BR documents the trumpet as an alternate way to reach the hat's goal
    // in Party Animal (Achievement), revision 337689.
    rule_for_key(PARTY_ANIMAL.hat)?.achievement_progress.clone()
}
