//! Trained caster for native field rune journeys.
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::debug};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

// Crystal destroy_field_rune.lua requires level 17 and magic level 3.
// Load the prepared character before the first step, including movement vitals.
pub(super) async fn prepare_caster(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    level: u32,
) -> TestResult {
    use super::death_ml_loss_composed_fixtures::current_fence;
    use super::fixture::id;
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };
    let formula = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.training_formula())
        .ok_or("training formula")?;
    let session = admitted.game_session_id;
    let initial = DurableBuildState::default();
    let druid = convert_vocation(formula, &initial, "druid").map_err(debug)?;
    let trained =
        DurableBuildState::new(druid.vocation(), (3, 0), druid.skills()).map_err(debug)?;
    for (seed, cause, before, after) in [
        (90, BuildCause::VocationChoice, initial, druid.clone()),
        (91, BuildCause::Training, druid, trained),
    ] {
        owner
            .root
            .commit_character_build(
                owner.character,
                owner.holder,
                current_fence(owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(seed)).map_err(debug)?,
                    cause,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
    }
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let character = admitted.item_fence.ok_or("caster fence")?.character_id;
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(owner.root, owner.character, character).await
    else {
        return Err("druid cast facts".into());
    };
    assert_eq!((facts.level, facts.magic_level), (level, 3));
    let build = owner
        .root
        .read_character_build_state(owner.character, character)
        .await
        .map_err(debug)?;
    let mut state = crate::spell::cast::PlayerSpellState::new(facts, 0, 0).ok_or("druid state")?;
    state.make_playable(owner.owner_now()).map_err(debug)?;
    state.load_owned_build(&build).map_err(debug)?;
    state
        .enable_owned_training(&build, formula)
        .map_err(debug)?;
    let runtime = owner.runtime.lock().await;
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .replace_owned_player_state_test_fixture(
                &runtime,
                actor,
                admitted.game_session_id,
                state
            )
    );
    Ok(())
}
