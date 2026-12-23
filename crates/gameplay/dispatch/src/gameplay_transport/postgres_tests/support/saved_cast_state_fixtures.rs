//! Installs the saved cast facts and monk state of the fixture character, as admission does.
use super::fixture::{debug, id};
use super::{Dependencies, TestResult};
use crate::gameplay_transport::ComposedFreshAdmission;

pub(super) async fn initialize_saved_cast_state(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };

    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let facts = match load_character_cast_facts(owner.root, owner.character, character).await {
        CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
        CastFactsLoad::Unavailable => return Err("fixture character's saved cast facts".into()),
    };
    let monk = owner
        .load_monk_state(character)
        .await
        .ok_or("fixture character's saved monk state")?;
    let runtime = owner.runtime.lock().await;
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                deps.actor,
                deps.admitted.game_session_id,
                facts,
                monk,
                owner.owner_now(),
            )
            .is_some()
    );
    Ok(())
}
