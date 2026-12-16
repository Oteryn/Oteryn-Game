//! Reuse the quest writer's already locked authoritative progression sample.
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTransition};

pub(in super::super) fn permits_level(
    catalogue: &QuestStateCatalogue,
    quest: &str,
    level: i64,
) -> bool {
    catalogue
        .authored_bindings()
        .and_then(|bindings| {
            bindings
                .quests
                .iter()
                .find(|binding| binding.quest == quest)
        })
        .and_then(|binding| binding.admission.as_ref())
        .is_none_or(|admission| level >= i64::from(admission.minimum_level))
}

pub(in super::super) fn requires_premium(
    catalogue: &QuestStateCatalogue,
    transition: &QuestTransition,
    npc_reward: bool,
) -> bool {
    let Some(bindings) = catalogue.authored_bindings() else {
        return false;
    };
    // These Premium routes share quest keys with independently registered
    // exchanges, including Explorer enrollment and eating a Forbidden Fruit.
    if npc_reward
        && matches!(
            transition.quest.as_str(),
            "oteryn:quest.the_explorer_society_quest" | "oteryn:quest.forgotten_knowledge_quest"
        )
        && !bindings
            .reward_callbacks()
            .any(|callback| callback.key == transition.key)
    {
        return false;
    }
    bindings
        .quests
        .iter()
        .find(|binding| binding.quest == transition.quest)
        .and_then(|binding| binding.admission.as_ref())
        .is_some_and(|admission| {
            admission.premium
                && admission
                    .premium_at
                    .as_deref()
                    .is_none_or(|key| key == transition.key)
        })
}

/// The Character root lock serializes prerequisite changes by the same owner.
/// This reads completed state and never creates or modifies the other quest.
pub(in super::super) async fn prerequisites_hold(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    catalogue: &QuestStateCatalogue,
    quest: &str,
) -> super::StoredResult<bool> {
    let Some(admission) = catalogue
        .authored_bindings()
        .and_then(|bindings| {
            bindings
                .quests
                .iter()
                .find(|binding| binding.quest == quest)
        })
        .and_then(|binding| binding.admission.as_ref())
    else {
        return Ok(true);
    };
    let keys: Vec<_> = admission
        .prerequisites
        .iter()
        .map(|required| required.quest.clone())
        .collect();
    prerequisites_hold_keys(tx, character, &keys).await
}

pub(super) async fn prerequisites_hold_keys(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: &[u8],
    prerequisite_keys: &[String],
) -> super::StoredResult<bool> {
    let mut keys = Vec::with_capacity(prerequisite_keys.len());
    for required in prerequisite_keys {
        match super::native_prerequisites::completed(tx, character, required).await? {
            Some(true) => {}
            Some(false) => return Ok(false),
            None => keys.push(required.as_str()),
        }
    }
    if keys.is_empty() {
        return Ok(true);
    }
    let required = keys.len();
    let completed: i64 = sqlx::query_scalar("SELECT count(*)::bigint FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=ANY($2::text[]) AND completed_character_revision IS NOT NULL")
        .bind(character).bind(keys).fetch_one(&mut **tx).await?;
    Ok(usize::try_from(completed).ok() == Some(required))
}
