//! The actual entry and timeout commands keep the same live attack owner state
//! through both scope barriers. No copied actor or manually installed destination
//! attack entry can satisfy these assertions.
use super::{Harness, TestResult, debug, exchange_command, wire};
use crate::combat_attack::AttackState;
use crate::foundation::{
    CommandRef, ExactActorRef, GameSessionId, GameSessionState, RuntimeScopeRefV1,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::activity_scope::ActivityScope;
use oteryn_protocol_oteryn::attack::{ChaseMode, FightMode, FightModes};
use oteryn_protocol_oteryn::boss_encounter::BossActivityReply;
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
use oteryn_simulation_determinism::SemanticTimeMicros;

const REST_STREAK: u32 = 7;

pub(super) struct AttackContinuity {
    source_session: GameSessionId,
    source_actor: ExactActorRef,
    state: AttackState<ExactActorRef, CommandRef>,
    modes: ExpertFightModes,
    observed_at: SemanticTimeMicros,
    deadline: SemanticTimeMicros,
}

pub(super) async fn prepare_attack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<AttackContinuity> {
    let actor = admitted.runtime_actor.ok_or("source attack actor")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "source position fence read")?
        .ok_or("source position fence")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));
    let resting = &owner.states.resting_areas;
    resting.install(admitted.game_session_id, actor, REST_STREAK);
    for _ in 1..120 {
        assert_eq!(
            resting.cadence(admitted.game_session_id, actor, true, true, 2520, 120),
            (false, false),
        );
    }
    let now = owner.owner_now();
    let runtime = owner.runtime.lock().await;
    let mut attack = owner.states.attack.lock().await;
    let modes = ExpertFightModes {
        modes: FightModes {
            fight_mode: FightMode::Defensive,
            chase: ChaseMode::Chase,
            secure: false,
        },
        expert: ExpertMode::RedFist,
    };
    assert!(attack.set_expert_modes(&runtime, actor, admitted.game_session_id, modes));
    // The existing hit owner supplies its checked-in in-fight duration. This
    // test never invents or extends a deadline during either scope transfer.
    attack.record_hit_taken(&runtime, actor, admitted.game_session_id, now);
    let state = attack
        .party_attack_state(actor, admitted.game_session_id)
        .ok_or("source native attack entry")?
        .clone();
    let deadline = state.in_fight_until().ok_or("source in-fight deadline")?;
    assert!(state.in_fight(now));
    Ok(AttackContinuity {
        source_session: admitted.game_session_id,
        source_actor: actor,
        state,
        modes,
        observed_at: now,
        deadline,
    })
}

async fn assert_attack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: &AttackContinuity,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("transferred attack actor")?;
    let runtime = owner.runtime.lock().await;
    runtime
        .player_control_facts(actor, admitted.game_session_id)
        .map_err(debug)?;
    let attack = owner.states.attack.lock().await;
    assert_eq!(
        attack.party_attack_state(actor, admitted.game_session_id),
        Some(&expected.state),
        "the native coordinator must install the retained actor-owned attack state",
    );
    assert_eq!(
        attack.expert_modes(actor, admitted.game_session_id),
        expected.modes
    );
    assert_eq!(
        attack.in_fight_until(actor, admitted.game_session_id, expected.observed_at),
        Some(expected.deadline),
    );
    assert_eq!(
        attack.in_fight_until(actor, admitted.game_session_id, expected.deadline),
        None
    );
    Ok(())
}

pub(super) async fn assert_entry_and_timeout_return(
    h: &Harness,
    origin: &ComposedFreshAdmission<'_, '_, '_>,
    instance: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    boss_key: &str,
    expected: AttackContinuity,
) -> TestResult {
    assert_attack(instance, *admitted, &expected).await?;
    let source = *admitted;
    let mut capacity_admitted = source;
    capacity_admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, CAPABILITY_INVENTORY_CAPACITY_V1],
    )
    .ok_or("capacity capability")?;
    assert!(
        origin
            .observe_inventory_capacity(capacity_admitted)
            .await
            .is_some_and(|capacity| capacity.capacity > 0),
        "the activity's own runtime must prove the capacity observation"
    );

    let instance_actor = source.runtime_actor.ok_or("Instance resting actor")?;
    let stored_position = || async {
        sqlx::query_scalar::<_, Option<serde_json::Value>>(
            "SELECT (SELECT to_jsonb(p) FROM game_character_last_positions p)",
        )
        .fetch_one(&h.pool)
        .await
    };
    let origin_position = stored_position().await?;
    assert_eq!(
        instance.write_due_last_positions(true).await,
        0,
        "an Instance must not submit an invalid position during shutdown flush",
    );
    assert_eq!(stored_position().await?, origin_position);
    assert_eq!(
        instance
            .states
            .resting_areas
            .streak(source.game_session_id, instance_actor),
        Some(REST_STREAK),
        "the entered Instance owns the same resting streak",
    );
    assert_eq!(
        origin
            .states
            .resting_areas
            .streak(expected.source_session, expected.source_actor),
        None,
    );
    let (deadline, now): (i64, i64) = sqlx::query_as(
        "SELECT deadline,floor(extract(epoch FROM clock_timestamp())*1000)::bigint FROM game_boss_room_activities",
    ).fetch_one(&h.pool).await?;
    // Case::Entry uses the existing isolated one-second room policy. Wait for
    // its real durable deadline; the command cannot manufacture a Timeout.
    tokio::time::sleep(std::time::Duration::from_millis(
        u64::try_from(deadline.saturating_sub(now).max(0))? + 5,
    ))
    .await;
    // Model a source capture that observed the old actor gone during an interrupted handoff.
    instance
        .states
        .last_positions
        .forget(source.game_session_id);
    let (_, reply, barrier) = exchange_command(
        origin,
        admitted,
        boss_key,
        true,
        wire::COMMAND_TYPE_BOSS_TIMEOUT,
    )
    .await?;
    let BossActivityReply::Accepted {
        handoff,
        deadline_unix_ms: None,
    } = reply
    else {
        return Err(format!("real timeout return expected: {reply:?}").into());
    };
    let barrier = barrier.ok_or("return scope barrier")?;
    assert_eq!(barrier.handoff, handoff);
    assert_eq!(barrier.source_session, *source.game_session_id.as_bytes());
    assert_eq!(barrier.session, *admitted.game_session_id.as_bytes());
    assert_ne!(source.game_session_id, admitted.game_session_id);
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = origin.runtime.lock().await.binding().runtime_scope()
    else {
        return Err("actual origin Channel".into());
    };
    assert_eq!(
        barrier.scope,
        ActivityScope::Channel {
            world: *world_id.as_bytes(),
            channel: *channel_id.as_bytes(),
        }
    );
    assert_eq!(barrier.connection_generation, 1);
    assert_eq!(
        barrier.lease_generation,
        source
            .item_fence
            .ok_or("Instance lease")?
            .character_lease_generation
            + 1,
    );
    assert_attack(origin, *admitted, &expected).await?;
    let returned_actor = admitted.runtime_actor.ok_or("returned resting actor")?;
    assert_eq!(
        origin.states.last_positions.tracked_actors(),
        [(admitted.game_session_id, returned_actor)],
    );
    assert!(!origin.last_position_cached_for_test(admitted.game_session_id));
    assert_eq!(origin.write_due_last_positions(true).await, 0);
    assert!(origin.last_position_cached_for_test(admitted.game_session_id));
    let persisted: (i32, i32, i16, String) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,character_lease_generation::text
         FROM game_character_last_positions",
    )
    .fetch_one(&h.pool)
    .await?;
    let live = origin
        .runtime
        .lock()
        .await
        .read_actor_position(returned_actor)
        .map_err(debug)?
        .position();
    assert_eq!(
        persisted,
        (
            live.x,
            live.y,
            live.floor,
            barrier.lease_generation.to_string()
        )
    );
    let resting = &origin.states.resting_areas;
    assert_eq!(
        resting.streak(admitted.game_session_id, returned_actor),
        Some(REST_STREAK),
    );
    assert_eq!(
        resting.tier(admitted.game_session_id, returned_actor, true),
        crate::gameplay_transport::resting_area::RESTING_TIER,
    );
    assert_eq!(
        resting.cadence(
            admitted.game_session_id,
            returned_actor,
            true,
            true,
            2520,
            120
        ),
        (false, true),
    );
    assert_eq!(
        instance
            .states
            .resting_areas
            .streak(source.game_session_id, instance_actor),
        None,
    );
    assert_eq!(
        origin.runtime.lock().await.hazard_level(
            admitted.runtime_actor.ok_or("returned Channel actor")?,
            admitted.game_session_id,
        ),
        Some(1),
        "the current returned session must reload its durable hazard selection"
    );
    assert!(
        instance
            .runtime
            .lock()
            .await
            .player_control_facts(
                source.runtime_actor.ok_or("old Instance actor")?,
                source.game_session_id
            )
            .is_err()
    );
    assert_eq!(
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(source.game_session_id)
            .await?
            .0
            .session_state(),
        GameSessionState::Terminal,
    );
    eprintln!("BOSS_ACTIVITY_ATTACK_STATE_ENTRY_AND_RETURN POSTGRES_CASE_COMPLETED");
    Ok(())
}
