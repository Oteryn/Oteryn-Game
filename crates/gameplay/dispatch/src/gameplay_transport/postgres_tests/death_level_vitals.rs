//! S7 C20c: the live respawn uses the same committed maxima as fresh admission.
use super::full_world_support::*;
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::spell::cast::PlayerSpellState;

#[test]
fn live_respawn_refills_health_and_mana_at_the_committed_lower_level() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("death-level-vitals", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "death_level_vitals",
        |h,
         _request,
         _seal,
         authority,
         world_id,
         _native,
         _world,
         _cells,
         _room,
         _pin,
         _deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let binding = owner.progression_binding(session).ok_or("progression")?;
            let experience = binding
                .policy
                .thresholds
                .iter()
                .find(|threshold| threshold.level == 20)
                .ok_or("level 20 threshold")?
                .minimum_experience;
            let current = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("fence")?;
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    current,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(132))
                            .map_err(debug)?,
                        amount: experience,
                        context: binding.context.clone(),
                        policy_revision: binding.policy_revision.clone(),
                        reward_revision: binding.reward_revision.clone(),
                        policy: binding.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
            owner.revision_sequencer =
                crate::durability::character_revision_sequencer::CharacterRevisionSequencer::new()
                    .into();
            let load = || load_character_cast_facts(&h.root, &authority, fence.character_id);
            let (CastFactsLoad::Ready { facts: before, .. }
            | CastFactsLoad::NoVocation { facts: before, .. }) = load().await
            else {
                return Err("admission facts before death".into());
            };
            let death = {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let mut state = PlayerSpellState::new(before, 0, 0).ok_or("spell state")?;
                state.make_playable(owner.owner_now()).map_err(debug)?;
                *states
                    .get_mut(&runtime, actor, session)
                    .ok_or("actor state")? = state;
                let hit = states
                    .apply_creature_damage_native(
                        &runtime,
                        actor,
                        session,
                        before.max_health,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                            owner.owner_now().get(),
                        ),
                    )
                    .ok_or("lethal damage")?;
                assert_eq!(hit.damage.health_after, 0);
                states
                    .player_death(&runtime, actor, session)
                    .ok_or("death")?
            };
            let (_, vitals) = owner
                .respawn_after_death(actor, session, death)
                .await
                .ok_or("live respawn")?;
            let (CastFactsLoad::Ready { facts: after, .. }
            | CastFactsLoad::NoVocation { facts: after, .. }) = load().await
            else {
                return Err("admission facts after death".into());
            };
            assert!(after.level < before.level);
            assert!(after.max_health < before.max_health);
            assert!(after.max_mana < before.max_mana);
            assert_eq!(
                (vitals.health, vitals.max_health),
                (after.max_health, after.max_health)
            );
            assert_eq!(
                (vitals.mana, vitals.max_mana),
                (after.max_mana, after.max_mana)
            );
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("respawned state")?
                    .matches_character_base(after)
            );
            eprintln!("DEATH_LEVEL_VITALS_POSTGRES_CASE_COMPLETED");
            Ok(())
        }
    )
}
