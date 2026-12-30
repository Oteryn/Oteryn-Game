//! The lethal swing against a fresh encounter boss, shared by the Outfit journeys.
use super::fixture::debug;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{CommandId, CommandRef, OwnerDamageCommand};
use crate::gameplay_transport::{
    grizzly_kills,
    kill_reward::{self, KillSink, TakeOutcome},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

// Use the encounter owner's admission and damage-share checks on each fresh
// boss, such as the Enraged Arbaziloth. The parent lever, combat phases and cooldown are outside
// this outfit case. No kill counter or quest transition is supplied by the test.
pub(super) async fn victory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult {
    let session = a.game_session_id;
    let actor = a.runtime_actor.ok_or("hunter")?;
    owner.refresh_quest_session(session, false).await;
    assert!(owner.refresh_source_party_presence(actor, session).await);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let queue = owner.states.attack.lock().await.kills().clone();
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    let (taken, entry) = {
        let mut runtime = owner.runtime.lock().await;
        let participants =
            oteryn_gameplay_dispatch_quests::gameplay_transport::grizzly_kills::capture_encounter_admission(&owner.quests(), &runtime, &[(actor, session)])
                .map_err(debug)?;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let mut at = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        at.x -= 1;
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let target = runtime
            .admit_encounter_actor(creature, health, at)
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, creature)
            .map_err(debug)?;
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_swing_damage_for_bound_attacker(
                target,
                actor,
                CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                1,
                OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"encounter_victory",
                    damage: health,
                },
            )
            .map_err(debug)?;
        let states = owner.states.spell_states.lock().await;
        kill_reward::record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            target,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor,
            },
            now,
            Some(observed),
        );
        let TakeOutcome::Taken(taken) = queue.take(session, lease.generation()) else {
            return Err("missing lethal receipt".into());
        };
        let mut entry = taken.entry().ok_or("queued death")?.clone();
        assert_eq!(entry.creature, creature);
        let credits = grizzly_kills::freeze_encounter_credit(
            &runtime,
            &states,
            creature,
            &participants,
            &entry.damage_shares,
            // As the encounter owner does: only an Arbaziloth fight settles the hard mode.
            (creature == oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED)
                .then_some(entry.facts.death),
        );
        assert!(!credits.is_empty());
        oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::replace_encounter_native_credit(&mut entry, credits);
        (taken, entry)
    };
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kills::settle(
        &owner.quests(),
        &entry,
    )
    .await
    .map_err(debug)?;
    taken.finish();
    Ok(())
}
