use super::TestResult;
use super::fixture::debug;
use super::quest_world_callbacks_fixtures::local;
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId, OwnerDamageCommand};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::atomic::Ordering;

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    callback: &Callback,
    variant: &str,
) -> TestResult {
    let gate = callback.effects.combat_gate.as_ref().ok_or("combat gate")?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let death_at = owner.owner_now();
    let queue = owner.states.attack.lock().await.kills().clone();
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let states = owner.states.spell_states.try_lock().map_err(|_| "fixture spell state is busy")?;
        let count = if variant == "one" {
            1
        } else {
            gate.members.len()
        };
        for (index, member) in gate.members.iter().take(count).enumerate() {
            let serial = u16::try_from(index)? + 1;
            let boss = runtime
                .realize_native_qualification_spawn_for_source(
                    serial,
                    pin.clone(),
                    &member.creature,
                    local(member.spawn),
                )
                .map_err(debug)?;
            let now = death_at.get() / 1_000;
            let hit = runtime
                .borrow_exact_actor_commit_at(now)
                .commit_damage_for_bound_attacker(
                    boss.actor,
                    actor,
                    CommandRef::new(
                        session,
                        CommandId::new(610 + u64::from(serial)).map_err(debug)?,
                    ),
                    0,
                    OwnerDamageCommand {
                        target: member.creature.as_bytes(),
                        occurrence: session.as_bytes(),
                        binding: b"inquisition-ward-test-combat",
                        damage: boss.health,
                    },
                )
                .map_err(debug)?;
            assert!(hit.applied);
            assert_eq!(hit.health_after, 0);
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: Some(&states),
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                boss.actor,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    session,
                    actor,
                },
                now,
                Some(death_at),
            );
        }
    }
    if variant == "expired" {
        owner.states.test_owner_time.store(
            death_at.get() + u64::from(gate.window_ms) * 1_000 + 1,
            Ordering::Relaxed,
        );
    }
    let (step, _) = owner.paced_step(actor, session, StepDirection::South).await;
    assert_eq!(
        step.disposition,
        oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
    );
    let expected = if variant == "both" {
        callback.teleport
    } else {
        callback.failure_teleport
    }
    .ok_or("ward landing")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    let state = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        state
            .tracks()
            .get(&callback.storage[0].track)
            .copied()
            .unwrap_or(0),
        if variant == "both" {
            callback.storage[0].set
        } else {
            0
        }
    );
    Ok(())
}
