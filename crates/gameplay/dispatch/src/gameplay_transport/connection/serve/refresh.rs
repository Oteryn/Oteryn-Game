//! Periodic state refreshes and chase progression.

use super::*;

/// Replace domain 17 from the native World owner. Other domains and command state retain their
/// own cursors. The serve loop writes the whole snapshot before polling further input.
pub(super) async fn resync_map<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let (Some(current), Some(items)) = (&mut session.world_map, &mut session.item_view) else {
        return Err(ServeEnd::Disconnected);
    };
    let mut replacement = SessionMapView::starting_after(current.revision());
    let Some((sequence, frames)) = world_map_frames(
        authority,
        session.actor,
        session.generation,
        session.sequence,
        &mut replacement,
        items,
    )
    .await
    .flatten() else {
        return Err(ServeEnd::Disconnected);
    };
    // A partially written snapshot can expose new handles before its commit.
    // Preserve their ordinals across a resumed connection even if writing fails.
    session.admitted.continuity.item_view = items.continuity();
    for frame in frames {
        write_frame(stream, &frame)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
    }
    *current = replacement;
    session.sequence = sequence;
    session.admitted.continuity.server_sequence = sequence;
    session.admitted.continuity.world_map_revision = current.revision();
    session.map_resync_pending = false;
    Ok(())
}

use crate::gameplay_transport::appearance_change::observation::ObservationError;
use oteryn_protocol_oteryn::chat::{line_extended, private_channel_extended};

pub(super) async fn serene<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let actor = session.actor;
    let admitted = session.admitted;
    let cast_refresh = session.selected_capabilities.contains(290);
    let changed = with_regeneration(stream, authority, session, async {
        if cast_refresh {
            authority.cast_refresh(admitted).await;
        }
        authority
            .tick_vitals(actor, admitted.game_session_id, &admitted.continuity)
            .await
    })
    .await?;
    if let Some(catalog) = &mut session.spell_catalog {
        catalog
            .refresh(
                stream,
                authority,
                session.actor,
                &mut session.admitted,
                &mut session.sequence,
            )
            .await?;
    }
    sounds(stream, authority, session).await?;
    let current = with_regeneration(
        stream,
        authority,
        session,
        authority.observe_vitals(actor, admitted.game_session_id),
    )
    .await?;
    cooldowns::refresh(stream, authority, session).await?;
    // An omitted join snapshot leaves no ACTOR_VITALS revision to delta from.
    // A lethal revision is never dropped: the session ends as before, so the
    // readmission seeds vitals and the owner can reach the respawn.
    if session.admitted.continuity.vitals_revision == 0 {
        if changed
            .as_ref()
            .or(current.as_ref())
            .is_some_and(|(_, vitals)| vitals.health == 0 && vitals.max_health > 0)
        {
            return Err(command::disconnected(
                "refresh.serene.vitals_delta",
                "unseeded_lethal",
            ));
        }
        return Ok(());
    }
    let selected = session.death_occurrence_selected();
    let newer = |(revision, _): &(u64, ActorVitals)| {
        *revision > session.admitted.continuity.vitals_revision
    };
    let newer_changed = changed.filter(newer);
    let unsent = newer_changed
        .filter(|(_, vitals)| selected && vitals.health == 0 && vitals.max_health > 0)
        .or(current
            .filter(newer)
            .filter(|(_, vitals)| vitals_delta_publishable(vitals, selected)))
        .or(newer_changed);
    let Some((_, observed)) = unsent.or(current).or(changed) else {
        return Ok(());
    };
    // The tick can capture lethal vitals before the activity owner retires the
    // actor. Recheck after the other awaited work, including for the fallback.
    if !authority
        .vitals_publication_current(session.actor, session.admitted)
        .await
    {
        return Ok(());
    }
    // A command may already have sent this revision. Capacity follows the observed maxima.
    inventory_capacity::reread_after_vitals(session, &observed);
    let Some((to, value)) = unsent else {
        return Ok(());
    };
    publish_vitals(stream, session, to, value).await
}

async fn with_regeneration<S, A, T>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    work: impl Future<Output = T>,
) -> Result<T, ServeEnd>
where
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if session.admitted.continuity.vitals_revision == 0 || session.serene.is_none() {
        return Ok(work.await);
    }
    let mut work = std::pin::pin!(work);
    loop {
        if let Some((to, value)) =
            authority.tick_native_regeneration(session.actor, session.admitted)
            && to > session.admitted.continuity.vitals_revision
            && vitals_delta_publishable(&value, session.death_occurrence_selected())
        {
            publish_vitals(stream, session, to, value).await?;
        }
        let Some(timer) = session.serene.as_mut() else {
            return Ok(work.await);
        };
        tokio::select! {
            biased;
            _ = timer.tick() => {}
            result = &mut work => return Ok(result),
        }
    }
}

async fn publish_vitals<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
    to: u64,
    value: ActorVitals,
) -> Result<(), ServeEnd> {
    let selected = session.death_occurrence_selected();
    let Some((delta_sequence, delta)) = vitals_delta(
        session.generation,
        session.sequence,
        session.admitted.continuity.vitals_revision,
        to,
        &value,
        selected,
    ) else {
        return Err(command::disconnected("refresh.serene.vitals_delta", "none"));
    };
    session.sequence = delta_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    if let Err(error) = write_frame(stream, &delta).await {
        return Err(command::disconnected(
            "refresh.serene.write_vitals",
            format_args!("{:?}", error.kind()),
        ));
    }
    session.admitted.continuity.vitals_revision = to;
    Ok(())
}

pub(super) async fn quest_log<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // QUEST-LOG-WIRE-1: a committed receipt that changes what domain 16 shows sends
    // a delta; an unchanged or unavailable copy sends nothing.
    let Some(state) = session.quest_log.as_mut() else {
        return Ok(());
    };
    let restore = !state.tracker_loaded && session.admitted.item_fence.is_some();
    let since = if restore { None } else { state.version() };
    let observation = authority
        .observe_quest_log(session.actor, session.admitted.game_session_id, since)
        .await;
    let progressed = state.progressed(&observation);
    if restore {
        state.tracker_loaded =
            restore_quest_tracker(authority, &mut session.admitted, &observation).await;
    }
    let Ok(changed) = state.refresh(&mut session.admitted.continuity.quest_log, observation) else {
        return Err(ServeEnd::Disconnected);
    };
    if let Some(domain) = changed {
        let (delta_sequence, frame) =
            quest_log_delta(session.generation, session.sequence, &domain)
                .ok_or(ServeEnd::Disconnected)?;
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        write_frame(stream, &frame)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
    }
    if !progressed {
        return Ok(());
    }
    tokio::time::timeout(
        session.policy.interval,
        zones_nologout_transport::emit_message(
            stream,
            &mut session.admitted,
            &mut session.sequence,
            &oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                "Your questlog has been updated.".into(),
            ),
        ),
    )
    .await
    .map_err(|_| {
        crate::gameplay_transport::tcp_tls::record_write_timeout();
        ServeEnd::ControlLost("server_message_timeout")
    })?
    .ok_or(ServeEnd::Disconnected)
}

pub(super) async fn restore_quest_tracker<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    observation: &QuestLogObservation,
) -> bool {
    let QuestLogObservation::Changed(source) = observation else {
        return false;
    };
    let mission_tracking = admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_MISSION_TRACKING_V1);
    let Some(saved) = authority
        .load_quest_tracker(*admitted, mission_tracking)
        .await
    else {
        return false;
    };
    admitted
        .continuity
        .quest_log
        .restore(source, mission_tracking, saved);
    true
}

pub(super) async fn chat<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if session.cast_chat_revision > 0 {
        for (delta_type, payload) in authority.cast_live_chat(session.admitted).await {
            let revision = session
                .cast_chat_revision
                .checked_add(1)
                .ok_or_else(|| command::disconnected("refresh.chat.cast_revision", "none"))?;
            let sequence = session
                .sequence
                .checked_add(1)
                .ok_or_else(|| command::disconnected("refresh.chat.cast_sequence", "none"))?;
            let frame = encode_state_delta(
                session.generation,
                sequence,
                103,
                session.cast_chat_revision,
                revision,
                delta_type,
                &payload,
            )
            .map_err(|error| {
                command::disconnected("refresh.chat.encode_cast_delta", format_args!("{error:?}"))
            })?;
            write_frame(stream, &frame).await.map_err(|error| {
                command::disconnected(
                    "refresh.chat.write_cast_delta",
                    format_args!("{:?}", error.kind()),
                )
            })?;
            session.sequence = sequence;
            session.admitted.continuity.server_sequence = sequence;
            session.cast_chat_revision = revision;
        }
    }
    super::native_cues::refresh(stream, authority, session).await?;
    channel_list(stream, authority, session).await?;
    typing(stream, authority, session).await?;
    super::vip_presence::refresh(stream, authority, session).await?;
    private_echoes(stream, authority, session).await?;
    chat_lines(stream, authority, session).await
}

pub(super) async fn chat_lines<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if !session
        .selected_capabilities
        .domain_selected(STATE_DOMAIN_CHAT)
    {
        return Ok(());
    }
    // At most one full queue per turn, whether woken by the relay or the refresh cadence.
    let mut owner_reads = EGRESS_MAX_LINES;
    for _ in 0..EGRESS_MAX_LINES {
        let Some((line, war_notice)) = authority
            .chat_next_delivery(session.admitted, &mut owner_reads)
            .await
        else {
            break;
        };
        if session
            .selected_capabilities
            .contains(line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1)
        {
            let payload = encode_chat_line(&line).map_err(|error| {
                command::disconnected("refresh.chat.encode_chat_line", format_args!("{error:?}"))
            })?;
            write_line(stream, session, payload).await?;
        } else {
            let Some((delta_sequence, frame, chat_revision)) = chat_line_delta(
                session.generation,
                session.sequence,
                session.admitted.continuity.chat_revision,
                &line,
            ) else {
                return Err(command::disconnected("refresh.chat.chat_delta", "none"));
            };
            session.sequence = delta_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            session.admitted.continuity.chat_revision = chat_revision;
            if let Err(error) = write_frame(stream, &frame).await {
                return Err(command::disconnected(
                    "refresh.chat.write_chat_delta",
                    format_args!("{:?}", error.kind()),
                ));
            }
        }
        // Everything below follows the socket write of the line, not its place in the queue.
        delivered(stream).await.map_err(|error| {
            command::disconnected("refresh.chat.flush", format_args!("{:?}", error.kind()))
        })?;
        if session.selected_capabilities.contains(290) {
            authority.cast_heard(session.admitted, &line).await;
        }
        // An escrow notice is acknowledged only after the socket write, and did not use a queue slot.
        if let Some(notice) = war_notice {
            authority
                .guild_war_notice_written(session.admitted, notice)
                .await;
        } else if !matches!(line, ChatLine::Dropped) {
            authority
                .chat_delivered(session.admitted.game_session_id)
                .await;
        }
    }
    Ok(())
}

/// WU26: one domain 12 line delta (type 1) of an encoded line. With capability 496 the line
/// carries field 13, the delta's own new revision, so it strictly increases per GameSession.
pub(super) fn line_delta(
    session: &ServeState,
    mut payload: Vec<u8>,
) -> Result<(u64, Vec<u8>, u64), ServeEnd> {
    if session
        .selected_capabilities
        .contains(line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1)
    {
        let line_sequence = session
            .admitted
            .continuity
            .chat_revision
            .checked_add(1)
            .ok_or_else(|| command::disconnected("refresh.write_line.revision", "none"))?;
        line_extended::append_line_sequence(&mut payload, line_sequence).map_err(|error| {
            command::disconnected(
                "refresh.write_line.line_sequence",
                format_args!("{error:?}"),
            )
        })?;
    }
    chat_delta(
        session.generation,
        session.sequence,
        session.admitted.continuity.chat_revision,
        DELTA_TYPE_CHAT_LINE_V1,
        &payload,
    )
    .ok_or_else(|| command::disconnected("refresh.write_line.delta", "none"))
}

async fn write_line<S>(
    stream: &mut S,
    session: &mut ServeState,
    payload: Vec<u8>,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (delta_sequence, frame, chat_revision) = line_delta(session, payload)?;
    session.sequence = delta_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    session.admitted.continuity.chat_revision = chat_revision;
    if let Err(error) = write_frame(stream, &frame).await {
        return Err(command::disconnected(
            "refresh.write_line.write_delta",
            format_args!("{:?}", error.kind()),
        ));
    }
    Ok(())
}

/// WU26 capability 493: the echoes of the session's accepted private lines, oldest first, at most
/// one egress bound per refresh.
async fn private_echoes<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if !session
        .selected_capabilities
        .contains(line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1)
    {
        return Ok(());
    }
    for _ in 0..EGRESS_MAX_LINES {
        let Some(echo) = authority.chat_private_echo_next(session.admitted).await else {
            break;
        };
        let payload = line_extended::encode_private_echo(&echo).map_err(|error| {
            command::disconnected(
                "refresh.private_echoes.encode_echo",
                format_args!("{error:?}"),
            )
        })?;
        write_line(stream, session, payload).await?;
    }
    Ok(())
}

/// S19: queued typing changes share the CHAT cadence and revision stream.
async fn typing<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    use oteryn_protocol_oteryn::player_typing;
    if !session
        .selected_capabilities
        .contains(player_typing::CAPABILITY_PLAYER_TYPING_V1)
    {
        return Ok(());
    }
    for _ in 0..EGRESS_MAX_LINES {
        let Some(update) = authority.player_typing_next(session.admitted).await else {
            break;
        };
        let payload = player_typing::encode_update(update);
        let Some((sequence, frame, revision)) = chat_delta(
            session.generation,
            session.sequence,
            session.admitted.continuity.chat_revision,
            player_typing::DELTA_TYPE_PLAYER_TYPING_V1,
            &payload,
        ) else {
            return Err(command::disconnected("refresh.typing.delta", "none"));
        };
        session.sequence = sequence;
        session.admitted.continuity.server_sequence = sequence;
        session.admitted.continuity.chat_revision = revision;
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "refresh.typing.write_delta",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    Ok(())
}

/// CHAT-PM-CHANNELS-1: a changed channel list is one domain 12 delta type 3, with capability 80
/// only.
pub(super) async fn channel_list<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    use oteryn_protocol_oteryn::chat::private_channel;
    if !session
        .selected_capabilities
        .contains(private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1)
    {
        return Ok(());
    }
    if session
        .selected_capabilities
        .contains(private_channel_extended::CAPABILITY_CHAT_JOINED_CHANNELS_V1)
        || session
            .selected_capabilities
            .contains(private_channel_extended::CAPABILITY_CHAT_CHANNEL_PARTICIPANTS_V1)
    {
        return channel_list_extended(stream, authority, session).await;
    }
    let Some(list) = authority.chat_channel_list_bound(session.admitted).await else {
        return Ok(());
    };
    let payload = private_channel::encode_channel_list(&list).map_err(|error| {
        command::disconnected(
            "refresh.channel_list.encode_list",
            format_args!("{error:?}"),
        )
    })?;
    let Some((delta_sequence, frame, chat_revision)) = chat_delta(
        session.generation,
        session.sequence,
        session.admitted.continuity.chat_revision,
        private_channel::DELTA_TYPE_CHAT_CHANNEL_LIST_V1,
        &payload,
    ) else {
        return Err(command::disconnected("refresh.channel_list.delta", "none"));
    };
    session.sequence = delta_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    session.admitted.continuity.chat_revision = chat_revision;
    if let Err(error) = write_frame(stream, &frame).await {
        return Err(command::disconnected(
            "refresh.channel_list.write_delta",
            format_args!("{:?}", error.kind()),
        ));
    }
    Ok(())
}

/// WU26 capabilities 494 and 495: the list delta with fields 4 and 5 when the list or its
/// extension changed, then one line kind 8 per member notice since the previous read.
async fn channel_list_extended<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    use oteryn_protocol_oteryn::chat::private_channel;
    let (list, notices) = authority
        .chat_channel_list_extended_bound(session.admitted)
        .await;
    if let Some((list, extension)) = list {
        let payload = private_channel_extended::encode_channel_list_extended(&list, &extension)
            .map_err(|error| {
                command::disconnected(
                    "refresh.channel_list_extended.encode_list",
                    format_args!("{error:?}"),
                )
            })?;
        let Some((delta_sequence, frame, chat_revision)) = chat_delta(
            session.generation,
            session.sequence,
            session.admitted.continuity.chat_revision,
            private_channel::DELTA_TYPE_CHAT_CHANNEL_LIST_V1,
            &payload,
        ) else {
            return Err(command::disconnected(
                "refresh.channel_list_extended.delta",
                "none",
            ));
        };
        session.sequence = delta_sequence;
        session.admitted.continuity.server_sequence = session.sequence;
        session.admitted.continuity.chat_revision = chat_revision;
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "refresh.channel_list_extended.write_delta",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    for notice in notices {
        let payload = line_extended::encode_channel_notice(&notice).map_err(|error| {
            command::disconnected(
                "refresh.channel_list_extended.encode_notice",
                format_args!("{error:?}"),
            )
        })?;
        write_line(stream, session, payload).await?;
    }
    Ok(())
}

pub(super) async fn npc<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let Some(update) = authority
        .npc_follow(
            session.actor,
            session.admitted.game_session_id,
            session.npc_shown,
        )
        .await
    else {
        return Ok(());
    };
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
        return Err(command::disconnected("refresh.npc.update_frames", "none"));
    };
    session.admitted.continuity.server_sequence = session.sequence;
    for frame in update_frames {
        if let Err(error) = write_frame(stream, &frame).await {
            return Err(command::disconnected(
                "refresh.npc.write_update",
                format_args!("{:?}", error.kind()),
            ));
        }
    }
    Ok(())
}

pub(super) async fn combat_unlock<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // A hit since the timer was armed can move the deadline. Re-read the owner
    // before publishing, and let the poller rearm if the lock still runs.
    session.combat_unlock_due = None;
    if let Some(state) = authority
        .observe_combat_state(session.actor, session.admitted.game_session_id)
        .await
        && !state.in_fight
    {
        combat_state(stream, session, state).await?;
    }
    Ok(())
}

pub(super) async fn combat<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // ATTACK-1b: due swings run; a changed domain 10 state sends a delta.
    let actor = session.actor;
    let game_session_id = session.admitted.game_session_id;
    let tick = std::pin::pin!(authority.tick_combat(actor, game_session_id));
    let state = if let Some(due) = session.combat_unlock_due {
        let mut tick = tick;
        tokio::select! {
            biased;
            // Keep polling a slow swing/reward turn while the deadline read waits
            // for the owner. Only the read can be cancelled, never a frame write.
            unlocked = async {
                tokio::time::sleep_until(due).await;
                authority.observe_combat_state(actor, game_session_id).await
            } => {
                if let Some(state) = unlocked && !state.in_fight {
                    session.combat_unlock_due = None;
                    combat_state(stream, session, state).await?;
                }
                tick.await
            }
            state = &mut tick => state,
        }
    } else {
        tick.await
    };
    pvp_expert::refresh(stream, authority, session, false).await?;
    let Some(state) = state else {
        return Ok(());
    };
    sounds(stream, authority, session).await?;
    if session.chase_due.is_none()
        && state.target.is_some()
        && state.modes.chase == ChaseMode::Chase
    {
        let now = tokio::time::Instant::now();
        session.chase_due = Some(session.pacer.wait_until(now).unwrap_or(now));
    }
    publish_combat(stream, authority, session, state, true).await
}

pub(super) async fn publish_combat<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    state: ActorCombatState,
    synchronize_target_loss: bool,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // A lethal swing clears the combat lock before the periodic visibility
    // update. Send the creature's removal first so a client cannot retarget the
    // stale incarnation. If the observation is busy, keep the last sent state
    // and retry its publication on the next combat tick.
    if synchronize_target_loss
        && state.target.is_none()
        && let Some(previous) = session
            .admitted
            .continuity
            .combat
            .sent
            .and_then(|sent| sent.target)
        && session
            .visibility
            .as_ref()
            .is_some_and(|view| view.shows_creature(previous))
    {
        let mut step = "entity_names";
        let observation = crate::durability::DurabilityRoot::with_background_holder(
            authority.background_operation(Box::pin(spatial_entities(
                stream, authority, session, &mut step,
            ))),
        )
        .await;
        match observation {
            Ok(()) => {}
            Err(
                ObservationError::HolderBusy
                | ObservationError::SlowReads
                | ObservationError::Changed { .. }
                | ObservationError::RespawnPending,
            ) => return Ok(()),
            Err(ObservationError::Unavailable) => {
                if step == "entity_names"
                    && retired_by_activity_switch(authority, session.admitted).await
                {
                    return Ok(());
                }
                operator_event(&format!("event=visibility_refresh_refused step={step}"));
                return Err(ServeEnd::Disconnected);
            }
        }
    }
    combat_state(stream, session, state).await
}

/// An activity return can retire the source actor while a refresh reads it. The read then
/// refuses, but the session goes on: settle the handoff and let the serve loop write the
/// barrier for the exact pending successor.
async fn retired_by_activity_switch<A: FreshAdmissionAuthority>(
    authority: &A,
    source: AdmittedSession,
) -> bool {
    Box::pin(super::activity_transfer::settle_retained(authority, source))
        .await
        .is_some_and(|current| current.game_session_id != source.game_session_id)
        && authority
            .pending_activity_switch(source)
            .await
            .is_ok_and(|switch| switch.is_some())
}

async fn combat_state<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
    state: ActorCombatState,
) -> Result<(), ServeEnd> {
    let Some(change) =
        session
            .admitted
            .continuity
            .combat
            .delta(session.generation, session.sequence, state)
    else {
        return Err(command::disconnected("refresh.combat.delta", "none"));
    };
    let Some((delta_sequence, frame)) = change else {
        return Ok(());
    };
    session.sequence = delta_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    if let Err(error) = write_frame(stream, &frame).await {
        return Err(command::disconnected(
            "refresh.combat.write_delta",
            format_args!("{:?}", error.kind()),
        ));
    }
    Ok(())
}

pub(super) async fn chase<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // CHASE-1: a client step waiting in the buffer wins over the chase.
    session.chase_due = None;
    session.chase_yielded = false;
    if session.buffered.is_some() {
        return Ok(());
    }
    if let Some(due) = begin_actor_step(
        &mut session.pacer,
        authority,
        session.actor,
        &session.step_holder,
    )
    .await
    {
        session.chase_due = Some(due);
        return Ok(());
    }
    // The window bounds the holder waits of the step, not the connection: a chase step that met
    // a busy store takes no step, and the next combat tick asks again.
    let deadline = crate::gameplay_transport::operation_deadline(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
    );
    let step = crate::durability::with_holder_deadline(
        deadline,
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            authority.chase_step(session.actor, session.admitted.game_session_id),
        ),
    )
    .await
    .map_err(|_| command::disconnected("refresh.chase.step_timeout", "elapsed"))?;
    let duration = step.as_ref().and_then(|(_, duration)| *duration);
    record_actor_step(
        &mut session.pacer,
        authority,
        session.actor,
        &session.step_holder,
        duration,
    )
    .await;
    let Some((outcome, _)) = step else {
        // RANGED0-RL-03: a search the Channel budget refused retries in the next
        // owner window, not at the next combat tick.
        if authority
            .chase_search_waiting(session.actor, session.admitted.game_session_id)
            .await
        {
            session.chase_due = Some(tokio::time::Instant::now() + CHASE_SEARCH_RETRY);
        }
        return Ok(());
    };
    // The answer has its own window: the step may have used all of the first one.
    let deadline = crate::gameplay_transport::operation_deadline(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
    );
    crate::gameplay_transport::within_operation(
        deadline,
        Box::pin(publish_chase(stream, authority, session, outcome)),
    )
    .await
    .map_err(|_| command::disconnected("refresh.chase.publish_timeout", "elapsed"))?
}

async fn publish_chase<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    outcome: StepOutcome,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if outcome.disposition == StepDisposition::Moved {
        authority
            .committed_paced_movement(session.admitted, outcome.moved_to)
            .await;
    }
    if authority
        .pending_activity_switch(session.admitted)
        .await
        .map_err(|error| {
            command::disconnected(
                "refresh.chase.pending_activity_switch",
                format_args!("{error:?}"),
            )
        })?
        .is_some()
    {
        return Ok(());
    }
    let Some(observation) = outcome.moved_to else {
        return Ok(());
    };
    effects::publish_position(stream, authority, session, observation).await?;
    if outcome.disposition == StepDisposition::Moved {
        effects::movement_vitals(stream, authority, session).await?;
    }
    let now = tokio::time::Instant::now();
    session.chase_due = Some(session.pacer.wait_until(now).unwrap_or(now));
    Ok(())
}

/// One picture that the next refresh reads again anyway. Several of them share the liveness
/// window of one refresh, and a stalled database must not use it up: that ends the session.
pub(super) const OPTIONAL_READ: std::time::Duration = std::time::Duration::from_secs(2);

pub(super) async fn visibility<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let mut step = "sounds";
    // Storage owners budget their own reads. Give the ordered wire turn the
    // transport's liveness window so a slow refresh can finish before due probes.
    let liveness_window = session
        .policy
        .interval
        .saturating_mul(session.policy.missed_limit.max(1));
    let result = tokio::time::timeout(
        liveness_window,
        crate::durability::DurabilityRoot::with_background_holder(authority.background_operation(
            Box::pin(visibility_inner(stream, authority, session, &mut step)),
        )),
    )
    .await
    .unwrap_or(Err(ServeEnd::Disconnected));
    // The background grant is released here, before the handoff settles. Neither step has
    // written a frame when its read refuses.
    if matches!(
        &result,
        Err(ServeEnd::Disconnected | ServeEnd::CommandFailure(_))
    ) && matches!(step, "world_map" | "entity_names")
        && retired_by_activity_switch(authority, session.admitted).await
    {
        return Ok(());
    }
    if result.is_err() {
        operator_event(&format!("event=visibility_refresh_refused step={step}"));
    }
    result
}

async fn visibility_inner<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    step: &mut &'static str,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // Sample settled kills before observing their world state. A kill that
    // settles during this observation waits for the next pass.
    *step = "cyclopedia_tracker";
    cyclopedia_tracker::collect(authority, session).await;
    *step = "sounds";
    sounds(stream, authority, session).await?;
    *step = "inventory_pending";
    let item_deadline_epoch = authority.item_deadline_epoch();
    let inventory_refresh_pending = session.item_view.as_ref().is_some_and(|view| {
        view.inventory_refresh_pending
            || view.corpse_refresh_pending
            || view.item_deadline_epoch != item_deadline_epoch
    });
    super::native_cues::refresh(stream, authority, session).await?;
    if let Some(view) = session.item_view.as_mut()
        && inventory_refresh_pending
    {
        if view.item_deadline_epoch != item_deadline_epoch
            && view.continuity().open_corpse.is_some()
        {
            view.corpse_refresh_pending = true;
        }
        item_use_view_refresh::refresh(
            stream,
            authority,
            session.actor,
            &mut session.admitted,
            view,
            session.container_views.as_mut(),
            &mut session.sequence,
        )
        .await
        .ok_or_else(|| {
            command::disconnected("refresh.visibility_inner.container_refresh", "none")
        })?;
        // The refresh retains its pending flag if the inventory projection is unavailable.
        view.item_deadline_epoch = item_deadline_epoch;
    }
    *step = "newhaven_inventory";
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
    .ok_or_else(|| command::disconnected("refresh.visibility_inner.spatial_refresh", "none"))?;
    *step = "player_trade";
    player_trade::refresh(stream, authority, session).await?;
    // Crystal's tile notifications refresh every observer, including an idle one.
    // Use the same bounded connection refresh already used after local item commits.
    // The pending inventory retry already observes these containers this tick.
    *step = "container_views";
    if !inventory_refresh_pending
        && session
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1)
        && let (Some(views), Some(view)) =
            (session.container_views.as_mut(), session.item_view.as_mut())
    {
        let refreshed = crate::gameplay_transport::container_view::refresh::refresh(
            authority,
            session.actor,
            Some(session.admitted),
            views,
            view,
        )
        .await
        .map_err(|error| {
            command::disconnected(
                "refresh.visibility_inner.browse_refresh",
                format_args!("{error:?}"),
            )
        })?;
        session.admitted.continuity.item_view = view.continuity();
        if let Some(delta) = refreshed {
            let (sequence, frame) = item_view_delta(session.generation, session.sequence, &delta)
                .ok_or_else(|| {
                command::disconnected("refresh.visibility_inner.browse_delta", "none")
            })?;
            session.sequence = sequence;
            session.admitted.continuity.server_sequence = sequence;
            write_frame(stream, &frame).await.map_err(|error| {
                command::disconnected(
                    "refresh.visibility_inner.write_browse_delta",
                    format_args!("{:?}", error.kind()),
                )
            })?;
        }
    }
    // VIS-3: entities that moved, entered or left without this actor's step.
    if session.visibility.is_none() {
        if let Some(current) = authority.observe(session.actor).await
            && current != session.own_spatial
        {
            effects::publish_position(stream, authority, session, current).await?;
        }
        return cyclopedia_tracker::emit(stream, session).await;
    }
    match spatial_entities(stream, authority, session, step).await {
        Ok(()) => {
            session.deferred_views = 0;
            *step = "party_skull";
            party_skull::refresh(stream, authority, session, false).await?;
            inventory_capacity::refresh(stream, authority, session).await?;
            guild_emblem::refresh(stream, authority, session).await?;
            world_map(stream, authority, session, step).await?;
            *step = "cyclopedia_tracker_write";
            cyclopedia_tracker::emit(stream, session).await?;
        }
        // The discarded candidate consumed no appearance, visibility or item cursor. A busy
        // runtime lock ends a periodic read as `Changed`, which can repeat on a busy Channel.
        Err(
            cause @ (ObservationError::HolderBusy
            | ObservationError::SlowReads
            | ObservationError::Changed { .. }),
        ) => {
            note_deferred_view(session, step, &cause);
            // The last published interest set still identifies the client's visible peers.
            *step = "party_skull";
            party_skull::refresh(stream, authority, session, false).await?;
            // The tiles do not wait for the creatures: a wall that rose on a busy Channel
            // blocks steps at once. Only while the client knows where its Character stands,
            // because the map follows the live position.
            if authority.observe(session.actor).await == Some(session.own_spatial) {
                world_map(stream, authority, session, step).await?;
            }
        }
        // A pending respawn fences the dead Character's appearance only until its
        // placement; the next refresh observes it again.
        Err(ObservationError::RespawnPending) => {}
        Err(ObservationError::Unavailable) => return Err(ServeEnd::Disconnected),
    }
    *step = "world_clock";
    // CLOCK-1 (§11.3): a due domain 18 delta, at most one per 10,000 ms.
    if session
        .selected_capabilities
        .contains(CAPABILITY_WORLD_LIGHT_V1)
    {
        let Some(now) = authority.world_clock_utc_ms() else {
            return Err(command::disconnected(
                "refresh.visibility_inner.world_clock",
                "none",
            ));
        };
        if let Some(reading) = session.world_clock_pacer.due(&session.world_clock, now) {
            let Some((delta_sequence, frame, to)) = world_clock_delta(
                session.generation,
                session.sequence,
                session.admitted.continuity.world_clock_revision,
                reading,
            ) else {
                return Err(command::disconnected(
                    "refresh.visibility_inner.clock_delta",
                    "none",
                ));
            };
            session.sequence = delta_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            session.admitted.continuity.world_clock_revision = to;
            if let Err(error) = write_frame(stream, &frame).await {
                return Err(command::disconnected(
                    "refresh.visibility_inner.write_clock",
                    format_args!("{:?}", error.kind()),
                ));
            }
        }
    }
    *step = "weather";
    // WEATHER-1: a full-replacement domain 22 delta only when the observation
    // changed (a new absolute slot, or a lost or restored binding). Visual only: no
    // gameplay owner is read or written.
    if let (Some(sent), Some(here)) = (session.weather_sent, authority.observe(session.actor).await)
    {
        let observed = observe_weather(authority, here.actor_position);
        if observed != sent {
            let Some((delta_sequence, frame, to)) = world_weather_delta(
                session.generation,
                session.sequence,
                session.admitted.continuity.world_weather_revision,
                observed,
            ) else {
                return Err(command::disconnected(
                    "refresh.visibility_inner.weather_delta",
                    "none",
                ));
            };
            session.sequence = delta_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            session.admitted.continuity.world_weather_revision = to;
            if let Err(error) = write_frame(stream, &frame).await {
                return Err(command::disconnected(
                    "refresh.visibility_inner.write_weather",
                    format_args!("{:?}", error.kind()),
                ));
            }
            session.weather_sent = Some(observed);
        }
    }
    Ok(())
}
/// Publish the tiles in view that others changed.
async fn world_map<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    step: &mut &'static str,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // MAP-WIRE-2: tiles in view changed by others (an item dropped, a door opened).
    *step = "world_map";
    // Keep the requested replacement as the next domain 17 publication.
    if !session.map_resync_pending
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
                "refresh.visibility_inner.world_map_update",
                "none",
            ));
        };
        if let Some((next_sequence, frames)) = update {
            *step = "world_map_write";
            session.sequence = next_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            session.admitted.continuity.world_map_revision = view.revision();
            for frame in frames {
                if let Err(error) = write_frame(stream, &frame).await {
                    return Err(command::disconnected(
                        "refresh.visibility_inner.write_world_map",
                        format_args!("{:?}", error.kind()),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// About two seconds of refreshes without a new view: the player sees a still picture.
const STILL_VIEW_REFRESHES: u8 = 8;

/// Logs once when a view stays still, until a refresh succeeds again.
fn note_deferred_view(session: &mut ServeState, step: &str, cause: &ObservationError) {
    session.deferred_views = session.deferred_views.saturating_add(1);
    if session.deferred_views == STILL_VIEW_REFRESHES {
        let cause = match cause {
            ObservationError::HolderBusy => "holder_busy",
            ObservationError::SlowReads => "slow_reads",
            ObservationError::Changed { .. } => "changed",
            _ => "other",
        };
        operator_event(&format!(
            "event=visibility_refresh_deferred step={step} cause={cause}"
        ));
    }
}

async fn spatial_entities<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    step: &mut &'static str,
) -> Result<(), ObservationError>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // VIS-3: entities that moved, entered or left without this actor's step.
    let Some(view) = session.visibility.as_mut() else {
        return Ok(());
    };
    *step = "entity_names";
    let mut channel = Box::pin(crate::gameplay_transport::entity_names::observe_result(
        authority,
        session.actor,
        session.admitted.continuity.selected_capabilities,
    ))
    .await;
    if matches!(channel, Err(AdmissionRefusal::Unavailable)) {
        let selected = session.admitted.continuity.selected_capabilities;
        let without_names = selected.without_projection(
            oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
        );
        if selected != without_names
            && let Ok(mut cached) = authority
                .observe_projected_entities(session.actor, without_names)
                .await
        {
            view.defer_unnamed_actors(&mut cached);
            channel = Ok(cached);
        }
    }
    let projection = match channel {
        Ok(channel) => {
            *step = "appearances";
            Box::pin(session.appearances.refresh_result(
                stream,
                authority,
                session.actor,
                &mut session.admitted,
                view,
                &channel,
                session.item_view.as_mut(),
                (session.sequence, session.revision),
                (false, true),
            ))
            .await
        }
        Err(AdmissionRefusal::Unavailable) => Err(ObservationError::HolderBusy),
        Err(_) => Err(ObservationError::Unavailable),
    };
    let (to_sequence, to_revision) = projection?;
    session.sequence = to_sequence;
    session.revision = to_revision;
    session.admitted.continuity.spatial_revision = to_revision;
    Ok(())
}

pub(super) async fn sounds<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    use oteryn_protocol_oteryn::presentation as wire;
    let presentation_selected = session
        .selected_capabilities
        .contains(wire::CAPABILITY_PRESENTATION_V1);
    let ambient_selected = session
        .selected_capabilities
        .contains(wire::CAPABILITY_AMBIENT_SOUND_V1);
    let item_selected = session
        .selected_capabilities
        .contains(wire::CAPABILITY_ITEM_EFFECTS_V1);
    if !presentation_selected && !ambient_selected && !item_selected {
        return Ok(());
    }
    let Some((cursor, mut events)) = authority
        .observe_sounds(
            session.actor,
            session.admitted.game_session_id,
            session.sound_cursor,
        )
        .await
    else {
        return Ok(());
    };
    if ambient_selected
        && let Some(cue_id) = events.iter().find_map(|event| match event.kind {
            wire::PresentationEventKind::AmbientSound { cue_id } => Some(cue_id),
            _ => None,
        })
    {
        ambient_sound(stream, session, cue_id).await?;
    }

    if session.selected_capabilities.contains(290) {
        authority.cast_effects(session.admitted, &events).await;
    }
    let item_events: Vec<_> = events
        .iter()
        .copied()
        .filter(|event| {
            item_selected && matches!(event.kind, wire::PresentationEventKind::MagicEffect { .. })
        })
        .collect();
    events.retain(|event| {
        presentation_selected
            && !matches!(event.kind, wire::PresentationEventKind::AmbientSound { .. })
            && !(item_selected
                && matches!(event.kind, wire::PresentationEventKind::MagicEffect { .. }))
    });
    if !events.is_empty() {
        let payload = wire::encode_presentation_batch(&events).map_err(|error| {
            command::disconnected("refresh.sounds.encode_batch", format_args!("{error:?}"))
        })?;
        let revision = session
            .admitted
            .continuity
            .presentation_revision
            .checked_add(1)
            .ok_or_else(|| command::disconnected("refresh.sounds.revision", "none"))?;
        let sequence = session
            .sequence
            .checked_add(1)
            .ok_or_else(|| command::disconnected("refresh.sounds.sequence", "none"))?;
        let frame = encode_state_delta(
            session.generation,
            sequence,
            wire::STATE_DOMAIN_WORLD_PRESENTATION,
            session.admitted.continuity.presentation_revision,
            revision,
            wire::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
            &payload,
        )
        .map_err(|error| {
            command::disconnected("refresh.sounds.encode_delta", format_args!("{error:?}"))
        })?;
        write_frame(stream, &frame).await.map_err(|error| {
            command::disconnected(
                "refresh.sounds.write_delta",
                format_args!("{:?}", error.kind()),
            )
        })?;
        session.sequence = sequence;
        session.admitted.continuity.server_sequence = sequence;
        session.admitted.continuity.presentation_revision = revision;
    }
    if !item_events.is_empty() {
        item_effects(stream, session, &item_events).await?;
    }
    session.sound_cursor = cursor;
    Ok(())
}

/// One private replacement, including the silence sent before entering House custody.
pub(super) async fn ambient_sound<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
    cue_id: u32,
) -> Result<(), ServeEnd> {
    use oteryn_protocol_oteryn::presentation as wire;
    let event = wire::PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: 1,
        kind: wire::PresentationEventKind::AmbientSound { cue_id },
    };
    let payload = wire::encode_presentation_batch(&[event]).map_err(|error| {
        command::disconnected(
            "refresh.ambient_sound.encode_batch",
            format_args!("{error:?}"),
        )
    })?;
    let revision = session
        .ambient_revision
        .checked_add(1)
        .ok_or_else(|| command::disconnected("refresh.ambient_sound.revision", "none"))?;
    let sequence = session
        .sequence
        .checked_add(1)
        .ok_or_else(|| command::disconnected("refresh.ambient_sound.sequence", "none"))?;
    let frame = encode_state_delta(
        session.generation,
        sequence,
        wire::STATE_DOMAIN_AMBIENT_SOUND,
        session.ambient_revision,
        revision,
        1,
        &payload,
    )
    .map_err(|error| {
        command::disconnected(
            "refresh.ambient_sound.encode_delta",
            format_args!("{error:?}"),
        )
    })?;
    write_frame(stream, &frame).await.map_err(|error| {
        command::disconnected(
            "refresh.ambient_sound.write_delta",
            format_args!("{:?}", error.kind()),
        )
    })?;
    session.ambient_revision = revision;
    session.sequence = sequence;
    session.admitted.continuity.server_sequence = sequence;
    Ok(())
}

async fn item_effects<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
    events: &[oteryn_protocol_oteryn::presentation::PresentationEvent],
) -> Result<(), ServeEnd> {
    use oteryn_protocol_oteryn::presentation as wire;
    let payload = wire::encode_item_effect_batch(events).map_err(|error| {
        command::disconnected(
            "refresh.item_effects.encode_batch",
            format_args!("{error:?}"),
        )
    })?;
    let revision = session
        .item_effects_revision
        .checked_add(1)
        .ok_or_else(|| command::disconnected("refresh.item_effects.revision", "none"))?;
    let sequence = session
        .sequence
        .checked_add(1)
        .ok_or_else(|| command::disconnected("refresh.item_effects.sequence", "none"))?;
    let frame = encode_state_delta(
        session.generation,
        sequence,
        wire::STATE_DOMAIN_ITEM_EFFECTS,
        session.item_effects_revision,
        revision,
        1,
        &payload,
    )
    .map_err(|error| {
        command::disconnected(
            "refresh.item_effects.encode_delta",
            format_args!("{error:?}"),
        )
    })?;
    write_frame(stream, &frame).await.map_err(|error| {
        command::disconnected(
            "refresh.item_effects.write_delta",
            format_args!("{:?}", error.kind()),
        )
    })?;
    session.sequence = sequence;
    session.admitted.continuity.server_sequence = sequence;
    session.item_effects_revision = revision;
    Ok(())
}
