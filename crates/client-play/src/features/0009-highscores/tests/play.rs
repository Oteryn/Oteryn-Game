use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel, run_session};
use oteryn_client_runtime::{
    ClientRuntime,
    highscores::wire,
    server_mechanic::{ServerMechanicCommand, ServerMechanicResponse},
};
use oteryn_client_ui::highscores::{self, Action};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::{Duration, Instant};

#[derive(Default)]
struct HighscoresPeer {
    catalogue: bool,
    battleye: bool,
    commands: std::sync::Arc<std::sync::Mutex<Vec<u32>>>,
}
impl Stepper for HighscoresPeer {
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        let reply = self
            .server_mechanic(
                &oteryn_client_runtime::server_mechanic::ServerMechanicCommand {
                    capability: command.capability,
                    command_type: command.kind,
                    payload: command.payload.clone(),
                },
            )
            .await?;
        crate::play::tests::tests_audit::fixture_feature_exchange(command, progress, reply)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        vec![]
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn feature_selected(&self, capability: u32) -> bool {
        match capability {
            507 => self.catalogue,
            583 => self.battleye,
            _ => false,
        }
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 9
    }
    async fn server_mechanic(
        &mut self,
        command: &ServerMechanicCommand,
    ) -> Result<ServerMechanicResponse, SessionError> {
        self.commands
            .lock()
            .map_err(|_| SessionError::SessionUnusable)?
            .push(command.command_type);
        if command.command_type == 6329 {
            use oteryn_client_runtime::highscores::catalogue::{
                self, BattlEyeEntry, BattlEyeStatus, Entry, WorldType,
            };
            assert!(self.battleye);
            assert_eq!(command.capability, 583);
            assert!(command.payload.is_empty());
            return Ok(ServerMechanicResponse {
                command_id: 1,
                server_sequence: 2,
                status: CommandStatus::Accepted,
                payload: catalogue::encode_battleye_catalogue(&[BattlEyeEntry {
                    entry: Entry {
                        world: wire::WorldId::decode(&[
                            1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1,
                        ])
                        .map_err(|_| SessionError::SessionUnusable)?,
                        world_type: WorldType::Optional,
                    },
                    battleye: BattlEyeStatus::ProtectedSinceLaunch,
                }])
                .map_err(|_| SessionError::SessionUnusable)?,
            });
        }
        let query = if self.catalogue {
            use oteryn_client_runtime::highscores::catalogue::{self, Entry, WorldType};
            assert_eq!(command.capability, 507);
            if command.command_type == 6244 {
                assert!(command.payload.is_empty());
                return Ok(ServerMechanicResponse {
                    command_id: 1,
                    server_sequence: 2,
                    status: CommandStatus::Accepted,
                    payload: catalogue::encode_catalogue(&[Entry {
                        world: wire::WorldId::decode(&[
                            1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1,
                        ])
                        .map_err(|_| SessionError::SessionUnusable)?,
                        world_type: WorldType::Optional,
                    }])
                    .map_err(|_| SessionError::SessionUnusable)?,
                });
            }
            assert_eq!(command.command_type, 6245);
            assert_eq!(command.payload, [0, 0x08, 1, 0x18, 1, 0x30, 1, 0x38, 1]);
            let (query, kind) = catalogue::decode_query(&command.payload)
                .map_err(|_| SessionError::SessionUnusable)?;
            assert_eq!(kind, None);
            query
        } else {
            assert_eq!((command.capability, command.command_type), (9, 14));
            wire::decode_highscores_query(&command.payload)
                .map_err(|_| SessionError::SessionUnusable)?
        };
        let result = wire::HighscoresResult {
            world: query.details.then_some(
                query.world.unwrap_or(
                    wire::WorldId::decode(&[
                        1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1,
                    ])
                    .map_err(|_| SessionError::SessionUnusable)?,
                ),
            ),
            total_pages: None,
            own_page: (query.world.is_none() && query.details).then_some(2),
            category: query.category,
            snapshot_id: 4,
            computed_at: 123,
            page: query.page,
            has_more: false,
            rows: vec![wire::HighscoreRow {
                rank: if query.world.is_none() && query.page == 2 {
                    1500
                } else {
                    7
                },
                name: if query.world.is_none() && query.page == 2 {
                    "Me"
                } else {
                    "Ada Knight"
                }
                .into(),
                vocation: "knight".into(),
                level: 90,
                value: if query.world.is_none() && query.page == 2 {
                    100
                } else {
                    123456
                },
            }],
            own_row: query.world.is_none().then_some(wire::HighscoreRow {
                rank: 1500,
                name: "Me".into(),
                vocation: "knight".into(),
                level: 90,
                value: 100,
            }),
        };
        Ok(ServerMechanicResponse {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: wire::encode_highscores_result(&result)
                .map_err(|_| SessionError::SessionUnusable)?,
        })
    }
}

#[test]
fn highscores_open_during_admission_sends_refresh_when_ready() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    outbox.begin_exchange_admission();
    outbox.highscores_initialize(true, true, true);
    assert!(link.highscores_panel().selected);
    let open = NormalizedInputEvent::Key {
        code: KeyCode::new(11).map_err(|error| error.to_string())?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    assert!(link.highscores_input(&[open]));
    assert!(commands.try_recv().is_err());

    outbox.scope_initialized();
    let marker = commands.try_recv().map_err(|error| error.to_string())?;
    let refresh = outbox
        .fixture_feature_command(marker)
        .ok_or("missing highscores refresh after admission")?;
    assert_eq!(refresh.capability, wire::CAPABILITY_HIGHSCORES_V1);
    assert_eq!(refresh.kind, wire::COMMAND_TYPE_HIGHSCORES_QUERY_V1);
    Ok(())
}

#[test]
fn shell_input_queries_live_highscores_and_projects_reply() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(scenario)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "highscores scenario panicked".to_string())?
}
fn scenario() -> Result<(), String> {
    scenario_category(2)
}
fn scenario_category(category: u32) -> Result<(), String> {
    let (link, commands, outbox) = play_channel();
    let runtime = ClientRuntime::new().map_err(|e| e.to_string())?;
    runtime
        .spawn(run_session(HighscoresPeer::default(), commands, outbox))
        .map_err(|e| e.to_string())?;
    let wait = |done: &dyn Fn() -> bool| -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            if Instant::now() >= deadline {
                return Err("highscores scenario deadline".into());
            }
            std::thread::yield_now();
        }
        Ok(())
    };
    wait(&|| {
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.highscores.selected && !mailbox.scope_initialize
    })?;
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(11).map_err(|e| e.to_string())?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    assert!(link.highscores_input(&[event]));
    wait(&|| link.highscores_panel().reply.is_some())?;
    assert!(link.highscores_panel().open);
    let text = highscores::panel_text(&link.highscores_panel());
    assert!(text.contains("Ada Knight") && text.contains("123456"));
    link.highscores_request(Action::Filter {
        category,
        vocation: 1,
    });
    wait(&|| {
        link.highscores_panel()
            .reply
            .as_ref()
            .is_some_and(|r| r.category == category)
    })?;
    if category == 14 {
        let text = highscores::panel_text(&link.highscores_panel());
        assert!(text.contains("Tibiadrome lifetime") && text.contains("123456"));
    }
    link.highscores_request(Action::ShowMe);
    wait(&|| {
        link.highscores_panel()
            .reply
            .as_ref()
            .is_some_and(|r| r.page == 2)
    })?;
    assert_eq!(
        link.highscores_panel()
            .reply
            .as_ref()
            .map(|r| r.snapshot_id),
        Some(4)
    );
    assert!(link.highscores_panel().reply.as_ref().is_some_and(|reply| {
        reply
            .rows
            .iter()
            .any(|row| row.name == "Me" && row.rank == 1500)
    }));
    let other = highscores::parse_world("5a020304-0506-7008-800a-0b0c0d0e0f5a")
        .flatten()
        .ok_or("foreign world")?;
    link.highscores_request(Action::World(Some(other)));
    wait(&|| {
        link.highscores_panel()
            .reply
            .as_ref()
            .is_some_and(|r| r.world == Some(other))
    })?;
    assert_eq!(
        link.highscores_panel().reply.as_ref().map(|r| r.page),
        Some(1)
    );
    assert!(
        link.highscores_panel()
            .reply
            .as_ref()
            .is_some_and(|r| r.own_row.is_none() && r.own_page.is_none())
    );
    link.highscores_request(Action::World(None));
    wait(&|| link.highscores_panel().world.is_none() && !link.highscores_panel().pending)?;
    // docs/reference/tibia-manual/combat.md:262: native filters use the existing highscore wire for both Drome lists.
    for (category, label) in [
        (14, "Tibiadrome lifetime"),
        (17, "Tibiadrome current rotation"),
    ] {
        link.highscores_request(Action::Filter {
            category,
            vocation: 0,
        });
        wait(&|| {
            link.highscores_panel()
                .reply
                .as_ref()
                .is_some_and(|r| r.category == category)
        })?;
        let text = highscores::panel_text(&link.highscores_panel());
        assert!(text.contains(label) && text.contains("Ada Knight") && text.contains("123456"));
    }
    drop(link);
    runtime.shutdown(Duration::from_millis(250));
    Ok(())
}

#[test]
fn phosphorus_record_category_uses_real_play_queue_and_displays_victory() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    outbox.highscores_initialize(true, false, false);
    link.highscores_request(Action::Filter {
        category: 16,
        vocation: 0,
    });
    let Some(command) = commands
        .try_recv()
        .ok()
        .and_then(|marker| outbox.fixture_feature_command(marker))
    else {
        return Err("missing highscore play command".into());
    };
    let Some(index) = highscores::category_selection(16) else {
        return Err("missing Phosphorus combo category".into());
    };
    assert_eq!(highscores::CATEGORIES[index], "Phosphorus Record");
    assert_eq!((command.capability, command.kind), (9, 14));
    let query = wire::decode_highscores_query(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(query.category, 16);
    let result = wire::HighscoresResult {
        world: None,
        total_pages: None,
        own_page: None,
        category: 16,
        snapshot_id: 1,
        computed_at: 1,
        page: 1,
        has_more: false,
        rows: vec![wire::HighscoreRow {
            rank: 1,
            name: "Victor".into(),
            vocation: "knight".into(),
            level: 90,
            value: 28,
        }],
        own_row: None,
    };
    outbox.highscores_result(&ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: wire::encode_highscores_result(&result).map_err(|e| format!("{e:?}"))?,
    });
    let text = highscores::panel_text(&link.highscores_panel());
    assert!(text.contains("Phosphorus Record") && text.contains("Victor") && text.contains("28"));
    Ok(())
}

#[test]
fn populated_then_delayed_no_data_keeps_the_newer_highscores_filter() -> Result<(), String> {
    // audit row L13-236
    let (link, mut commands, outbox) = play_channel();
    outbox.highscores_initialize(true, false, false);
    let response = |command_id, category, rows| -> Result<ServerMechanicResponse, String> {
        let result = wire::HighscoresResult {
            world: None,
            total_pages: None,
            own_page: None,
            category,
            snapshot_id: command_id,
            computed_at: command_id as i64,
            page: 1,
            has_more: false,
            rows,
            own_row: None,
        };
        Ok(ServerMechanicResponse {
            command_id,
            server_sequence: command_id,
            status: CommandStatus::Accepted,
            payload: wire::encode_highscores_result(&result).map_err(|e| format!("{e:?}"))?,
        })
    };
    link.highscores_request(Action::Filter {
        category: 1,
        vocation: 0,
    });
    let Some(old_command) =
        outbox.fixture_feature_command(commands.try_recv().map_err(|e| e.to_string())?)
    else {
        return Err("old query".into());
    };
    assert_eq!(
        wire::decode_highscores_query(&old_command.payload)
            .map_err(|e| format!("{e:?}"))?
            .category,
        1
    );
    outbox.highscores_result(&response(1, 1, vec![])?);
    link.highscores_request(Action::Filter {
        category: 2,
        vocation: 0,
    });
    let Some(new_command) =
        outbox.fixture_feature_command(commands.try_recv().map_err(|e| e.to_string())?)
    else {
        return Err("new query".into());
    };
    assert_eq!(
        wire::decode_highscores_query(&new_command.payload)
            .map_err(|e| format!("{e:?}"))?
            .category,
        2
    );
    outbox.highscores_result(&response(
        2,
        2,
        vec![wire::HighscoreRow {
            rank: 1,
            name: "Newest".into(),
            vocation: "knight".into(),
            level: 10,
            value: 20,
        }],
    )?);
    outbox.highscores_result(&response(1, 1, vec![])?);
    assert_eq!(
        link.highscores_panel()
            .reply
            .as_ref()
            .map(|reply| reply.category),
        Some(2)
    );
    assert!(
        link.highscores_panel()
            .reply
            .as_ref()
            .is_some_and(|reply| !reply.rows.is_empty())
    );
    Ok(())
}

#[test]
fn reordered_highscores_pages_and_dropped_reply_do_not_borrow_rows() -> Result<(), String> {
    // audit row L13-237
    let (link, mut commands, outbox) = play_channel();
    outbox.highscores_initialize(true, false, false);
    let result = |id, category, name: &str| -> Result<ServerMechanicResponse, String> {
        let result = wire::HighscoresResult {
            world: None,
            total_pages: None,
            own_page: None,
            category,
            snapshot_id: id,
            computed_at: id as i64,
            page: 1,
            has_more: false,
            rows: vec![wire::HighscoreRow {
                rank: 1,
                name: name.into(),
                vocation: "none".into(),
                level: 1,
                value: 1,
            }],
            own_row: None,
        };
        Ok(ServerMechanicResponse {
            command_id: id,
            server_sequence: id,
            status: CommandStatus::Accepted,
            payload: wire::encode_highscores_result(&result).map_err(|e| format!("{e:?}"))?,
        })
    };
    for (id, category, name) in [(1, 3, "old"), (2, 4, "new")] {
        link.highscores_request(Action::Filter {
            category,
            vocation: 0,
        });
        let Some(command) =
            outbox.fixture_feature_command(commands.try_recv().map_err(|e| e.to_string())?)
        else {
            return Err("query".into());
        };
        assert_eq!(
            wire::decode_highscores_query(&command.payload)
                .map_err(|e| format!("{e:?}"))?
                .category,
            category
        );
        outbox.highscores_result(&result(id, category, name)?);
    }
    link.highscores_request(Action::Filter {
        category: 5,
        vocation: 0,
    });
    let Some(command) =
        outbox.fixture_feature_command(commands.try_recv().map_err(|e| e.to_string())?)
    else {
        return Err("query".into());
    };
    assert_eq!(
        wire::decode_highscores_query(&command.payload)
            .map_err(|e| format!("{e:?}"))?
            .category,
        5
    );
    outbox.highscores_result(&result(1, 3, "old")?);
    let panel = link.highscores_panel();
    assert!(!panel.pending);
    assert_eq!(panel.reply.as_ref().map(|reply| reply.category), None);
    Ok(())
}

#[test]
fn srx3_drome_lifetime_highscores_native_filter_crosses_session() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario_category(14))
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Drome lifetime native Highscores thread panicked".to_owned())?
}

#[test]
fn review_shared_highscores_caller_continues_catalogue_with_exactly_one_query() -> Result<(), String>
{
    highscores_catalogue_exchange(false, [6244, 6245])
}

#[test]
fn gap_0583_highscores_battleye_catalogue() -> Result<(), String> {
    highscores_catalogue_exchange(true, [6329, 6245])
}

fn highscores_catalogue_exchange(battleye: bool, expected: [u32; 2]) -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = ClientRuntime::new().map_err(|e| e.to_string())?;
            runtime
                .block_on(async {
                    let peer = HighscoresPeer {
                        catalogue: true,
                        battleye,
                        ..Default::default()
                    };
                    let seen = std::sync::Arc::clone(&peer.commands);
                    let (link, commands, outbox) = play_channel();
                    let mut task = tokio::spawn(run_session(peer, commands, outbox));
                    tokio::time::timeout(Duration::from_secs(5), async {
                        while {
                            let mailbox = crate::play::mailbox::lock(&link.mailbox);
                            !mailbox.highscores.catalogue_selected || mailbox.scope_initialize
                        } {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                    link.highscores_request(Action::Refresh);
                    let complete = tokio::time::timeout(Duration::from_secs(5), async {
                        while link.highscores_panel().reply.is_none()
                            || link.highscores_panel().pending
                        {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await;
                    drop(link);
                    match tokio::time::timeout(Duration::from_secs(5), &mut task).await {
                        Ok(result) => result.map_err(|error| error.to_string())?,
                        Err(_) => {
                            task.abort();
                            return Err("Highscores session shutdown timed out".into());
                        }
                    }
                    assert_eq!(
                        *seen
                            .lock()
                            .map_err(|_| "command log poisoned".to_string())?,
                        expected
                    );
                    complete.map_err(|e| e.to_string())?;
                    Ok::<_, String>(())
                })
                .map_err(|e| e.to_string())?
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "catalogue scenario panicked".to_string())?
}

#[test]
fn loyalty_v1_retains_old_query_bytes() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    outbox.highscores_initialize(true, true, false);
    link.highscores_request(Action::Filter {
        category: 13,
        vocation: 0,
    });
    let Some(command) = commands
        .try_recv()
        .ok()
        .and_then(|marker| outbox.fixture_feature_command(marker))
    else {
        return Err("missing Loyalty command".into());
    };
    assert_eq!((command.capability, command.kind), (9, 14));
    assert_eq!(command.payload, [0x08, 13, 0x18, 1, 0x30, 1, 0x38, 1]);
    // The panel opts into page counts. Older callers omit field 7.
    let mut query =
        wire::decode_highscores_query(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert!(query.page_count);
    query.page_count = false;
    assert_eq!(
        wire::encode_highscores_query(query).map_err(|e| format!("{e:?}"))?,
        [0x08, 13, 0x18, 1, 0x30, 1]
    );
    Ok(())
}

#[test]
fn an_unanswered_page_is_told_to_the_player() -> Result<(), String> {
    use crate::play::mailbox::logout::{ExchangeSlot, unsent::Fate};
    let (link, _commands, outbox) = play_channel();
    outbox.highscores_initialize(true, false, false);
    link.highscores_request(Action::Filter {
        category: 3,
        vocation: 0,
    });
    let attempt = outbox
        .fixture_take_ordered_slot(ExchangeSlot::Highscores)
        .ok_or("query")?;
    let given_up = Err(SessionError::LogoutInterrupted { sent: true });
    assert!(outbox.hold_exchange_reply(attempt.id, given_up).is_err());
    let panel = link.highscores_panel();
    assert!(!panel.pending);
    assert_eq!(panel.feedback.as_deref(), Some(Fate::Unknown.text()));
    Ok(())
}
