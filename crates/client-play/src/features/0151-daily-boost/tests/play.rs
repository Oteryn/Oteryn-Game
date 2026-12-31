use oteryn_client_ui::daily_boost::{DailyBoostPanel, Intent, request};
#[test]
fn daily_boost_maps_supported_command() {
    let mut panel = DailyBoostPanel {
        selected: true,
        ..Default::default()
    };
    let command = request(
        &mut panel,
        Intent {
            command: 177,
            payload: Vec::new(),
        },
    );
    assert_eq!(
        command.map(|value| (value.capability, value.kind)),
        Some((151, 177))
    );
}

// CL25J exercises both newly composed command paths through the actual session loop.
#[test]
fn cl25j_feature_commands_cross_the_session_loop()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            use crate::play::{Stepper, play_channel, run_session};
            use oteryn_client_runtime::raw_feature::FeatureCommand;
            use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
            use oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1;
            use oteryn_session::{GatedCommandResult, SessionError};
            struct Features;
            fn result(capability: u32) -> GatedCommandResult {
                GatedCommandResult {
                    command_id: 1,
                    status: oteryn_session::CommandStatus::Accepted,
                    server_sequence: 1,
                    payload: if capability == 151 {
                        let mut payload = 42_u64.to_be_bytes().to_vec();
                        payload.extend([3, b'r', b'a', b't', 4, b'b', b'o', b's', b's']);
                        payload
                    } else {
                        capability.to_be_bytes().to_vec()
                    },
                }
            }
            impl Stepper for Features {
                async fn feature_exchange(
                    &mut self,
                    command: &FeatureCommand,
                    _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
                    progress: &oteryn_session::ExchangeProgress,
                ) -> Result<GatedCommandResult, SessionError> {
                    let reply = self.feature(command).await?;
                    crate::play::tests::tests_audit::fixture_feature_exchange(command, progress, reply)
                }

                async fn step(
                    &mut self,
                    _: oteryn_session::StepDirection,
                ) -> Result<oteryn_session::StepOutcome, SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                async fn serve(&mut self, _: std::time::Duration) -> Result<(), SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
                    Vec::new()
                }
                async fn combat(
                    &mut self,
                    _: crate::combat_input::CombatCommand,
                ) -> Result<crate::combat_input::CombatReport, SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                async fn logout(
                    &mut self,
                ) -> Result<Option<oteryn_session::LogoutResult>, SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                fn feature_selected(&self, capability: u32) -> bool {
                    capability != CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1
                }
                // This fixture provides the catalogue snapshot and opts out of Quick Loot restoration.
                fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
                    (domain == 100).then(Vec::new)
                }
                fn server_mechanic_selected(&self, _: u32) -> bool {
                    true
                }
                async fn feature(
                    &mut self,
                    command: &FeatureCommand,
                ) -> Result<GatedCommandResult, SessionError> {
                    let payload = match command.capability {
                        382 => {
                            assert_eq!(command.kind, 664);
                            assert!(command.payload.is_empty());
                            vec![0]
                        }
                        450 => {
                            assert_eq!(command.kind, 736);
                            assert_eq!(
                                command.payload,
                                oteryn_client_runtime::server_modal::QUERY_WITH_TERMINAL_REPLY
                            );
                            oteryn_client_runtime::server_modal::Reply::None
                                .encode()
                                .map_err(|_| SessionError::SessionUnusable)?
                        }
                        451 => {
                            assert_eq!(command.kind, 741);
                            assert!(command.payload.is_empty());
                            oteryn_client_runtime::personal_map_marks::PersonalMapMarks::default()
                                .encode()
                                .ok_or(SessionError::SessionUnusable)?
                        }
                        _ => return Ok(result(command.capability)),
                    };
                    Ok(GatedCommandResult {
                        payload,
                        ..result(command.capability)
                    })
                }
                async fn server_mechanic(
                    &mut self,
                    command: &ServerMechanicCommand,
                ) -> Result<GatedCommandResult, SessionError> {
                    Ok(result(command.capability))
                }
            }
            let (link, commands, outbox) = play_channel();
            outbox.daily_boost_initialize(true);
            outbox.item_forge_initialize(true);
            use oteryn_input_actions::{
                ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
            };
            assert!(link.daily_boost_input(&[NormalizedInputEvent::Key {
                code: KeyCode::KEY_D,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt).with(Modifier::Shift),
                repeat: false,
            }]));
            link.item_forge_request(vec![2]);
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(run_session(Features, commands, outbox));
            let daily = link.daily_boost_panel();
            assert!(!daily.pending);
            assert_eq!(
                daily
                    .boost
                    .as_ref()
                    .map(|boost| boost.creature_key.as_str()),
                Some("rat")
            );
            assert!(oteryn_client_ui::daily_boost::panel_text(&daily).contains("Reset epoch: 42"));
            let forge = link.item_forge_panel();
            assert!(!forge.pending);
            assert_eq!(forge.response, 152_u32.to_be_bytes());
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })?
        .join()
        .map_err(|_| "CL25J session-loop test thread panicked")?
}

#[test]
fn daily_boost_shell_input_queries_selected_session() {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, _) = crate::play::play_channel();
    let event = NormalizedInputEvent::Key {
        code: KeyCode::KEY_D,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat: false,
    };
    assert!(link.daily_boost_input(std::slice::from_ref(&event)));
    assert!(commands.try_recv().is_err());
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.daily_boost_initialize(true);
    assert!(link.daily_boost_input(std::slice::from_ref(&event)));
    assert!(
        matches!(commands.try_recv(), Ok(crate::combat_input::PlayCommand::Feature(c)) if c.capability == 151 && c.kind == 177 && c.payload.is_empty())
    );
    assert!(link.daily_boost_input(&[event]));
    assert!(commands.try_recv().is_err());
    let mut payload = 42_u64.to_be_bytes().to_vec();
    payload.extend([3, b'r', b'a', b't', 4, b'b', b'o', b's', b's']);
    outbox.daily_boost_result(&oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    });

    #[cfg(bevy_shell)]
    assert!(
        link.take_window_notices()
            .pop_back()
            .is_some_and(|notice| notice.text.contains("Boosted creature: Rat"))
    );
    assert_eq!(
        oteryn_client_ui::daily_boost::panel_text(&link.daily_boost_panel()),
        "Daily spotlight\nReset epoch: 42\nBoosted creature: Rat\nrat\nBoosted boss: Boss\nboss\n"
    );
}

#[test]
fn daily_boost_open_requests_potion_durations_for_the_xp_boost_lines()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{combat_input::PlayCommand, play::play_channel};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut incoming, outbox) = play_channel();
    outbox.daily_boost_initialize(true);
    outbox.potion_durations_initialize(true);
    let code = KeyCode::new(7)?;
    assert!(
        link.daily_boost_input(&[NormalizedInputEvent::Key {
            code,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control)
                .with(Modifier::Alt)
                .with(Modifier::Shift),
            repeat: false,
        }])
    );
    let mut capabilities = Vec::new();
    while let Ok(PlayCommand::Feature(command)) = incoming.try_recv() {
        capabilities.push(command.capability);
    }
    assert_eq!(capabilities, [151, 381]);
    Ok(())
}

#[test]
fn daily_boost_worker_releases_sender_when_owner_drops() {
    use crate::play::{feature_0151_daily_boost::input::window_open, mailbox::lock, play_channel};
    let (link, mut commands, _outbox) = play_channel();
    let shared = link.mailbox.clone();
    let sender = link.commands.clone();
    lock(&shared).daily_boost.open = true;
    assert!(window_open(&lock(&shared)));
    drop(link);
    assert!(!window_open(&lock(&shared)));
    drop(sender);
    assert!(commands.is_closed());
    assert!(commands.try_recv().is_err());
}

#[test]
fn open_daily_boost_refreshes_both_observations_after_refusal() {
    use crate::{combat_input::PlayCommand, play::play_channel};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut incoming, outbox) = play_channel();
    outbox.daily_boost_initialize(true);
    outbox.potion_durations_initialize(true);
    let event = NormalizedInputEvent::Key {
        code: KeyCode::KEY_D,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control)
            .with(Modifier::Alt)
            .with(Modifier::Shift),
        repeat: false,
    };
    assert!(link.daily_boost_input(std::slice::from_ref(&event)));
    while incoming.try_recv().is_ok() {}
    let refused = oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Rejected,
        payload: Vec::new(),
    };
    outbox.daily_boost_result(&refused);
    outbox.potion_durations_result(&refused);
    assert!(link.daily_boost_panel().open);
    assert!(link.daily_boost_input(&[event]));
    let mut capabilities = Vec::new();
    while let Ok(PlayCommand::Feature(command)) = incoming.try_recv() {
        capabilities.push(command.capability);
    }
    assert_eq!(capabilities, [151, 381]);
}
