//! Inject receipt facts after production ingress reserves the original wire command.
use super::*;
use crate::gameplay_transport::session_ingress::{SessionCommands, UseReceipt};
use crate::gameplay_transport::{PendingCommand, ReceiptOutcome, ReceiptReadFailure, WriteState};
use oteryn_protocol_oteryn::{ClientCommandValue, ClientCommandView, encode_client_command};

#[derive(Clone, Copy, Debug)]
enum Fault {
    NotIssued,
    ReadFailed,
    IssuedUnknown,
}

tokio::task_local! {
    static FAULT: Fault;
}

pub(super) fn probe(
    authority: &impl FreshAdmissionAuthority,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    if command.command_id != 1 {
        return None;
    }
    let Ok(fault) = FAULT.try_with(|fault| *fault) else {
        return None;
    };
    let state = match fault {
        Fault::NotIssued => WriteState::not_issued(),
        Fault::ReadFailed => WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable),
        Fault::IssuedUnknown => {
            let identity = PendingCommand::from_wire(admitted.game_session_id, command)?;
            let id = crate::foundation::CommandId::new(command.command_id).ok()?;
            let reference = crate::foundation::CommandRef::new(admitted.game_session_id, id);
            let ledger = authority.session_commands()?;
            ledger.remember_use_wire(reference, command.payload)?;
            ledger.set_use_receipt(reference, Some(UseReceipt::House));
            ledger.wait_for_use_receipt(reference);
            WriteState::IssuedUnknown(identity)
        }
    };
    Some(Dispatch::Interrupted(state))
}

#[derive(Default)]
struct Authority {
    commands: SessionCommands,
    unavailable_calls: std::cell::Cell<u32>,
    podium_approach_ready: bool,
}

impl FreshAdmissionAuthority for Authority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        })
    }

    async fn house_transfer(
        &self,
        _: AdmittedSession,
        _: u64,
        _: &[u8],
    ) -> crate::gameplay_transport::house_transfer::TransferResult {
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable)
    }

    async fn house_podium_approach(
        &self,
        _: AdmittedSession,
        _: [u8; 16],
    ) -> crate::gameplay_transport::house_podium::Approach {
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        if self.podium_approach_ready {
            crate::gameplay_transport::house_podium::Approach::Ready
        } else {
            crate::gameplay_transport::house_podium::Approach::Unavailable
        }
    }

    async fn house_podium(
        &self,
        _: AdmittedSession,
        request: crate::gameplay_transport::house_podium::Request,
        _: crate::durability::command_replay::ReceiptKey<'_>,
    ) -> Option<Vec<u8>> {
        use crate::gameplay_transport::house_podium::Request;
        assert!(matches!(
            request,
            Request::Set(_) | Request::Query(_) | Request::Projection(_)
        ));
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        None
    }

    async fn house_sale_command(
        &self,
        _: AdmittedSession,
        _: u64,
        _: &[u8],
    ) -> crate::gameplay_transport::house_sale::HouseSaleReply {
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        crate::gameplay_transport::house_sale::HouseSaleReply::Unavailable
    }

    async fn house_furniture_catalogue(
        &self,
        _: AdmittedSession,
        _: u16,
    ) -> Option<
        Result<
            oteryn_protocol_oteryn::house_wrap::Catalogue,
            oteryn_protocol_oteryn::house_wrap::Refusal,
        >,
    > {
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        None
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }
}

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

fn admitted_for_matrix(selected: SelectedCapabilities) -> Result<AdmittedSession, String> {
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let world_id = WorldId::decode(&id).map_err(|error| format!("{error:?}"))?;
    let channel_id = ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?;
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        item_fence: None,
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
    })
}

async fn serve_case(
    mut server: tokio::io::DuplexStream,
    authority: &Authority,
    admitted: AdmittedSession,
    house: bool,
) -> Result<ConnectionEnd, Box<dyn std::error::Error + Send + Sync>> {
    let end = if house {
        let mut integrity = integrity::Integrity::default();
        match Box::pin(house_transfer::serve(
            &mut server,
            admitted,
            authority,
            authority,
            &mut None,
            house_transfer::Join {
                policy: IDLE_LIVENESS,
                integrity: &mut integrity,
                require_session_binding: false,
                deadline: None,
                repaired_io: None,
            },
        ))
        .await
        {
            Ok(result) => {
                return Err(
                    format!("unexpected House transition: {:?}", result.game_session_id).into(),
                );
            }
            Err(end) => *end,
        }
    } else {
        Box::pin(crate::gameplay_transport::connection::serve_admitted(
            &mut server,
            admitted,
            authority,
            IDLE_LIVENESS,
        ))
        .await
    };
    Ok(end)
}

async fn matrix_case(
    selected: SelectedCapabilities,
    house: bool,
    id: u32,
    fault: Fault,
) -> TestResult {
    let admitted = admitted_for_matrix(selected)?;
    let authority = Authority::default();
    authority.commands.admit(admitted.game_session_id);
    let (server, mut client) = tokio::io::duplex(1 << 17);
    let wire = [0xA7, 0x18];
    let serving = serve_case(server, &authority, admitted, house);
    let drive = async {
        let encode = |command_id, command_type, payload| {
            encode_client_command(
                1,
                &ClientCommandValue {
                    command_id,
                    command_type,
                    payload,
                },
            )
        };
        write_frame(&mut client, &encode(1, id, &wire)?).await?;
        let first = read_result(&mut client).await?;
        match fault {
            Fault::IssuedUnknown => {
                assert!(
                    first.is_none(),
                    "issued-unknown {id} terminalized in House={house}"
                );
                return Ok(());
            }
            Fault::NotIssued | Fault::ReadFailed => {}
        }
        let (command_id, status, payload) = first.ok_or_else(|| {
            format!("missing typed refusal for command {id}, House={house}, fault={fault:?}")
        })?;
        assert_eq!(command_id, 1);
        let is_forge =
            id == oteryn_protocol_oteryn::forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN;
        let staged_refusal = if is_forge {
            routing::forge_world_open::refusal(admitted, &wire)
        } else {
            integrity::refusal(&selected, id)
        };
        match staged_refusal {
            Dispatch::Reply(CommandStatus::Accepted, expected_payload)
                if is_forge || crate::durability::command_replay::ReceiptKey::covers(id) =>
            {
                assert_eq!(
                    (status, payload),
                    (CommandStatus::Accepted, expected_payload),
                    "command {id}"
                );
            }
            _ => assert_eq!(status, CommandStatus::Rejected, "command {id}"),
        }
        write_frame(&mut client, &encode(2, u32::MAX, &[])?).await?;
        let next = read_result(&mut client)
            .await?
            .ok_or("typed refusal ended the command stream")?;
        assert_eq!(next.0, 2);
        tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    };
    let (end, drove) = FAULT
        .scope(fault, async { tokio::join!(serving, drive) })
        .await;
    drove?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end? else {
        return Err(format!("command {id} lost control in House={house}, fault={fault:?}").into());
    };
    match fault {
        Fault::NotIssued | Fault::ReadFailed => {
            assert_eq!(ended.continuity.next_command_id, 3);
            assert!(authority.commands.resumable(&ended));
        }
        Fault::IssuedUnknown => {
            let reference = crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(1)?,
            );
            assert!(authority.commands.pending_reconciliation(reference));
            let pending = authority
                .commands
                .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
                .flatten()
                .ok_or("lost the pending receipt")?;
            assert_eq!(pending.0, reference);
            assert_eq!(pending.1, wire);
            assert!(matches!(pending.2, UseReceipt::House));
        }
    }
    Ok(())
}

async fn read_result(
    stream: &mut tokio::io::DuplexStream,
) -> Result<Option<(u64, CommandStatus, Vec<u8>)>, Box<dyn std::error::Error + Send + Sync>> {
    loop {
        let frame = match crate::gameplay_transport::tcp_tls::read_frame(stream).await {
            Ok(frame) => frame,
            Err(_) => return Ok(None),
        };
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
            return Ok(Some((
                result.command_id,
                result.status,
                result.payload.to_vec(),
            )));
        }
    }
}

#[test]
fn parked_command_exit_matrix_uses_both_production_serve_loops() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?;
            runtime.block_on(async {
                use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
                let selected =
                    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[6])
                        .ok_or("USE capabilities")?;
                let registry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../docs/contracts/protocol-oteryn/v1/registry/command_types");
                let mut ids = std::collections::BTreeSet::new();
                for entry in std::fs::read_dir(registry)? {
                    let path = entry?.path();
                    if path.extension().is_some_and(|ext| ext == "json") {
                        let data: serde_json::Value =
                            serde_json::from_reader(std::fs::File::open(path)?)?;
                        ids.insert(u32::try_from(data["id"].as_u64().ok_or("command id")?)?);
                    }
                }
                assert_eq!(ids.len(), 243);
                assert!(selected.command_selected(
                    oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
                ));
                for id in ids {
                    for house in [false, true] {
                        for fault in [Fault::NotIssued, Fault::ReadFailed, Fault::IssuedUnknown] {
                            tokio::time::timeout(
                                std::time::Duration::from_secs(3),
                                matrix_case(selected, house, id, fault),
                            )
                            .await??;
                        }
                    }
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "serve-loop matrix thread panicked")?
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpaqueExit {
    Pending,
    Cancelled { approach_ready: bool },
    Rejected,
}

fn assert_opaque_house_failure(
    capability: u32,
    command_type: u32,
    payload: Vec<u8>,
    house: bool,
    expected: OpaqueExit,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> TestResult {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                use crate::gameplay_transport::capabilities::OfferedCapability;
                use oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_V1;
                use oteryn_protocol_oteryn::house_podium::CAPABILITY_HOUSE_PODIUM_V1;
                let mut offers = vec![OfferedCapability {
                    id: CAPABILITY_HOUSE_V1,
                    requires: &[],
                }];
                if capability != CAPABILITY_HOUSE_V1 {
                    offers.push(OfferedCapability {
                        id: capability,
                        requires: if capability == CAPABILITY_HOUSE_PODIUM_V1 {
                            &[CAPABILITY_HOUSE_V1]
                        } else {
                            &[]
                        },
                    });
                }
                let selected = SelectedCapabilities::select(
                    &offers,
                    &offers.iter().map(|offer| offer.id).collect::<Vec<_>>(),
                )
                .ok_or("capability selection")?;
                assert!(selected.command_selected(command_type));
                let admitted = admitted_for_matrix(selected)?;
                let authority = Authority {
                    podium_approach_ready: expected
                        == (OpaqueExit::Cancelled {
                            approach_ready: true,
                        }),
                    ..Authority::default()
                };
                authority.commands.admit(admitted.game_session_id);
                let (server, mut client) = tokio::io::duplex(1 << 17);
                let frame = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type,
                        payload: &payload,
                    },
                )?;
                write_frame(&mut client, &frame).await?;
                let receive = async {
                    let reply = read_result(&mut client).await?;
                    if expected == OpaqueExit::Rejected {
                        assert_eq!(reply, Some((1, CommandStatus::Rejected, Vec::new())));
                        let successor = encode_client_command(
                            1,
                            &ClientCommandValue {
                                command_id: 2,
                                command_type: u32::MAX,
                                payload: &[],
                            },
                        )?;
                        write_frame(&mut client, &successor).await?;
                        assert_eq!(
                            read_result(&mut client).await?,
                            Some((2, CommandStatus::Rejected, Vec::new()))
                        );
                        tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                    } else {
                        assert_eq!(
                            reply, None,
                            "the command must send no reply before disconnecting"
                        );
                    }
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                };
                let (end, reply) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    tokio::join!(serve_case(server, &authority, admitted, house), receive)
                })
                .await?;
                reply?;
                let expected_calls = if command_type
                    == oteryn_protocol_oteryn::house_podium::COMMAND_QUERY
                    && authority.podium_approach_ready
                {
                    2
                } else {
                    1
                };
                assert_eq!(authority.unavailable_calls.get(), expected_calls);
                assert!(matches!(end?, ConnectionEnd::AdmittedThenDisconnected(_)));
                let reference = crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(1).map_err(|error| format!("{error:?}"))?,
                );
                if matches!(expected, OpaqueExit::Cancelled { .. }) {
                    assert!(!authority.commands.pending_reconciliation(reference));
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "serve case panicked")?
}

#[test]
fn house_transfer_source_readback_failure_disconnects_without_result_in_both_loops() -> TestResult {
    use oteryn_protocol_oteryn::house_transfer::{
        CAPABILITY_HOUSE_TRANSFER_V1, COMMAND_TYPE_HOUSE_TRANSFER,
    };
    let house_key = b"oteryn:content.house.admiral_s_avenue_1";
    for house in [false, true] {
        let mut intent = vec![8, 1 + u8::from(house), 18, u8::try_from(house_key.len())?];
        intent.extend(house_key);
        assert_opaque_house_failure(
            CAPABILITY_HOUSE_TRANSFER_V1,
            COMMAND_TYPE_HOUSE_TRANSFER,
            intent,
            house,
            OpaqueExit::Pending,
        )?;
    }
    Ok(())
}

#[test]
fn house_podium_set_opaque_mutation_failure_disconnects_without_result() -> TestResult {
    use oteryn_protocol_oteryn::house_podium::{
        CAPABILITY_HOUSE_PODIUM_V1, COMMAND_SET, SetRequest,
    };
    let payload = SetRequest {
        item: [7; 16],
        expected_revision: 9,
        display_kind: 1,
        direction: 3,
        key: "oteryn:content.outfit.citizen".into(),
    }
    .encode()
    .ok_or("SET payload")?;
    assert_opaque_house_failure(
        CAPABILITY_HOUSE_PODIUM_V1,
        COMMAND_SET,
        payload,
        true,
        OpaqueExit::Pending,
    )
}

#[test]
fn house_podium_query_unavailable_approach_disconnects_without_result() -> TestResult {
    use oteryn_protocol_oteryn::house_podium::{CAPABILITY_HOUSE_PODIUM_V1, COMMAND_QUERY};
    assert_opaque_house_failure(
        CAPABILITY_HOUSE_PODIUM_V1,
        COMMAND_QUERY,
        vec![7; 16],
        true,
        OpaqueExit::Cancelled {
            approach_ready: false,
        },
    )
}

#[test]
fn house_podium_unreadable_query_or_projection_does_not_strand_ordinal() -> TestResult {
    use oteryn_protocol_oteryn::house_podium::{
        CAPABILITY_HOUSE_PODIUM_V1, COMMAND_PROJECTION, COMMAND_QUERY,
    };
    for command in [COMMAND_QUERY, COMMAND_PROJECTION] {
        assert_opaque_house_failure(
            CAPABILITY_HOUSE_PODIUM_V1,
            command,
            vec![7; 16],
            true,
            OpaqueExit::Cancelled {
                approach_ready: true,
            },
        )?;
    }
    Ok(())
}

#[test]
fn house_wrap_unavailable_catalogue_rejects_without_stranding_the_command() -> TestResult {
    use oteryn_protocol_oteryn::house_wrap as wire;
    assert_opaque_house_failure(
        wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
        wire::COMMAND_WRAP,
        wire::encode_catalogue_query(0).ok_or("wrap catalogue payload")?,
        true,
        OpaqueExit::Rejected,
    )
}

#[test]
fn house_sale_legacy_unavailability_preserves_sequenced_refusal() -> TestResult {
    use oteryn_protocol_oteryn::house_sale as wire;
    assert_opaque_house_failure(
        wire::CAPABILITY,
        wire::COMMAND,
        Vec::new(),
        true,
        OpaqueExit::Rejected,
    )
}
