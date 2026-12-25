//! Cancel-safe polling with a bounded input turn and fair periodic refreshes.

use super::*;

const PERIODIC_REFRESHES: u8 = 9;

pub(super) enum Next {
    Frame(std::io::Result<Vec<u8>>),
    /// A frame read while a step waited in the buffer, or while a logout ran.
    Held(Vec<u8>, bool, tokio::time::Instant),
    StepDue(ParkWake),
    Probe,
    ServerMessage,
    PartyNotice,
    PartyIcons,
    Serene,
    QuestLog,
    Chat,
    ChatLines,
    Visibility,
    Combat,
    CombatUnlock,
    Chase,
    TargetMove,
    Npc,
}

impl Next {
    /// A closed diagnostic label, independent of client frames and database errors.
    pub(super) const fn phase(&self) -> &'static str {
        match self {
            Self::Frame(Ok(_)) => "frame",
            Self::Frame(Err(_)) => "frame_error",
            Self::Held(..) => "held",
            Self::StepDue(_) => "step_due",
            Self::Probe => "probe",
            Self::ServerMessage => "server_message",
            Self::PartyNotice => "party_notice",
            Self::PartyIcons => "party_icons",
            Self::Serene => "serene",
            Self::QuestLog => "quest_log",
            Self::Chat => "chat",
            Self::ChatLines => "chat_lines",
            Self::Visibility => "visibility",
            Self::Combat => "combat",
            Self::CombatUnlock => "combat_unlock",
            Self::Chase => "chase",
            Self::TargetMove => "target_move",
            Self::Npc => "npc",
        }
    }
}

pub(super) async fn next<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Next {
    if session
        .admitted
        .continuity
        .combat
        .sent
        .is_some_and(|state| state.in_fight)
    {
        if session.combat_unlock_due.is_none() {
            session.combat_unlock_due = authority
                .combat_unlock_deadline(session.actor, session.admitted.game_session_id)
                .await;
        }
    } else {
        session.combat_unlock_due = None;
    }
    if session
        .combat_unlock_due
        .is_some_and(|due| due <= tokio::time::Instant::now())
    {
        return Next::CombatUnlock;
    }
    next_with_held(stream, authority, session, 0).await
}

pub(super) async fn next_with_held<
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    held_offset: usize,
) -> Next {
    let combat_unlock_due = session.combat_unlock_due;
    // All futures are cancel-safe: the frame reader keeps partial bytes and a dropped
    // interval tick is not consumed. After periodic work, give ready input one turn
    // before timers: a slow refresh can otherwise remain due and starve even probe ACKs.
    // Only one input turn is granted, so flooding cannot starve the probe cadence.
    let held_frame = if session.buffered.is_none() {
        session.held.remove(held_offset)
    } else {
        None
    };
    if let Some((frame, behind_step, received_at)) = held_frame {
        session.input_after_refresh = false;
        Next::Held(frame, behind_step, received_at)
    } else {
        let buffered = session.buffered.as_ref();
        let reading = session.held.len() < MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP;
        let mut step_due = std::pin::pin!(async {
            match buffered {
                Some(step) => step.wait(authority.item_move_holder_root()).await,
                None => std::future::pending().await,
            }
        });
        let mut read = std::pin::pin!(session.frames.next(stream));
        let mut tick = std::pin::pin!(session.cadence.tick());
        let mut server_message =
            std::pin::pin!(authority.server_messages_changed(session.admitted));
        let mut party_icons_changed = std::pin::pin!(async {
            if let Some(updates) = session.party_icon_updates.as_mut()
                && updates.changed().await.is_ok()
            {
                return;
            }
            std::future::pending::<()>().await;
        });
        let party_icons_retry_at = session.party_icons_retry_at;
        let mut party_icons_retry = std::pin::pin!(async {
            match party_icons_retry_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        });
        let mut serene_tick = std::pin::pin!(async {
            match session.serene.as_mut() {
                Some(timer) => timer.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut quest_log_tick = std::pin::pin!(async {
            match session.quest_log_refresh.as_mut() {
                Some(refresh) => refresh.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut chat_tick = std::pin::pin!(async {
            match session.chat_refresh.as_mut() {
                Some(refresh) => refresh.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut chat_relay = std::pin::pin!(async {
            if session
                .selected_capabilities
                .domain_selected(STATE_DOMAIN_CHAT)
                && let Some(wake) = authority.chat_relay_wake(session.admitted.game_session_id)
            {
                wake.notified().await;
            } else {
                std::future::pending().await
            }
        });
        let mut visibility_tick = std::pin::pin!(async {
            match session.visibility_refresh.as_mut() {
                Some(refresh) => refresh.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut party_notice_tick = std::pin::pin!(async {
            match session.party_notice_refresh.as_mut() {
                Some(refresh) => refresh.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut npc_tick = std::pin::pin!(async {
            match session.npc_refresh.as_mut() {
                Some(refresh) => refresh.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut combat_unlock = std::pin::pin!(async {
            match combat_unlock_due {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        });
        let mut combat_tick = std::pin::pin!(async {
            match session.combat_refresh.as_mut() {
                Some(refresh) => refresh.tick().await,
                None => std::future::pending().await,
            }
        });
        let mut chase_tick = std::pin::pin!(async {
            match session.chase_due {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        });
        let mut target_tick = std::pin::pin!(async {
            match session.target_walk.as_ref().map(|walk| walk.due) {
                Some(due) => tokio::time::sleep_until(due).await,
                None => std::future::pending().await,
            }
        });
        let input_after_refresh = session.input_after_refresh;
        let mut input = |context: &mut std::task::Context<'_>| {
            // CHASE-1: one ready client frame is read before a due chase step, so a client
            // step wins over the chase (RANGED-0 §8) and is never paced behind it; after
            // that frame the due chase step runs before the next one.
            let target_ready = target_tick.as_mut().poll(context).is_ready();
            if target_ready && session.chase_yielded {
                return Some(Next::TargetMove);
            }
            let chase_ready = chase_tick.as_mut().poll(context).is_ready();
            if chase_ready && session.chase_yielded {
                return Some(Next::Chase);
            }
            if reading && let std::task::Poll::Ready(read) = read.as_mut().poll(context) {
                session.chase_yielded = chase_ready || target_ready;
                return Some(Next::Frame(read));
            }
            if target_ready {
                return Some(Next::TargetMove);
            }
            if chase_ready {
                return Some(Next::Chase);
            }
            None
        };
        let next = std::future::poll_fn(|context| {
            if combat_unlock.as_mut().poll(context).is_ready() {
                return std::task::Poll::Ready(Next::CombatUnlock);
            }
            // A ready buffered command already owns the next result and may
            // have only its reserved refusal window left.
            if let std::task::Poll::Ready(wake) = step_due.as_mut().poll(context) {
                return std::task::Poll::Ready(Next::StepDue(wake));
            }
            if input_after_refresh && let Some(next) = input(context) {
                return std::task::Poll::Ready(next);
            }
            if tick.as_mut().poll(context).is_ready() {
                return std::task::Poll::Ready(Next::Probe);
            }
            if server_message.as_mut().poll(context).is_ready() {
                return std::task::Poll::Ready(Next::ServerMessage);
            }
            // A refresh (or its following input turn) may outlast the timer's period.
            // Rotate only after selecting a refresh: every continuously ready timer gets
            // a turn within nine refresh selections, even when Serene is always overdue.
            // Probe/server-message priority and the one input turn remain above this ring.
            for offset in 0..PERIODIC_REFRESHES {
                let refresh = (session.next_periodic_refresh + offset) % PERIODIC_REFRESHES;
                let (next, ready) = match refresh {
                    0 => (Next::Serene, serene_tick.as_mut().poll(context).is_ready()),
                    1 => (
                        Next::QuestLog,
                        quest_log_tick.as_mut().poll(context).is_ready(),
                    ),
                    2 => (Next::Chat, chat_tick.as_mut().poll(context).is_ready()),
                    3 => (
                        Next::Visibility,
                        visibility_tick.as_mut().poll(context).is_ready(),
                    ),
                    4 => (Next::Combat, combat_tick.as_mut().poll(context).is_ready()),
                    5 => (Next::Npc, npc_tick.as_mut().poll(context).is_ready()),
                    6 => (
                        Next::PartyIcons,
                        party_icons_changed.as_mut().poll(context).is_ready()
                            || party_icons_retry.as_mut().poll(context).is_ready(),
                    ),
                    7 => (
                        Next::PartyNotice,
                        party_notice_tick.as_mut().poll(context).is_ready(),
                    ),
                    _ => (
                        Next::ChatLines,
                        chat_relay.as_mut().poll(context).is_ready(),
                    ),
                };
                if ready {
                    session.next_periodic_refresh = (refresh + 1) % PERIODIC_REFRESHES;
                    return std::task::Poll::Ready(next);
                }
            }
            if let Some(next) = input(context) {
                return std::task::Poll::Ready(next);
            }
            std::task::Poll::Pending
        })
        .await;
        session.input_after_refresh = matches!(
            next,
            Next::Probe
                | Next::ServerMessage
                | Next::PartyNotice
                | Next::PartyIcons
                | Next::Serene
                | Next::QuestLog
                | Next::Chat
                | Next::ChatLines
                | Next::Visibility
                | Next::Combat
                | Next::CombatUnlock
                | Next::Npc
        );
        next
    }
}

pub(super) fn is_receipt_input(frame: &[u8], generation: u64) -> bool {
    decode_wire_envelope(frame)
        .and_then(|envelope| envelope.client_command(generation))
        .is_ok_and(|command| {
            crate::durability::command_replay::ReceiptKey::covers(command.command_type)
        })
}

pub(super) async fn ready_input<S: AsyncRead + Unpin>(
    stream: &mut S,
    frames: &mut FrameReader,
    held: &mut std::collections::VecDeque<(Vec<u8>, bool, tokio::time::Instant)>,
    held_offset: Option<usize>,
) -> Option<Next> {
    if let Some(offset) = held_offset
        && let Some((frame, behind_step, received_at)) = held.remove(offset)
    {
        return Some(Next::Held(frame, behind_step, received_at));
    }
    if held.len() >= MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP {
        return None;
    }
    match read_ready_frame(stream, frames).await {
        std::task::Poll::Ready(frame) => Some(Next::Frame(frame)),
        std::task::Poll::Pending => None,
    }
}

async fn read_ready_frame(
    stream: &mut (impl AsyncRead + Unpin),
    frames: &mut FrameReader,
) -> std::task::Poll<std::io::Result<Vec<u8>>> {
    let mut read = std::pin::pin!(frames.next(stream));
    // The cancel-safe reader retains partial prefix and body bytes.
    std::future::poll_fn(|cx| std::task::Poll::Ready(read.as_mut().poll(cx))).await
}

/// One nonblocking look ahead when a timer wins. Non-receipt frames keep
/// their normal order and a partial frame stays in the cancel-safe reader.
pub(super) async fn ready_receipt_input(
    stream: &mut (impl AsyncRead + Unpin),
    frames: &mut FrameReader,
    generation: u64,
) -> Option<Vec<u8>> {
    match read_ready_frame(stream, frames).await {
        std::task::Poll::Ready(Ok(frame)) if is_receipt_input(&frame, generation) => Some(frame),
        std::task::Poll::Ready(frame) => {
            frames.put_back(frame);
            None
        }
        std::task::Poll::Pending => None,
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "poll_tests.rs"]
pub(super) mod tests;
