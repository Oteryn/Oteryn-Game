//! Explicit walks and FOLLOW share the existing actor step clock and ordinary step owner.
use super::*;
use crate::gameplay_transport::{AutoWalkRoute, AutoWalkTarget};
use oteryn_protocol_oteryn::target_move::{TargetMoveIntent, decode_target_move_intent};
use std::time::Duration;

pub(super) struct PendingWalk {
    target: AutoWalkTarget,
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

pub(super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Dispatch, ServeEnd> {
    if !session
        .target_move_window
        .admit(tokio::time::Instant::now())
    {
        return Ok(reply(3));
    }
    let Ok(intent) = decode_target_move_intent(command.payload) else {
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
                let route = result.ok().flatten();
                if route.is_some() {
                    // Canary FOLLOW clears the attack target; walking uses one Movement clock.
                    let _ = authority
                        .attack_target(actor, id, command.command_id, None)
                        .await;
                }
                if route.is_some()
                    || (disposition == 2 && matches!(target, AutoWalkTarget::Cell(_)))
                {
                    session.target_walk = Some(PendingWalk {
                        target,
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

pub(super) async fn tick<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    let deadline = crate::gameplay_transport::operation_deadline(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
    );
    crate::gameplay_transport::within_operation(
        deadline,
        tick_with_deadline(stream, authority, session),
    )
    .await
    .map_err(|_| {
        crate::gameplay_transport::operator_event("event=target_move_tick_end cause=operation_deadline");
        ServeEnd::Disconnected
    })?
}

async fn tick_with_deadline<S: AsyncRead + AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    session.chase_yielded = false;
    let Some(mut walk) = session.target_walk.take() else {
        return Ok(());
    };
    if walk.route.is_none() {
        crate::gameplay_transport::operator_event(
            "event=target_move_route_end cause=initial_no_route",
        );
        return no_way(stream, session).await;
    }
    let Some(input) = authority
        .enter_input(session.admitted.game_session_id)
        .await
    else {
        crate::gameplay_transport::operator_event(
            "event=target_move_route_end cause=input_unavailable",
        );
        return Ok(());
    };
    let actor = session.actor;
    let id = session.admitted.game_session_id;
    let mut stopped = false;
    let result = tokio::time::timeout(Duration::from_secs(10), async {
        let route = walk.route.as_mut()?;
        if !authority.item_walk_valid(actor, id, route.expected).await {
            crate::gameplay_transport::operator_event(
                "event=target_move_route_end cause=invalid_snapshot",
            );
            return None;
        }
        if matches!(walk.target, AutoWalkTarget::Follow(_)) || route.deferred {
            match authority
                .item_walk_route(actor, id, walk.target.clone())
                .await
            {
                Ok(Some(current)) => *route = current,
                result => {
                    crate::gameplay_transport::operator_event(if result.is_err() {
                        "event=target_move_route_end cause=refresh_refused"
                    } else {
                        "event=target_move_route_end cause=refresh_no_authority"
                    });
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
            } else if matches!(walk.target, AutoWalkTarget::Cell(_)) {
                crate::gameplay_transport::operator_event(
                    "event=target_move_route_end cause=steps_exhausted",
                );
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
            // A target can move during equipment/quest reads. Re-path on the next check;
            // the owner snapshot gate prevented this obsolete step from committing.
            walk.due = tokio::time::Instant::now() + Duration::from_millis(100);
            session.target_walk = Some(walk);
        } else if outcome.disposition != StepDisposition::Moved
            && matches!(walk.target, AutoWalkTarget::Cell(_))
        {
            if walk.retried {
                crate::gameplay_transport::operator_event(
                    "event=target_move_route_end cause=second_step_refused",
                );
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
                    result => {
                        crate::gameplay_transport::operator_event(if result.is_err() {
                            "event=target_move_route_end cause=repath_refused"
                        } else {
                            "event=target_move_route_end cause=repath_no_authority"
                        });
                        stopped = result.is_err();
                    }
                }
            }
        } else if outcome.disposition == StepDisposition::Moved
            && matches!(walk.target, AutoWalkTarget::Cell(_))
        {
            crate::gameplay_transport::operator_event(
                "event=target_move_route_end cause=moved_without_successor",
            );
        }
        Some(outcome)
    })
    .await
    .map_err(|_| command::disconnected("target_move.tick.timeout", "elapsed"))?;
    drop(input);
    if let Some(outcome) = result {
        if outcome.disposition == StepDisposition::Moved {
            authority
                .committed_paced_movement(session.admitted, outcome.moved_to)
                .await;
            if authority
                .pending_activity_switch(session.admitted)
                .await
                .map_err(|_| {
                    crate::gameplay_transport::operator_event(
                        "event=target_move_tick_end cause=activity_switch_read",
                    );
                    ServeEnd::Disconnected
                })?
                .is_some()
            {
                return Ok(());
            }
        }
        effects::step(stream, authority, session, outcome)
            .await
            .inspect_err(|_| {
                crate::gameplay_transport::operator_event(
                    "event=target_move_tick_end cause=step_effect",
                );
            })?;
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
