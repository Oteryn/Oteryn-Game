//! P15 replay: the server's exercise-training replies applied by the production client reducer.
//!
//! The consumer is `apply` in `apps/client/src/features/0054-training/protocol.rs`; requests are
//! built by the production `command` so the reducer sees the exact kind the app sends.
use super::*;
use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::training::panel_text;
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::{collections::VecDeque, time::Duration};

fn value(expected: &str, key: &str) -> Result<u32, Box<dyn std::error::Error>> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent"))?
        .parse()
        .map_err(Into::into)
}

struct Replies {
    status: GatedCommandResult,
    refused: GatedCommandResult,
    running: GatedCommandResult,
    stopped: GatedCommandResult,
    expected: String,
}

fn fixture_replies() -> Result<Replies, Box<dyn std::error::Error>> {
    let encode = |disposition, revision, charges| {
        adapter::loop_training::encode_training_result(adapter::loop_training::TrainingResult {
            disposition,
            revision,
            pool_seconds: 0,
            charges,
        })
        .map_err(|error| format!("{error:?}"))
    };
    Ok(Replies {
        status: result(CommandStatus::Accepted, &encode(2, 5, 500)?),
        refused: result(CommandStatus::Rejected, &encode(4, 0, 0)?),
        running: result(CommandStatus::Accepted, &encode(1, 6, 500)?),
        stopped: result(CommandStatus::Accepted, &encode(2, 7, 499)?),
        expected: "status_disposition=2\nstatus_charges=500\nrefused_disposition=4\nrunning_disposition=1\nrunning_charges=500\nstopped_disposition=2\nstopped_charges=499\nrestored_charges=499\n".into(),
    })
}

fn captured_result(
    root: &std::path::Path,
    name: &str,
) -> Result<([u8; 16], Vec<u8>, GatedCommandResult), Box<dyn std::error::Error>> {
    let (session, command_id, server_sequence, status, request, payload): (
        [u8; 16],
        u64,
        u64,
        u32,
        Vec<u8>,
        Vec<u8>,
    ) = serde_json::from_slice(&std::fs::read(root.join(name))?)?;
    if command_id == 0 || server_sequence == 0 {
        return Err(format!("invalid captured sequence in {name}").into());
    }
    let status = match status {
        1 => CommandStatus::Accepted,
        2 => CommandStatus::Rejected,
        _ => return Err(format!("unexpected captured command status in {name}").into()),
    };
    Ok((
        session,
        request,
        GatedCommandResult {
            command_id,
            server_sequence,
            status,
            payload,
        },
    ))
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: payload.to_vec(),
    }
}

fn pending() -> Panel {
    let mut panel = Panel {
        selected: true,
        open: true,
        pending: true,
        pending_kind: 67,
        ..Panel::default()
    };
    panel.fields = ["".into(), "7".into(), "9".into()];
    panel
}

fn summary(charges: u32) -> String {
    format!("Remaining charges: {charges}\r\nOffline pool: 0 seconds")
}

#[test]
fn p15_applies_fixture_exercise_training_replies() -> Result<(), Box<dyn std::error::Error>> {
    assert_training_replies(fixture_replies()?)
}

struct CapturedTransport {
    replies: VecDeque<(Vec<u8>, GatedCommandResult)>,
}

impl Stepper for CapturedTransport {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 54
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> Result<GatedCommandResult, SessionError> {
        let (request, reply) = self
            .replies
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        assert_eq!(
            (command.capability, command.kind, &command.payload),
            (54, 67, &request)
        );
        Ok(reply)
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Err(SessionError::SessionUnusable)
    }
}

#[test]
#[ignore = "requires a fresh P15.client live capture"]
fn e2e_p15_replays_exercise_training_replies() -> Result<(), Box<dyn std::error::Error>> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing P15 live capture directory")?;
    let root = std::path::Path::new(&root);
    let mut session = None;
    let mut previous = (0, 0);
    let mut replies = VecDeque::new();
    let mut actions = Vec::new();
    for (file, expected_intent, status, charges, feedback) in [
        (
            "p15-status.json",
            Intent::Status,
            CommandStatus::Accepted,
            0,
            "Exercise training stopped or settled",
        ),
        (
            "p15-refused.json",
            Intent::Start,
            CommandStatus::Rejected,
            0,
            "The server refused the training request",
        ),
        (
            "p15-range-refused.json",
            Intent::Start,
            CommandStatus::Rejected,
            0,
            "The server refused the training request",
        ),
        (
            "p15-protection-refused.json",
            Intent::Start,
            CommandStatus::Rejected,
            0,
            "The server refused the training request",
        ),
        (
            "p15-running.json",
            Intent::Start,
            CommandStatus::Accepted,
            500,
            "Exercise training is running",
        ),
        (
            "p15-stopped.json",
            Intent::Stop,
            CommandStatus::Accepted,
            495,
            "Exercise training stopped or settled",
        ),
        (
            "p15-cooldown-online.json",
            Intent::Start,
            CommandStatus::Rejected,
            495,
            "The server refused the training request",
        ),
        (
            "p15-relogged.json",
            Intent::Status,
            CommandStatus::Accepted,
            0,
            "Exercise training stopped or settled",
        ),
        (
            "p15-cooldown-relog.json",
            Intent::Start,
            CommandStatus::Rejected,
            0,
            "The server refused the training request",
        ),
        (
            "p15-resumed.json",
            Intent::Start,
            CommandStatus::Accepted,
            495,
            "Exercise training is running",
        ),
        (
            "p15-interrupted.json",
            Intent::Status,
            CommandStatus::Accepted,
            495,
            "Exercise training stopped or settled",
        ),
    ] {
        let (id, request, reply) = captured_result(root, file)?;
        assert_ne!(id, [0; 16]);
        if file == "p15-relogged.json" {
            assert_ne!(session.replace(id), Some(id));
            previous = (0, 0);
        }
        assert_eq!(*session.get_or_insert(id), id);
        assert!(reply.command_id > previous.0 && reply.server_sequence > previous.1);
        previous = (reply.command_id, reply.server_sequence);
        assert_eq!(reply.status, status);
        if status == CommandStatus::Rejected {
            assert_eq!(
                adapter::training_result(&reply.payload),
                Some(wire::TrainingResult::REFUSED)
            );
        }
        let intent =
            wire::decode_exercise_training(&request).map_err(|error| format!("{error:?}"))?;
        let actual = match intent {
            wire::ExerciseIntent::Start { .. } => Intent::Start,
            wire::ExerciseIntent::Status => Intent::Status,
            wire::ExerciseIntent::Stop => Intent::Stop,
        };
        assert_eq!(actual, expected_intent);
        actions.push((intent, charges, feedback));
        replies.push_back((request, reply));
    }
    let thread = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(async {
                let (link, incoming, outbox) = play_channel();
                let task =
                    tokio::spawn(run_session(CapturedTransport { replies }, incoming, outbox));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.training_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .map_err(|error| error.to_string())?;
                link.training_open();
                for (intent, charges, feedback) in actions {
                    let intent = match intent {
                        wire::ExerciseIntent::Status => Intent::Status,
                        wire::ExerciseIntent::Stop => Intent::Stop,
                        wire::ExerciseIntent::Start { weapon, dummy } => {
                            link.training_edit(1, weapon.get().to_string());
                            link.training_edit(2, dummy.get().to_string());
                            Intent::Start
                        }
                    };
                    link.training_request(intent);
                    assert!(link.training_panel().pending);
                    tokio::time::timeout(Duration::from_secs(3), async {
                        while link.training_panel().pending {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .map_err(|error| error.to_string())?;
                    let panel = link.training_panel();
                    assert!(panel.open);
                    assert_eq!(panel.charges, Some(charges));
                    assert_eq!(
                        panel_text(&panel),
                        format!("Training\r\n\r\n{}\r\n{feedback}", summary(charges))
                    );
                }
                drop(link);
                tokio::time::timeout(Duration::from_secs(3), task)
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
            })
        })?;
    thread.join().map_err(|_| "P15 client replay panicked")??;
    Ok(())
}

fn assert_training_replies(replies: Replies) -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(replies.status.status, CommandStatus::Accepted);
    assert_eq!(replies.refused.status, CommandStatus::Rejected);
    assert_eq!(replies.running.status, CommandStatus::Accepted);
    assert_eq!(replies.stopped.status, CommandStatus::Accepted);
    assert_eq!(
        adapter::training_result(&replies.refused.payload),
        Some(wire::TrainingResult::REFUSED)
    );
    let panel = pending();
    let start = command(&panel, Intent::Start)?;
    assert_eq!((start.capability, start.kind), (54, 67));
    assert_eq!(start.payload, [8, 1, 16, 7, 24, 9]);
    let status = command(&panel, Intent::Status)?;
    assert_eq!(status.payload, [8, 2]);
    let stop = command(&panel, Intent::Stop)?;
    assert_eq!(stop.payload, [8, 3]);

    // STATUS before any run: stopped, with the durable charges the server reported.
    let status_charges = value(&replies.expected, "status_charges")?;
    assert_eq!(value(&replies.expected, "status_disposition")?, 2);
    let mut stopped_status = panel.clone();
    apply(&mut stopped_status, &status, &replies.status);
    assert_eq!(
        stopped_status.feedback,
        "Exercise training stopped or settled"
    );
    assert_eq!(stopped_status.charges, Some(status_charges));
    assert_eq!(stopped_status.pool_seconds, Some(0));
    assert_eq!(stopped_status.summary, summary(status_charges));

    // Refused START leaves the previously observed state intact.
    assert_eq!(value(&replies.expected, "refused_disposition")?, 4);
    let mut refused = stopped_status.clone();
    refused.pending = true;
    apply(&mut refused, &start, &replies.refused);
    assert!(!refused.pending);
    assert_eq!(refused.feedback, "The server refused the training request");
    assert_eq!(refused.charges, stopped_status.charges);
    assert_eq!(refused.pool_seconds, stopped_status.pool_seconds);
    assert_eq!(refused.summary, stopped_status.summary);

    // START of a carried weapon on an authored dummy: running with the weapon's charges.
    let running_charges = value(&replies.expected, "running_charges")?;
    assert_eq!(value(&replies.expected, "running_disposition")?, 1);
    let mut running = panel.clone();
    apply(&mut running, &start, &replies.running);
    assert_eq!(running.feedback, "Exercise training is running");
    assert_eq!(running.charges, Some(running_charges));
    assert_eq!(running.summary, summary(running_charges));
    assert_eq!(
        panel_text(&running),
        format!(
            "Training\r\n\r\n{}\r\nExercise training is running",
            summary(running_charges)
        )
    );

    // STOP settles the run; the charges never exceed the running count.
    let stopped_charges = value(&replies.expected, "stopped_charges")?;
    assert_eq!(value(&replies.expected, "stopped_disposition")?, 2);
    assert_eq!(Some(stopped_charges), running_charges.checked_sub(1));
    assert_eq!(
        value(&replies.expected, "restored_charges")?,
        stopped_charges
    );
    let mut stopped = running.clone();
    stopped.pending = true;
    apply(&mut stopped, &stop, &replies.stopped);
    assert_eq!(stopped.feedback, "Exercise training stopped or settled");
    assert_eq!(stopped.charges, Some(stopped_charges));
    assert_eq!(stopped.summary, summary(stopped_charges));

    assert_invalid_inputs(panel, running, &start, &replies.running);
    Ok(())
}

fn assert_invalid_inputs(
    panel: Panel,
    running: Panel,
    start: &oteryn_client_runtime::raw_feature::FeatureCommand,
    reply: &GatedCommandResult,
) {
    // Distinguish the pre-state from the captured START so an erroneous apply cannot pass.
    let mut previous = running;
    previous.pending = true;
    previous.charges = Some(499);
    previous.pool_seconds = Some(1);
    previous.summary = "previous training state".into();
    for (code, payload, feedback) in [
        (
            CommandStatus::Rejected,
            reply.payload.as_slice(),
            "The server refused the training request",
        ),
        (
            CommandStatus::Accepted,
            &reply.payload[..reply.payload.len() - 1],
            "Invalid training reply",
        ),
        (CommandStatus::Accepted, &[], "Invalid training reply"),
    ] {
        let mut invalid = previous.clone();
        let mut expected = previous.clone();
        expected.pending = false;
        expected.feedback = feedback.into();
        let mut malformed = reply.clone();
        malformed.status = code;
        malformed.payload = payload.to_vec();
        apply(&mut invalid, start, &malformed);
        assert_eq!(invalid, expected);
    }
    // A reply for another request kind changes nothing.
    let mut other = Panel {
        pending_kind: 66,
        ..panel
    };
    let before = other.clone();
    apply(&mut other, start, reply);
    assert_eq!(other, before);
}
