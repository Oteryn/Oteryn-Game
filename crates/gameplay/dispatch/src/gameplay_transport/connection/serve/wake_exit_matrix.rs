//! Inject receipt facts after production ingress reserves the original wire command.
use super::*;
use crate::gameplay_transport::session_ingress::{SessionCommands, UseReceipt};
use crate::gameplay_transport::{PendingCommand, ReceiptReadFailure, WriteState};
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

async fn matrix_case(
    selected: SelectedCapabilities,
    house: bool,
    id: u32,
    fault: Fault,
) -> TestResult {
    let admitted = admitted_for_matrix(selected)?;
    let authority = Authority::default();
    authority.commands.admit(admitted.game_session_id);
    let (mut server, mut client) = tokio::io::duplex(1 << 17);
    let wire = [0xA7, 0x18];
    let serving = async {
        let end = if house {
            let mut integrity = integrity::Integrity::default();
            match Box::pin(house_transfer::serve(
                &mut server,
                admitted,
                &authority,
                &authority,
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
                    return Err(format!(
                        "unexpected House transition: {:?}",
                        result.game_session_id
                    )
                    .into());
                }
                Err(end) => *end,
            }
        } else {
            Box::pin(crate::gameplay_transport::connection::serve_admitted(
                &mut server,
                admitted,
                &authority,
                IDLE_LIVENESS,
            ))
            .await
        };
        drop(server);
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(end)
    };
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
