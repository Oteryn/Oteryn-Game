//! Qualification scenario format and state machine. This module requires no renderer.
use serde::{Deserialize, Serialize};

#[cfg(any(test, feature = "test-support", bevy_shell))]
pub mod deeds;
mod driver;
#[cfg(any(test, feature = "test-support", bevy_shell))]
pub mod probe;
#[cfg(any(test, feature = "test-support", bevy_shell))]
pub mod rules;
#[cfg(any(test, feature = "test-support", bevy_shell))]
pub mod survey;
#[cfg(any(test, feature = "test-support"))]
mod tests;
#[cfg(bevy_shell)]
pub mod trace;

#[cfg(any(test, feature = "test-support"))]
use driver::MOVE_DIRECTIONS;
pub use driver::{Driver, Input, MoveReplies, Observation, StepPress, Transition};

/// The diagnostic mode of the desktop client: scenarios, with or without `--no-gui`. Set this to
/// `false` to take it out of the players' builds; a build with `e2e-automation` keeps it.
#[cfg(bevy_shell)]
const DIAGNOSTIC_MODE: bool = true;
#[cfg(bevy_shell)]
pub const ENABLED: bool = DIAGNOSTIC_MODE || cfg!(feature = "e2e-automation");

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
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
pub struct Step {
    pub kind: StepKind,
    pub timeout_seconds: u32,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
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
