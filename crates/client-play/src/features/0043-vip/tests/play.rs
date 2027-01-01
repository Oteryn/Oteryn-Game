use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::Stepper;
use oteryn_client_runtime::vip::{VipCommand, VipResponse, vip};
use oteryn_client_ui::vip::{Intent, panel_text};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::time::Duration;

struct Peer {
    added: bool,
    close_after_remove: bool,
}
impl Stepper for Peer {
    fn vip_selected(&self) -> bool {
        true
    }
    async fn vip(&mut self, command: &VipCommand) -> Result<VipResponse, SessionError> {
        let request = vip::decode_request(command.kind, &command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        if request.operation == vip::Operation::Add {
            assert_eq!(request.text, "Alice");
            self.added = true;
        } else if request.operation == vip::Operation::Remove {
            assert!(self.added);
            assert_eq!(request.number, 1);
            self.added = false;
        } else {
            assert_eq!(request.operation, vip::Operation::Query);
            if self.close_after_remove && !self.added {
                assert_eq!(request.number, 0);
                return Err(SessionError::SessionUnusable);
            }
        }
        let payload = vip::encode_result(
            1,
            4,
            0,
            0,
            if request.operation == vip::Operation::Add { "" } else if request.number == 1 {
                r#"{"entries":[{"entry":2,"name":"Bob"}],"next_entry":0}"#
            } else if self.added {
                r#"{"entries":[{"entry":1,"name":"Alice","description":"","confirmed":false}],"groups":[],"consents":[],"next_entry":1}"#
            } else { r#"{"entries":[],"groups":[],"consents":[]}"# },
        )
        .map_err(|_| SessionError::SessionUnusable)?;
        Ok(VipResponse {
            status: CommandStatus::Accepted,
            result: vip::decode_result(&payload).map_err(|_| SessionError::SessionUnusable)?,
        })
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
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
}

#[test]
fn vip_query_uses_the_wire_codec_and_applies_the_server_view()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        let mut panel = oteryn_client_ui::vip::VipPanel {
            selected: true,
            ..Default::default()
        };
        let command =
            oteryn_client_ui::vip::request(&mut panel, Intent::Query(0)).ok_or("command")?;
        let response = Peer {
            added: true,
            close_after_remove: false,
        }
        .vip(&command)
        .await?;
        oteryn_client_ui::vip::apply_result(&mut panel, &response);
        assert!(panel_text(&panel).contains("Alice"));
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    })?
}

#[test]
fn vip_management_projects_named_rows_and_hides_handles() -> Result<(), Box<dyn std::error::Error>>
{
    let view = crate::play::feature_0043_vip::view::management_view(Some(
        r#"{"entries":[{"entry":73,"name":"Alice","description":"Friend","icon":2,"notify":true,"groups":[1],"confirmed":true}],"groups":[{"group":1,"name":"Friends"}],"consents":[{"handle":99,"name":"Bob","accepted":false}],"next_entry":73}"#,
    ))?;
    assert_eq!(view.entries[0].number, 73);
    assert_eq!(view.entries[0].label, "Alice — Friend (confirmed)");
    assert_eq!(view.groups[0].label, "Friends");
    assert_eq!(view.consents[0].label, "Bob (pending)");
    assert_eq!(view.next_entry, 73);
    Ok(())
}

#[test]
fn vip_shell_shortcut_runs_through_the_session_loop()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                use crate::play::{play_channel, run_session};
                use oteryn_input_actions::{
                    ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        added: false,
                        close_after_remove: false,
                    },
                    incoming,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.vip_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                let event = |repeat, modifiers| NormalizedInputEvent::Key {
                    code: KeyCode::new(25).unwrap_or(KeyCode::KEY_A),
                    state: ButtonState::Pressed,
                    modifiers,
                    repeat,
                };
                assert!(!link.vip_input(&[event(true, Modifiers::one(Modifier::Control))]));
                assert!(!link.vip_input(&[event(false, Modifiers::NONE)]));
                assert!(!link.vip_input(&[event(
                    false,
                    Modifiers::one(Modifier::Control).with(Modifier::Shift)
                )]));
                assert!(link.vip_input(&[event(false, Modifiers::one(Modifier::Control))]));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.vip_panel().pending || link.vip_panel().view.is_none() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.vip_panel().open);
                assert!(!panel_text(&link.vip_panel()).contains("Alice"));
                link.vip_request(Intent::Add("Alice".into()));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.vip_panel().pending
                        || !panel_text(&link.vip_panel()).contains("Alice")
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(panel_text(&link.vip_panel()).contains("Alice"));
                drop(link);
                task.await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "VIP scenario thread panicked")?
}

#[test]
fn vip_failed_refresh_and_empty_stash_refusal_keep_play_usable()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::play::{play_channel, run_session};
    use oteryn_session::{Admission, Session, read_frame, stash, test_support::wire, write_frame};
    type Error = Box<dyn std::error::Error + Send + Sync>;
    const DEADLINE: Duration = Duration::from_secs(3);
    const CAPS: &[u32] = &[vip::CAPABILITY_VIP_V1, stash::CAPABILITY_STASH_V1];
    const ID: [u8; 16] = [1, 3, 4, 5, 6, 7, 0x70, 9, 0x80, 11, 12, 13, 14, 15, 16, 17];
    const PAGE: &str = r#"{"entries":[],"next_entry":0}"#;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, mut peer) = tokio::io::duplex(4096);
                let bootstrap = async {
                    read_frame(&mut peer).await?;
                    write_frame(
                        &mut peer,
                        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                            game_session_id: wire::GameSessionId::decode(&ID)?,
                            world_id: wire::WorldId::decode(&ID)?,
                            channel_id: wire::ChannelId::decode(&ID)?,
                            connection_generation: 1,
                            current_server_sequence: 0,
                            next_command_id: 1,
                            schema_revision: 1,
                            selected_capabilities: CAPS,
                        })?,
                    )
                    .await?;
                    use wire::{world_object, world_spatial};
                    let spatial = world_spatial::encode_world_spatial(
                        &world_spatial::WorldSpatialObservation {
                            content_generation: [1; 32],
                            actor_position: world_spatial::ActorPosition {
                                x: 100,
                                y: 100,
                                floor: 7,
                            },
                        },
                    );
                    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
                        .map_err(SessionError::from)?;
                    let domains = [
                        wire::DomainSnapshot {
                            domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                            revision: 1,
                            snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                            payload: &spatial,
                        },
                        wire::DomainSnapshot {
                            domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                            revision: 1,
                            snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                            payload: &overlay,
                        },
                    ];
                    for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
                        write_frame(&mut peer, &frame).await?;
                    }
                    Ok::<(), Error>(())
                };
                let (session, joined) = tokio::join!(
                    Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: wire::CharacterId::decode(&ID)?,
                            admission_material: b"vip-rate-limit",
                            client_build_id: "vip-rate-limit-test",
                            supported_capabilities: CAPS,
                            deadline: DEADLINE,
                        }
                    ),
                    bootstrap,
                );
                joined?;
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(session?, incoming, outbox));
                tokio::time::timeout(DEADLINE, async {
                    while !link.vip_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;

                let page = vip::encode_result(1, 7, 0, 0, PAGE).map_err(|_| "VIP page")?;
                let timed_refusal =
                    vip::encode_result(8, 0, 0, 3, "").map_err(|_| "VIP rate limit")?;
                for (index, (kind, status, payload, feedback)) in [
                    (
                        vip::COMMAND_TYPE_VIP_QUERY,
                        CommandStatus::Accepted,
                        page.as_slice(),
                        None,
                    ),
                    (
                        vip::COMMAND_TYPE_VIP_QUERY,
                        CommandStatus::Rejected,
                        &[][..],
                        Some("Sorry, not possible."),
                    ),
                    (
                        vip::COMMAND_TYPE_VIP_LIST,
                        CommandStatus::Accepted,
                        timed_refusal.as_slice(),
                        Some("You are exhausted. Wait 3 s"),
                    ),
                    (
                        vip::COMMAND_TYPE_VIP_QUERY,
                        CommandStatus::Accepted,
                        page.as_slice(),
                        None,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let index = u64::try_from(index)? + 1;
                    if kind == vip::COMMAND_TYPE_VIP_LIST {
                        link.account_friends_control(2, ["Alice".into(), String::new()]);
                    } else {
                        link.vip_request(Intent::Query(0));
                    }
                    let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, kind);
                    assert_eq!(command.command_id, index);
                    let result = wire::encode_command_result(1, index, index, status, payload)?;
                    write_frame(&mut peer, &result).await?;
                    tokio::time::timeout(DEADLINE, async {
                        while link.vip_panel().pending && !task.is_finished() {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await?;

                    let panel = link.vip_panel();
                    assert_eq!(panel.feedback.as_deref(), feedback, "VIP reply {index}");
                    assert!(
                        !task.is_finished(),
                        "VIP reply {index} ended the play session"
                    );
                    assert!(!panel.pending);
                    assert_eq!(panel.revision, 7);
                    assert_eq!(panel.view.as_deref(), Some(PAGE));
                }
                link.account_friends_control(3, [String::new(), "7".into()]);
                let committed = vip::encode_result(1, 0, 0, 0, "").map_err(|_| "VIP receipt")?;
                for (id, operation, status, payload) in [
                    (
                        5,
                        vip::Operation::FriendAccept,
                        CommandStatus::Accepted,
                        committed.as_slice(),
                    ),
                    (
                        6,
                        vip::Operation::FriendsQuery,
                        CommandStatus::Rejected,
                        &[][..],
                    ),
                    (
                        7,
                        vip::Operation::FriendsQuery,
                        CommandStatus::Rejected,
                        &[][..],
                    ),
                ] {
                    let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                    let request = vip::decode_request(command.command_type, command.payload)
                        .map_err(|_| "VIP request")?;
                    assert_eq!(request.operation, operation);
                    assert_eq!(command.command_id, id);
                    write_frame(
                        &mut peer,
                        &wire::encode_command_result(1, id, id, status, payload)?,
                    )
                    .await?;
                }
                tokio::time::timeout(DEADLINE, async {
                    while link.vip_panel().pending && !task.is_finished() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                let panel = link.vip_panel();
                // The account receipt carries no list revision; the shown page keeps its own.
                assert_eq!(panel.revision, 7);
                assert_eq!(panel.view.as_deref(), Some(PAGE));
                assert_eq!(
                    panel.feedback.as_deref(),
                    Some("VIP change saved; list refresh failed. Refresh to try again.")
                );

                let rows = vec![stash::StashRow {
                    handle: [7; 16],
                    definition_key: "item.apple".into(),
                    definition_revision: "r1".into(),
                    quantity: 12,
                    migration_required: false,
                    marketable: None,
                    stack_maximum: None,
                }];
                let opened = stash::encode_stash_reply(&stash::StashReply {
                    outcome: stash::StashOutcome::Opened,
                    stowed_quantity: 0,
                    transaction: None,
                    page: 0,
                    has_more: false,
                    rows: rows.clone(),
                })
                .map_err(|_| "stash page")?;
                use oteryn_client_ui::stash::Intent as StashIntent;
                for id in 8..=11 {
                    match id {
                        8 => link.open_stash(),
                        9 => link.stash_request(StashIntent::Withdraw { row: 0, amount: 1 }),
                        11 => link.stash_request(StashIntent::Refresh),
                        _ => {}
                    }
                    let frame = tokio::time::timeout(DEADLINE, read_frame(&mut peer)).await??;
                    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_id, id);
                    assert_eq!(command.command_type, stash::COMMAND_TYPE_STASH_INTENT);
                    let (intent, _) =
                        stash::decode_stash_query(command.payload).map_err(|_| "stash intent")?;
                    let (action, status, payload) = if id == 10 {
                        (
                            stash::StashAction::Withdraw {
                                row: [7; 16],
                                amount: 1,
                            },
                            CommandStatus::Rejected,
                            &[][..],
                        )
                    } else {
                        (
                            stash::StashAction::Browse,
                            CommandStatus::Accepted,
                            opened.as_slice(),
                        )
                    };
                    assert_eq!(intent.action, action);
                    write_frame(
                        &mut peer,
                        &wire::encode_command_result(1, id, id, status, payload)?,
                    )
                    .await?;
                    if id != 9 {
                        tokio::time::timeout(DEADLINE, async {
                            while link.stash_panel().pending && !task.is_finished() {
                                tokio::task::yield_now().await;
                            }
                        })
                        .await?;
                        let panel = link.stash_panel();
                        assert!(!panel.pending);
                        assert_eq!(panel.rows, rows);
                        assert!(!task.is_finished());
                        if id == 10 {
                            assert_eq!(
                                panel.feedback.as_deref(),
                                Some("Stash request refused. Try again.")
                            );
                        }
                    }
                }
                drop(link);
                tokio::time::timeout(DEADLINE, task).await??;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "VIP rate limit scenario thread panicked")?
}

#[test]
fn vip_refreshes_only_successful_mutations_and_gates_pending_requests()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0043_vip::protocol::refresh_after;
    use oteryn_client_ui::vip::{VipPanel, request};
    let mut panel = VipPanel::default();
    assert!(request(&mut panel, Intent::Add("Alice".into())).is_none());
    panel.selected = true;
    let add = request(&mut panel, Intent::Add("Alice".into())).ok_or("add")?;
    assert!(request(&mut panel, Intent::Query(0)).is_none());
    let mut response = VipResponse {
        status: CommandStatus::Accepted,
        result: vip::ResultView {
            code: 1,
            revision: 1,
            number: 1,
            wait: 0,
            view: String::new(),
        },
    };
    let refresh = refresh_after(&add, &response).ok_or("refresh")?;
    assert_eq!(
        vip::decode_request(refresh.kind, &refresh.payload)
            .map_err(|_| "invalid refresh")?
            .operation,
        vip::Operation::Query
    );
    assert!(refresh_after(&refresh, &response).is_none());
    response.result.code = 4;
    assert!(refresh_after(&add, &response).is_none());
    oteryn_client_ui::vip::apply_result(&mut panel, &response);
    assert!(!panel.pending);
    assert!(panel_text(&panel).contains("You cannot add more buddies."));
    Ok(())
}

#[test]
fn vip_window_closes_when_the_play_link_is_dropped() {
    let (link, _incoming, _outbox) = crate::play::play_channel();
    let shared = std::sync::Arc::clone(&link.mailbox);
    crate::play::mailbox::lock(&shared).vip.open = true;
    drop(link);
    assert!(!crate::play::mailbox::lock(&shared).vip.open);
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_vip_fixture(
        &self,
        raw: &str,
        revision: u64,
        presence: oteryn_session::VipPresenceBatch,
    ) {
        self.vip_initialize(true);
        self.vip_result(&oteryn_client_runtime::vip::VipResponse {
            status: oteryn_session::CommandStatus::Accepted,
            result: oteryn_client_runtime::vip::vip::ResultView {
                code: 1,
                revision,
                number: 0,
                wait: 0,
                view: raw.to_owned(),
            },
        });
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.vip_presence.selected = true;
        mailbox.vip_presence.presence = presence;
    }
}

#[cfg(bevy_shell)]
#[test]
fn shared_vip_visibility_uses_the_canonical_shortcut_and_close_preserves_pending_data()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    let raw = r#"{"entries":[],"groups":[]}"#;
    outbox.bevy_vip_fixture(raw, 7, oteryn_session::VipPresenceBatch::default());
    assert!(!link.vip_is_open());
    assert!(link.vip_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(25)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false
    }]));
    assert!(link.vip_is_open());
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Vip(_)
    ));
    assert!(link.vip_panel().pending);
    link.vip_close();
    assert!(!link.vip_is_open());
    let panel = link.vip_panel();
    assert!(panel.pending);
    assert_eq!(panel.revision, 7);
    assert_eq!(panel.view.as_deref(), Some(raw));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_vip_refusal_fixture(&self, code: u8) {
        let revision = crate::play::mailbox::lock(&self.0).vip.revision;
        self.vip_result(&oteryn_client_runtime::vip::VipResponse {
            status: oteryn_session::CommandStatus::Rejected,
            result: oteryn_client_runtime::vip::vip::ResultView {
                code,
                revision,
                number: 0,
                wait: 0,
                view: String::new(),
            },
        });
    }
}

#[test]
fn vip_filter_fetches_remaining_names_without_switching_the_displayed_page()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                use crate::play::{play_channel, run_session};
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        added: true,
                        close_after_remove: false,
                    },
                    incoming,
                    outbox,
                ));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.vip_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                link.chat_lists_open(None);
                let form = crate::play::FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|f| f.title(&link) == "Communication lists")
                    .ok_or("form")?;
                let toggle = link
                    .feature_form_view(form)
                    .buttons
                    .iter()
                    .position(|label| *label == "Allow VIP speakers")
                    .ok_or("VIP switch")?;
                link.feature_form_submit(form, toggle, vec![]);
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link
                        .chat_panel()
                        .console
                        .communication
                        .vip_names
                        .contains("bob")
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(
                    link.vip_panel()
                        .view
                        .as_deref()
                        .is_some_and(|view| view.contains("Alice") && !view.contains("Bob"))
                );
                drop(link);
                task.await?;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "VIP filter thread failed")?
}

#[tokio::test]
async fn rv3404_vip_membership_and_page_are_published_together() -> Result<(), SessionError> {
    let (link, _, outbox) = crate::play::play_channel();
    crate::play::mailbox::lock(&outbox.0)
        .chat
        .console
        .communication
        .allow_vips = true;
    let query = VipCommand::new(&vip::Request {
        operation: vip::Operation::Query,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .ok_or(SessionError::SessionUnusable)?;
    crate::play::feature_0043_vip::protocol::send_vip(
        &mut Peer {
            added: true,
            close_after_remove: false,
        },
        &outbox,
        &query,
    )
    .await?;
    assert!(
        link.chat_panel()
            .console
            .communication
            .vip_names
            .contains("bob")
    );
    assert!(
        link.vip_panel()
            .view
            .as_ref()
            .is_some_and(|page| page.contains("Alice"))
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[tokio::test(start_paused = true)]
async fn vip_remove_survives_eof_during_first_page_refresh()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _, outbox) = crate::play::play_channel();
    let mut peer = Peer {
        added: true,
        close_after_remove: true,
    };
    let command = VipCommand::new(&vip::Request {
        operation: vip::Operation::Remove,
        number: 1,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .ok_or("remove command")?;
    assert!(matches!(
        crate::play::feature_0043_vip::protocol::send_vip(&mut peer, &outbox, &command).await,
        Err(SessionError::SessionUnusable)
    ));
    assert!(!peer.added);
    outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
    assert!(link.terminal_outcomes().contains("VIP contact removed."));
    Ok(())
}

/// Answers every VIP command with the next scripted reply through the real codec.
struct Scripted(std::collections::VecDeque<(u8, &'static str)>);
impl Stepper for Scripted {
    fn vip_selected(&self) -> bool {
        true
    }
    async fn vip(&mut self, _: &VipCommand) -> Result<VipResponse, SessionError> {
        let (code, view) = self.0.pop_front().ok_or(SessionError::SessionUnusable)?;
        let payload =
            vip::encode_result(code, 4, 0, 0, view).map_err(|_| SessionError::SessionUnusable)?;
        Ok(VipResponse {
            status: CommandStatus::Accepted,
            result: vip::decode_result(&payload).map_err(|_| SessionError::SessionUnusable)?,
        })
    }
    async fn serve(&mut self, _: Duration) -> Result<(), SessionError> {
        Err(SessionError::SessionUnusable)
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
}

#[test]
fn vip_unavailable_detail_reaches_the_panel_and_keeps_the_list()
-> Result<(), Box<dyn std::error::Error>> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.vip_initialize(true);
    let mut peer = Scripted(
        [
            (
                1,
                r#"{"entries":[{"entry":1,"name":"Alice"}],"groups":[],"consents":[]}"#,
            ),
            (9, r#"{"reason":"holder_unavailable"}"#),
            (9, ""),
        ]
        .into(),
    );
    let query = VipCommand::new(&vip::Request {
        operation: vip::Operation::Query,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .ok_or("query")?;
    for message in [
        None,
        Some("VIP data is temporarily unavailable. Try again in a moment."),
        Some("VIP data is temporarily unavailable. Try again in a moment."),
    ] {
        let sent = crate::play::feature_0043_vip::protocol::send_vip(&mut peer, &outbox, &query);
        runtime.block_on(sent)??;
        let text = panel_text(&link.vip_panel());
        assert!(
            message.is_none_or(|message| text.contains(message)),
            "{text}"
        );
        assert!(text.contains("Alice"), "{text}");
    }
    assert!(peer.0.is_empty());
    Ok(())
}

#[test]
fn an_account_reply_keeps_the_vip_list_revision() {
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.vip_initialize(true);
    let reply = |revision, view: &str| VipResponse {
        status: CommandStatus::Accepted,
        result: vip::ResultView {
            code: 1,
            revision,
            number: 0,
            wait: 0,
            view: view.into(),
        },
    };
    outbox.vip_result(&reply(4, r#"{"entries":[]}"#));
    assert_eq!(link.vip_panel().revision, 4);
    outbox.vip_result(&reply(0, r#"{"account_friends":[]}"#));
    assert_eq!(link.vip_panel().revision, 4);
}

/// The filter reads the names of the other pages; the page itself was already answered.
#[tokio::test]
async fn an_answered_vip_page_is_shown_when_the_next_page_is_interrupted()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.vip_initialize(true);
    crate::play::mailbox::lock(&outbox.0)
        .chat
        .console
        .communication
        .allow_vips = true;
    let mut peer = Scripted(
        [(
            1,
            r#"{"entries":[{"entry":1,"name":"Alice"}],"groups":[],"consents":[],"next_entry":1}"#,
        )]
        .into(),
    );
    let query = VipCommand::new(&vip::Request {
        operation: vip::Operation::Query,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
    .ok_or("query")?;
    assert!(
        crate::play::feature_0043_vip::protocol::send_vip(&mut peer, &outbox, &query)
            .await
            .is_err()
    );
    let text = panel_text(&link.vip_panel());
    assert!(text.contains("Alice"), "{text}");
    Ok(())
}

fn vip_action(operation: vip::Operation, number: u64) -> Option<VipCommand> {
    VipCommand::new(&vip::Request {
        operation,
        number,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![],
    })
}

/// The chat hides strangers: contacts of a page that did not come still speak, a removed one
/// does not.
#[tokio::test]
async fn the_chat_keeps_known_contacts_and_drops_a_removed_one()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.vip_initialize(true);
    {
        let mut mailbox = crate::play::mailbox::lock(&outbox.0);
        let communication = &mut mailbox.chat.console.communication;
        communication.allow_vips = true;
        communication.vip_names = ["alice".to_owned(), "bob".to_owned()].into();
    }
    let names = || link.chat_panel().console.communication.vip_names;
    const FIRST: &str =
        r#"{"entries":[{"entry":1,"name":"Alice"}],"groups":[],"consents":[],"next_entry":1}"#;
    // The second page is refused.
    let mut peer = Scripted([(1, FIRST), (9, "")].into());
    let query = vip_action(vip::Operation::Query, 0).ok_or("query")?;
    crate::play::feature_0043_vip::protocol::send_vip(&mut peer, &outbox, &query).await?;
    assert_eq!(
        names(),
        std::collections::BTreeSet::from(["alice".to_owned(), "bob".to_owned()])
    );
    // The removal is saved, and no list comes after it.
    let mut peer = Scripted([(1, ""), (9, ""), (9, "")].into());
    let remove = vip_action(vip::Operation::Remove, 1).ok_or("remove")?;
    crate::play::feature_0043_vip::protocol::send_vip(&mut peer, &outbox, &remove).await?;
    assert_eq!(
        names(),
        std::collections::BTreeSet::from(["bob".to_owned()])
    );
    Ok(())
}
