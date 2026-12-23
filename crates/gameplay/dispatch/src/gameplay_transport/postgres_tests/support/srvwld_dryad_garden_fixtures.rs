use super::TestResult;

use super::fixture::debug;

use super::quest_world_callbacks_fixtures::{local, wire};

use crate::foundation::ExactActorRef;

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand},
};

use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

use oteryn_protocol_oteryn::presentation::PresentationEventKind;

use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: ExactActorRef,
    callback: &Callback,
    trigger: Position,
    busy_holder: bool,
) -> TestResult {
    let key = oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
        .ok_or("key")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: 0,
    };
    let (cursor, _) = owner
        .observe_sounds(actor, admitted.game_session_id, u64::MAX)
        .await
        .ok_or("presentation cursor")?;
    let disposition = if busy_holder {
        // Keep the primary holder checked out across both probes. The callback has no durable
        // quest mutation, but its movement policy is read through the holder: the USE parks
        // with nothing written, and the connection repeats the same command afterwards.
        owner.root.await_ready().await?;
        let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1,
            item_fence: admitted.item_fence,
        };
        let harvest = owner.use_event_world_object(actor, command, target.clone()).await;
        let parked = crate::gameplay_transport::detect_parked_command(
            owner.use_object(actor, command, target.clone()),
        )
        .await;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert!(matches!(harvest, Ok(None)), "harvest probe intercepted a quest portal: {harvest:?}");
        assert!(parked.is_err(), "a busy holder parks the portal USE, it does not refuse it");
        owner.use_object(actor, command, target).await.disposition
    } else {
        let reply = wire(
            owner,
            admitted,
            1,
            2,
            encode_use_intent(&target).map_err(debug)?,
        )
        .await?;
        decode_use_result(&reply).map_err(debug)?
    };
    assert_eq!(disposition, UseDisposition::Committed);
    let destination = local(callback.teleport.ok_or("destination")?);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        destination
    );
    let (_, events) = owner
        .observe_sounds(actor, admitted.game_session_id, cursor)
        .await
        .ok_or("presentation")?;
    let splashes: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            PresentationEventKind::MagicEffect {
                effect_id: 54,
                position,
                ..
            } => Some(position),
            _ => None,
        })
        .collect();
    assert_eq!(
        splashes,
        vec![oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: destination.x,
            y: destination.y,
            floor: destination.floor,
        }]
    );
    Ok(())
}
