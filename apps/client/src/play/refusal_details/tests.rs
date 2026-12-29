//! Canary `src/utils/tools.cpp:1392-1415,1601` and
//! `data/scripts/actions/doors/key_door.lua:32`: preserve the server's refusal text.
use crate::combat_input::{CombatCommand, CombatReport, PlayCommand};
use crate::input::StepDir;
use crate::play::{PlayLink, PlayView, Stepper, play_channel, run_session};
use oteryn_client_runtime::world_interaction::{Action, Command, Target};
use oteryn_session::refusal_detail::RefusalDetail;
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepDisposition,
    StepOutcome,
};
use std::collections::VecDeque;
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

struct Peer {
    steps: VecDeque<(StepDisposition, Option<RefusalDetail>)>,
    uses: VecDeque<String>,
    detail: Option<RefusalDetail>,
}

impl Stepper for Peer {
    fn feature_selected(&self, capability: u32) -> bool {
        capability == 64
    }

    async fn server_mechanic(
        &mut self,
        command: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) -> Result<oteryn_client_runtime::server_mechanic::ServerMechanicResponse, SessionError> {
        use oteryn_session::target_move::{TargetMoveIntent, decode_target_move_intent};
        let payload = match decode_target_move_intent(&command.payload) {
            Ok(TargetMoveIntent::Stop) => vec![8, 1],
            Ok(TargetMoveIntent::Follow(_)) => vec![8, 2],
            _ => return Err(SessionError::SessionUnusable),
        };
        Ok(
            oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        )
    }

    fn refusal_detail(&self) -> Option<RefusalDetail> {
        self.detail
    }

    async fn step(&mut self, direction: StepDirection) -> Result<StepOutcome, SessionError> {
        assert_eq!(direction, StepDirection::North);
        let (disposition, detail) = self
            .steps
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        self.detail = detail;
        Ok(StepOutcome {
            step_wait_ms: 0,
            command_id: 1,
            status: match disposition {
                StepDisposition::Rejected | StepDisposition::TooEarly => CommandStatus::Rejected,
                StepDisposition::Moved | StepDisposition::Blocked => CommandStatus::Accepted,
            },
            disposition,
            result_server_sequence: 1,
            world_spatial_delta: None,
            world_object_overlay_delta: None,
            gate_message_id: None,
        })
    }

    async fn world_context(&mut self, command: &Command, _: bool) -> Result<String, SessionError> {
        assert_eq!(command.action, Action::Use);
        self.uses.pop_front().ok_or(SessionError::SessionUnusable)
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(Some(LogoutResult::Accepted))
    }
}

async fn rendered(
    view: &mut PlayView,
    link: &PlayLink,
    ready: impl Fn(&PlayView) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            view.tick(link).map_err(|_| "native tick failed")?;
            if ready(view) {
                return Ok::<(), Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

#[test]
fn clhud_step_and_use_driver_present_every_detail_and_clear_success() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            oteryn_client_runtime::ClientRuntime::new()
                .map_err(|error| format!("{error:?}"))?
                .block_on(async {
                    let (link, commands, outbox) = play_channel();
                    let mut steps: VecDeque<_> = RefusalDetail::ALL
                        .into_iter()
                        .map(|detail| (StepDisposition::Blocked, Some(detail)))
                        .collect();
                    steps.push_back((StepDisposition::Moved, None));
                    let mut uses: VecDeque<_> = RefusalDetail::ALL
                        .into_iter()
                        .map(|detail| detail.reference_message().to_owned())
                        .collect();
                    uses.push_back("Use: completed".into());
                    // Opened before the spawn, as `start_play` does: the wait below cannot
                    // pass before the session task has reached its own admission.
                    outbox.begin_exchange_admission();
                    let task = tokio::spawn(run_session(
                        Peer {
                            steps,
                            uses,
                            detail: None,
                        },
                        commands,
                        outbox,
                    ));
                    let mut view = crate::play::tests::view()?;
                    while crate::play::mailbox::lock(&link.mailbox).scope_initialize {
                        tokio::task::yield_now().await;
                    }
                    for detail in RefusalDetail::ALL {
                        link.request(StepDir::North);
                        rendered(&mut view, &link, |view| {
                            view.combat_status().contains(detail.reference_message())
                        })
                        .await?;
                    }
                    link.request(StepDir::North);
                    rendered(&mut view, &link, |view| {
                        !RefusalDetail::ALL
                            .iter()
                            .any(|detail| view.combat_status().contains(detail.reference_message()))
                    })
                    .await?;
                    for expected in RefusalDetail::ALL
                        .into_iter()
                        .map(RefusalDetail::reference_message)
                        .chain(["Use: completed"])
                    {
                        link.commands.send(PlayCommand::WorldContext(Command {
                            target: Target::Item(oteryn_session::ItemHandle::MIN),
                            action: Action::Use,
                            selection: None,
                        }))?;
                        rendered(&mut view, &link, |view| {
                            view.hud_status().contains(expected)
                        })
                        .await?;
                        assert_eq!(link.world_context_feedback().as_deref(), Some(expected));
                    }
                    assert!(!view.hud_status().contains("It is locked."));
                    link.request_logout();
                    tokio::time::timeout(Duration::from_secs(3), task).await??;
                    Ok::<(), Error>(())
                })
                .map_err(|error| format!("{error:?}"))?
        })?
        .join()
        .map_err(|_| "refusal detail driver thread failed")?
}

#[cfg(bevy_shell)]
#[test]
fn native_arrow_displays_step_refusals_without_server_detail() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let cases = [
                    (StepDisposition::Rejected, "Movement refused."),
                    (StepDisposition::TooEarly, "Wait before moving again."),
                    (StepDisposition::Blocked, "The way is blocked."),
                ];
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        steps: cases
                            .into_iter()
                            .flat_map(|(disposition, _)| {
                                let count = if disposition == StepDisposition::TooEarly {
                                    oteryn_session::STEP_RETRY_ATTEMPTS
                                } else {
                                    1
                                };
                                std::iter::repeat_n((disposition, None), count as usize)
                            })
                            .collect(),
                        uses: VecDeque::new(),
                        detail: None,
                    },
                    commands,
                    outbox,
                ));
                let mut view = crate::play::tests::view()?;
                let origin = view.own();
                for (index, (_, expected)) in cases.into_iter().enumerate() {
                    // OTClient lets no step go for 250 ms after a refused one.
                    view.steps.unlock();
                    view.arrow(StepDir::North);
                    rendered(&mut view, &link, |view| {
                        view.step_receipt()
                            .is_some_and(|step| step.reply_count == index as u64 + 1)
                    })
                    .await?;
                    assert_eq!(view.own(), origin);
                    assert_eq!(view.combat_status(), format!("spells 1-4 {expected}"));
                }
                link.request_logout();
                tokio::time::timeout(Duration::from_secs(3), task).await??;
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "step refusal driver thread failed")?
}

#[test]
fn native_steps_replace_stop_and_follow_feedback_in_both_hud_layouts() -> Result<(), Error> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        steps: [
                            (StepDisposition::Blocked, None),
                            (StepDisposition::Moved, None),
                        ]
                        .into(),
                        uses: VecDeque::new(),
                        detail: None,
                    },
                    commands,
                    outbox,
                ));
                let mut view = crate::play::tests::view()?.with_entities(vec![
                    oteryn_session::WorldSpatialEntity {
                        entity: oteryn_session::EntityRef {
                            identity: [3; 16],
                            generation: 1,
                        },
                        kind: oteryn_session::EntityKind::Player,
                        position: oteryn_session::ActorPosition {
                            x: 101,
                            y: 200,
                            floor: 0,
                        },
                        detail: oteryn_session::EntityDetail::Actor {
                            direction: StepDirection::South,
                            appearance_ref: 1,
                            health_percent: 100,
                        },
                        motion: None,
                        display_name: None,
                    },
                ])?;
                tokio::task::yield_now().await;
                let arrow = NormalizedInputEvent::Key {
                    code: KeyCode::ARROW_UP,
                    modifiers: Modifiers::NONE,
                    state: ButtonState::Pressed,
                    repeat: false,
                };
                assert!(!view.target_move_input(&link, &[arrow]));
                view.arrow(StepDir::North);
                rendered(&mut view, &link, |view| {
                    view.combat_status().contains("The way is blocked.")
                })
                .await?;
                assert_eq!(link.movement_feedback(), None);
                assert!(!view.compact_hud_status(None).contains("Movement accepted"));
                assert!(view.hud_status().contains("The way is blocked."));

                view.scene
                    .select_actor(oteryn_renderer::TileCoord::new(101, 200))?;
                assert!(view.target_move_input(
                    &link,
                    &[NormalizedInputEvent::Key {
                        code: KeyCode::new(9)?,
                        modifiers: Modifiers::one(oteryn_input_actions::Modifier::Control),
                        state: ButtonState::Pressed,
                        repeat: false,
                    }]
                ));
                rendered(&mut view, &link, |view| {
                    view.compact_hud_status(None).contains("No route")
                })
                .await?;
                // A repeated arrow routes a step without another Stop.
                let repeat = NormalizedInputEvent::Key {
                    code: KeyCode::ARROW_UP,
                    modifiers: Modifiers::NONE,
                    state: ButtonState::Pressed,
                    repeat: true,
                };
                assert!(!view.target_move_input(&link, &[repeat]));
                // OTClient lets no step go for 250 ms after a refused one.
                view.steps.unlock();
                view.arrow(StepDir::North);
                rendered(&mut view, &link, |view| {
                    !view.combat_status().contains("The way is blocked.")
                })
                .await?;
                assert_eq!(link.movement_feedback(), None);
                assert!(!view.compact_hud_status(None).contains("No route"));
                link.request_logout();
                tokio::time::timeout(Duration::from_secs(3), task).await??;
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "native movement test thread failed")?
}

#[test]
fn cgap_0066_refusal_detail() -> Result<(), Box<dyn std::error::Error>> {
    clhud_step_and_use_driver_present_every_detail_and_clear_success()
        .map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0066-refusal-detail", "supported", &[])
}
