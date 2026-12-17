//! Command effects emitted after the command result.

use super::*;

pub(super) struct StepEffectFailure {
    kind: StepEffectStage,
    pub(super) end: ServeEnd,
}

#[derive(Clone, Copy)]
enum StepEffectStage {
    Spatial,
    Vitals,
    Inventory,
    Tutorial,
}

impl StepEffectStage {
    const fn target_move_event(self) -> &'static str {
        match self {
            Self::Spatial => "event=target_move_tick_end cause=step_effect_spatial",
            Self::Vitals => "event=target_move_tick_end cause=step_effect_vitals",
            Self::Inventory => "event=target_move_tick_end cause=step_effect_inventory",
            Self::Tutorial => "event=target_move_tick_end cause=step_effect_tutorial",
        }
    }
}

impl StepEffectFailure {
    pub(super) const fn target_move_event(&self) -> &'static str {
        self.kind.target_move_event()
    }
}

#[cfg(test)]
#[test]
fn target_move_step_effect_diagnostics_are_closed() {
    use StepEffectStage::*;
    assert_eq!(
        [Spatial, Vitals, Inventory, Tutorial].map(StepEffectStage::target_move_event),
        [
            "event=target_move_tick_end cause=step_effect_spatial",
            "event=target_move_tick_end cause=step_effect_vitals",
            "event=target_move_tick_end cause=step_effect_inventory",
            "event=target_move_tick_end cause=step_effect_tutorial",
        ],
    );
}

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
    step_classified(stream, authority, session, outcome)
        .await
        .map_err(|failure| failure.end)
}

pub(super) async fn step_classified<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    outcome: StepOutcome,
) -> Result<(), StepEffectFailure>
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
        return Err(StepEffectFailure {
            kind: StepEffectStage::Spatial,
            end: command::disconnected("effects.step.spatial", "none"),
        });
    }
    if outcome.disposition == StepDisposition::Moved {
        movement_vitals(stream, authority, session)
            .await
            .map_err(|end| StepEffectFailure {
                kind: StepEffectStage::Vitals,
                end,
            })?;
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
    .ok_or_else(|| StepEffectFailure {
        kind: StepEffectStage::Inventory,
        end: command::disconnected("effects.step.tutorial_notice", "none"),
    })?;
    if tutorial_notices_transport::emit(
        stream,
        authority,
        &mut session.admitted,
        &mut session.sequence,
    )
    .await
    .is_none()
    {
        return Err(StepEffectFailure {
            kind: StepEffectStage::Tutorial,
            end: command::disconnected("effects.step.refresh_vitals", "none"),
        });
    }
    Ok(())
}

pub(super) async fn movement_vitals<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    if session.admitted.continuity.vitals_revision != 0
        && let Some((revision, value)) = authority
            .observe_movement_vitals(session.actor, session.admitted)
            .await
    {
        inventory_capacity::reread_after_vitals(session, &value);
        if revision > session.admitted.continuity.vitals_revision
            && vitals_delta_publishable(&value, session.death_occurrence_selected())
        {
            write_vitals(stream, session, revision, &value).await?;
        }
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
    cooldowns::refresh(stream, authority, session).await?;
    let publishable = |(revision, vitals): &(u64, ActorVitals)| {
        *revision > session.admitted.continuity.vitals_revision
            && vitals_delta_publishable(vitals, session.death_occurrence_selected())
    };
    if session.admitted.continuity.vitals_revision != 0
        && let Some((to, value)) = observed
            .filter(publishable)
            .or(outcome.vitals.filter(publishable))
    {
        write_vitals(stream, session, to, &value).await?;
    }
    if outcome.disposition == SpellCastDisposition::Rejected {
        tutorial_notices_transport::emit(
            stream,
            authority,
            &mut session.admitted,
            &mut session.sequence,
        )
        .await
        .ok_or(ServeEnd::Disconnected)?;
    }
    Ok(())
}

async fn write_vitals<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
    to: u64,
    value: &ActorVitals,
) -> Result<(), ServeEnd> {
    let Some((delta_sequence, delta)) = vitals_delta(
        session.generation,
        session.sequence,
        session.admitted.continuity.vitals_revision,
        to,
        value,
        session.death_occurrence_selected(),
    ) else {
        return Err(ServeEnd::Disconnected);
    };
    session.sequence = delta_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    if write_frame(stream, &delta).await.is_err() {
        return Err(ServeEnd::Disconnected);
    }
    session.admitted.continuity.vitals_revision = to;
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
    command: u64,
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
    npc(authority, stream, session, command, update).await
}

pub(super) async fn npc<S, A: FreshAdmissionAuthority>(
    authority: &A,
    stream: &mut S,
    session: &mut ServeState,
    command: u64,
    update: NpcUpdate,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let previous_sequence = session.sequence;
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
    for (index, frame) in update_frames.into_iter().enumerate() {
        if write_frame(stream, &frame).await.is_err() {
            return Err(ServeEnd::Disconnected);
        }
        if index == 0
            && update
                .conversation
                .as_ref()
                .is_some_and(|reply| !reply.lines.is_empty())
        {
            authority.npc_reply_sent(
                session.admitted.game_session_id,
                command,
                previous_sequence + 1,
            );
        }
    }
    Ok(())
}
