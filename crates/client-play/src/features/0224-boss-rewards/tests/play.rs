use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{PlayLink, Stepper, play_channel, run_session};
use oteryn_client_runtime::boss_rewards::{
    BossRewardsCommand, BossRewardsReply, BossRewardsResponse, boss_rewards,
};
use oteryn_client_ui::boss_rewards::{Intent, panel_text};
use oteryn_protocol_oteryn::boss_encounter;
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
type Error = Box<dyn std::error::Error + Send + Sync>;
const DEATH: [u8; 16] = [9; 16];
type Commands = Arc<Mutex<Vec<(u32, Vec<u8>)>>>;
struct Peer {
    commands: Commands,
}
impl Stepper for Peer {
    fn boss_rewards_selected(&self) -> bool {
        true
    }
    async fn boss_rewards(
        &mut self,
        command: &BossRewardsCommand,
    ) -> Result<BossRewardsResponse, SessionError> {
        let (kind, bytes, reply) = match command {
            BossRewardsCommand::Browse(value) => (
                boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
                boss_rewards::encode_browse_request(value)
                    .map_err(|_| SessionError::SessionUnusable)?,
                BossRewardsReply::Browse(
                    boss_rewards::decode_browse_reply(
                        &boss_rewards::encode_browse_reply(&boss_rewards::BrowseReply {
                            status: boss_rewards::BossRewardStatus::Ok,
                            death: value.death,
                            expires_at_unix_ms: 99,
                            rows: vec![boss_rewards::RewardRow {
                                ordinal: 4,
                                definition_reference: 700,
                                quantity: 3,
                            }],
                            more: false,
                        })
                        .map_err(|_| SessionError::SessionUnusable)?,
                    )
                    .map_err(|_| SessionError::SessionUnusable)?,
                ),
            ),
            BossRewardsCommand::Take(value) => (
                boss_rewards::COMMAND_TYPE_BOSS_REWARD_TAKE,
                boss_rewards::encode_take_request(value)
                    .map_err(|_| SessionError::SessionUnusable)?,
                BossRewardsReply::Collect(boss_rewards::CollectReply {
                    status: boss_rewards::BossRewardStatus::Ok,
                    moved: 1,
                    remaining: 0,
                }),
            ),
            BossRewardsCommand::CollectAll(_) | BossRewardsCommand::CollectAllAndRefresh(_) => {
                let request = match command {
                    BossRewardsCommand::CollectAll(value) => *value,
                    _ => boss_rewards::CollectAllRequest { death: None },
                };
                (
                    boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
                    boss_rewards::encode_collect_all_request(&request)
                        .map_err(|_| SessionError::SessionUnusable)?,
                    BossRewardsReply::Collect(boss_rewards::CollectReply {
                        status: boss_rewards::BossRewardStatus::Ok,
                        moved: 2,
                        remaining: 0,
                    }),
                )
            }
        };
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((kind, bytes));
        Ok(BossRewardsResponse {
            item_names: Default::default(),
            status: CommandStatus::Accepted,
            reply: Some(reply),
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
async fn ready(link: &PlayLink, loaded: bool) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let p = link.boss_rewards_panel();
            if p.selected && !p.pending && (!loaded || p.browse.is_some()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}
#[test]
fn boss_reward_actions_emit_exact_payloads_and_apply_server_projection() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let commands = Arc::new(Mutex::new(Vec::new()));
                let peer = Peer {
                    commands: Arc::clone(&commands),
                };
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(peer, incoming, outbox));
                ready(&link, false).await?;
                {
                    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
                    mailbox.boss_rewards.death = DEATH;
                    mailbox.boss_rewards.after_ordinal = 2;
                    mailbox.boss_rewards.selected_ordinal = 4;
                }
                link.boss_rewards_request(Intent::Browse);
                ready(&link, true).await?;
                assert!(panel_text(&link.boss_rewards_panel()).contains("item 700 x3"));
                link.boss_rewards_request(Intent::Take);
                tokio::time::timeout(Duration::from_secs(3), async {
                    while commands
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .len()
                        < 2
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                {
                    let held = commands.lock().unwrap_or_else(PoisonError::into_inner);
                    assert_eq!(held[0].0, 428);
                    assert_eq!(
                        held[0].1,
                        [vec![1], DEATH.to_vec(), 2_u16.to_le_bytes().to_vec()].concat()
                    );
                    assert_eq!(held[1].0, 429);
                    assert_eq!(held[1].1.len(), 19);
                }
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "boss rewards UI test thread panicked")?
}

#[path = "../native.rs"]
mod native;

#[test]
fn reward_death_id_rejects_unicode_without_panicking() {
    assert_eq!(native::parse_death(&format!("a€{}", "0".repeat(28))), None);
    assert_eq!(native::parse_death(&"g".repeat(32)), None);
    assert_eq!(
        native::parse_death(" 0123456789abcdefABCDEF0123456789 "),
        Some([
            1, 35, 69, 103, 137, 171, 205, 239, 171, 205, 239, 1, 35, 69, 103, 137,
        ])
    );
}

#[test]
fn reopened_reward_form_uses_the_retained_death_and_ordinal() {
    let panel = oteryn_client_ui::boss_rewards::BossRewardsPanel {
        death: [0xab; 16],
        selected_ordinal: 7,
        ..Default::default()
    };
    let fields = native::initial_fields(&panel);
    assert_eq!(native::parse_death(&fields[0]), Some(panel.death));
    assert_eq!(fields[1], "7");
}

#[test]
fn partial_collection_shows_moved_and_remaining() -> Result<(), Error> {
    reward_session(
        vec![
            browse_exchange(0, &[(4, 700), (7, 701)], false)?,
            Exchange {
                kind: boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
                request: boss_rewards::encode_collect_all_request(&boss_rewards::CollectAllRequest {
                    death: None,
                })
                .map_err(|error| format!("{error:?}"))?,
                reply: boss_rewards::encode_collect_reply(&boss_rewards::CollectReply {
                    status: boss_rewards::BossRewardStatus::Ok,
                    moved: 1,
                    remaining: 1,
                })
                .map_err(|error| format!("{error:?}"))?,
            },
            browse_exchange(0, &[(7, 701)], false)?,
        ],
        async |link, form| {
            submit(link, form, "Browse").await?;
            assert!(link.feature_form_view(form).text.contains("#4: item 700"));
            submit(link, form, "Collect all").await?;
            let view = link.feature_form_view(form);
            assert!(view.text.contains("Moved 1"), "{}", view.text);
            assert!(view.text.contains("1 remaining"), "{}", view.text);
            assert!(view.text.contains("#7: item 701"), "{}", view.text);
            assert!(!view.text.contains("#4: item 700"), "{}", view.text);
            Ok(())
        },
    )
}

#[test]
fn reward_items_next_page_uses_after_ordinal() -> Result<(), Error> {
    reward_session(
        vec![
            browse_exchange(0, &[(4, 700), (7, 701)], true)?,
            browse_exchange(7, &[(10, 702)], false)?,
            browse_exchange(0, &[(4, 700), (7, 701)], true)?,
        ],
        async |link, form| {
            assert!(!link.feature_form_view(form).buttons.contains(&"Next"));
            submit(link, form, "Browse").await?;
            assert!(link.feature_form_view(form).text.contains("#7: item 701"));
            submit(link, form, "Next").await?;
            let view = link.feature_form_view(form);
            assert!(view.text.contains("#10: item 702"), "{}", view.text);
            assert!(!view.text.contains("#7: item 701"), "{}", view.text);
            assert!(!view.buttons.contains(&"Next"));
            submit(link, form, "Browse").await?;
            assert!(link.feature_form_view(form).text.contains("#4: item 700"));
            Ok(())
        },
    )
}

#[test]
fn reward_browse_resolves_item_name_through_the_admitted_catalogue() -> Result<(), Error> {
    use oteryn_session::inspection;

    reward_session(
        vec![
            browse_exchange(0, &[(4, 700), (7, 700)], false)?,
            Exchange {
                kind: inspection::COMMAND_TYPE_INSPECTION,
                request: inspection::encode_request(inspection::Request::Catalogue(700))
                    .map_err(|error| format!("{error:?}"))?,
                reply: inspection::encode_reply(&inspection::Reply {
                    status: 1,
                    requests: vec![],
                    catalogue: None,
                    items: vec![inspection::InspectedItem {
                        slot: 0,
                        definition_ref: 700,
                        count: 1,
                        tier: 0,
                        name: "Silver sword".into(),
                        attributes: vec![],
                    }],
                })
                .map_err(|error| format!("{error:?}"))?,
            },
        ],
        async |link, form| {
            submit(link, form, "Browse").await?;
            let shown = link.feature_form_view(form).text;
            assert!(shown.contains("#4: Silver sword x1"), "{shown}");
            assert!(shown.contains("#7: Silver sword x1"), "{shown}");
            Ok(())
        },
    )
}

#[test]
fn reward_browse_survives_inspection_disconnect() -> Result<(), Error> {
    reward_inspection_disconnect("Browse")
}

#[test]
fn reward_next_page_survives_inspection_disconnect() -> Result<(), Error> {
    reward_inspection_disconnect("Next")
}

#[test]
fn reward_partial_collection_survives_inspection_disconnect() -> Result<(), Error> {
    reward_inspection_disconnect("Collect group")?;
    reward_inspection_disconnect("Collect all")
}

fn reward_inspection_disconnect(button: &'static str) -> Result<(), Error> {
    use oteryn_session::inspection;

    let inspection = |reference| -> Result<Exchange, Error> {
        Ok(Exchange {
            kind: inspection::COMMAND_TYPE_INSPECTION,
            request: inspection::encode_request(inspection::Request::Catalogue(reference))
                .map_err(|error| format!("{error:?}"))?,
            reply: inspection::encode_reply(&inspection::Reply {
                status: 1,
                requests: vec![],
                catalogue: None,
                items: vec![],
            })
            .map_err(|error| format!("{error:?}"))?,
        })
    };
    let collection = matches!(button, "Collect group" | "Collect all");
    let seeded = matches!(button, "Next" | "Collect all");
    let mut exchanges = Vec::new();
    if seeded {
        exchanges.extend([browse_exchange(0, &[(4, 700)], true)?, inspection(700)?]);
    }
    if collection {
        exchanges.push(Exchange {
            kind: boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
            request: boss_rewards::encode_collect_all_request(&boss_rewards::CollectAllRequest {
                death: (button == "Collect group").then_some(DEATH),
            })
            .map_err(|error| format!("{error:?}"))?,
            reply: boss_rewards::encode_collect_reply(&boss_rewards::CollectReply {
                status: boss_rewards::BossRewardStatus::Ok,
                moved: 1,
                remaining: 1,
            })
            .map_err(|error| format!("{error:?}"))?,
        });
    }
    exchanges.extend([
        browse_exchange(if button == "Next" { 4 } else { 0 }, &[(7, 701)], false)?,
        inspection(701)?,
    ]);
    reward_session_with_disconnect(exchanges, true, async move |link, form| {
        if seeded {
            submit(link, form, "Browse").await?;
        }
        submit_button(link, form, button)?;
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if matches!(link.poll(), Some(crate::play::PlayEvent::Ended(_))) {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let view = link.feature_form_view(form);
        assert!(
            !view.pending,
            "{button}: terminal notice preceded the confirmed result"
        );
        assert!(
            view.text.contains("#7: item 701 x1 (name unavailable)"),
            "{}",
            view.text
        );
        if collection {
            assert!(view.text.contains("Moved 1. 1 remaining."), "{}", view.text);
        }
        Ok(())
    })
}

struct Exchange {
    kind: u32,
    request: Vec<u8>,
    reply: Vec<u8>,
}

fn browse_exchange(after_ordinal: u16, rows: &[(u16, u32)], more: bool) -> Result<Exchange, Error> {
    Ok(Exchange {
        kind: boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE,
        request: [vec![1], DEATH.to_vec(), after_ordinal.to_le_bytes().to_vec()].concat(),
        reply: boss_rewards::encode_browse_reply(&boss_rewards::BrowseReply {
            status: boss_rewards::BossRewardStatus::Ok,
            death: DEATH,
            expires_at_unix_ms: 99,
            rows: rows
                .iter()
                .map(|&(ordinal, definition_reference)| boss_rewards::RewardRow {
                    ordinal,
                    definition_reference,
                    quantity: 1,
                })
                .collect(),
            more,
        })
        .map_err(|error| format!("{error:?}"))?,
    })
}

async fn submit(
    link: &PlayLink,
    form: crate::play::FeatureForm,
    button: &str,
) -> Result<(), Error> {
    submit_button(link, form, button)?;
    ready(link, false).await
}

fn submit_button(
    link: &PlayLink,
    form: crate::play::FeatureForm,
    button: &str,
) -> Result<(), Error> {
    let action = link
        .feature_form_view(form)
        .buttons
        .iter()
        .position(|label| *label == button)
        .ok_or_else(|| format!("missing {button} button"))?;
    link.feature_form_submit(form, action, vec!["09".repeat(16), "4".into()]);
    Ok(())
}

fn reward_session(
    exchanges: Vec<Exchange>,
    scenario: impl AsyncFnOnce(&PlayLink, crate::play::FeatureForm) -> Result<(), Error>
    + Send
    + 'static,
) -> Result<(), Error> {
    reward_session_with_disconnect(exchanges, false, scenario)
}

fn reward_session_with_disconnect(
    mut exchanges: Vec<Exchange>,
    disconnect: bool,
    scenario: impl AsyncFnOnce(&PlayLink, crate::play::FeatureForm) -> Result<(), Error>
    + Send
    + 'static,
) -> Result<(), Error> {
    // The window asks for the bosses of its list as soon as it opens.
    exchanges.insert(
        0,
        Exchange {
            kind: boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            request: Vec::new(),
            reply: boss_encounter::encode_reward_chest(1, &[])
                .map_err(|error| format!("{error:?}"))?,
        },
    );
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                use oteryn_input_actions::{
                    ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                };
                use oteryn_session::{
                    Admission, CharacterId, Session, read_frame, test_support::wire, write_frame,
                };

                const ID: [u8; 16] = [
                    1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1,
                ];
                let capabilities = if exchanges
                    .iter()
                    .any(|exchange| exchange.kind == wire::inspection::COMMAND_TYPE_INSPECTION)
                {
                    &[4, 6, 117, 132, boss_rewards::CAPABILITY_BOSS_REWARDS_V1][..]
                } else {
                    &[4, 6, 117, boss_rewards::CAPABILITY_BOSS_REWARDS_V1][..]
                };
                let (client, mut server) = tokio::io::duplex(4096);
                let peer = tokio::spawn(async move {
                    read_frame(&mut server).await?;
                    write_frame(
                        &mut server,
                        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                            game_session_id: wire::GameSessionId::decode(&ID)?,
                            world_id: wire::WorldId::decode(&ID)?,
                            channel_id: wire::ChannelId::decode(&ID)?,
                            connection_generation: 1,
                            current_server_sequence: 0,
                            next_command_id: 1,
                            schema_revision: 1,
                            selected_capabilities: capabilities,
                        })?,
                    )
                    .await?;
                    for frame in reward_join_snapshot(ID)? {
                        write_frame(&mut server, &frame).await?;
                    }
                    let exchange_count = exchanges.len();
                    for (index, exchange) in exchanges.into_iter().enumerate() {
                        let frame = read_frame(&mut server).await?;
                        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                        let command_id = u64::try_from(index)? + 1;
                        assert_eq!(command.command_id, command_id);
                        assert_eq!(command.command_type, exchange.kind);
                        assert_eq!(command.payload, exchange.request);
                        if disconnect && index + 1 == exchange_count {
                            drop(server);
                            return Ok::<_, Error>(None);
                        }
                        write_frame(
                            &mut server,
                            &wire::encode_command_result(
                                1,
                                command_id + 1,
                                command_id,
                                wire::CommandStatus::Accepted,
                                &exchange.reply,
                            )?,
                        )
                        .await?;
                    }
                    Ok::<_, Error>(Some(server))
                });
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&ID)?,
                        admission_material: b"boss-rewards",
                        client_build_id: "boss-rewards-play-test",
                        supported_capabilities: capabilities,
                        deadline: Duration::from_secs(3),
                    },
                )
                .await?;
                let (link, incoming, outbox) = play_channel();
                link.use_shared_frontend();
                let task = tokio::spawn(run_session(session, incoming, outbox));
                ready(&link, false).await?;
                // The list of bosses belongs to a capability of its own.
                tokio::time::timeout(Duration::from_secs(3), async {
                    while !link.boss_encounter_panel().selected {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.boss_rewards_input(&[NormalizedInputEvent::Key {
                    code: KeyCode::new(30)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
                    repeat: false,
                }]));
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.boss_encounter_panel().pending {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                let form = crate::play::FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|form| form.title(&link) == "Boss rewards")
                    .ok_or("boss rewards form is missing")?;
                let result = scenario(&link, form).await;
                if result.is_err() {
                    peer.abort();
                    task.abort();
                    return result;
                }
                let _server = tokio::time::timeout(Duration::from_secs(3), peer).await???;
                drop(link);
                task.await?;
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "boss rewards session test thread panicked")??
}

fn reward_join_snapshot(identity: [u8; 16]) -> Result<[Vec<u8>; 3], Error> {
    use oteryn_session::test_support::wire::{
        self, DomainSnapshot, world_object, world_spatial,
        world_spatial_entities::{self, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity},
    };
    let spatial = world_spatial_entities::encode_world_spatial_entities_snapshot(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: world_spatial::ActorPosition { x: 100, y: 100, floor: 7 },
            own_identity: identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                entity: EntityRef { identity, generation: 1 },
                kind: EntityKind::Player,
                display_name: None,
                position: world_spatial::ActorPosition { x: 100, y: 100, floor: 7 },
                detail: EntityDetail::Actor {
                    direction: world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    Ok(wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )?)
}

#[test]
fn partial_collection_page_records_analyser_history() {
    let (_, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    outbox.boss_rewards_result(&BossRewardsResponse {
        item_names: Default::default(),
        status: CommandStatus::Accepted,
        reply: Some(BossRewardsReply::CollectWithPage {
            collection: boss_rewards::CollectReply {
                status: boss_rewards::BossRewardStatus::Ok,
                moved: 2,
                remaining: 1,
            },
            page: boss_rewards::BrowseReply {
                status: boss_rewards::BossRewardStatus::Ok,
                death: DEATH,
                expires_at_unix_ms: 100,
                rows: vec![boss_rewards::RewardRow {
                    ordinal: 3,
                    definition_reference: 700,
                    quantity: 1,
                }],
                more: false,
            },
        }),
    });
    let mailbox = crate::play::mailbox::lock(&outbox.0);
    assert_eq!(mailbox.analyser.boss_drops.len(), 1);
    assert_eq!(mailbox.analyser.boss_drops[0].ordinal, 3);
    assert_eq!(mailbox.analyser.boss_drops[0].definition, 700);
}

#[test]
fn a_connection_lost_during_the_collection_refresh_keeps_the_receipt() -> Result<(), Error> {
    use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
    const ID: [u8; 16] = [1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1];
    const CAPS: &[u32] = &[4, 6, 117, boss_rewards::CAPABILITY_BOSS_REWARDS_V1];
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let (client, mut server) = tokio::io::duplex(4096);
                let peer = tokio::spawn(async move {
                    read_frame(&mut server).await?;
                    write_frame(&mut server, &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                        game_session_id: wire::GameSessionId::decode(&ID)?,
                        world_id: wire::WorldId::decode(&ID)?,
                        channel_id: wire::ChannelId::decode(&ID)?,
                        connection_generation: 1, current_server_sequence: 0, next_command_id: 1,
                        schema_revision: 1, selected_capabilities: CAPS,
                    })?).await?;
                    for frame in reward_join_snapshot(ID)? {
                        write_frame(&mut server, &frame).await?;
                    }
                    let collect = read_frame(&mut server).await?;
                    let collect = wire::decode_wire_envelope(&collect)?.client_command(1)?;
                    assert_eq!(collect.command_type, boss_rewards::COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL);
                    let receipt = boss_rewards::encode_collect_reply(&boss_rewards::CollectReply {
                        status: boss_rewards::BossRewardStatus::Ok, moved: 1, remaining: 1,
                    }).map_err(|err| format!("{err:?}"))?;
                    write_frame(&mut server, &wire::encode_command_result(
                        1, 2, collect.command_id, CommandStatus::Accepted, &receipt,
                    )?).await?;
                    let browse = read_frame(&mut server).await?;
                    let browse = wire::decode_wire_envelope(&browse)?.client_command(1)?;
                    assert_eq!(browse.command_type, boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE);
                    // Dropping the admitted stream leaves the follow-up command without a reply.
                    Ok::<(), Error>(())
                });
                let mut session = Session::admit(client, Admission {
                    appearance_items: None, schema_revision: 1,
                    character_id: wire::CharacterId::decode(&ID)?,
                    admission_material: b"boss-rewards",
                    client_build_id: "boss-rewards-terminal-refresh",
                    supported_capabilities: CAPS,
                    deadline: Duration::from_secs(3),
                }).await?;
                let result = oteryn_client_runtime::boss_rewards::send(
                    &mut session, &BossRewardsCommand::CollectAllAndRefresh(DEATH),
                ).await;
                peer.await??;
                let reply = result?.reply;
                assert!(
                    matches!(
                        &reply,
                        Some(BossRewardsReply::Collect(collected))
                            if (collected.moved, collected.remaining) == (1, 1)
                    ),
                    "{reply:?}"
                );
                assert!(!session.is_usable());
                Ok::<(), Error>(())
            }).await?
        })
    })?.join().map_err(|_| "terminal boss rewards test thread panicked")??
}
