//! Explicit walks and FOLLOW share the existing actor step clock and ordinary step owner.
use super::*;
use crate::gameplay_transport::{AutoWalkRoute, AutoWalkTarget};
use oteryn_protocol_oteryn::target_move::{TargetMoveIntent, decode_target_move_intent};
use std::time::Duration;

pub(super) struct PendingWalk {
    target: AutoWalkTarget,
    #[cfg(feature = "qualification-cast-evidence")]
    command_id: u64,
    // None queues the terminal notice after the command receipt.
    route: Option<AutoWalkRoute>,
    retried: bool,
    pub(super) due: tokio::time::Instant,
}

impl PendingWalk {
    fn schedule(&mut self, due: tokio::time::Instant) {
        // Target loss must be noticed while a slow step clock is waiting too.
        self.due = if matches!(self.target, AutoWalkTarget::Follow(_)) {
            due.min(tokio::time::Instant::now() + Duration::from_millis(100))
        } else {
            due
        };
    }
}

fn reply(disposition: u8) -> Dispatch {
    Dispatch::Reply(
        if disposition == 3 {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        },
        vec![8, disposition],
    )
}

pub(super) async fn follow_state(
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    payload: &[u8],
) -> Dispatch {
    if !payload.is_empty() {
        return Dispatch::Reply(CommandStatus::Rejected, Vec::new());
    }
    let target = match &session.target_walk {
        Some(PendingWalk {
            target: AutoWalkTarget::Follow(target),
            route: Some(route),
            ..
        }) if authority
            .item_walk_valid(
                session.actor,
                session.admitted.game_session_id,
                route.expected,
            )
            .await =>
        {
            Some(target)
        }
        _ => None,
    };
    match oteryn_protocol_oteryn::attack::encode_attack_target_intent(target) {
        Ok(bytes) => Dispatch::Reply(CommandStatus::Accepted, bytes),
        Err(_) => Dispatch::Reply(CommandStatus::Rejected, Vec::new()),
    }
}

#[cfg(feature = "qualification-cast-evidence")]
fn trace_refusal(session: &ServeState, command_id: u64, reason: &str) {
    operator_event(&format!(
        "event=qualification_target_command_refused session={} command_id={command_id} server_sequence={} reason={reason} retained_walk={}",
        super::super::super::format_connection_trace(*session.admitted.game_session_id.as_bytes()),
        session.sequence,
        session.target_walk.is_some(),
    ));
}

pub(super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Dispatch, ServeEnd> {
    if !session
        .target_move_window
        .admit(tokio::time::Instant::now())
    {
        #[cfg(feature = "qualification-cast-evidence")]
        trace_refusal(session, command.command_id, "intent_window");
        return Ok(reply(3));
    }
    let Ok(intent) = decode_target_move_intent(command.payload) else {
        #[cfg(feature = "qualification-cast-evidence")]
        trace_refusal(session, command.command_id, "invalid_intent");
        return Ok(reply(3));
    };
    session.target_walk = None;
    session.chase_due = None;
    session.chase_yielded = false;
    let actor = session.actor;
    let id = session.admitted.game_session_id;
    let reply = tokio::time::timeout(Duration::from_secs(10), async {
        authority.yield_chase_to_client(actor, id).await;
        match intent {
            TargetMoveIntent::Turn(direction) => {
                reply(if authority.turn_actor(actor, id, direction).await {
                    1
                } else {
                    3
                })
            }
            TargetMoveIntent::Stop => {
                let valid = authority.turn_actor_valid(actor, id).await;
                reply(if valid { 1 } else { 3 })
            }
            intent => {
                let target = match intent {
                    TargetMoveIntent::Walk(cell) => AutoWalkTarget::Cell(cell),
                    TargetMoveIntent::Follow(target) => AutoWalkTarget::Follow(target),
                    TargetMoveIntent::Stop | TargetMoveIntent::Turn(_) => unreachable!(),
                };
                let result = authority.item_walk_route(actor, id, target.clone()).await;
                let disposition = match &result {
                    Ok(Some(_)) => 1,
                    Ok(None) => 3,
                    Err(()) => 2,
                };
                #[cfg(feature = "qualification-cast-evidence")]
                if disposition == 3 {
                    trace_refusal(session, command.command_id, "route_rejected");
                }
                let route = result.ok().flatten();
                if route.is_some() && matches!(target, AutoWalkTarget::Follow(_)) {
                    // Canary FOLLOW clears the attack target; a walk to a cell keeps it (Crystal
                    // `Game::playerAutoWalk`). Walking uses one Movement clock.
                    let _ = authority
                        .attack_target(actor, id, command.command_id, None)
                        .await;
                }
                if route.is_some()
                    || (disposition == 2 && matches!(target, AutoWalkTarget::Cell(_)))
                {
                    session.target_walk = Some(PendingWalk {
                        target,
                        #[cfg(feature = "qualification-cast-evidence")]
                        command_id: command.command_id,
                        route,
                        retried: false,
                        due: tokio::time::Instant::now(),
                    });
                }
                reply(disposition)
            }
        }
    })
    .await
    .map_err(|_| command::disconnected("target_move.route.timeout", "elapsed"))?;
    Ok(reply)
}

#[cfg(feature = "qualification-cast-evidence")]
fn qualification_replan(id: GameSessionId, command_id: u64, sequence: u64, reason: &str) {
    operator_event(&replan_event(*id.as_bytes(), command_id, sequence, reason));
}

#[cfg(any(test, feature = "qualification-cast-evidence"))]
fn replan_event(session: [u8; 16], command_id: u64, sequence: u64, reason: &str) -> String {
    format!(
        "event=qualification_target_replan session={} command_id={command_id} server_sequence={sequence} reason={reason}",
        super::super::super::format_connection_trace(session)
    )
}

#[test]
fn replan_evidence_keeps_original_command_and_current_sequence() {
    let line = replan_event([5; 16], 12, 78, "deferred_route");
    assert!(line.starts_with("event=qualification_target_replan session="));
    assert!(line.ends_with(" command_id=12 server_sequence=78 reason=deferred_route"));
}

pub(super) async fn tick<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    session.chase_yielded = false;
    let Some(mut walk) = session.target_walk.take() else {
        return Ok(());
    };
    if walk.route.is_none() {
        return no_way(stream, session).await;
    }
    let Some(input) = authority
        .enter_input(session.admitted.game_session_id)
        .await
    else {
        return Ok(());
    };
    let actor = session.actor;
    let id = session.admitted.game_session_id;
    let mut stopped = false;
    // The window bounds the holder waits, not the connection: a step that met a busy store is
    // parked and repeated, so a slow store never ends the session.
    let deadline = crate::gameplay_transport::operation_deadline(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
    );
    let walked = tokio::time::timeout(Duration::from_secs(10), async {
        let route = walk.route.as_mut()?;
        if !authority.item_walk_valid(actor, id, route.expected).await {
            return None;
        }
        if matches!(walk.target, AutoWalkTarget::Follow(_)) || route.deferred {
            #[cfg(feature = "qualification-cast-evidence")]
            if route.deferred {
                qualification_replan(id, walk.command_id, session.sequence, "deferred_route");
            }
            match authority
                .item_walk_route(actor, id, walk.target.clone())
                .await
            {
                Ok(Some(current)) => *route = current,
                result => {
                    stopped = result.is_err() && matches!(walk.target, AutoWalkTarget::Cell(_));
                    return None;
                }
            }
        }
        let now = tokio::time::Instant::now();
        if route.deferred || route.steps.is_empty() {
            if matches!(walk.target, AutoWalkTarget::Follow(_)) || route.deferred {
                walk.due = now + Duration::from_millis(100);
                session.target_walk = Some(walk);
            }
            return None;
        }
        if let Some(due) = session.pacer.wait_until(now) {
            walk.schedule(due);
            session.target_walk = Some(walk);
            return None;
        }
        if let Some(due) =
            begin_actor_step(&mut session.pacer, authority, actor, &session.step_holder).await
        {
            walk.schedule(due);
            session.target_walk = Some(walk);
            return None;
        }
        let direction = route.steps.pop_front()?;
        let (outcome, duration, current) = match crate::gameplay_transport::detect_parked_command(
            authority.item_walk_step(actor, id, route.expected, direction, route.follow),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => {
                record_actor_step(
                    &mut session.pacer,
                    authority,
                    actor,
                    &session.step_holder,
                    None,
                )
                .await;
                route.steps.push_front(direction);
                walk.due =
                    tokio::time::Instant::now() + crate::gameplay_transport::HOLDER_RETRY_FLOOR;
                session.target_walk = Some(walk);
                return None;
            }
        };
        #[cfg(feature = "qualification-cast-evidence")]
        if outcome.disposition != StepDisposition::Moved {
            let target = match walk.target {
                AutoWalkTarget::Cell(_) => "autowalk",
                AutoWalkTarget::Follow(_) => "follow",
                AutoWalkTarget::AdjacentCell(_) => "adjacent_cell",
                AutoWalkTarget::Item(_) => "item",
                AutoWalkTarget::Object(_) => "object",
            };
            let at = route.expected.position();
            operator_event(&format!(
                "event=qualification_target_step_refused session={} command_id={} server_sequence={} target={target} direction={direction:?} from_x={} from_y={} floor={} disposition={:?}",
                super::super::super::format_connection_trace(*id.as_bytes()),
                walk.command_id,
                session.sequence,
                at.x,
                at.y,
                at.floor,
                outcome.disposition,
            ));
        }
        let pace_from = if matches!(walk.target, AutoWalkTarget::Cell(_))
            && current.is_some()
            && !route.steps.is_empty()
        {
            // Keep successive cell steps on the deadline that armed this step.
            walk.due
        } else {
            tokio::time::Instant::now()
        };
        session.pacer.record(pace_from, duration);
        authority
            .record_actor_step_deadline(
                actor,
                &session.step_holder,
                duration.and(session.pacer.next_due()),
            )
            .await;
        if let Some(current) = current.filter(|_| outcome.disposition == StepDisposition::Moved) {
            route.expected = current;
            let now = tokio::time::Instant::now();
            walk.schedule(session.pacer.wait_until(now).unwrap_or(now));
            session.target_walk = Some(walk);
        } else if matches!(walk.target, AutoWalkTarget::Follow(_)) {
            #[cfg(feature = "qualification-cast-evidence")]
            if outcome.disposition == StepDisposition::Moved {
                qualification_replan(
                    id,
                    walk.command_id,
                    session.sequence,
                    "missing_follow_continuation",
                );
            }
            // A target can move during equipment/quest reads. Re-path on the next check;
            // the owner snapshot gate prevented this obsolete step from committing.
            walk.due = tokio::time::Instant::now() + Duration::from_millis(100);
            session.target_walk = Some(walk);
        } else if outcome.disposition != StepDisposition::Moved
            && matches!(walk.target, AutoWalkTarget::Cell(_))
        {
            if walk.retried {
                stopped = true;
            } else {
                walk.retried = true;
                // The route owner reads the actor's current fenced position, rather than
                // continuing with the refused step's expected snapshot.
                match authority
                    .item_walk_route(actor, id, walk.target.clone())
                    .await
                {
                    Ok(Some(current)) => {
                        walk.route = Some(current);
                        let now = tokio::time::Instant::now();
                        walk.schedule(session.pacer.wait_until(now).unwrap_or(now));
                        session.target_walk = Some(walk);
                    }
                    result => stopped = result.is_err(),
                }
            }
        }
        Some(outcome)
    });
    let result = crate::durability::with_holder_deadline(deadline, walked)
        .await
        .map_err(|_| command::disconnected("target_move.tick.timeout", "elapsed"))?;
    drop(input);
    // The answer has its own window: the step may have used all of the first one.
    let deadline = crate::gameplay_transport::operation_deadline(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
    );
    crate::gameplay_transport::within_operation(
        deadline,
        publish_tick(stream, authority, session, result, stopped),
    )
    .await
    .map_err(|_| command::disconnected("target_move.tick.publish_timeout", "elapsed"))?
}

async fn publish_tick<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    result: Option<StepOutcome>,
    stopped: bool,
) -> Result<(), ServeEnd> {
    if let Some(outcome) = result {
        if outcome.disposition == StepDisposition::Moved {
            authority
                .committed_paced_movement(session.admitted, outcome.moved_to)
                .await;
            if authority
                .pending_activity_switch(session.admitted)
                .await
                .map_err(|_| ServeEnd::Disconnected)?
                .is_some()
            {
                return Ok(());
            }
        }
        effects::step(stream, authority, session, outcome).await?;
    }
    if stopped {
        no_way(stream, session).await?;
    }
    Ok(())
}

async fn no_way<S: AsyncWrite + Unpin>(
    stream: &mut S,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    tutorial_notices_transport::emit_notice(
        stream,
        &mut session.admitted,
        &mut session.sequence,
        &oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
            "There is no way.".into(),
        ),
    )
    .await
    .ok_or_else(|| command::disconnected("target_move.no_way.emit_notice", "none"))
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
