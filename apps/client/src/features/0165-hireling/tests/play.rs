use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::hireling::{CommandStatus, HirelingCommand, HirelingResponse, hireling};
use oteryn_client_ui::hireling::{Intent, panel_text};
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;

const SESSION_WAIT: Duration = Duration::from_secs(3);

struct Peer {
    position: Option<oteryn_session::ActorPosition>,
    commands: Arc<Mutex<Vec<hireling::Request>>>,
}
impl Stepper for Peer {
    fn world_position(&self) -> Option<oteryn_session::ActorPosition> {
        self.position
    }

    fn hireling_selected(&self) -> bool {
        true
    }
    async fn hireling(
        &mut self,
        request: &HirelingCommand,
    ) -> Result<HirelingResponse, SessionError> {
        let decoded =
            hireling::Request::decode(&request.0.encode()).ok_or(SessionError::SessionUnusable)?;
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(decoded);
        Ok(HirelingResponse {
            status: CommandStatus::Accepted,
            active: hireling::decode_reply(&hireling::encode_reply(!matches!(
                decoded,
                hireling::Request::Dismiss
            ))),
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

async fn ready(
    link: &PlayLink,
    task: &tokio::task::JoinHandle<()>,
    phase: &str,
) -> Result<(), Error> {
    tokio::time::timeout(SESSION_WAIT, async {
        loop {
            let panel = link.hireling_panel();
            if task.is_finished() {
                return Err(format!(
                    "hireling session ended during {phase}: selected={}, pending={:?}",
                    panel.selected, panel.pending
                )
                .into());
            }
            if panel.selected && panel.pending.is_none() {
                return Ok(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("hireling session timed out during {phase}"))?
}

async fn stop(mut task: tokio::task::JoinHandle<()>) -> Result<(), Error> {
    match tokio::time::timeout(SESSION_WAIT, &mut task).await {
        Ok(result) => result.map_err(Into::into),
        Err(_) => {
            task.abort();
            Err("hireling session shutdown timed out".into())
        }
    }
}

#[test]
fn hireling_controls_use_real_codec_requests_and_apply_replies() -> Result<(), Error> {
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    runtime.block_on(async {
        let commands = Arc::new(Mutex::new(Vec::new()));
        let (link, incoming, outbox) = play_channel();
        let task = tokio::spawn(run_session(
            Peer {
                commands: Arc::clone(&commands),
                position: None,
            },
            incoming,
            outbox,
        ));
        ready(&link, &task, "capability selection").await?;
        link.hireling_request(Intent::Refresh);
        ready(&link, &task, "refresh reply").await?;
        link.hireling_target(7, 9, 1);
        link.hireling_request(Intent::Summon);
        ready(&link, &task, "summon reply").await?;
        assert!(panel_text(&link.hireling_panel()).contains("summoned"));
        link.hireling_request(Intent::Dismiss);
        ready(&link, &task, "dismiss reply").await?;
        assert_eq!(
            *commands.lock().unwrap_or_else(PoisonError::into_inner),
            vec![
                hireling::Request::Query,
                hireling::Request::Summon {
                    x: 7,
                    y: 9,
                    floor: 1
                },
                hireling::Request::Dismiss
            ]
        );
        drop(link);
        stop(task).await?;
        Ok::<(), Error>(())
    })??;
    Ok(())
}

#[test]
fn first_map_pick_summons_at_the_admission_actor_position_without_a_map() -> Result<(), Error> {
    let builder = std::thread::Builder::new().stack_size(64 << 20);
    let thread = builder.spawn(|| {
        let runtime = oteryn_client_runtime::ClientRuntime::new()?;
        runtime.block_on(async {
            use crate::play::{PlayView, mailbox::lock};
            use oteryn_renderer::TileCoord;
            use oteryn_session::ActorPosition;

            let commands = Arc::new(Mutex::new(Vec::new()));
            let (link, incoming, outbox) = play_channel();
            let task = tokio::spawn(run_session(
                Peer {
                    commands: Arc::clone(&commands),
                    position: Some(ActorPosition {
                        x: 100,
                        y: 100,
                        floor: -7,
                    }),
                },
                incoming,
                outbox,
            ));
            ready(&link, &task, "capability selection").await?;
            let mut view = PlayView::new(TileCoord::new(100, 100), -7, &[])?;
            let form = crate::play::feature_0165_hireling::view::form(&link);
            (form.submit)(&mut lock(&link.mailbox), &link.commands, 3, Vec::new());
            view.primary_click(TileCoord::new(101, 100), &link)?;
            assert_eq!(link.hireling_panel().target, Some((101, 100, -7)));
            (form.submit)(&mut lock(&link.mailbox), &link.commands, 0, Vec::new());
            ready(&link, &task, "summon reply").await?;
            assert_eq!(
                *commands.lock().unwrap_or_else(PoisonError::into_inner),
                [hireling::Request::Summon {
                    x: 100,
                    y: 100,
                    floor: 7
                }]
            );
            drop(link);
            stop(task).await?;
            Ok::<(), Error>(())
        })?
    })?;
    thread.join().map_err(|_| "hireling test thread panicked")?
}

type Exchange = (u32, Vec<u8>, CommandStatus, Vec<u8>);

pub(super) async fn wire_session(
    capabilities: &'static [u32],
    exchanges: Vec<Exchange>,
) -> Result<
    (
        PlayLink,
        tokio::task::JoinHandle<()>,
        tokio::task::JoinHandle<Result<(), Error>>,
    ),
    Error,
> {
    use oteryn_session::test_support::wire;
    use oteryn_session::{Admission, Session, read_frame, write_frame};

    fn id(last: u8) -> [u8; 16] {
        [1, 2, 3, 4, 5, 6, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, last]
    }

    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(async move {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)?
                .client_bootstrap()?
                .supported_capabilities,
            capabilities
        );
        write_frame(
            &mut server,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(1))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: capabilities,
            })?,
        )
        .await?;
        use wire::world_spatial::{self, ActorPosition, WorldSpatialObservation};
        use wire::{item_view, world_object, world_spatial_entities as entities};
        let position = ActorPosition {
            x: 7,
            y: 9,
            floor: 1,
        };
        let content_generation = [1; 32];
        let (spatial_type, spatial) =
            if capabilities.contains(&entities::CAPABILITY_WORLD_SPATIAL_ENTITIES) {
                (
                    entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    entities::encode_world_spatial_entities_snapshot(
                        &entities::WorldSpatialEntitiesSnapshot {
                            content_generation,
                            actor_position: position,
                            own_identity: id(4),
                            entities: vec![entities::WorldSpatialEntity {
                                motion: None,
                                display_name: None,
                                entity: entities::EntityRef {
                                    identity: id(4),
                                    generation: 1,
                                },
                                kind: entities::EntityKind::Player,
                                position,
                                detail: entities::EntityDetail::Actor {
                                    direction: StepDirection::South,
                                    appearance_ref: 1,
                                    health_percent: 100,
                                },
                            }],
                        },
                    )
                    .map_err(|error| format!("{error:?}"))?,
                )
            } else {
                (
                    world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                    world_spatial::encode_world_spatial(&WorldSpatialObservation {
                        content_generation,
                        actor_position: position,
                    }),
                )
            };
        let overlay = world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|error| format!("overlay: {error:?}"))?;
        let mut domains = vec![
            wire::DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: spatial_type,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ];
        let (inventory, container);
        if capabilities.contains(&item_view::CAPABILITY_ITEM_VIEW_MOVE_V1) {
            inventory =
                item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                    .map_err(|error| format!("{error:?}"))?;
            container = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(|error| format!("{error:?}"))?;
            domains.extend([
                wire::DomainSnapshot {
                    domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    revision: 1,
                    snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    payload: &inventory,
                },
                wire::DomainSnapshot {
                    domain_id: item_view::STATE_DOMAIN_OPEN_CONTAINER,
                    revision: 1,
                    snapshot_type: item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                    payload: &container,
                },
            ]);
        }
        for frame in wire::encode_single_chunk_snapshot(1, 1, 2, &domains)? {
            write_frame(&mut server, &frame).await?;
        }
        for (index, (kind, payload, status, reply)) in exchanges.into_iter().enumerate() {
            let frame = read_frame(&mut server).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            let id = u64::try_from(index)? + 1;
            assert_eq!(command.command_id, id);
            assert_eq!(
                (command.command_type, command.payload),
                (kind, payload.as_slice())
            );
            write_frame(
                &mut server,
                &wire::encode_command_result(1, id + 2, id, status, &reply)?,
            )
            .await?;
        }
        // Keep the transport available until the play loop shuts down.
        let mut byte = [0];
        use tokio::io::AsyncReadExt;
        assert_eq!(server.read(&mut byte).await?, 0);
        Ok(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"hireling-test",
            client_build_id: "hireling-play-test",
            supported_capabilities: capabilities,
            deadline: SESSION_WAIT,
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    ready(&link, &task, "wire admission").await?;
    if capabilities.contains(&hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1) {
        tokio::time::timeout(SESSION_WAIT, async {
            while !link.hireling_management_panel().selected {
                tokio::task::yield_now().await;
            }
        })
        .await?;
    }
    Ok((link, task, peer))
}

pub(super) fn native_form(link: &PlayLink, title: &str) -> Result<crate::play::FeatureForm, Error> {
    crate::play::FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(link) == title)
        .ok_or_else(|| format!("missing native form {title}").into())
}

#[test]
fn refused_summon_is_not_shown_as_dismissal() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let summon = hireling::Request::Summon {
                    x: 7,
                    y: 9,
                    floor: 1,
                };
                let (link, task, peer) = wire_session(
                    &[3, 51, 165],
                    vec![
                        (
                            220,
                            hireling::Request::Query.encode(),
                            CommandStatus::Accepted,
                            vec![0],
                        ),
                        // V1 uses Accepted + false for refused summons and confirmed dismissals.
                        // Retain coverage for the transient Rejected envelope as well.
                        (220, summon.encode(), CommandStatus::Accepted, vec![0]),
                        (220, summon.encode(), CommandStatus::Rejected, vec![0]),
                        (220, hireling::Request::Dismiss.encode(), CommandStatus::Accepted, vec![0]),
                    ],
                )
                .await?;
                crate::play::mailbox::lock(&link.mailbox).hireling.open = true;
                let form = native_form(&link, "Banker Hireling")?;
                link.feature_form_submit(form, 2, Vec::new());
                ready(&link, &task, "initial query").await?;
                assert_eq!(link.hireling_panel().active, Some(false));
                link.hireling_target(7, 9, 1);
                for phase in ["V1 refusal", "Rejected refusal"] {
                    link.feature_form_submit(form, 0, Vec::new());
                    ready(&link, &task, phase).await?;
                    let shown = link.feature_form_view(form).text;
                    assert!(
                        shown.contains("The server refused the hireling request"),
                        "{phase}: {shown}"
                    );
                    assert!(!shown.contains("dismissed"), "{phase}: {shown}");
                    assert_eq!(link.hireling_panel().active, Some(false));
                }
                link.feature_form_submit(form, 1, Vec::new());
                ready(&link, &task, "confirmed dismissal").await?;
                let shown = link.feature_form_view(form).text;
                assert!(shown.contains("dismissed"), "{shown}");
                assert!(!shown.contains("refused"), "{shown}");
                drop(link);
                stop(task).await?;
                peer.await??;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "summon refusal test thread panicked")?
}

#[test]
fn only_placed_hirelings_with_banker_skill_get_banker_label() -> Result<(), Error> {
    let (link, _, _) = play_channel();
    let form = native_form(&link, "Banker Hireling")?;
    let id = [5; 16];
    for (position, skills, label) in [
        (Some((7, 9, 1)), 0b10, "Active"),
        (Some((7, 9, 1)), 0b11, "Banker hireling: summoned"),
        (None, 0b01, "In lamp"),
    ] {
        {
            let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
            mailbox.hireling.managed_identity = Some(id);
            mailbox.hireling_management.entries = vec![hireling::management::Entry {
                hireling: id,
                name: "Bea".into(),
                sex: 2,
                look_type: 1107,
                colors: [0; 4],
                skills,
                outfits: 0,
                position,
            }];
        }
        assert_eq!(link.feature_form_view(form).text, format!("Bea\r\n{label}"));
    }
    Ok(())
}

#[test]
fn banker_form_retains_legacy_actions_with_management_open() -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    use crate::play::mailbox::lock;

    let (link, mut commands, outbox) = play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.hireling.selected = true;
        mailbox.hireling_management.selected = true;
        mailbox.hireling_management.open = true;
    }
    let management = native_form(&link, "Hireling management")?;
    let management_view = link.feature_form_view(management);
    let banker_action = management_view
        .buttons
        .iter()
        .position(|label| *label == "Banker")
        .ok_or("missing Banker action")?;
    link.feature_form_submit(management, banker_action, Vec::new());
    let PlayCommand::Hireling(query) = commands.try_recv()? else {
        return Err("expected a banker status query".into());
    };
    assert_eq!(query.0, hireling::Request::Query);
    let banker = native_form(&link, "Banker Hireling")?;

    for (label, expected, active) in [
        (
            "Summon banker",
            hireling::Request::Summon {
                x: 7,
                y: 9,
                floor: 1,
            },
            false,
        ),
        ("Dismiss", hireling::Request::Dismiss, true),
    ] {
        outbox.hireling_result(&HirelingResponse {
            status: CommandStatus::Accepted,
            active: Some(active),
        });
        link.hireling_target(7, 9, 1);
        let view = link.feature_form_view(banker);
        assert!(view.open);
        let action = view.buttons.iter().position(|button| *button == label);
        assert!(action.is_some(), "missing {label} action");
        link.feature_form_submit(banker, action.ok_or("missing banker action")?, Vec::new());
        let PlayCommand::Hireling(command) = commands.try_recv()? else {
            return Err("expected a legacy banker command".into());
        };
        assert_eq!(command.0, expected);
    }
    Ok(())
}
