//! One pending item command drives a bounded queue on the existing actor pacing clock.
use super::poll::ready_input;
use super::*;
use crate::gameplay_transport::AutoWalkTarget;
use oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
use std::time::Duration;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static PAUSE_ITEM_WALK_AFTER_STEP:
        (
            std::cell::Cell<u8>,
            std::sync::Arc<tokio::sync::Notify>,
            crate::gameplay_transport::session_ingress::SessionCommands,
        );
}

const WALK_USE_RETRY_DELAY: Duration = Duration::from_millis(400);

#[must_use]
pub(super) enum WalkOutcome {
    Arrived,
    Cancelled,
    NoPath,
    InputDenied,
    Unavailable,
    HolderBusy {
        busy: crate::gameplay_transport::HolderBusy,
        paced_or_moved: bool,
    },
}

pub(super) fn too_far(dispatch: &Dispatch) -> bool {
    matches!(
        dispatch,
        Dispatch::Use(UseOutcome {
            disposition: UseDisposition::TooFar,
            ..
        }) | Dispatch::UseItem(OpenDecision::TooFar, _)
            | Dispatch::ItemMove(ItemMoveOutcome::TooFar, _, _)
            | Dispatch::ContainerView(
                oteryn_protocol_oteryn::container_tree::ContainerViewOutcome::TooFar,
                _
            )
    )
}

pub(super) fn target(
    session: &ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Option<AutoWalkTarget> {
    let items = session.item_view.as_ref();
    if command.command_type == oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE {
        return match oteryn_protocol_oteryn::item_rotate::decode(command.payload).ok()? {
            UseTarget::WorldObject(target) => Some(AutoWalkTarget::Object(target)),
            UseTarget::Item(handle) => Some(AutoWalkTarget::Item(
                items?.table().resolve_for_rotate(handle)?,
            )),
            UseTarget::ItemByDefinition(_) => None,
        };
    }
    if command.command_type
        == oteryn_protocol_oteryn::browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT
    {
        return match oteryn_protocol_oteryn::browse_field::decode_browse_field_intent(
            command.payload,
        )
        .ok()?
        {
            oteryn_protocol_oteryn::browse_field::BrowseFieldIntent::Open { position } => {
                Some(AutoWalkTarget::AdjacentCell(position))
            }
            oteryn_protocol_oteryn::browse_field::BrowseFieldIntent::Seek { .. } => None,
        };
    }
    if command.command_type == COMMAND_TYPE_USE_INTENT {
        use oteryn_protocol_oteryn::world_object::MapUseTarget;
        let intent =
            decode_use_intent_target(session.selected_capabilities.as_slice(), command.payload)
                .ok()?;
        if let Some(target) = intent.use_with_map_item {
            return match target {
                MapUseTarget::Item(handle) => Some(AutoWalkTarget::Item(items?.resolve(handle)?)),
                MapUseTarget::Object(target) => Some(AutoWalkTarget::Object(target)),
            };
        }
        return match intent.target {
            UseTarget::WorldObject(target) => Some(AutoWalkTarget::Object(target)),
            UseTarget::Item(handle) => Some(AutoWalkTarget::Item(items?.resolve(handle)?)),
            UseTarget::ItemByDefinition(_) => None,
        };
    }
    if command.command_type == oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT {
        let selection = ItemMoveSelection {
            equip_drop: session
                .selected_capabilities
                .contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
            container_tree: session
                .selected_capabilities
                .contains(CAPABILITY_CONTAINER_TREE_V1),
            world_interaction: session
                .selected_capabilities
                .contains(CAPABILITY_WORLD_INTERACTION_V1),
            manual_sort: session
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1),
        };
        let intent = if session
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1)
        {
            oteryn_protocol_oteryn::item_view::decode_item_move_intent_with_count_for(
                command.payload,
                selection,
            )
            .ok()?
            .0
        } else {
            oteryn_protocol_oteryn::item_view::decode_item_move_intent_for(
                command.payload,
                selection,
            )
            .ok()?
        };
        let items = items?;
        let source = items.resolve(intent.source)?;
        return Some(AutoWalkTarget::Item(
            items.open_corpse_of(&source).unwrap_or(source),
        ));
    }
    None
}

pub(super) async fn walk<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    target: AutoWalkTarget,
    holder_deadline: Option<tokio::time::Instant>,
) -> Result<WalkOutcome, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    // Crystal 201189f8 game.cpp:4222-4238 (USE) and :5036-5044 (browse) store
    // a 400 ms next-walk-action task. Do not race the initial USE's cooldown.
    let delay_retry = command.command_type == COMMAND_TYPE_USE_INTENT
        || command.command_type == oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
        || matches!(&target, AutoWalkTarget::AdjacentCell(_));
    let command_id = command.command_id;
    let mut lookahead = WalkLookahead::default();
    let fresh_deadline = || {
        crate::gameplay_transport::operation_deadline(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        )
    };
    let route_by = holder_deadline.unwrap_or_else(fresh_deadline);
    let input = match crate::gameplay_transport::within_operation(
        route_by,
        authority.enter_input(session.admitted.game_session_id),
    )
    .await
    {
        Ok(Some(input)) => input,
        Ok(None) => return Ok(WalkOutcome::InputDenied),
        Err(_) => return Ok(WalkOutcome::Unavailable),
    };
    let route = crate::gameplay_transport::within_operation(
        route_by,
        authority.item_walk_route(session.actor, session.admitted.game_session_id, target),
    )
    .await;
    drop(input);
    let Ok(route) = route else {
        return Ok(WalkOutcome::Unavailable);
    };
    let mut queue = match route {
        Ok(Some(queue)) => queue,
        Ok(None) => return Ok(WalkOutcome::Cancelled),
        Err(()) => return Ok(WalkOutcome::NoPath),
    };
    session.chase_due = None;
    session.chase_yielded = false;
    authority
        .yield_chase_to_client(session.actor, session.admitted.game_session_id)
        .await;
    let mut paced_or_moved = false;
    while let Some(direction) = queue.steps.pop_front() {
        paced_or_moved |= session
            .pacer
            .wait_until(tokio::time::Instant::now())
            .is_some();
        // A ready client action wins even if this step is already due. Liveness and owner
        // refreshes remain live while waiting; no second command reserves an ingress slot.
        if !wait(stream, authority, session, command_id, &mut lookahead).await? {
            return Ok(WalkOutcome::Cancelled);
        }
        loop {
            if begin_actor_step(
                &mut session.pacer,
                authority,
                session.actor,
                &session.step_holder,
            )
            .await
            .is_some()
            {
                paced_or_moved = true;
                if !wait(stream, authority, session, command_id, &mut lookahead).await? {
                    return Ok(WalkOutcome::Cancelled);
                }
            } else {
                break;
            }
        }
        // A woken command keeps its cutoff until pacing or movement starts a new turn.
        let deadline = holder_deadline
            .filter(|_| !paced_or_moved)
            .unwrap_or_else(fresh_deadline);
        let step = async {
            // Finish the claimed step through record_actor_step even if its budget expired.
            if tokio::time::Instant::now() >= deadline {
                return Err(WalkOutcome::Unavailable);
            }
            let step_input = match crate::gameplay_transport::within_operation(
                deadline,
                authority.enter_input(session.admitted.game_session_id),
            )
            .await
            {
                Ok(Some(input)) => input,
                Ok(None) => return Err(WalkOutcome::InputDenied),
                Err(_) => return Err(WalkOutcome::Unavailable),
            };
            if !Box::pin(authority.command_controller_current(session.admitted)).await {
                return Err(WalkOutcome::Cancelled);
            }
            let step = crate::gameplay_transport::detect_parked_command(authority.item_walk_step(
                session.actor,
                session.admitted.game_session_id,
                queue.expected,
                direction,
                None,
            ))
            .await
            .map_err(|busy| WalkOutcome::HolderBusy {
                busy,
                paced_or_moved,
            })?;
            drop(step_input);
            Ok(step)
        };
        let attempt = crate::durability::with_pass_issuance_deadline(
            deadline,
            crate::durability::with_holder_deadline(deadline, step),
        )
        .await;
        let duration = attempt.as_ref().ok().and_then(|(_, duration, _)| *duration);
        record_actor_step(
            &mut session.pacer,
            authority,
            session.actor,
            &session.step_holder,
            duration,
        )
        .await;
        let (outcome, _, current) = match attempt {
            Ok(step) => step,
            Err(outcome) => return Ok(outcome),
        };
        let disposition = outcome.disposition;
        let moved = disposition == StepDisposition::Moved;
        if moved {
            authority
                .committed_paced_movement(session.admitted, outcome.moved_to)
                .await;
            match authority.pending_activity_switch(session.admitted).await {
                Ok(Some(_)) => {
                    // The moved player must see the queued USE result before the barrier.
                    return Ok(WalkOutcome::Cancelled);
                }
                Ok(None) => {}
                Err(()) => return Ok(WalkOutcome::Unavailable),
            }
        }
        effects::step(stream, authority, session, outcome).await?;
        #[cfg(test)]
        if moved
            && let Ok(Some(release)) = PAUSE_ITEM_WALK_AFTER_STEP.try_with(|(steps, release, _)| {
                let remaining = steps.get();
                steps.set(remaining.saturating_sub(1));
                (remaining == 1).then(|| std::sync::Arc::clone(release))
            })
        {
            release.notified().await;
        }
        let Some(current) = current.filter(|_| moved) else {
            return Ok(if disposition == StepDisposition::Blocked {
                WalkOutcome::NoPath
            } else {
                WalkOutcome::Cancelled
            });
        };
        queue.expected = current;
        paced_or_moved = true;
    }
    if !wait(stream, authority, session, command_id, &mut lookahead).await? {
        return Ok(WalkOutcome::Cancelled);
    }
    if delay_retry
        && !wait_until(
            stream,
            authority,
            session,
            command_id,
            tokio::time::Instant::now() + WALK_USE_RETRY_DELAY,
            &mut lookahead,
        )
        .await?
    {
        return Ok(WalkOutcome::Cancelled);
    }
    Ok(
        if authority
            .item_walk_valid(
                session.actor,
                session.admitted.game_session_id,
                queue.expected,
            )
            .await
            && Box::pin(authority.command_controller_current(session.admitted)).await
        {
            WalkOutcome::Arrived
        } else {
            WalkOutcome::Cancelled
        },
    )
}

#[derive(Default)]
struct WalkLookahead {
    // Checked frames remain at the head of the queue for ordinary ingress.
    held_offset: usize,
    successor_seen: bool,
}

async fn wait<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command_id: u64,
    lookahead: &mut WalkLookahead,
) -> Result<bool, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let due = session
        .pacer
        .wait_until(tokio::time::Instant::now())
        .unwrap_or_else(tokio::time::Instant::now);
    wait_until(stream, authority, session, command_id, due, lookahead).await
}

async fn wait_until<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command_id: u64,
    due: tokio::time::Instant,
    lookahead: &mut WalkLookahead,
) -> Result<bool, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let mut deadline = WaitDeadline::new(due);
    let mut scan_until = None;
    loop {
        let event = if scan_until.is_none() {
            deadline
                .next(poll::next_with_held(
                    stream,
                    authority,
                    session,
                    lookahead.held_offset,
                ))
                .await
        } else {
            None
        };
        let reached_deadline = event.is_none();
        let event = match event {
            Some(event) => event,
            None => {
                // Read the ready prefix in wire order for at most one liveness
                // interval per due turn. Retries and ACKs share that allowance.
                let until = *scan_until
                    .get_or_insert_with(|| tokio::time::Instant::now() + session.policy.interval);
                tokio::task::consume_budget().await;
                let probe_due = std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(session.cadence.poll_tick(cx).is_ready())
                })
                .await;
                if probe_due {
                    let _ = inbound::receive(stream, authority, session, poll::Next::Probe).await?;
                }
                if tokio::time::Instant::now() >= until {
                    return Ok(true);
                }
                // A cooperative yield must not look like a gap in socket input.
                let Some(event) = tokio::task::unconstrained(ready_input(
                    stream,
                    &mut session.frames,
                    &mut session.held,
                    session.buffered.is_none().then_some(lookahead.held_offset),
                ))
                .await
                else {
                    return Ok(true);
                };
                event
            }
        };
        if let poll::Next::Frame(Err(_)) = event {
            return Ok(false);
        }
        if let Some(input) = inbound::receive(stream, authority, session, event).await? {
            // Do not consume another player action on behalf of this pending item command.
            // The normal command decoder handles stop, logout and malformed/stale frames too.
            if let Ok(envelope) = decode_wire_envelope(&input.frame)
                && envelope.connection_generation() == session.generation
                && envelope.message_type() == MessageType::LivenessAck
            {
                let ack = envelope.liveness_ack(session.generation).and_then(|ack| {
                    session
                        .liveness
                        .ack_applied(authority, &session.admitted, ack)
                });
                if let Err(error) = ack {
                    return Err(close(stream, session.admitted, error).await);
                }
                continue;
            }
            let command = decode_wire_envelope(&input.frame)
                .and_then(|envelope| envelope.client_command(session.generation));
            if let Ok(command) = command {
                if super::command::consume_duplicate(stream, authority, session, command).await? {
                    continue;
                }
                // Transport-only fixtures advance the counter at terminalization.
                if command.command_id == command_id {
                    continue;
                }
            }
            let cancels_walk = if !lookahead.successor_seen
                && let Ok(command) = command
                && command_id.checked_add(1) == Some(command.command_id)
            {
                lookahead.successor_seen = true;
                super::command::selected_for_controller(authority, session.admitted, command)
                    .await?
            } else {
                false
            };
            session.held.insert(
                lookahead.held_offset,
                (input.frame, input.arrived_while_buffered, input.received_at),
            );
            lookahead.held_offset += 1;
            if cancels_walk {
                return Ok(false);
            }
            if reached_deadline && lookahead.successor_seen {
                return Ok(true);
            }
        }
        // A combat tick may arm chase; item walks retain the single Movement clock.
        session.chase_due = None;
    }
}

/// Give one ready event priority; once due, even a continuously ready owner cadence yields.
struct WaitDeadline {
    due: tokio::time::Instant,
    yielded: bool,
}

impl WaitDeadline {
    fn new(due: tokio::time::Instant) -> Self {
        Self {
            due,
            yielded: false,
        }
    }

    async fn next<F: std::future::Future>(&mut self, next: F) -> Option<F::Output> {
        let mut next = std::pin::pin!(next);
        let mut timer = std::pin::pin!(tokio::time::sleep_until(self.due));
        let event = std::future::poll_fn(|context| {
            if self.yielded && timer.as_mut().poll(context).is_ready() {
                return std::task::Poll::Ready(None);
            }
            if let std::task::Poll::Ready(event) = next.as_mut().poll(context) {
                return std::task::Poll::Ready(Some(event));
            }
            timer.as_mut().poll(context).map(|()| None)
        })
        .await;
        self.yielded = true;
        event
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "autowalk_tests.rs"]
mod tests;
