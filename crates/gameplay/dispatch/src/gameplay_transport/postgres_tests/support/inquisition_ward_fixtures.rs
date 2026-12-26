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
        let states = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?;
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
    let landing = local(expected);
    // Name each landing rule in the failure text: a refused teleport reports only `Blocked`.
    let (position, landing_facts) = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let cells = owner.movement_cells();
        let cell = crate::content::LogicalCell {
            x: landing.x,
            y: landing.y,
            z: i32::from(landing.floor),
        };
        (
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            format!(
                "ground={:?} zone={:?} occupied={:?} pz_blocked={}",
                cells.index().lookup(cells.scope(), cell),
                cells
                    .spell_tiles()
                    .lookup(cells.scope(), cell)
                    .map(|tile| tile.flags().protection_zone),
                runtime.position_occupied_by_other(actor, landing),
                crate::gameplay_transport::pvp_live::pz_blocked(
                    &states,
                    actor,
                    session,
                    owner.owner_now()
                ),
            ),
        )
    };
    assert_eq!(position, landing, "{variant} landing: {landing_facts}");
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

pub(super) async fn exercise_reward(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
    h: &super::fixture::Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    world: &crate::map::boot::BundleWorld,
    trigger: oteryn_gameplay_quests::quest::world_callbacks::Position,
) -> TestResult {
    use super::classic_quests_fixtures::{install, progress, talk};
    use super::quest_world_callbacks_fixtures::wire;
    use super::questpc2_henricus_fixtures::PREFIX;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
    use oteryn_protocol_oteryn::world_object::{decode_use_result, encode_use_intent};

    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("POSTGRES_STARTED inquisition_reward server={version}");
    let [npc] = install(owner, admitted, ["oteryn:npc.henricus"]).await?;
    let questline = format!("{PREFIX}questline");
    let mission = format!("{PREFIX}mission07");
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(questline.clone(), 23), (mission.clone(), 3)],
        139,
    )
    .await?;
    // The seed writes only the store, and the USE gate reads the session's copy.
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let tile = world
        .base()
        .tile(trigger.x, trigger.y, trigger.floor)
        .ok_or("chest tile")?;
    let ordinal = (0..=u8::MAX)
        .find(|&ordinal| {
            tile.unique(ordinal)
                .is_some_and(|entry| entry.unique == 1300)
        })
        .ok_or("retained Inquisition reward UID 1300")?;
    let key =
        oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, ordinal)
            .ok_or("chest placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: 0,
    };
    let payload = encode_use_intent(&target).map_err(debug)?;
    // A connection accepts only the next command id of its session, and a session
    // with no wire command yet may only start at 1. The talks below do not use
    // the wire, so the two uses are wire commands 1 and 2.
    admitted.continuity.next_command_id = 1;
    let before = wire(owner, admitted, 1, 2, payload.clone()).await?;
    assert_ne!(
        decode_use_result(&before).map_err(debug)?,
        UseDisposition::Committed
    );
    talk(owner, admitted, npc, 30_001, "hi").await?;
    talk(owner, admitted, npc, 30_002, "addon").await?;
    assert_eq!(progress(owner, admitted, authority, &questline).await?, 24);
    assert_eq!(progress(owner, admitted, authority, &mission).await?, 4);
    admitted.continuity.next_command_id = 2;
    let after = wire(owner, admitted, 2, 2, payload).await?;
    assert_eq!(
        decode_use_result(&after).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(progress(owner, admitted, authority, &questline).await?, 25);
    assert_eq!(progress(owner, admitted, authority, &mission).await?, 5);
    Ok(())
}
