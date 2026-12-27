//! Compile the exact private production read path, with no public test API.
use oteryn_gameplay_durability::durability::DurabilityError;
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTransition};
type StoredResult<T> = Result<T, DurabilityError>;

/// The requirement that the included admission source reads from its parent module.
#[derive(serde::Deserialize)]
struct QuestItems<'a> {
    #[serde(borrow)]
    premium_routes: [&'a str; 2],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static QUEST_ITEMS: std::sync::LazyLock<QuestItems<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/quest-item-requirements.json"
    ))
    .expect("quest item requirements")
});

#[allow(dead_code)]
#[path = "../../src/durability/quest_state/authored_admission.rs"]
mod authored_admission;
#[allow(dead_code)]
#[path = "../../src/durability/quest_state/native_prerequisites.rs"]
mod native_prerequisites;

pub async fn prerequisites_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    catalogue: &QuestStateCatalogue,
    quest: &str,
) -> StoredResult<bool> {
    authored_admission::prerequisites_hold(tx, character, catalogue, quest).await
}

/// Probe the exact production level predicate with explicit boundary samples.
pub fn permits_level(catalogue: &QuestStateCatalogue, quest: &str, level: i64) -> bool {
    authored_admission::permits_level(catalogue, quest, level)
}

/// Inspect the production binding's premium requirement.
pub fn requires_premium(catalogue: &QuestStateCatalogue, transition: &QuestTransition) -> bool {
    authored_admission::requires_premium(catalogue, transition, false)
}
