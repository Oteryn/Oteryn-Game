//! Retain command outcomes and publish their results and ordered domain updates.

use super::*;
use crate::gameplay_transport::session_ingress::{RetainedLook, RetainedReply};
use oteryn_protocol_oteryn::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT;
use routing::item_look::{self, LookViews};

/// Keep backpressure from holding a serve phase beyond the existing liveness cadence. The frame
/// is queued for the socket's own task, in order; only a peer whose queue is full waits here.
pub(super) async fn write_frame<W: AsyncWrite + Unpin>(
    stream: &mut W,
    frame: &[u8],
) -> std::io::Result<()> {
    tokio::time::timeout(
        IDLE_LIVENESS.interval,
        crate::gameplay_transport::tcp_tls::queue_frame(stream, frame),
    )
    .await
    .map_err(|_| crate::gameplay_transport::tcp_tls::record_write_timeout())?
}

/// [`write_frame`] for a caller that must know that the frame was written to the socket.
pub(super) async fn deliver_frame<W: AsyncWrite + Unpin>(
    stream: &mut W,
    frame: &[u8],
) -> std::io::Result<()> {
    tokio::time::timeout(
        IDLE_LIVENESS.interval,
        crate::gameplay_transport::tcp_tls::write_frame(stream, frame),
    )
    .await
    .map_err(|_| crate::gameplay_transport::tcp_tls::record_write_timeout())?
}

/// Waits until every frame so far was written to the socket. The socket's task bounds each of
/// its writes by the liveness interval, so a peer that takes nothing ends this wait too.
pub(super) async fn delivered<W: AsyncWrite + Unpin>(stream: &mut W) -> std::io::Result<()> {
    tokio::io::AsyncWriteExt::flush(stream)
        .await
        .inspect_err(crate::gameplay_transport::tcp_tls::record_write_failure)
}

pub(super) async fn stash_delta<W: AsyncWrite + Unpin>(
    stream: &mut W,
    session: &mut ServeState,
    reply: &oteryn_protocol_oteryn::stash::StashReply,
) -> Result<(), ServeEnd> {
    if !session
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::stash::CAPABILITY_STASH_V1)
    {
        return Err(ServeEnd::Disconnected);
    }
    let revision = session
        .stash_revision
        .checked_add(1)
        .ok_or(ServeEnd::Disconnected)?;
    let sequence = session
        .sequence
        .checked_add(1)
        .ok_or(ServeEnd::Disconnected)?;
    let payload = oteryn_protocol_oteryn::stash::encode_stash_reply(reply)
        .map_err(|_| ServeEnd::Disconnected)?;
    let frame = oteryn_protocol_oteryn::encode_state_delta(
        session.generation,
        sequence,
        oteryn_protocol_oteryn::stash::DOMAIN_STASH,
        session.stash_revision,
        revision,
        1,
        &payload,
    )
    .map_err(|_| ServeEnd::Disconnected)?;
    write_frame(stream, &frame)
        .await
        .map_err(|_| ServeEnd::Disconnected)?;
    session.stash_revision = revision;
    session.sequence = sequence;
    session.admitted.continuity.server_sequence = sequence;
    Ok(())
}

pub(super) fn movement_magic_effect_event(
    ordinal: u32,
    position: crate::map::overlay::TilePos,
    effect_id: u16,
) -> Option<oteryn_protocol_oteryn::presentation::PresentationEvent> {
    Some(oteryn_protocol_oteryn::presentation::PresentationEvent {
        decision_ordinal: 1,
        emission_ordinal: ordinal,
        kind: oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect {
            position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: i32::from(position.x),
                y: i32::from(position.y),
                floor: i16::from(position.floor).checked_neg()?,
            },
            effect_id: u32::from(effect_id),
            source: oteryn_protocol_oteryn::presentation::PresentationSource::Own,
        },
    })
}

pub(super) fn movement_effect_visible(
    observer: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    position: crate::map::overlay::TilePos,
) -> bool {
    let observer =
        crate::movement::interest::VisibilityPosition::new(observer.x, observer.y, observer.floor);
    let target = crate::movement::interest::VisibilityPosition::new(
        i32::from(position.x),
        i32::from(position.y),
        i16::from(position.floor),
    );
    match (observer, target) {
        (Ok(observer), Ok(target)) => {
            crate::movement::interest::VisibilitySettings::REFERENCE.can_see(observer, target)
        }
        _ => false,
    }
}

async fn authorize_retained_command(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    retained: &RetainedReply,
    frame: &[u8],
    look_views: LookViews<'_>,
) -> Result<bool, ServeEnd> {
    let binding = &retained.command;
    if binding.command_type == COMMAND_TYPE_ITEM_LOOK_INTENT {
        let (Some(actor), Some(look)) = (admitted.runtime_actor, &retained.look) else {
            return Ok(false);
        };
        if !binding.matches(&admitted) {
            return Ok(false);
        }
        // A duplicate can carry different bytes. Recheck only the original target
        // through the normal owner, without consuming another LOOK rate slot.
        let current =
            item_look::observe(authority, actor, admitted, &look.target, look_views).await;
        return Ok(
            matches!(current.result, ItemLookResult::Text(_)) && current.grants.allows(look.grants)
        );
    }
    if let Some(capability) = binding.receipt_capability {
        return Ok(admitted
            .continuity
            .selected_capabilities
            .contains(capability)
            && authority.authorize_command_receipt_replay(admitted).await);
    }
    // A House query reply is a read under the House permission of its moment and
    // its binding has no target to reauthorize. Never hand it out again: the client
    // queries afresh under current permission.
    if binding.command_type == oteryn_protocol_oteryn::house::COMMAND_TYPE_HOUSE_QUERY {
        return Ok(false);
    }
    use oteryn_protocol_oteryn::server_modal::{
        COMMAND_TYPE_HIRELING_STORE_SELECTION, COMMAND_TYPE_SERVER_MODAL_QUERY, Reply, input,
    };
    if matches!(
        binding.command_type,
        COMMAND_TYPE_HIRELING_STORE_SELECTION | COMMAND_TYPE_SERVER_MODAL_QUERY
    ) {
        let Ok(result) = decode_wire_envelope(frame)
            .and_then(|envelope| oteryn_protocol_oteryn::decode_command_result(envelope.payload()))
        else {
            return Ok(false);
        };
        if result.payload.is_empty() {
            return Ok(true);
        }
        let reply = if admitted
            .continuity
            .selected_capabilities
            .contains(input::CAPABILITY_SERVER_MODAL_INPUT_V1)
        {
            input::decode_reply_with_input(result.payload).map(|(reply, _)| reply)
        } else {
            Reply::decode(result.payload)
        };
        return Ok(match reply {
            Ok(Reply::Dialog(dialog)) => {
                authority.server_modal_dialog_is_pending(admitted, dialog.id)
            }
            Ok(Reply::None) => true,
            _ => false,
        });
    }
    if binding.target.is_none() {
        return Ok(true);
    }
    if !binding.matches(&admitted) {
        return Ok(false);
    }
    let Some(badges) = binding.badges_in_reply(frame) else {
        return Ok(false);
    };
    authority
        .reauthorize_retained_reply(admitted, binding.target, binding.profile, &badges)
        .await
        .map_err(|_| ServeEnd::Disconnected)
}

pub(super) async fn replay(
    stream: &mut (impl AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    frame: Vec<u8>,
    retained: &RetainedReply,
    look_views: LookViews<'_>,
) -> Result<(), ServeEnd> {
    admitted.continuity.server_sequence += 1; // Ingress checked the successor.
    let binding = &retained.command;
    let selected = admitted.continuity.selected_capabilities;
    let retry_selected = selected.command_selected(command.command_type);
    use oteryn_protocol_oteryn::house_transfer::{
        COMMAND_TYPE_HOUSE_TRANSFER, HouseTransferRefusal,
    };
    let house_transfer_capability_refusal = !retry_selected
        && command.command_type == COMMAND_TYPE_HOUSE_TRANSFER
        && binding.command_type == COMMAND_TYPE_HOUSE_TRANSFER
        && decode_wire_envelope(&frame)
            .and_then(|envelope| oteryn_protocol_oteryn::decode_command_result(envelope.payload()))
            .is_ok_and(|reply| reply.payload == HouseTransferRefusal::CapabilityRequired.encode());
    // A reconciled NPC outcome belongs to its original command ID. A replacement of
    // any other type, selected or not, replays that outcome and never runs.
    let npc_original =
        binding.command_type == oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT;
    let frame = if house_transfer_capability_refusal
        || ((retry_selected || npc_original)
            && selected.command_selected(binding.command_type)
            && authorize_retained_command(authority, *admitted, retained, &frame, look_views)
                .await?)
    {
        frame
    } else {
        use oteryn_protocol_oteryn::character_info::{
            CAPABILITY_CHARACTER_INFO_REFUSAL_V1, COMMAND_TYPE_CHARACTER_INFO, CharacterInfoRefusal,
        };
        use oteryn_protocol_oteryn::forge_world_open::{COMMAND_TYPE_FORGE_WORLD_OPEN, Status};
        let payload = if binding.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN
            && command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN
            && !crate::gameplay_transport::forge_world_open::selected(&selected)
        {
            Status::Unavailable.encode().to_vec()
        } else if !retry_selected && binding.command_type != COMMAND_TYPE_ITEM_LOOK_INTENT {
            Vec::new()
        } else if binding.command_type == COMMAND_TYPE_CHARACTER_INFO
            && admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_CHARACTER_INFO_REFUSAL_V1)
        {
            vec![CharacterInfoRefusal::AuthorizationDenied as u8]
        } else {
            super::result::unavailable_payload(binding.command_type, selected)?
        };
        oteryn_protocol_oteryn::encode_command_result(
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            command.command_id,
            CommandStatus::DuplicateReplay,
            &payload,
        )
        .map_err(|_| ServeEnd::Disconnected)?
    };
    write_frame(stream, &frame)
        .await
        .map_err(|_| ServeEnd::Disconnected)
}

/// Publish a sequenced result for a command that could not reach its owner.
pub(crate) async fn reject_parked_or_unavailable(
    stream: &mut (impl AsyncWrite + Unpin),
    admitted: &mut AdmittedSession,
    commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    command_id: u64,
    payload: &[u8],
    status: CommandStatus,
) -> Result<(), ServeEnd> {
    if commands.requires_receipt(command_id) {
        return Err(ServeEnd::Disconnected);
    }
    let sequence = admitted
        .continuity
        .server_sequence
        .checked_add(1)
        .ok_or(ServeEnd::Disconnected)?;
    let result = oteryn_protocol_oteryn::encode_command_result(
        admitted.continuity.connection_generation,
        sequence,
        command_id,
        status,
        payload,
    )
    .map_err(|_| ServeEnd::Disconnected)?;
    commands
        .terminalize(command_id, &result)
        .ok_or(ServeEnd::Disconnected)?;
    admitted.continuity.next_command_id = commands.next_command_id();
    admitted.continuity.server_sequence = sequence;
    write_frame(stream, &result)
        .await
        .map_err(|_| ServeEnd::Disconnected)
}

// Keep result publication and its projections out of the command poll frame.
#[inline(never)]
pub(super) fn finish<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'a>,
    dispatch: Dispatch,
    batch: (Vec<Vec<u8>>, Vec<u8>),
    outcome: CommandOutcome,
) -> std::pin::Pin<Box<impl Future<Output = Result<(), ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let game_session_id = session.admitted.game_session_id;
    let settles = commits_cast(&dispatch, || authority.take_rune_cast(game_session_id))
        .then_some(game_session_id);
    let publication = Box::pin(finish_inner(
        stream, authority, session, command, dispatch, batch, outcome,
    ));
    Box::pin(async move {
        let published = publication.await;
        // The kills of a committed cast settle behind its result, also when the client is gone.
        if let Some(game_session_id) = settles {
            authority.settle_cast_rewards(game_session_id).await;
        }
        published
    })
}

/// A committed rune answers as a committed item use; `rune` tells it from a potion or a door.
fn commits_cast(dispatch: &Dispatch, rune: impl FnOnce() -> bool) -> bool {
    use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
    match dispatch {
        Dispatch::Spell(cast)
        | Dispatch::ParameterSpell(cast, _)
        | Dispatch::Chat(_, Some(cast)) => cast.disposition == SpellCastDisposition::Cast,
        Dispatch::Use(used) => {
            used.disposition == oteryn_protocol_oteryn::world_object::UseDisposition::Committed
                && rune()
        }
        _ => false,
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod commits_cast_tests {
    use super::*;
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    #[test]
    fn only_a_committed_rune_settles_kills_after_an_item_use() {
        let used = |disposition| {
            Dispatch::Use(UseOutcome {
                disposition,
                ..UseOutcome::rejected()
            })
        };
        assert!(commits_cast(&used(UseDisposition::Committed), || true));
        assert!(!commits_cast(&used(UseDisposition::Committed), || false));
        assert!(!commits_cast(&used(UseDisposition::Exhausted), || true));
    }
}

async fn finish_inner<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    dispatch: Dispatch,
    batch: (Vec<Vec<u8>>, Vec<u8>),
    mut outcome: CommandOutcome,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let (mut cooldown_frames, mut result) = batch;
    let retained_look = match &dispatch {
        Dispatch::Look(look, _, Some(target)) if matches!(look.result, ItemLookResult::Text(_)) => {
            Some(RetainedLook {
                target: target.clone(),
                grants: look.grants,
            })
        }
        _ => None,
    };
    if session
        .commands
        .terminalize_with_look(command.command_id, &result, retained_look, || {
            authority
                .player_trade_terminalized(session.admitted.game_session_id, command.command_id)
        })
        .is_none()
    {
        return Err(command::disconnected("outbound.finish.terminalize", "none"));
    }
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    if matches!(dispatch, Dispatch::Depot(_))
        && let Some(view) = &session.item_view
    {
        // Carry reserved display ordinals across resume, even if writing the reply fails.
        session.admitted.continuity.item_view = view.continuity();
    }
    let mut result_sequence = result::next_sequence(session)?;
    let mut relocation_seq = None;
    if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
        && outcome.npc_relocation.is_some()
        && authority
            .current_activity_connection(session.admitted)
            .game_session_id
            == session.admitted.game_session_id
    {
        // Retain the committed semantic result before awaiting the spatial and map
        // writes. Replay encodes that result at the resumed stream's next sequence
        // after its snapshot. The original reply gets its live sequence below.
        let published = Box::pin(async {
            cooldowns::write_batch(stream, &cooldown_frames, None).await?;
            emit_command_relocation(stream, authority, session, outcome.npc_relocation.take()).await
        })
        .await;
        cooldown_frames.clear();
        if let Err(end) = published {
            // Preserve the retained result's reservation even if the first
            // relocation frame failed. Resume still owns the committed command.
            session.sequence = session.sequence.max(result_sequence);
            session.admitted.continuity.server_sequence = session.sequence;
            return Err(end);
        }
        relocation_seq = Some(session.sequence);
        result_sequence = result::next_sequence(session)?;
        let payload = decode_wire_envelope(&result)
            .and_then(|envelope| oteryn_protocol_oteryn::decode_command_result(envelope.payload()))
            .map_err(|_| ServeEnd::Disconnected)?;
        result = encode_command_result(
            session.generation,
            result_sequence,
            command.command_id,
            payload.status,
            payload.payload,
        )
        .map_err(|_| ServeEnd::Disconnected)?;
    }
    session.sequence = result_sequence;
    #[cfg(feature = "qualification-clock")]
    if matches!(dispatch, Dispatch::Logout(LogoutResult::Accepted)) {
        step_clock_trace::logout_released(
            session.admitted,
            command.command_id,
            outcome.logout_release,
            result_sequence,
        );
    }
    session.admitted.continuity.server_sequence = session.sequence;
    if matches!(
        dispatch,
        Dispatch::Logout(LogoutResult::Accepted)
            | Dispatch::ServerModal(
                crate::gameplay_transport::server_modal::ServerModalOutcome::LoggedOut(_)
            )
    ) {
        // §1.6: the release committed before this result. No command is read any more and
        // the transport closes cleanly; a failed write is no control loss either. A second
        // logout read before this result is still the `LOGOUT-RL-01` protocol error, but the
        // committed release keeps this a logout end.
        if cooldowns::write_batch(stream, &cooldown_frames, Some(&result))
            .await
            .is_ok()
            && (!outcome.second_logout
                || send_error(
                    stream,
                    FoundationProtocolError::TooManyOutstandingCommands,
                    session.admitted.continuity.connection_generation,
                )
                .await
                .is_ok())
        {
            let _ = tokio::time::timeout(
                session.policy.interval,
                tokio::io::AsyncWriteExt::shutdown(stream),
            )
            .await;
        }
        return Err(ServeEnd::LoggedOut);
    }
    cooldowns::write_batch(stream, &cooldown_frames, Some(&result)).await?;
    if matches!(&dispatch, Dispatch::Reply(CommandStatus::Accepted, _)) {
        use oteryn_protocol_oteryn::cyclopedia_tracker::{
            COMMAND_TYPE_BESTIARY_TRACKER, COMMAND_TYPE_BOSSTIARY_TRACKER,
        };
        // A direct reply supersedes any older snapshot held during a busy pass.
        match command.command_type {
            COMMAND_TYPE_BESTIARY_TRACKER => session.pending_cyclopedia_trackers[0] = None,
            COMMAND_TYPE_BOSSTIARY_TRACKER => session.pending_cyclopedia_trackers[1] = None,
            _ => {}
        }
    }
    if let Some(relocation_seq) = relocation_seq {
        operator_event(&format!(
            "event=use_relocation_published command_id={} relocation_seq={relocation_seq} use_result_seq={result_sequence}",
            command.command_id,
        ));
    }
    // Native movement can commit an activity return and retire this actor.
    // Send its command result first; the serve loop then crosses the existing
    // scope barrier before observing any destination-owned state.
    if authority
        .current_activity_connection(session.admitted)
        .game_session_id
        != session.admitted.game_session_id
    {
        return Ok(());
    }
    if outcome.refresh_capacity {
        session.inventory_capacity_refresh_at = None;
        inventory_capacity::refresh(stream, authority, session).await?;
    }
    if matches!(dispatch, Dispatch::Logout(_) | Dispatch::NoLogout) {
        if outcome.second_logout {
            return Err(close(
                stream,
                session.admitted,
                FoundationProtocolError::TooManyOutstandingCommands,
            )
            .await);
        }
        if outcome.lost_while_logging_out {
            return Err(command::disconnected(
                "outbound.finish.logout_peer",
                "peer_lost",
            ));
        }
    }
    // The result encoder moved the reply payload into the frame. Restore the
    // combat refresh only for refusals reached by evaluating the command.
    let dispatch = if matches!(dispatch, Dispatch::Reply(CommandStatus::Rejected, _))
        && evaluated_combat_refusal(command.command_type, &result)
    {
        Dispatch::Attack(AttackIntentDisposition::Rejected)
    } else {
        dispatch
    };
    start_emit(
        stream,
        authority,
        session,
        command,
        dispatch,
        outcome.npc_relocation,
        outcome.training_logged_out,
    )
    .await?;
    super::analyser::emit(stream, authority, session).await
}

// The result publication frame stays live while post-command projections run.
#[inline(never)]
fn start_emit<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'a>,
    dispatch: Dispatch,
    npc_relocation: Option<WorldSpatialObservation>,
    training_logged_out: bool,
) -> std::pin::Pin<Box<impl Future<Output = Result<(), ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(emit(
        stream,
        authority,
        session,
        command,
        dispatch,
        npc_relocation,
        training_logged_out,
    ))
}

async fn emit<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    dispatch: Dispatch,
    npc_relocation: Option<WorldSpatialObservation>,
    training_logged_out: bool,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // Every native action/trade/travel source can grant through the shared account owner.
    // Passive kill/event grants are observed on the existing liveness cadence as well.
    let observe_achievements = matches!(
        &dispatch,
        Dispatch::Use(UseOutcome {
            disposition: UseDisposition::Committed,
            ..
        }) | Dispatch::Npc(..)
            | Dispatch::NpcTrade(..)
            | Dispatch::NpcShop(..)
            | Dispatch::Reply(crate::foundation::CommandStatus::Accepted, _)
            | Dispatch::TaskBoardDelivery(_)
    );
    let committed_store_claim = matches!(
        &dispatch,
        Dispatch::Reply(status, payload)
            if routing::store::is_committed_claim(command.command_type, *status, payload)
    );
    let committed_character_service = match &dispatch {
        Dispatch::Reply(status, payload) => {
            routing::store::committed_character_service(command, *status, payload)
        }
        _ => None,
    };
    let committed_arena_entry = matches!(
        &dispatch,
        Dispatch::Reply(CommandStatus::Accepted, payload)
            if routing::arena_match::is_committed_entry(command, payload)
    );
    if committed_store_claim || committed_arena_entry {
        session.inventory_capacity_refresh_at = None;
    }
    match dispatch {
        Dispatch::Interrupted(_) | Dispatch::Retry(_) => {
            return Err(ServeEnd::ControlLost("wake_exit_missing"));
        }
        Dispatch::NoLogout | Dispatch::Logout(LogoutResult::InFight { .. }) => {
            use oteryn_protocol_oteryn::zones_nologout::{IN_FIGHT_MESSAGE, NO_LOGOUT_MESSAGE};
            let text = if matches!(dispatch, Dispatch::NoLogout) {
                NO_LOGOUT_MESSAGE
            } else {
                IN_FIGHT_MESSAGE
            };
            zones_nologout_transport::emit(
                stream,
                &mut session.admitted,
                &mut session.sequence,
                text,
            )
            .await
            .ok_or_else(|| command::disconnected("outbound.emit.logout_notice", "none"))?;
        }
        Dispatch::Step(outcome, _) => {
            effects::step(stream, authority, session, outcome).await?;
        }
        Dispatch::Use(outcome) => {
            use_effects::use_effects(stream, authority, session, command, outcome).await?;
        }
        Dispatch::Spell(outcome) | Dispatch::ParameterSpell(outcome, _) => {
            effects::spell(stream, authority, session, outcome).await?;
        }
        Dispatch::Timed(_, deltas) | Dispatch::ContainerSort(deltas) => {
            for delta in deltas {
                let Some((delta_sequence, frame)) =
                    item_view_delta(session.generation, session.sequence, &delta)
                else {
                    return Err(command::disconnected(
                        "outbound.emit.batch_item_delta",
                        "none",
                    ));
                };
                session.sequence = delta_sequence;
                session.admitted.continuity.server_sequence = session.sequence;
                if let Err(error) = write_frame(stream, &frame).await {
                    return Err(command::disconnected(
                        "outbound.emit.write_batch_item_delta",
                        format_args!("{:?}", error.kind()),
                    ));
                }
            }
        }
        Dispatch::UseItem(_, Some(delta))
        | Dispatch::ContainerView(_, Some(delta))
        | Dispatch::ContainerPage(_, delta) => {
            let Some((delta_sequence, frame)) =
                item_view_delta(session.generation, session.sequence, &delta)
            else {
                return Err(command::disconnected("outbound.emit.item_delta", "none"));
            };
            session.sequence = delta_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            if let Err(error) = write_frame(stream, &frame).await {
                return Err(command::disconnected(
                    "outbound.emit.write_item_delta",
                    format_args!("{:?}", error.kind()),
                ));
            }
        }
        Dispatch::Stash(reply) => {
            stash_delta(stream, session, &reply).await?;
            if reply.outcome == oteryn_protocol_oteryn::stash::StashOutcome::Committed {
                let Some(view) = session.item_view.as_mut() else {
                    return Err(command::disconnected(
                        "outbound.emit.stash_item_view",
                        "none",
                    ));
                };
                if item_use_view_refresh::refresh(
                    stream,
                    authority,
                    session.actor,
                    &mut session.admitted,
                    view,
                    session.container_views.as_mut(),
                    &mut session.sequence,
                )
                .await
                .is_none()
                {
                    return Err(command::disconnected("outbound.emit.stash_refresh", "none"));
                }
            }
        }
        Dispatch::CarriedBatch(reply) => {
            if matches!(
                reply,
                oteryn_protocol_oteryn::container_batch::Reply::Committed(_)
            ) {
                let Some(view) = session.item_view.as_mut() else {
                    return Err(command::disconnected(
                        "outbound.emit.carried_batch_item_view",
                        "none",
                    ));
                };
                if item_use_view_refresh::refresh(
                    stream,
                    authority,
                    session.actor,
                    &mut session.admitted,
                    view,
                    session.container_views.as_mut(),
                    &mut session.sequence,
                )
                .await
                .is_none()
                {
                    return Err(command::disconnected(
                        "outbound.emit.carried_batch_refresh",
                        "none",
                    ));
                }
            }
        }
        Dispatch::Depot(reply) => {
            if reply.outcome == oteryn_protocol_oteryn::depot::DepotOutcome::Moved {
                let Some(view) = session.item_view.as_mut() else {
                    return Err(command::disconnected(
                        "outbound.emit.depot_item_view",
                        "none",
                    ));
                };
                if item_use_view_refresh::refresh(
                    stream,
                    authority,
                    session.actor,
                    &mut session.admitted,
                    view,
                    session.container_views.as_mut(),
                    &mut session.sequence,
                )
                .await
                .is_none()
                {
                    return Err(command::disconnected("outbound.emit.depot_refresh", "none"));
                }
            }
        }
        Dispatch::Reply(_, payload)
            if (command.command_type
                == oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
                && oteryn_protocol_oteryn::depot_search::decode_reply(&payload).is_ok_and(
                    |reply| {
                        reply.outcome == oteryn_protocol_oteryn::depot_search::Outcome::Retrieved
                    },
                ))
                || routing::mail::changes_inventory(command.command_type, &payload)
                || ((committed_store_claim || committed_arena_entry)
                    && session.item_view.is_some()) =>
        {
            if command.command_type
                == oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
            {
                session.inventory_capacity_refresh_at = None;
            }
            let Some(view) = session.item_view.as_mut() else {
                return Err(command::disconnected(
                    "outbound.emit.reply_item_view",
                    "none",
                ));
            };
            if item_use_view_refresh::refresh(
                stream,
                authority,
                session.actor,
                &mut session.admitted,
                view,
                session.container_views.as_mut(),
                &mut session.sequence,
            )
            .await
            .is_none()
            {
                return Err(command::disconnected("outbound.emit.reply_refresh", "none"));
            }
        }
        Dispatch::Reply(CommandStatus::Accepted, _)
            if forge::changes_inventory(command)
                || command.command_type
                    == oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE =>
        {
            session.inventory_capacity_refresh_at = None;
            forge::refresh(stream, authority, session).await?;
        }
        // A placed or cleared imbuement took its materials and gold from the backpack.
        Dispatch::Reply(CommandStatus::Accepted, payload)
            if session.item_view.is_some() && forge::imbuement_committed(command, &payload) =>
        {
            session.inventory_capacity_refresh_at = None;
            forge::refresh(stream, authority, session).await?;
        }
        // A Quick Loot that moved at least one item changes the open backpack
        // views and carried capacity, as an explicit item move does.
        Dispatch::Reply(CommandStatus::Accepted, payload)
            if matches!(
                command.command_type,
                oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT
                    | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2
            ) && session.item_view.is_some()
                && oteryn_protocol_oteryn::quick_loot::decode_quick_loot_result(&payload)
                    .is_ok_and(|result| result.items.iter().any(|item| item.accepted)) =>
        {
            if let Some(view) = session.item_view.as_mut()
                && view.continuity().open_corpse.is_some()
            {
                view.corpse_refresh_pending = true;
            }
            session.inventory_capacity_refresh_at = None;
            forge::refresh(stream, authority, session).await?;
        }
        Dispatch::ItemMove(outcome, deltas, _) => {
            effects::item_move(stream, authority, session, outcome, deltas).await?;
        }
        Dispatch::Reply(_, payload)
            if command.command_type == oteryn_protocol_oteryn::market::COMMAND_TYPE_MARKET
                && session
                    .selected_capabilities
                    .domain_selected(oteryn_protocol_oteryn::market::STATE_DOMAIN_MARKET) =>
        {
            let next = session
                .market_revision
                .checked_add(1)
                .ok_or_else(|| command::disconnected("outbound.emit.market_revision", "none"))?;
            let sequence = session
                .sequence
                .checked_add(1)
                .ok_or_else(|| command::disconnected("outbound.emit.market_sequence", "none"))?;
            let frame = encode_state_delta(
                session.generation,
                sequence,
                oteryn_protocol_oteryn::market::STATE_DOMAIN_MARKET,
                session.market_revision,
                next,
                1,
                &payload,
            )
            .map_err(|error| {
                command::disconnected(
                    "outbound.emit.encode_market_delta",
                    format_args!("{error:?}"),
                )
            })?;
            session.market_revision = next;
            session.sequence = sequence;
            session.admitted.continuity.server_sequence = sequence;
            write_frame(stream, &frame).await.map_err(|error| {
                command::disconnected(
                    "outbound.emit.write_market_delta",
                    format_args!("{:?}", error.kind()),
                )
            })?;
        }
        Dispatch::QuestLog(domain) => {
            let Some((delta_sequence, frame)) =
                quest_log_delta(session.generation, session.sequence, &domain)
            else {
                return Err(command::disconnected(
                    "outbound.emit.quest_log_delta",
                    "none",
                ));
            };
            session.sequence = delta_sequence;
            session.admitted.continuity.server_sequence = session.sequence;
            if let Err(error) = write_frame(stream, &frame).await {
                return Err(command::disconnected(
                    "outbound.emit.write_quest_log",
                    format_args!("{:?}", error.kind()),
                ));
            }
        }
        // CHAT-WIRE-1: the lines reach the hearers' domain 12 on their own ticks. CHAT-2B: an
        // opened or closed room follows the result as one domain 12 delta type 2.
        Dispatch::Chat(_, spell) => {
            use oteryn_protocol_oteryn::chat::{
                ChatIntent, decode_chat_intent, private_channel::PrivateChannelIntent,
            };
            if let Some(outcome) = spell {
                effects::spell(stream, authority, session, outcome).await?;
            }
            let rooms = authority.chat_rooms_changed_bound(session.admitted).await;
            if let Some(rooms) = rooms {
                let Some((delta_sequence, frame, chat_revision)) = chat_delta(
                    session.generation,
                    session.sequence,
                    session.admitted.continuity.chat_revision,
                    DELTA_TYPE_CHAT_ROOMS_V1,
                    &encode_chat_rooms(rooms),
                ) else {
                    return Err(command::disconnected(
                        "outbound.emit.chat_rooms_delta",
                        "none",
                    ));
                };
                session.sequence = delta_sequence;
                session.admitted.continuity.server_sequence = session.sequence;
                session.admitted.continuity.chat_revision = chat_revision;
                if let Err(error) = write_frame(stream, &frame).await {
                    return Err(command::disconnected(
                        "outbound.emit.write_chat_rooms",
                        format_args!("{:?}", error.kind()),
                    ));
                }
            }
            // Speech has no private-channel list result. A list read can wait on
            // other participants' World lock, so leave it to the refresh cadence.
            if rooms.is_some()
                || matches!(
                    decode_chat_intent(command.payload),
                    Ok(ChatIntent::PrivateChannel(intent))
                        if !matches!(intent, PrivateChannelIntent::Say { .. })
                )
            {
                refresh::channel_list(stream, authority, session).await?;
            }
        }
        // NPC-CMD-1a: the whole domain 7 payload, then the domain 8 window (NPC-CMD-1b-read),
        // follow the result, to the speaker alone.
        Dispatch::NpcTrade(_, update, deltas) | Dispatch::NpcShop(_, _, update, deltas) => {
            effects::npc_trade(
                authority,
                stream,
                session,
                command.command_id,
                update,
                deltas,
            )
            .await?;
        }
        Dispatch::Npc(_, update, _) => {
            effects::npc(authority, stream, session, command.command_id, update).await?;
        }
        Dispatch::Attack(disposition) => {
            let expert_set = disposition == AttackIntentDisposition::Ok
                && command.command_type
                    == oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT;
            pvp_expert::refresh(stream, authority, session, expert_set).await?;
            // The changed target or modes reach domain 10 right after the result.
            let Some(state) = authority
                .observe_combat_state(session.actor, session.admitted.game_session_id)
                .await
            else {
                return Ok(());
            };
            let cancel = command.command_type
                == oteryn_protocol_oteryn::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
                && matches!(decode_attack_target_intent(command.payload), Ok(None));
            refresh::publish_combat(stream, authority, session, state, !cancel).await?;
        }
        Dispatch::Guild(_) if command.command_type == 73 && command.payload.first() == Some(&4) => {
            if let Some(view) = session.item_view.as_mut()
                && item_use_view_refresh::refresh(
                    stream,
                    authority,
                    session.actor,
                    &mut session.admitted,
                    view,
                    session.container_views.as_mut(),
                    &mut session.sequence,
                )
                .await
                .is_none()
            {
                return Err(command::disconnected(
                    "outbound.emit.guild_inventory_refresh",
                    "none",
                ));
            }
        }
        Dispatch::UseItem(_, None)
        | Dispatch::ContainerView(_, None)
        | Dispatch::Look(..)
        | Dispatch::Achievements(_)
        | Dispatch::CharacterInfo(_)
        | Dispatch::Highscores(_)
        | Dispatch::Guild(_)
        | Dispatch::Reply(..)
        | Dispatch::TaskBoardDelivery(_)
        | Dispatch::ServerModal(_)
        | Dispatch::Vip(_)
        | Dispatch::Appearance(_)
        | Dispatch::Training(_)
        | Dispatch::Logout(LogoutResult::Accepted | LogoutResult::Busy)
        | Dispatch::House(_)
        | Dispatch::Unregistered => {}
    }
    match committed_character_service {
        Some(crate::durability::store::CHARACTER_SEX_CHANGE_OFFER)
            if session.visibility.is_some() =>
        {
            refresh::visibility(stream, authority, session).await?;
        }
        Some(oteryn_protocol_oteryn::store::CHARACTER_NAME_CHANGE_OFFER) => {
            zones_nologout_transport::emit(
                stream,
                &mut session.admitted,
                &mut session.sequence,
                "Your character name has changed. Log in again to display the new name.",
            )
            .await
            .ok_or(ServeEnd::Disconnected)?;
        }
        _ => {}
    }
    refresh::sounds(stream, authority, session).await?;
    player_trade::refresh(stream, authority, session).await?;
    if !session.selected_capabilities.domain_selected(
        oteryn_protocol_oteryn::cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
    ) {
        cyclopedia_tracker::collect(authority, session).await;
    }
    native_cues::refresh(stream, authority, session).await?;
    if training_logged_out {
        return Err(ServeEnd::LoggedOut);
    }
    if npc_relocation.is_some() {
        Box::pin(emit_command_relocation(
            stream,
            authority,
            session,
            npc_relocation,
        ))
        .await?;
    }
    if observe_achievements {
        achievement_notices::refresh(stream, authority, session).await?;
    }
    Ok(())
}

async fn emit_command_relocation<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    npc_relocation: Option<WorldSpatialObservation>,
) -> Result<(), ServeEnd> {
    if newhaven_travel_transport::emit_relocation(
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
        npc_relocation,
    )
    .await
    .is_none()
    {
        return Err(command::disconnected("outbound.emit.relocation", "none"));
    }
    if let Some(observation) = npc_relocation {
        session.own_spatial = observation;
    }
    Ok(())
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod movement_effect_tests {
    use super::*;

    #[test]
    fn movement_effects_are_visible_only_inside_the_viewer_range() {
        let observer = oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        };
        let at = |x, y, floor| crate::map::overlay::TilePos { x, y, floor };
        assert!(movement_effect_visible(observer, at(108, 106, -7)));
        assert!(!movement_effect_visible(observer, at(110, 100, -7)));
        assert!(!movement_effect_visible(observer, at(100, 108, -7)));
        assert!(!movement_effect_visible(observer, at(100, 100, -8)));
    }

    #[test]
    fn trap_effect_encodes_on_capability_23_wire_with_donor_id()
    -> Result<(), Box<dyn std::error::Error>> {
        // Crystal data/scripts/movements/trap.lua:36, CONST_ME_HITAREA = 11.
        let event = movement_magic_effect_event(
            1,
            crate::map::overlay::TilePos {
                x: 7,
                y: 8,
                floor: -7,
            },
            11,
        )
        .ok_or("movement effect position")?;
        let payload = oteryn_protocol_oteryn::presentation::encode_presentation_batch(&[event])
            .map_err(|error| format!("{error:?}"))?;
        let frame = encode_state_delta(
            1,
            1,
            oteryn_protocol_oteryn::presentation::STATE_DOMAIN_WORLD_PRESENTATION,
            0,
            1,
            oteryn_protocol_oteryn::presentation::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1,
            &payload,
        )
        .map_err(|error| format!("{error:?}"))?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)
            .map_err(|error| format!("{error:?}"))?;
        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            delta.domain_id,
            oteryn_protocol_oteryn::presentation::STATE_DOMAIN_WORLD_PRESENTATION
        );
        let decoded =
            oteryn_protocol_oteryn::presentation::decode_presentation_batch(delta.payload)
                .map_err(|error| format!("{error:?}"))?;
        assert_eq!(decoded, vec![event]);
        Ok(())
    }
}

fn evaluated_combat_refusal(command_type: u32, frame: &[u8]) -> bool {
    use oteryn_protocol_oteryn::{
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        decode_command_result, decode_wire_envelope,
        pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        refusal_detail::{RefusalDetail, split_command_refusal_detail},
    };
    if !matches!(
        command_type,
        COMMAND_TYPE_ATTACK_TARGET_INTENT | COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT
    ) {
        return false;
    }
    decode_wire_envelope(frame)
        .and_then(|envelope| decode_command_result(envelope.payload()))
        .ok()
        .and_then(|reply| split_command_refusal_detail(reply.payload).ok())
        .is_some_and(|(legacy, detail)| {
            !legacy.is_empty()
                && matches!(
                    detail,
                    Some(
                        RefusalDetail::AuthorityChanged
                            | RefusalDetail::BlackSkullModeRestricted
                            | RefusalDetail::NoPlayerControl
                            | RefusalDetail::Pacified
                            | RefusalDetail::TargetNotAllowed
                    )
                )
        })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod look_replay_tests {
    use super::*;
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use crate::gameplay_transport::item_view::ItemViewError;
    use crate::gameplay_transport::session_ingress::{
        CommandAction, SessionCommandStream, SessionCommands,
    };
    use oteryn_protocol_oteryn::item_look::{
        ItemLookIntent, ItemLookTarget, decode_item_look_result_for, encode_item_look_intent_for,
        encode_item_look_result_for,
    };
    use oteryn_protocol_oteryn::item_view::ItemHandle;
    use oteryn_protocol_oteryn::world_object::WorldObjectTarget;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    use oteryn_protocol_oteryn::{ClientCommandView, decode_command_result, encode_command_result};
    use std::cell::RefCell;

    type TestResult = Result<(), Box<dyn std::error::Error>>;
    const SELECTION: ItemLookSelection = ItemLookSelection { extended: true };
    const RING: &str = "You see a wedding ring.";
    const ENGRAVING: &str = "Ada and Bela";

    struct LookOwner {
        target: ItemLookTarget,
        fresh: RefCell<Option<LookReply>>,
    }

    impl LookOwner {
        fn read(&self, target: &ItemLookTarget) -> LookReply {
            assert_eq!(&self.target, target);
            self.fresh.borrow_mut().take().unwrap_or_else(|| {
                LookReply::plain(ItemLookResult::Refused(ItemLookRefusal::NotAvailable))
            })
        }
    }

    impl FreshAdmissionAuthority for LookOwner {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn look_item(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            _: Option<CurrentCharacterItemFence>,
            _: &SessionItemView,
            handle: ItemHandle,
        ) -> LookReply {
            self.read(&ItemLookTarget::Item(handle))
        }

        async fn look_world_object(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            target: &WorldObjectTarget,
        ) -> LookReply {
            self.read(&ItemLookTarget::WorldObject(target.clone()))
        }

        async fn look_creature(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
            target: EntityRef,
        ) -> ItemLookResult {
            self.read(&ItemLookTarget::Creature(target)).result
        }
    }

    fn text(text: &str) -> LookReply {
        LookReply::plain(ItemLookResult::Text(text.into()))
    }

    fn engraved(text: &str) -> LookReply {
        let mut reply = self::text(text);
        reply.append_private_text(ENGRAVING);
        reply
    }

    async fn check_replay(
        target: Option<ItemLookTarget>,
        original: LookReply,
        fresh: LookReply,
        expected: ItemLookResult,
    ) -> TestResult {
        let mut admitted =
            super::super::poll::tests::admitted().map_err(|error| error.to_string())?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 18, 28])
                .ok_or("LOOK capabilities")?;
        let mut views = SessionItemView::resume(admitted.continuity.item_view).with_map_view();
        let key = ItemKey::Instance([7; 16]);
        let handle = views
            .map_view(&[key], |table| {
                table.handle(&key).ok_or(ItemViewError::Encode)
            })
            .map_err(|error| format!("ring handle: {error:?}"))?;
        let target = target.unwrap_or(ItemLookTarget::Item(handle));
        let command_payload = encode_item_look_intent_for(
            ItemLookIntent {
                target: target.clone(),
            },
            SELECTION,
        )
        .map_err(|error| format!("encode LOOK intent: {error:?}"))?;
        let command = ClientCommandView {
            command_id: 1,
            command_type: COMMAND_TYPE_ITEM_LOOK_INTENT,
            payload: &command_payload,
        };
        let owner = SessionCommands::default();
        let mut commands =
            SessionCommandStream::open(Some(&owner), &admitted).ok_or("command stream")?;
        let ingress_error = |error| format!("LOOK ingress: {error:?}");
        assert!(matches!(
            commands
                .begin_command(command, &admitted, 0, false)
                .map_err(ingress_error)?,
            CommandAction::Execute
        ));
        let payload = encode_item_look_result_for(&original.result, SELECTION)
            .map_err(|error| format!("encode retained LOOK result: {error:?}"))?;
        let frame = encode_command_result(
            admitted.continuity.connection_generation,
            1,
            1,
            CommandStatus::Accepted,
            &payload,
        )?;
        let authorization = RetainedLook {
            target: target.clone(),
            grants: original.grants,
        };
        commands
            .terminalize_with_look(1, &frame, Some(authorization), || {})
            .ok_or("retain LOOK reply")?;
        admitted.continuity.server_sequence = 1;

        let (mut server, mut client) = tokio::io::duplex(4096);
        let CommandAction::Replay(frame, binding) = commands
            .begin_command(command, &admitted, 1, false)
            .map_err(ingress_error)?
        else {
            return Err("LOOK retry did not reach retained replay".into());
        };
        let owner = LookOwner {
            target,
            fresh: RefCell::new(Some(fresh)),
        };
        replay(
            &mut server,
            &owner,
            &mut admitted,
            command,
            frame,
            &binding,
            LookViews {
                items: Some(&views),
                visibility: None,
            },
        )
        .await
        .map_err(|_| "send retained LOOK reply")?;
        let received = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
        let envelope = decode_wire_envelope(&received)?;
        assert_eq!(envelope.server_sequence(), 2);
        let reply = decode_command_result(envelope.payload())?;
        assert_eq!(reply.command_id, 1);
        assert_eq!(reply.status, CommandStatus::DuplicateReplay);
        assert_eq!(
            decode_item_look_result_for(reply.payload, SELECTION)
                .map_err(|error| format!("decode replayed LOOK result: {error:?}"))?,
            expected
        );
        if expected == original.result {
            assert_eq!(reply.payload, payload.as_slice());
        }
        Ok(())
    }

    #[test]
    fn retained_look_withholds_engraving_when_current_read_omits_it() -> TestResult {
        super::super::run_connection_test(|| async {
            check_replay(None, engraved(RING), engraved(RING), engraved(RING).result).await?;
            check_replay(
                None,
                engraved(RING),
                text(RING),
                ItemLookResult::Refused(ItemLookRefusal::NotAvailable),
            )
            .await
        })
    }

    #[test]
    fn retained_look_replays_original_bytes_when_only_weight_changes() -> TestResult {
        super::super::run_connection_test(|| async {
            check_replay(
                None,
                engraved(RING),
                engraved("You see a wedding ring.\nIt weighs 0.90 oz."),
                engraved(RING).result,
            )
            .await
        })
    }

    #[test]
    fn retained_look_refuses_world_object_outside_current_visibility() -> TestResult {
        super::super::run_connection_test(|| async {
            check_replay(
                Some(ItemLookTarget::WorldObject(WorldObjectTarget {
                    placement: vec![7; 40],
                    expected_revision: 1,
                })),
                text("You see a sign."),
                LookReply::plain(ItemLookResult::Refused(ItemLookRefusal::NotVisible)),
                ItemLookResult::Refused(ItemLookRefusal::NotAvailable),
            )
            .await
        })
    }

    #[test]
    fn retained_look_refuses_creature_no_longer_shown() -> TestResult {
        super::super::run_connection_test(|| async {
            // The owner would return Text if queried. The creature is absent from the current
            // session projection, so the shared LOOK path must refuse before that owner read.
            check_replay(
                Some(ItemLookTarget::Creature(EntityRef {
                    identity: [8; 16],
                    generation: 1,
                })),
                text("You see a rat."),
                text("You see a rat."),
                ItemLookResult::Refused(ItemLookRefusal::NotAvailable),
            )
            .await
        })
    }
}
