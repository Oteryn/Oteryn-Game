use super::{
    fixture::{Harness, debug},
    quest_world_callbacks_fixtures::{local, wire},
    AdmittedSession, ComposedFreshAdmission, TestResult,
};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, encode_step_intent};
use std::time::Duration;

fn advance(owner: &mut ComposedFreshAdmission<'_, '_, '_>, seconds: u64) -> TestResult {
    owner.clock_origin = owner.clock_origin
        .checked_sub(Duration::from_secs(seconds))
        .ok_or("advance owner clock")?;
    Ok(())
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
) -> TestResult<crate::foundation::MovementLocalPosition> {
    Ok(owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    let room = callback.effects.encounter.as_ref().ok_or("Kroazur encounter")?;
    let timeout = room.visit_timeout.ok_or("Kroazur deadline")?;
    let member = room.players.first().ok_or("visitor")?;
    let source = room.monsters.first().ok_or("boss")?;
    let west = oteryn_gameplay_quests::quest::world_callbacks::Position {
        x: member.from.x - 1,
        ..member.from
    };
    let actor = admitted.runtime_actor.ok_or("Kroazur visitor")?;
    {
        let native = owner.active_generation.and_then(|generation| generation.native_gameplay())
            .ok_or("Kroazur native policies")?;
        let mut runtime = owner.runtime.lock().await;
        native.install_companion_policies(&mut runtime).map_err(debug)?;
    }
    h.root.set_test_quest_clock(1_700_000_000)?;
    wire(owner, admitted, 1, 1, encode_step_intent(StepDirection::East)).await?;
    assert_eq!(position(owner, actor).await?, local(west));
    let access = callback.storage.first().ok_or("access guard")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, owner, admitted, &[(access.track.clone(), access.minimum)], 192,
    ).await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    advance(owner, 2)?;
    wire(owner, admitted, 2, 1, encode_step_intent(StepDirection::East)).await?;
    assert_eq!(position(owner, actor).await?, local(member.to));
    let boss = {
        let runtime = owner.runtime.lock().await;
        runtime.current_live_creature_census().map_err(debug)?.into_iter().find(|actor| {
            runtime.read_actor_position(*actor).is_ok_and(|value| value.position() == local(source.position))
        }).ok_or("Kroazur spawned")?
    };
    let session = admitted.game_session_id;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .record_control_loss(
                actor,
                session,
                crate::foundation::ControlLossMark {
                    epoch: 1,
                    grace_deadline: i64::MAX,
                },
            )
            .map_err(debug)?;
        runtime
            .fence_player_writes(
                actor,
                session,
                crate::foundation::ChannelRuntimeV1::grace_expiry_fence(1),
            )
            .map_err(debug)?;
        assert!(runtime.bound_attacker_lease(actor, session).is_err());
        assert_eq!(
            runtime.present_player_lease(actor).map_err(debug)?.0,
            session
        );
    }
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(position(owner, actor).await?, local(member.to));
    assert!(
        owner.runtime.lock().await.contains_live_creature(boss),
        "disconnect must preserve the visit"
    );
    advance(owner, u64::from(timeout.seconds))?;
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(position(owner, actor).await?, local(timeout.exit));
    assert!(!owner.runtime.lock().await.contains_live_creature(boss));
    owner
        .runtime
        .lock()
        .await
        .restore_control(actor, session, 1)
        .map_err(debug)?;
    assert_eq!(position(owner, actor).await?, local(timeout.exit));
    let approach = oteryn_gameplay_quests::quest::world_callbacks::Position {
        y: member.from.y + 1,
        ..member.from
    };
    for id in 3..=4 {
        advance(owner, 2)?;
        wire(owner, admitted, id, 1, encode_step_intent(StepDirection::North)).await?;
        assert_eq!(position(owner, actor).await?, local(approach));
    }
    Ok(())
}
