//! Qualification scenario format and state machine. This module requires no renderer.
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[cfg(any(test, bevy_shell))]
pub(crate) mod survey;
#[cfg(test)]
mod tests;
#[cfg(bevy_shell)]
pub(crate) mod trace;

/// The diagnostic mode of the desktop client: scenarios, with or without `--no-gui`. Set this to
/// `false` to take it out of the players' builds; a build with `e2e-automation` keeps it.
#[cfg(bevy_shell)]
const DIAGNOSTIC_MODE: bool = true;
#[cfg(bevy_shell)]
pub(crate) const ENABLED: bool = DIAGNOSTIC_MODE || cfg!(feature = "e2e-automation");

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StepKind {
    Login,
    SelectCharacter,
    AwaitAdmitted,
    AwaitSnapshot,
    MoveOneTile,
    /// Stays in the world for `timeout_seconds`. Only a session failure ends it early.
    Wait,
    /// Checks windows, combat and motion for `timeout_seconds` and reports each result. A broken
    /// check fails the scenario at its end, not here.
    Survey,
    Logout,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Step {
    pub kind: StepKind,
    pub timeout_seconds: u32,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Scenario {
    steps: Vec<Step>,
}

impl Scenario {
    pub fn parse(source: &str, extension: &str) -> Result<Self, &'static str> {
        let scenario = match extension {
            "json" => serde_json::from_str(source).map_err(|_| "invalid JSON scenario")?,
            "toml" => Self::parse_toml(source)?,
            _ => return Err("scenario must have a .toml or .json extension"),
        };
        // A scenario may stop at any milestone. An empty scenario opens the login dialog.
        // One-tile moves, waits and surveys may repeat, in any mix, between the snapshot and logout.
        let entry = [
            StepKind::Login,
            StepKind::SelectCharacter,
            StepKind::AwaitAdmitted,
            StepKind::AwaitSnapshot,
        ];
        let kinds = scenario
            .steps
            .iter()
            .map(|step| step.kind)
            .collect::<Vec<_>>();
        let ordered = kinds.strip_prefix(&entry).map_or_else(
            || entry.starts_with(&kinds),
            |world| {
                world
                    .strip_suffix(&[StepKind::Logout])
                    .unwrap_or(world)
                    .iter()
                    .all(|kind| {
                        matches!(
                            kind,
                            StepKind::MoveOneTile | StepKind::Wait | StepKind::Survey
                        )
                    })
            },
        );
        if !ordered {
            return Err("scenario steps must follow the login-to-logout order");
        }
        if scenario.steps.iter().any(|step| step.timeout_seconds == 0) {
            return Err("every step needs a positive timeout_seconds");
        }
        Ok(scenario)
    }

    // The scenario TOML format consists of [[steps]] tables with two scalar fields.
    // It also accepts steps = [] for a login-screen smoke run.
    fn parse_toml(source: &str) -> Result<Self, &'static str> {
        let mut tables = Vec::new();
        let mut empty = false;
        for line in source.lines() {
            // Step names contain no '#' or escapes in the scenario format.
            let line = line
                .split_once('#')
                .map_or(line, |(prefix, _)| prefix)
                .trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[steps]]" && !empty {
                tables.push(serde_json::Map::new());
                continue;
            }
            let (key, value) = line.split_once('=').ok_or("expected a scenario field")?;
            let (key, value) = (key.trim(), value.trim());
            if key == "steps" && value == "[]" && tables.is_empty() && !empty {
                empty = true;
                continue;
            }
            let table = tables.last_mut().ok_or("expected a [[steps]] table")?;
            let value = match key {
                "kind" => serde_json::from_str::<StepKind>(value)
                    .and_then(serde_json::to_value)
                    .map_err(|_| "unknown scenario step")?,
                "timeout_seconds" if value.bytes().all(|byte| byte.is_ascii_digit()) => {
                    let seconds = value
                        .parse::<u32>()
                        .map_err(|_| "invalid timeout_seconds")?;
                    if seconds.to_string() != value {
                        return Err("invalid timeout_seconds");
                    }
                    serde_json::Value::from(seconds)
                }
                _ => return Err("unknown or invalid scenario field"),
            };
            if table.insert(key.into(), value).is_some() {
                return Err("duplicate scenario field");
            }
        }
        if empty {
            return Ok(Self { steps: Vec::new() });
        }
        if tables.is_empty() {
            return Err("scenario must declare steps");
        }
        let steps = tables
            .into_iter()
            .map(|table| serde_json::from_value(serde_json::Value::Object(table)))
            .collect::<Result<_, _>>()
            .map_err(|_| "each step needs kind and timeout_seconds")?;
        Ok(Self { steps })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Input {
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
pub(super) const MOVE_DIRECTIONS: u8 = 4;

/// The server's step replies seen by the play view: how many, and whether the latest one was an
/// accepted command that moved the character. Never inferred from local input or prediction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct MoveReplies {
    pub count: u64,
    pub accepted_move: bool,
}

#[derive(Default)]
pub(super) struct Observation {
    pub available: [bool; Input::ALL.len()],
    pub oauth_received: bool,
    pub character_selected: bool,
    pub admitted: bool,
    pub snapshot_committed: bool,
    pub move_replies: MoveReplies,
    pub logged_out: bool,
    pub failure: Option<&'static str>,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum Transition {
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

pub(super) struct Driver {
    scenario: Scenario,
    next: usize,
    start: Instant,
    sent: [bool; Input::ALL.len()],
    move_baseline: Option<u64>,
    moves_sent: u8,
    first_direction: u8,
}

impl Driver {
    pub fn new(scenario: Scenario, now: Instant) -> Self {
        Self {
            scenario,
            next: 0,
            start: now,
            sent: [false; Input::ALL.len()],
            move_baseline: None,
            moves_sent: 0,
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
    pub fn surveying(&self) -> bool {
        let step = self.scenario.steps.get(self.next);
        step.is_some_and(|step| step.kind == StepKind::Survey)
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
            Some(StepKind::Login) => observation.oauth_received && ready(Input::PlayCharacter),
            Some(StepKind::SelectCharacter) => observation.character_selected,
            Some(StepKind::AwaitAdmitted) => observation.admitted,
            Some(StepKind::AwaitSnapshot) => observation.snapshot_committed,
            Some(StepKind::MoveOneTile) => {
                let baseline = *self
                    .move_baseline
                    .get_or_insert(observation.move_replies.count);
                observation.move_replies.count > baseline && observation.move_replies.accepted_move
            }
            Some(StepKind::Wait | StepKind::Survey) => elapsed,
            Some(StepKind::Logout) => observation.logged_out,
        };
        if complete {
            let Some(kind) = kind else {
                return Transition::Finished;
            };
            if kind == StepKind::MoveOneTile {
                self.move_baseline = None;
                self.moves_sent = 0;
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
                if replied < u64::from(self.moves_sent) {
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
        for &input in inputs {
            if ready(input) && !std::mem::replace(&mut self.sent[input as usize], true) {
                return Transition::Activate(input);
            }
        }
        Transition::Wait
    }
}
