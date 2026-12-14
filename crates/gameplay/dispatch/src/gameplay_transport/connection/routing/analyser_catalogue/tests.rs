use super::*;
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::{AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity},
    session_ingress::SessionCommands,
};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail as Reason;
use std::cell::Cell;
#[derive(Default)]
struct Authority {
    calls: Cell<usize>,
    commands: SessionCommands,
}

impl FreshAdmissionAuthority for Authority {
    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }
    async fn observe(
        &self,
        _actor: crate::foundation::ExactActorRef,
    ) -> Option<crate::gameplay_transport::world_spatial::WorldSpatialObservation> {
        use crate::gameplay_transport::world_spatial::{ActorPosition, WorldSpatialObservation};

        Some(WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
        })
    }

    async fn analyser_npc_prices_query(
        &self,
        _: AdmittedSession,
        ids: &[u32],
        npc_sell_price: bool,
    ) -> Result<Vec<u8>, Reason> {
        assert!(!npc_sell_price);
        self.calls.set(self.calls.get() + 1);
        match ids {
            [3] => return Err(Reason::UnknownItem),
            [4] => return Err(Reason::CatalogueUnavailable),
            _ => {}
        }
        assert_eq!(ids, &[1, 2]);
        oteryn_protocol_oteryn::analyser_catalogue::encode_npc_prices(&[(1, Some(15)), (2, None)])
            .map_err(|_| Reason::CatalogueUnavailable)
    }
    async fn analyser_catalogue_query(
        &self,
        _: AdmittedSession,
        ids: &[u32],
    ) -> Result<Vec<u8>, Reason> {
        self.calls.set(self.calls.get() + 1);
        match ids {
            [3] => return Err(Reason::UnknownItem),
            [4] => return Err(Reason::CatalogueUnavailable),
            _ => {}
        }
        oteryn_protocol_oteryn::analyser_catalogue::encode_reply(
            &ids.iter()
                .map(|id| oteryn_protocol_oteryn::analyser_catalogue::ItemInfo {
                    item_type: *id,
                    name: "Item".into(),
                    coin_worth: 0,
                })
                .collect::<Vec<_>>(),
        )
        .map_err(|_| Reason::CatalogueUnavailable)
    }
}
#[test]
fn analyser_catalogue_route_enforces_selection_and_bounded_request()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(async {
                    let (runtime, actor, session) =
                        crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
                    let mut admitted = AdmittedSession {
                        game_session_id: session,
                        world_id: runtime.binding().world_id(),
                        channel_id: runtime.binding().channel_id().ok_or("channel")?,
                        runtime_actor: Some(actor),
                        first_entry: FirstEntryOutcome::Positioned,
                        controller: None,
                        continuity: SessionContinuity::FRESH,
                        item_fence: None,
                    };
                    let authority = Authority::default();
                    let payload = oteryn_protocol_oteryn::analyser_catalogue::encode_request(&[1])?;
                    let command = oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: 734,
                        payload: &payload,
                    };
                    assert!(matches!(
                        route(&authority, &admitted, command).await,
                        Dispatch::Reply(crate::foundation::CommandStatus::Rejected, _)
                    ));
                    assert_eq!(authority.calls.get(), 0);
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        &[OfferedCapability {
                            id: 10,
                            requires: &[],
                        }],
                        &[10],
                    )
                    .ok_or("selection")?;
                    assert!(matches!(
                        route(
                            &authority,
                            &admitted,
                            oteryn_protocol_oteryn::ClientCommandView {
                                payload: &[1, 0],
                                ..command
                            }
                        )
                        .await,
                        Dispatch::Reply(crate::foundation::CommandStatus::Rejected, _)
                    ));
                    assert_eq!(authority.calls.get(), 0);
                    let Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply) =
                        route(&authority, &admitted, command).await
                    else {
                        return Err("reply".into());
                    };
                    assert_eq!(
                        oteryn_protocol_oteryn::analyser_catalogue::decode_reply(&reply)?[0]
                            .item_type,
                        1
                    );
                    assert_eq!(authority.calls.get(), 1);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "analyser catalogue test thread")?
}

#[test]
fn analyser_valuable_prices_route_requires_capability_and_returns_definition_prices()
-> Result<(), Box<dyn std::error::Error>> {
    let (runtime, actor, session) =
        crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
    let mut admitted = AdmittedSession {
        game_session_id: session,
        world_id: runtime.binding().world_id(),
        channel_id: runtime.binding().channel_id().ok_or("channel")?,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    let authority = Authority::default();
    let payload = oteryn_protocol_oteryn::analyser_catalogue::encode_request(&[1, 2])?;
    let command = oteryn_protocol_oteryn::ClientCommandView {
        command_id: 1,
        command_type: 6360,
        payload: &payload,
    };
    let offered = [
        OfferedCapability {
            id: 10,
            requires: &[],
        },
        OfferedCapability {
            id: 599,
            requires: &[10],
        },
    ];
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[10]).ok_or("legacy selection")?;
        assert!(matches!(
            route(&authority, &admitted, command).await,
            Dispatch::Reply(crate::foundation::CommandStatus::Rejected, _)
        ));
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[10, 599]).ok_or("price selection")?;
        let Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply) =
            route(&authority, &admitted, command).await
        else {
            return Err("price reply".into());
        };
        let rows = oteryn_protocol_oteryn::analyser_catalogue::decode_npc_prices(&reply)?;
        assert_eq!(rows, vec![(1, Some(15)), (2, None)]);
        Ok(())
    })
}

#[test]
fn supply_analyser_reports_npc_sell_price_without_trade_window() -> SupplyResult {
    supply_prices("oteryn:item.tibia.i3577", Some(3))
}

#[test]
fn absent_when_no_npc_sells_item() -> SupplyResult {
    supply_prices("oteryn:item.tibia.i3415", None)
}

type SupplyResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

fn supply_prices(key: &'static str, expected: Option<u64>) -> SupplyResult {
    use oteryn_protocol_oteryn::analyser_catalogue as wire;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> SupplyResult {
            let (runtime, actor, session) =
                crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
            let offered =
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
            let admitted = AdmittedSession {
                game_session_id: session,
                world_id: runtime.binding().world_id(),
                channel_id: runtime.binding().channel_id().ok_or("channel")?,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: None,
                continuity: SessionContinuity {
                    selected_capabilities: SelectedCapabilities::select(
                        offered,
                        &[CAPABILITY_ANALYSER_V1, CAPABILITY_ANALYSER_NPC_PRICES_V1],
                    )
                    .ok_or("NPC price selection")?,
                    ..SessionContinuity::FRESH
                },
                item_fence: None,
            };
            let authority = SupplyAuthority::new(key)?;
            let payload = wire::encode_npc_sell_price_request(&[1])?;
            let reply = tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(route(
                    &authority,
                    &admitted,
                    oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: COMMAND_TYPE_ANALYSER_NPC_PRICES,
                        payload: &payload,
                    },
                ));
            let Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply) = reply else {
                return Err("supply NPC price request rejected".into());
            };
            assert_eq!(wire::decode_npc_prices(&reply)?, [(1, expected)]);
            Ok(())
        })?
        .join()
        .map_err(|_| "supply price test thread panicked")?
}

struct SupplyAuthority {
    book: crate::gameplay_transport::NpcTalkBook,
    index: crate::content::item_ref::ItemDefinitionIndex,
}

impl SupplyAuthority {
    fn new(key: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let index = crate::content::item_ref::ItemDefinitionIndex::decode(
            format!(
                r#"{{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["{key}","definition-r1"]]}}"#
            )
            .as_bytes(),
        )?;
        Ok(Self {
            book: crate::gameplay_transport::NpcTalkBook::from_model(&model),
            index,
        })
    }
}

impl FreshAdmissionAuthority for SupplyAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    async fn analyser_npc_prices_query(
        &self,
        _: AdmittedSession,
        ids: &[u32],
        npc_sell_price: bool,
    ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
        crate::gameplay_transport::analyser_catalogue::project_npc_prices(
            &self.index,
            &self.book,
            ids,
            npc_sell_price,
        )
    }
}

#[test]
fn catalogue_and_npc_price_routes_distinguish_invalid_request_and_unavailable()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::foundation::CommandStatus;
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use oteryn_protocol_oteryn::refusal_detail::split_command_refusal_detail;
    use oteryn_protocol_oteryn::{ClientCommandView, analyser_catalogue as wire};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (runtime, actor, session) =
                        crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
                    let mut admitted = AdmittedSession {
                        game_session_id: session,
                        world_id: runtime.binding().world_id(),
                        channel_id: runtime.binding().channel_id().ok_or("channel")?,
                        runtime_actor: Some(actor),
                        first_entry: FirstEntryOutcome::Positioned,
                        controller: None,
                        continuity: SessionContinuity::FRESH,
                        item_fence: None,
                    };
                    let valid = wire::encode_request(&[1, 2])?;
                    let unknown = wire::encode_request(&[3])?;
                    let unavailable = wire::encode_request(&[4])?;
                    let authority = Authority::default();
                    let mut details = Vec::new();
                    let mut expected = Vec::new();
                    for (selected, capabilities) in
                        [(false, &[10, 66, 599][..]), (true, &[10, 66, 599, 744][..])]
                    {
                        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                            BUNDLE_WORLD_OFFERED_CAPABILITIES,
                            capabilities,
                        )
                        .ok_or("catalogue selection")?;
                        for kind in [
                            wire::COMMAND_TYPE_ANALYSER_ITEM_QUERY,
                            COMMAND_TYPE_ANALYSER_NPC_PRICES,
                        ] {
                            let mut success = Vec::new();
                            for (payload, reason) in [
                                (&[0][..], Some(Reason::InvalidRequest)),
                                (&unknown[..], Some(Reason::UnknownItem)),
                                (&unavailable[..], Some(Reason::CatalogueUnavailable)),
                                (&valid[..], None),
                            ] {
                                let calls = authority.calls.get();
                                let Dispatch::Reply(status, bytes) = route(
                                    &authority,
                                    &admitted,
                                    ClientCommandView {
                                        command_id: 1,
                                        command_type: kind,
                                        payload,
                                    },
                                )
                                .await
                                else {
                                    return Err("catalogue dispatch".into());
                                };
                                if let Some(reason) = reason {
                                    assert_eq!(status, CommandStatus::Rejected);
                                    if reason == Reason::InvalidRequest {
                                        assert_eq!(authority.calls.get(), calls);
                                    }
                                    if !selected {
                                        assert!(bytes.is_empty());
                                    }
                                    let (base, detail) = split_command_refusal_detail(&bytes)
                                        .map_err(|error| format!("{error:?}"))?;
                                    assert!(base.is_empty());
                                    details.push(detail);
                                    expected.push(selected.then_some(reason));
                                } else {
                                    assert_eq!(status, CommandStatus::Accepted);
                                    success = bytes;
                                }
                            }
                            if kind == COMMAND_TYPE_ANALYSER_NPC_PRICES {
                                assert_eq!(
                                    success,
                                    wire::encode_npc_prices(&[(1, Some(15)), (2, None)])?
                                );
                            } else {
                                let expected_rows = [1, 2].map(|item_type| wire::ItemInfo {
                                    item_type,
                                    name: "Item".into(),
                                    coin_worth: 0,
                                });
                                assert_eq!(success, wire::encode_reply(&expected_rows)?);
                            }
                        }
                    }
                    assert_eq!(details, expected, "catalogue route refusal details");
                    for kind in [
                        wire::COMMAND_TYPE_ANALYSER_ITEM_QUERY,
                        COMMAND_TYPE_ANALYSER_NPC_PRICES,
                    ] {
                        assert_refusal_replay(admitted, kind, &unknown).await?;
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "catalogue test thread")?
}

async fn assert_refusal_replay(
    admitted: AdmittedSession,
    command_type: u32,
    payload: &[u8],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::gameplay_transport::{
        connection::{IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_wire_envelope, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;
    let command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type,
            payload,
        },
    )?;
    let authority = Authority::default();
    let (mut server, mut client) = tokio::io::duplex(4096);
    let server = async { serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await };
    let client = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let mut original = None;
        for status in [CommandStatus::Rejected, CommandStatus::DuplicateReplay] {
            write_frame(&mut client, &command).await?;
            loop {
                let bytes = read_frame(&mut client).await?;
                let frame = decode_wire_envelope(&bytes)?;
                if frame.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(frame.payload())?;
                    assert_eq!(reply.status, status);
                    if let Some(original) = &original {
                        assert_eq!(reply.payload, original);
                    } else {
                        original = Some(reply.payload.to_vec());
                    }
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(Box::pin(server), client)
    })
    .await?;
    result?;
    assert_eq!(authority.calls.get(), 1);
    Ok(())
}
