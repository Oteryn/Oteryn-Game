//! Qualification replay of a live player-push command exchange.
use super::*;
use oteryn_protocol_oteryn::creature_push::{
    CAPABILITY_CREATURE_PUSH_V1, COMMAND_TYPE_CREATURE_PUSH_INTENT, CreaturePushIntent,
    decode_creature_push_intent,
};
use std::io::Cursor;

pub fn assert_player_push_delay(elapsed_ms: u64) -> Result<(), Box<dyn std::error::Error>> {
    if elapsed_ms < 1_000 {
        return Err(
            format!("M04 player push committed before the 1000 ms delay: {elapsed_ms} ms").into(),
        );
    }
    Ok(())
}

pub type PushReplaySession<'a, 'wire> =
    Session<tokio::io::Join<&'a mut Cursor<&'wire [u8]>, tokio::io::Sink>>;

pub struct PushReplayBinding {
    pub character: CharacterId,
    pub session_id: [u8; 16],
    pub target: EntityRef,
    pub before: ActorPosition,
    pub landing: ActorPosition,
    pub command_boundaries: [(u64, u64, u64); 4],
    pub delta_sequence: u64,
    pub elapsed_ms: u64,
    pub logout_sequence: u64,
}

pub async fn replay_player_push(
    frames: &[u8],
    binding: PushReplayBinding,
    mut drive: impl FnMut(
        &mut PushReplaySession<'_, '_>,
        ActorPosition,
        ActorPosition,
    ) -> Result<[Vec<u8>; 2], Box<dyn std::error::Error>>,
    mut observe: impl FnMut(
        &mut PushReplaySession<'_, '_>,
        &GatedCommandResult,
    ) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    assert_player_push_delay(binding.elapsed_ms)?;
    let mut wire = Cursor::new(frames);
    let mut session = Session::admit(
        tokio::io::join(&mut wire, tokio::io::sink()),
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: binding.character,
            admission_material: b"offline-replay",
            client_build_id: "m04-replay",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    if session.join_snapshot().game_session_id.as_bytes() != &binding.session_id {
        return Err("M04 capture session ID mismatch".into());
    }
    let occupied = session.world_spatial().actor_position;
    if occupied == binding.before
        || occupied == binding.landing
        || binding.before == binding.landing
    {
        return Err("M04 replay positions are not discriminating".into());
    }

    for ((destination, disposition), boundaries) in [(occupied, 5), (binding.landing, 1)]
        .into_iter()
        .zip(binding.command_boundaries.chunks_exact(2))
    {
        let (before, stop_id, stop_sequence) = boundaries[0];
        let (push_before, command_id, result_sequence) = boundaries[1];
        while session.last_server_sequence() < before {
            let (sequence, payload) = session
                .read_sequenced("M04 before push", MessageType::StateDelta)
                .await?;
            session.apply_state_delta(sequence, &payload)?;
        }
        let entities = session
            .world_entities()
            .ok_or("M04 pre-command entities missing")?;
        if session.last_server_sequence() != before
            || entities.get(&binding.target).is_none_or(|entity| {
                entity.kind != EntityKind::Player || entity.position != binding.before
            })
        {
            return Err("M04 command boundary or target does not match the capture".into());
        }
        let [stop, payload] = drive(&mut session, occupied, destination)?;
        use oteryn_protocol_oteryn::target_move::{
            CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT,
        };
        if stop != [16, 1] {
            return Err("M04 native control did not stop target movement".into());
        }
        let stopped = session
            .gated_command(
                CAPABILITY_TARGET_MOVE_V1,
                COMMAND_TYPE_TARGET_MOVE_INTENT,
                &stop,
            )
            .await?;
        if stopped.status != CommandStatus::Accepted
            || stopped.payload != [8, 1]
            || stopped.command_id != stop_id
            || stopped.server_sequence != stop_sequence
            || session.last_server_sequence() != push_before
        {
            return Err(format!("M04 replay stop reply: {stopped:?}").into());
        }
        let intent = decode_creature_push_intent(&payload)
            .map_err(|error| format!("M04 native command: {error:?}"))?;
        if intent
            != (CreaturePushIntent {
                target: binding.target,
                destination,
            })
        {
            return Err("M04 native control emitted a different command".into());
        }
        let reply = session
            .gated_command(
                CAPABILITY_CREATURE_PUSH_V1,
                COMMAND_TYPE_CREATURE_PUSH_INTENT,
                &payload,
            )
            .await?;
        if reply.command_id != command_id
            || reply.server_sequence != result_sequence
            || reply.status != CommandStatus::Accepted
            || reply.payload != [8, disposition]
        {
            return Err(format!("M04 replay push reply: {reply:?}").into());
        }
        if disposition == 1 {
            while session.last_server_sequence() < binding.delta_sequence {
                let (sequence, payload) = session
                    .read_sequenced("M04 push delta", MessageType::StateDelta)
                    .await?;
                session.apply_state_delta(sequence, &payload)?;
            }
            let mut updates = session
                .raw_world_entity_deltas()
                .iter()
                .filter(|delta| delta.server_sequence > push_before);
            let delta = updates.next().ok_or("M04 replay omitted push delta")?;
            let fields =
                world_spatial_entities::EntityFields::selected(session.selected_capabilities());
            let (delta_value, _) =
                world_spatial_entities::decode_world_spatial_entities_delta_with_fields(
                    &delta.payload,
                    fields,
                )
                .map_err(|error| format!("M04 spatial delta: {error:?}"))?;
            if delta.server_sequence != binding.delta_sequence
                || delta_value.actor_position != occupied
                || updates.next().is_some()
                || !delta_value.enter.is_empty()
                || !delta_value.leave.is_empty()
                || !matches!(delta_value.update.as_slice(), [entity] if entity.entity == binding.target && entity.position == binding.landing)
            {
                return Err("M04 first push delta must only move the bound target once".into());
            }
        }
        let after = if disposition == 1 {
            binding.landing
        } else {
            binding.before
        };
        let entities = session
            .world_entities()
            .ok_or("M04 post-command entities missing")?;
        if entities
            .get(&binding.target)
            .is_none_or(|entity| entity.position != after)
        {
            return Err("M04 replay target ended at the wrong position".into());
        }
        observe(&mut session, &reply)?;
    }
    session.take_events();
    let logout = session.logout().await?;
    if logout.status != CommandStatus::Accepted
        || logout.result != Some(LogoutResult::Accepted)
        || logout.result_server_sequence != binding.logout_sequence
        || !session.take_duplicate_outcomes().is_empty()
    {
        return Err(format!("M04 replay terminal logout mismatch: {logout:?}").into());
    }
    for event in session.take_events() {
        match event {
            SessionEvent::WorldSpatialEntities(delta) => {
                assert_no_late_push(&delta.value, occupied, binding.target)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("M04 late collateral publication: {event:?}").into());
            }
            _ => {}
        }
    }
    drop(session);
    if wire.position() != frames.len() as u64 {
        return Err("M04 replay left unconsumed captured bytes".into());
    }
    Ok(())
}

fn assert_no_late_push(
    delta: &WorldSpatialEntitiesDelta,
    own: ActorPosition,
    target: EntityRef,
) -> Result<(), Box<dyn std::error::Error>> {
    if delta.actor_position != own
        || delta
            .enter
            .iter()
            .chain(&delta.update)
            .any(|entity| entity.entity == target)
    {
        return Err("M04 late movement of a push participant".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_push_delay_rejects_immediate_and_early_results() {
        assert!(assert_player_push_delay(0).is_err());
        assert!(assert_player_push_delay(999).is_err());
        assert!(assert_player_push_delay(1000).is_ok());
    }
    #[test]
    fn replay_tail_rejects_duplicate_target_and_pusher_movement() {
        let own = ActorPosition {
            x: 11,
            y: 23,
            floor: 7,
        };
        let target = EntityRef {
            identity: [17; 16],
            generation: 2,
        };
        let mut delta = WorldSpatialEntitiesDelta {
            content_generation: [1; 32],
            actor_position: own,
            enter: Vec::new(),
            update: Vec::new(),
            leave: vec![target],
        };
        assert!(assert_no_late_push(&delta, own, target).is_ok());
        delta.actor_position.x += 1;
        assert!(assert_no_late_push(&delta, own, target).is_err());
        delta.actor_position = own;
        delta.leave.clear();
        delta.update.push(WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: target,
            position: ActorPosition { x: 12, ..own },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        });
        assert!(assert_no_late_push(&delta, own, target).is_err());
    }
}
