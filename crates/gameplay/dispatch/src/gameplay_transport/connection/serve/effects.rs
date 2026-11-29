//! Command effects emitted after the command result.

use super::*;

pub(super) async fn step<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    outcome: StepOutcome,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if let Some(observation) = outcome.moved_to
        && moved_step_frames(
            stream,
            authority,
            session.actor,
            &mut session.admitted,
            session.visibility.as_mut(),
            session.item_view.as_mut(),
            session.container_views.as_mut(),
            session.world_map.as_mut(),
            session.generation,
            &mut session.sequence,
            &mut session.revision,
            &mut session.appearances,
            observation,
        )
        .await
        .is_none()
    {
        return Err(command::disconnected("effects.step.spatial", "none"));
    }
    refresh_newhaven_inventory(
        stream,
        authority,
        session.actor,
        &mut session.admitted,
        session.item_view.as_mut(),
        session.container_views.as_mut(),
        &mut session.sequence,
    )
    .await
    .ok_or_else(|| command::disconnected("effects.step.tutorial_notice", "none"))?;
    if tutorial_notices_transport::emit(
        stream,
        authority,
        &mut session.admitted,
        &mut session.sequence,
    )
    .await
    .is_none()
    {
        return Err(command::disconnected("effects.step.refresh_vitals", "none"));
    }
    Ok(())
}

pub(super) async fn spell<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    outcome: SpellCastOutcome,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // ACTOR_VITALS (domain 3, delta type 1) carries the owner's own per-actor
    // revision: a committed cast advances it by exactly one. Revisions start at 1, so
    // 0 means the join carried no ACTOR_VITALS snapshot: there is no base to delta
    // from, and the session keeps its spell result without the domain.
    let observed = authority
        .observe_vitals(session.actor, session.admitted.game_session_id)
        .await;
    if session.admitted.continuity.vitals_revision != 0
        && let Some((to, value)) = observed
            .filter(|(observed_revision, _)| {
                *observed_revision > session.admitted.continuity.vitals_revision
            })
            .or(outcome.vitals.filter(|(observed_revision, _)| {
                *observed_revision > session.admitted.continuity.vitals_revision
            }))
    {
        let Some((delta_sequence, delta)) = vitals_delta(
            session.generation,
            session.sequence,
            session.admitted.continuity.vitals_revision,
            to,
            &value,
        ) else {
            return Err(command::disconnected("effects.spell.vitals_delta", "none"));
        };
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        if let Err(error) = write_frame(stream, &delta).await {
            return Err(command::disconnected(
                "effects.spell.write_vitals",
                format_args!("{:?}", error.kind()),
            ));
        }
        session.admitted.continuity.vitals_revision = to;
    }
    use oteryn_protocol_oteryn::presentation as wire;
    if outcome.disposition == SpellCastDisposition::Cast
        && session
            .selected_capabilities
            .contains(wire::CAPABILITY_PRESENTATION_V1)
        && let Some(cooldowns) = authority
            .observe_actor_cooldowns(session.actor, session.admitted.game_session_id)
            .await
    {
        let sequence = session
            .sequence
            .checked_add(1)
            .ok_or_else(|| command::disconnected("effects.spell.cooldown_sequence", "overflow"))?;
        let revision = session
            .cooldown_revision
            .checked_add(1)
            .ok_or_else(|| command::disconnected("effects.spell.cooldown_revision", "overflow"))?;
        let payload = wire::encode_actor_cooldowns(&cooldowns).map_err(|error| {
            command::disconnected("effects.spell.cooldown_payload", format_args!("{error:?}"))
        })?;
        let frame = encode_state_delta(
            session.generation,
            sequence,
            wire::STATE_DOMAIN_ACTOR_COOLDOWNS,
            session.cooldown_revision,
            revision,
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_V1,
            &payload,
        )
        .map_err(|error| {
            command::disconnected("effects.spell.cooldown_frame", format_args!("{error:?}"))
        })?;
        write_frame(stream, &frame).await.map_err(|error| {
            command::disconnected("effects.spell.cooldown_write", format_args!("{error:?}"))
        })?;
        session.sequence = sequence;
        session.admitted.continuity.server_sequence = sequence;
        session.cooldown_revision = revision;
    }
    Ok(())
}

pub(super) async fn item_move<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    outcome: ItemMoveOutcome,
    deltas: Vec<ItemViewDelta>,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    for delta in deltas {
        let Some((delta_sequence, frame)) =
            item_view_delta(session.generation, session.sequence, &delta)
        else {
            return Err(command::disconnected(
                "effects.item_move.item_delta",
                "none",
            ));
        };
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "effects.item_move.write_item_delta",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    // ITEM-LOOP-1: a drop or pickup changed a tile in view; domain 17 shows it now.
    if matches!(outcome, ItemMoveOutcome::Moved)
        && let (Some(view), Some(items)) = (session.world_map.as_mut(), session.item_view.as_mut())
    {
        let update = world_map_frames(
            authority,
            session.actor,
            session.generation,
            session.sequence,
            view,
            items,
        )
        .await;
        session.admitted.continuity.item_view = items.continuity();
        let Some(update) = update else {
            return Err(command::disconnected(
                "effects.item_move.map_update",
                "none",
            ));
        };
        if let Some((next_sequence, frames)) = update {
            session.sequence = next_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            session.admitted.continuity.world_map_revision = view.revision();
            for frame in frames {
                if let Err(error) = write_frame(stream, &frame).await {
                    return Err(command::disconnected(
                        "effects.item_move.write_map",
                        format_args!("{:?}", error.kind()),
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(super) async fn npc_trade<S, A: FreshAdmissionAuthority>(
    authority: &A,
    stream: &mut S,
    session: &mut ServeState,
    update: NpcUpdate,
    deltas: Vec<ItemViewDelta>,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    for delta in deltas {
        let Some((delta_sequence, frame)) =
            item_view_delta(session.generation, session.sequence, &delta)
        else {
            return Err(command::disconnected(
                "effects.npc_trade.item_delta",
                "none",
            ));
        };
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "effects.npc_trade.write_item_delta",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    let Some(update_frames) = npc_update_frames(
        authority,
        (
            session.admitted.game_session_id,
            session.selected_capabilities,
        ),
        session.generation,
        &mut session.sequence,
        &mut session.admitted.continuity.npc,
        &update,
        &mut session.npc_shown,
    ) else {
        return Err(command::disconnected(
            "effects.npc_trade.npc_update",
            "none",
        ));
    };
    session.admitted.continuity.server_sequence = session.sequence;
    for frame in update_frames {
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "effects.npc_trade.write_npc_update",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    Ok(())
}

pub(super) async fn npc<S, A: FreshAdmissionAuthority>(
    authority: &A,
    stream: &mut S,
    session: &mut ServeState,
    update: NpcUpdate,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let Some(update_frames) = npc_update_frames(
        authority,
        (
            session.admitted.game_session_id,
            session.selected_capabilities,
        ),
        session.generation,
        &mut session.sequence,
        &mut session.admitted.continuity.npc,
        &update,
        &mut session.npc_shown,
    ) else {
        return Err(command::disconnected("effects.npc.npc_update", "none"));
    };
    session.admitted.continuity.server_sequence = session.sequence;
    for frame in update_frames {
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "effects.npc.write_npc_update",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    Ok(())
}
