//! Walks a scenario step by step from what the client observes.
#[cfg(bevy_shell)]
use super::Step;
use super::{Scenario, StepKind};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    OpenLogin,
    SubmitLogin,
    ChooseRoute,
    PlayCharacter,
    RequestLogout,
    ConfirmLogout,
}

impl Input {
    pub const ALL: [Self; 6] = [
        Self::OpenLogin,
        Self::SubmitLogin,
        Self::ChooseRoute,
        Self::PlayCharacter,
        Self::RequestLogout,
        Self::ConfirmLogout,
    ];
}

/// Directions tried in turn (north, east, south, west) until the server accepts one move. Each
/// later move step starts one direction further, so four of them walk a small loop.
pub(crate) const MOVE_DIRECTIONS: u8 = 4;

/// How long a survey may outlive its time to put a taken-off item back on. It covers both server
/// answers that the survey waits for.
pub(crate) const RESTORE_GRACE: Duration = Duration::from_secs(15);

/// The server's step replies seen by the play view: how many, and whether the latest one was an
/// accepted command that moved the character. Never inferred from local input or prediction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MoveReplies {
    pub count: u64,
    pub accepted_move: bool,
}

#[derive(Default)]
pub struct Observation {
    pub available: [bool; Input::ALL.len()],
    pub oauth_received: bool,
    pub character_selected: bool,
    pub admitted: bool,
    pub snapshot_committed: bool,
    pub move_replies: MoveReplies,
    pub logged_out: bool,
    /// The survey went through all its checks.
    pub surveyed: bool,
    /// The survey took an item off and the server has not confirmed it back on.
    pub restoring: bool,
    pub failure: Option<&'static str>,
}

/// How long the logout step waits for the end of the session before it asks again.
const LOGOUT_RETRY: Duration = Duration::from_secs(3);

#[derive(Debug, Eq, PartialEq)]
pub enum Transition {
    Wait,
    Activate(Input),
    /// Send one step in direction `0..MOVE_DIRECTIONS`.
    Move(u8),
    StepOk {
        index: usize,
        kind: StepKind,
    },
    Failed {
        index: usize,
        kind: Option<StepKind>,
        reason: &'static str,
    },
    Finished,
}

/// What the play view does with one pressed direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPress {
    Sent,
    /// The client sees a wall or a creature there and sends nothing.
    Blocked,
    /// A lock, a turn or the death window loses the press; it has to be repeated.
    Held,
}

pub struct Driver {
    scenario: Scenario,
    next: usize,
    start: Instant,
    sent: [bool; Input::ALL.len()],
    /// When the last control was pressed.
    pressed: Option<Instant>,
    move_baseline: Option<u64>,
    moves_sent: u8,
    /// Of those, the ones that the client itself dropped at a wall: no reply comes for them.
    moves_blocked: u8,
    first_direction: u8,
}

impl Driver {
    pub fn new(scenario: Scenario, now: Instant) -> Self {
        Self {
            scenario,
            next: 0,
            start: now,
            sent: [false; Input::ALL.len()],
            pressed: None,
            move_baseline: None,
            moves_sent: 0,
            moves_blocked: 0,
            first_direction: 0,
        }
    }

    /// Only the logout, for a run that failed with the character in the world.
    #[cfg(bevy_shell)]
    pub fn logout(now: Instant) -> Self {
        let step = Step {
            kind: StepKind::Logout,
            timeout_seconds: 30,
        };
        Self::new(Scenario { steps: vec![step] }, now)
    }

    #[cfg(bevy_shell)]
    pub fn logging_out(&self) -> bool {
        let step = self.scenario.steps.get(self.next);
        step.is_some_and(|step| step.kind == StepKind::Logout)
    }

    #[cfg(bevy_shell)]
    pub fn surveying(&self) -> bool {
        let step = self.scenario.steps.get(self.next);
        step.is_some_and(|step| step.kind == StepKind::Survey)
    }

    /// What became of the last [`Transition::Move`]; only a sent step gets a server reply.
    pub fn moved(&mut self, press: StepPress) {
        match press {
            StepPress::Sent => {}
            StepPress::Blocked => self.moves_blocked = self.moves_blocked.saturating_add(1),
            StepPress::Held => self.moves_sent = self.moves_sent.saturating_sub(1),
        }
    }

    pub fn advance(&mut self, now: Instant, observation: &Observation) -> Transition {
        let step = self.scenario.steps.get(self.next);
        let kind = step.map(|step| step.kind);
        let index = self.next + 1;
        if kind.is_none() && self.next > 0 {
            return Transition::Finished;
        }
        let budget = Duration::from_secs(step.map_or(30, |step| u64::from(step.timeout_seconds)));
        let elapsed = now.saturating_duration_since(self.start) >= budget;
        let failure = observation.failure.or_else(|| {
            let timed = matches!(kind, Some(StepKind::Wait | StepKind::Survey));
            let stripped = observation.restoring
                && kind == Some(StepKind::Survey)
                && now.saturating_duration_since(self.start) >= budget + RESTORE_GRACE;
            if stripped {
                return Some("item_not_put_back");
            }
            (elapsed && !timed).then_some("timeout")
        });
        if let Some(reason) = failure {
            return Transition::Failed {
                index,
                kind,
                reason,
            };
        }
        let ready = |input: Input| observation.available[input as usize];
        let complete = match kind {
            None => ready(Input::SubmitLogin),
            // Quick login enters with the saved character, so its picker never opens.
            Some(StepKind::Login) => {
                observation.oauth_received
                    && (ready(Input::PlayCharacter) || observation.character_selected)
            }
            Some(StepKind::SelectCharacter) => observation.character_selected,
            Some(StepKind::AwaitAdmitted) => observation.admitted,
            Some(StepKind::AwaitSnapshot) => observation.snapshot_committed,
            Some(StepKind::MoveOneTile) => {
                let baseline = *self
                    .move_baseline
                    .get_or_insert(observation.move_replies.count);
                observation.move_replies.count > baseline && observation.move_replies.accepted_move
            }
            Some(StepKind::Wait) => elapsed,
            Some(StepKind::Survey) => observation.surveyed || (elapsed && !observation.restoring),
            Some(StepKind::Logout) => observation.logged_out,
        };
        if complete {
            let Some(kind) = kind else {
                return Transition::Finished;
            };
            if kind == StepKind::MoveOneTile {
                self.move_baseline = None;
                self.moves_sent = 0;
                self.moves_blocked = 0;
                self.first_direction = (self.first_direction + 1) % MOVE_DIRECTIONS;
            }
            self.next += 1;
            self.start = now;
            return Transition::StepOk { index, kind };
        }
        let inputs: &[Input] = match kind {
            None => &[Input::OpenLogin],
            Some(StepKind::Login) => &[Input::ChooseRoute, Input::SubmitLogin, Input::OpenLogin],
            Some(StepKind::SelectCharacter) => &[Input::PlayCharacter],
            Some(StepKind::Logout) => &[Input::ConfirmLogout, Input::RequestLogout],
            Some(
                StepKind::AwaitAdmitted
                | StepKind::AwaitSnapshot
                | StepKind::Wait
                | StepKind::Survey,
            ) => {
                return Transition::Wait;
            }
            Some(StepKind::MoveOneTile) => {
                // One step at a time: the next direction goes only after the server answered.
                let replied = observation
                    .move_replies
                    .count
                    .saturating_sub(self.move_baseline.unwrap_or_default());
                if replied < u64::from(self.moves_sent.saturating_sub(self.moves_blocked)) {
                    return Transition::Wait;
                }
                if self.moves_sent >= MOVE_DIRECTIONS {
                    return Transition::Failed {
                        index,
                        kind,
                        reason: "move_not_accepted",
                    };
                }
                let direction = (self.first_direction + self.moves_sent) % MOVE_DIRECTIONS;
                self.moves_sent += 1;
                return Transition::Move(direction);
            }
        };
        if kind == Some(StepKind::Logout)
            && self
                .pressed
                .is_some_and(|last| now.saturating_duration_since(last) >= LOGOUT_RETRY)
        {
            // The server refuses a logout in a fight or while it is busy, and the question can
            // close unanswered: the player presses the button again.
            for &input in inputs {
                self.sent[input as usize] = false;
            }
        }
        for &input in inputs {
            if ready(input) && !std::mem::replace(&mut self.sent[input as usize], true) {
                self.pressed = Some(now);
                return Transition::Activate(input);
            }
        }
        Transition::Wait
    }
}
