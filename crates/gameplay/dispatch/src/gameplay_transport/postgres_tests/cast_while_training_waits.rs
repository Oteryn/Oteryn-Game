//! The list of the Channel holds a new level of the caster, so the stored build is behind memory.
//! A cast goes on all the same, and its mana waits for the list too.
use super::TestResult;
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug};
use super::parameter_spell_fixtures::find_fiend_client_scenario;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::gameplay_transport::last_position::AdmissionPosition;
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_progression::hit_training::SkillFamily;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use std::num::NonZeroU32;

#[test]
fn an_unsaved_level_does_not_stop_a_cast_postgres() -> TestResult {
    find_fiend_client_scenario(async |harness, owner, admitted| {
        Some(cast_after_a_level(harness, owner, admitted).await)
    })
}

async fn cast_after_a_level(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let fence = current_fence(owner, session).await?;
    let character = fence.character_id;
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("formula")?;
    owner.open_list(true).await.ok_or("a new list")?;
    let journal = std::sync::Arc::clone(owner.states.journal.get().ok_or("the list is on")?);
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    let stored = async || {
        h.root
            .read_character_build_state(owner.character, character)
            .await
            .map_err(debug)
    };
    let before = stored().await?;
    let sword = SkillFamily::Sword.index();
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        // As a login does: the list carries tries only together with the stored stamina.
        states.load_stamina(&runtime, actor, session, 2520);
        let trained = states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .train_skill(SkillFamily::Sword, owner.owner_now().get(), formula, |_| 50)
            .map_err(debug)?;
        assert!(trained.checkpoint_due, "50 tries are a level of a druid");
    }
    owner.record_everybody_s_training(&journal).await;
    assert!(owner.owes_training(session));
    assert_eq!(stored().await?, before, "nothing is saved yet");

    let light_healing = (1..=owner.spells.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .find(|index| {
            owner
                .spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Light Healing")
        })
        .ok_or("Light Healing")?;
    let cast = owner
        .cast_spell_completion(
            actor,
            session,
            1,
            SpellCastIntent {
                spell: light_healing,
                target: SpellTarget::None,
                aim_at_target: false,
            },
        )
        .await
        .ok_or("completion")?;
    assert_eq!(cast.disposition, SpellCastDisposition::Cast);
    assert_eq!(stored().await?, before, "the cast wrote no build");
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert!(
            states.has_training_to_flush(&runtime, actor, session),
            "the mana of the cast waits"
        );
    }

    owner.record_everybody_s_training(&journal).await;
    let stop = CancellationToken::new();
    let (end, saved) = tokio::join!(owner.run_list_saver(&stop), async {
        let saved = owner.save_spell_training(actor, session, true).await;
        stop.cancel();
        saved
    });
    assert_eq!(end, RunEnd::Saved);
    assert_eq!(
        saved,
        crate::gameplay_transport::actor_spell::TrainingSave::NotApplicable,
        "nothing new, and all is saved"
    );
    let after = stored().await?;
    assert_eq!(after.skills()[sword].0, before.skills()[sword].0 + 1);
    assert!(after.magic().1 > before.magic().1, "the mana is saved too");
    Ok(())
}
