use super::{ActorPosition, MAX_WALK_RETRIES, WALK_STALL, WalkState};

pub fn request(state: &mut WalkState, position: ActorPosition) -> Option<ActorPosition> {
    if !state.selected {
        state.feedback = Some(tr!("Server walking unavailable"));
        return None;
    }
    if state.pending {
        return None;
    }
    state.pending = true;
    // The answer of an earlier walk says nothing about this one.
    state.response = None;
    state.feedback = Some(tr!("Walk request pending"));
    state.goal = Some(position);
    state.retries = 0;
    state.blocked = false;
    state.last_progress = None;
    Some(position)
}

/// The slowest step the server reports for the own actor: its last step time and the step
/// forecasts from its position. Zero when no motion is known.
pub fn slowest_step(
    own: Option<&oteryn_client_runtime::WorldSpatialEntity>,
) -> std::time::Duration {
    let slowest = own.and_then(|own| own.motion).map_or(0, |motion| {
        motion
            .prewalk_ms
            .into_iter()
            .fold(motion.step_duration_ms, u32::max)
    });
    std::time::Duration::from_millis(u64::from(slowest))
}

/// Arrival ends the walk; a new own position restarts the stall window. `step_ms` is the step
/// time the server reports for `own`: zero means a relocation, unknown when there is no motion.
pub fn progress(
    state: &mut WalkState,
    own: ActorPosition,
    step_ms: Option<u32>,
    slowest_step: std::time::Duration,
    now: std::time::Instant,
) {
    state.slowest_step = slowest_step;
    // Stairs, holes and teleports leave the clicked route behind; asking again would walk back.
    let displaced = state.last_position.is_some_and(|last| {
        last.floor != own.floor
            || (last != own
                && match step_ms {
                    Some(ms) => ms == 0,
                    // Two merged steps arrive as one update.
                    None => last.x.abs_diff(own.x) > 2 || last.y.abs_diff(own.y) > 2,
                })
    });
    if state.goal == Some(own) || displaced {
        cancel(state);
    } else if state.last_position != Some(own) || state.last_progress.is_none() {
        state.last_progress = Some(now);
        if state.last_position != Some(own) {
            // A walk that advances gets all its retries again for the next obstacle.
            state.retries = 0;
        }
    }
    state.last_position = Some(own);
}

/// "There is no way." during an accepted walk: a step was blocked.
pub fn no_way(state: &mut WalkState) {
    if state.goal.is_some() && !state.pending {
        state.blocked = true;
    }
}

/// User input ends the walk and its re-requests.
pub fn cancel(state: &mut WalkState) {
    if state.goal.take().is_some() {
        // What was said of this walk no longer holds.
        state.feedback = None;
    }
    state.blocked = false;
}

/// Like Tibia Global, a blocked step or a dropped walk asks the server again for a route to the
/// same destination, at most `MAX_WALK_RETRIES` times until the next step; the server's
/// answer decides what follows.
pub fn retry(state: &mut WalkState, now: std::time::Instant) -> Option<ActorPosition> {
    let goal = state.goal?;
    if !state.selected || state.pending {
        return None;
    }
    let stalled = state
        .response
        .is_some_and(|response| response.disposition == Some(super::WalkDisposition::Accepted))
        && state.last_progress.is_some_and(|last| {
            now.saturating_duration_since(last) >= WALK_STALL + state.slowest_step
        });
    if !state.blocked && !stalled {
        return None;
    }
    if state.retries >= MAX_WALK_RETRIES {
        cancel(state);
        state.feedback = Some(tr!("There is no way."));
        return None;
    }
    state.retries += 1;
    state.blocked = false;
    state.pending = true;
    state.last_progress = None;
    state.feedback = Some(tr!("Walk request pending"));
    Some(goal)
}
