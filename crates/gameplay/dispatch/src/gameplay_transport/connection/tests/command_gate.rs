use super::*;
use crate::durability::{DurabilityError, item_transfer::CurrentCharacterItemFence};
use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use oteryn_protocol_oteryn::{
    ClientCommandValue, decode_command_result, encode_client_command,
    weapon_proficiency_receipt::{
        CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1, COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT, Reply,
        Request, Submission,
    },
    weapon_proficiency_state::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
};
use std::num::NonZeroU64;

type CommandResults = Vec<(u64, CommandStatus, Vec<u8>)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Blocked {
    Input,
    Guard,
}

#[derive(Default)]
struct GateAuthority {
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
    bank: Cell<usize>,
    bank_holder_busy: bool,
    training: Cell<usize>,
    inputs: Cell<usize>,
    guards: Cell<usize>,
    lookups: Cell<usize>,
    transfers: Cell<usize>,
    block: Cell<Option<Blocked>>,
}

impl FreshAdmissionAuthority for GateAuthority {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        Some(crate::gameplay_transport::item_view::InventoryItems::default())
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn enter_input(&self, _: GameSessionId) -> Option<InputPermit<'_>> {
        self.inputs.set(self.inputs.get() + 1);
        if self.block.get() == Some(Blocked::Input) {
            self.block.set(None);
            std::future::pending::<()>().await;
        }
        Some(InputPermit::ungated())
    }

    async fn activity_transfer_input(&self, _: AdmittedSession) -> Result<(), DurabilityError> {
        self.guards.set(self.guards.get() + 1);
        if self.block.get() == Some(Blocked::Guard) {
            self.block.set(None);
            std::future::pending::<()>().await;
        }
        Ok(())
    }

    async fn resume_npc_bank(&self, _: ExactActorRef, _: UseCommand) -> Option<NpcTalkOutcome> {
        self.bank.set(self.bank.get() + 1);
        self.bank_holder_busy.then_some(NpcTalkOutcome {
            unknown: true,
            disposition: oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
            conversation: None,
            window: None,
            inventory_changed: false,
        })
    }

    async fn training_activity(&self, _: AdmittedSession, _: u32) -> Option<bool> {
        self.training.set(self.training.get() + 1);
        Some(true)
    }

    async fn house_transfer(
        &self,
        _: AdmittedSession,
        _: u64,
        _: &[u8],
    ) -> crate::gameplay_transport::house_transfer::TransferResult {
        self.transfers.set(self.transfers.get() + 1);
        crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
            crate::gameplay_transport::ReceiptReadFailure::Unavailable,
        )
    }

    async fn weapon_proficiency_receipt_query(
        &self,
        _: AdmittedSession,
        _: Request,
    ) -> Option<Vec<u8>> {
        self.lookups.set(self.lookups.get() + 1);
        Reply::NotFound.encode()
    }
}

fn selected() -> Result<SelectedCapabilities, Box<dyn Error>> {
    let selected = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            oteryn_protocol_oteryn::weapon_proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
            CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
            CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
        ],
    )
    .ok_or("receipt capabilities")?;
    assert!(selected.command_selected(COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT));
    Ok(selected)
}

fn lookup(admitted: AdmittedSession, ordinal: u64) -> Result<Vec<u8>, Box<dyn Error>> {
    let payload = Request {
        actor_placement: [1; 16],
        original_session: admitted.game_session_id,
        original_command_id: NonZeroU64::MIN,
        submission: Submission::Select,
    }
    .encode();
    Ok(encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: ordinal,
            command_type: COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
            payload: &payload,
        },
    )?)
}

fn results(frames: &[Vec<u8>]) -> Result<CommandResults, Box<dyn Error>> {
    let mut results = Vec::new();
    for frame in frames {
        let envelope = decode_wire_envelope(frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            results.push((result.command_id, result.status, result.payload.to_vec()));
        }
    }
    Ok(results)
}

fn on_thread(
    case: impl FnOnce() -> Result<(), Box<dyn Error>> + Send + 'static,
) -> Result<(), Box<dyn Error>> {
    oteryn_task_supervisor::spawn_thread_supervised("command-gate", 64 << 20, move || {
        case().map_err(|error| error.to_string())
    })?
    .join()
    .map_err(|_| "command gate scenario panicked")?
    .map_err(Into::into)
}

fn fence(
    admitted: AdmittedSession,
    runtime_scope: RuntimeScopeRefV1,
) -> Result<CurrentCharacterItemFence, Box<dyn Error>> {
    Ok(CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(CHARACTER)
            .map_err(|error| format!("{error:?}"))?,
        game_session_id: admitted.game_session_id,
        connection_generation: ConnectionGeneration::new(admitted.continuity.connection_generation)
            .map_err(|error| format!("{error:?}"))?,
        character_lease_generation: 1,
        runtime_scope,
        scope_ownership_generation: ScopeOwnershipGeneration::new(1)
            .map_err(|error| format!("{error:?}"))?,
    })
}

#[test]
fn command_gate_replay_checks_original_capability_and_generation() -> Result<(), Box<dyn Error>> {
    on_thread(|| {
        run(async {
            let authority = GateAuthority::default();
            let mut original = positioned()?;
            original.continuity.selected_capabilities = selected()?;
            let (end, frames) =
                drive_session(&authority, original, &[lookup(original, 1)?]).await?;
            assert_eq!(results(&frames)?, [(1, CommandStatus::Accepted, vec![0])]);
            let ConnectionEnd::AdmittedThenDisconnected(mut resumed) = end else {
                return Err(format!("{end:?}").into());
            };
            resumed.continuity.connection_generation = RESUMED_GENERATION;
            let mut stale_generation = resumed;
            stale_generation.item_fence = Some(fence(
                original,
                original
                    .runtime_actor
                    .ok_or("original actor")?
                    .runtime_scope(),
            )?);
            let mut stale_actor = resumed;
            stale_actor.runtime_actor = Some(ExactActorRef::transport_fixture(
                stale_actor.world_id,
                ChannelId::decode(&uuid_v7(0x66))?,
            ));
            for stale in [stale_generation, stale_actor] {
                let (end, frames) = drive_session(&authority, stale, &[lookup(stale, 1)?]).await?;
                assert!(results(&frames)?.is_empty());
                assert!(matches!(end, ConnectionEnd::AdmittedThenControlLost(ended)
                if ended.continuity.server_sequence == resumed.continuity.server_sequence));
            }
            // Production keeps its selection across resume. An injected narrower
            // selection exercises the retained type check against a core retry.
            resumed.continuity.selected_capabilities = SelectedCapabilities::NONE;
            let retransmission = command(
                RESUMED_GENERATION,
                1,
                u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                StepDirection::East,
            );
            let (_, frames) = drive_session(&authority, resumed, &[retransmission]).await?;
            assert_eq!(
                results(&frames)?,
                [(1, CommandStatus::DuplicateReplay, Vec::new())]
            );
            assert_eq!(authority.lookups.get(), 1);
            Ok(())
        })
    })
}

#[test]
fn command_gate_unused_resumed_ordinal_skips_bank_even_if_holder_is_busy()
-> Result<(), Box<dyn Error>> {
    on_thread(|| {
        run(async {
            for (caps, status, payload) in [
                (SelectedCapabilities::NONE, CommandStatus::Rejected, vec![]),
                (selected()?, CommandStatus::Accepted, vec![0]),
            ] {
                let authority = GateAuthority {
                    bank_holder_busy: true,
                    ..Default::default()
                };
                let mut resumed = resumed_positioned()?;
                resumed.continuity.selected_capabilities = caps;
                let (_, frames) = drive_session(
                    &authority,
                    resumed,
                    &[lookup(resumed, 1)?, lookup(resumed, 2)?],
                )
                .await?;
                assert_eq!(authority.bank.get(), 0);
                assert_eq!(
                    results(&frames)?,
                    [(1, status, payload.clone()), (2, status, payload),]
                );
            }
            Ok(())
        })
    })
}

#[test]
fn command_gate_unselected_lookup_never_enters_training_or_input_guards()
-> Result<(), Box<dyn Error>> {
    on_thread(|| {
        run(async {
            let authority = GateAuthority::default();
            let admitted = positioned()?;
            let (_, frames) = drive_session(&authority, admitted, &[lookup(admitted, 1)?]).await?;
            assert_eq!(authority.training.get(), 0);
            assert_eq!(authority.inputs.get(), 0);
            assert_eq!(authority.guards.get(), 0);
            assert_eq!(authority.lookups.get(), 0);
            assert_eq!(
                results(&frames)?,
                [(1, CommandStatus::Rejected, Vec::new())]
            );
            Ok(())
        })
    })
}

#[test]
fn command_gate_house_lookup_refuses_input_and_guard_timeouts_then_routes()
-> Result<(), Box<dyn Error>> {
    on_thread(|| {
        run(async {
            tokio::time::pause();
            let mut admitted = positioned()?;
            admitted.continuity.selected_capabilities = selected()?;
            admitted.item_fence = Some(fence(
                admitted,
                RuntimeScopeRefV1::instance(admitted.world_id, uuid_v7(0x66))
                    .map_err(|error| format!("{error:?}"))?,
            )?);
            for blocked in [Blocked::Input, Blocked::Guard] {
                let authority = GateAuthority {
                    block: Cell::new(Some(blocked)),
                    ..Default::default()
                };
                let (_, frames) = drive_session(
                    &authority,
                    admitted,
                    &[lookup(admitted, 1)?, lookup(admitted, 2)?],
                )
                .await?;
                assert_eq!(
                    results(&frames)?,
                    [
                        (1, CommandStatus::Rejected, Vec::new()),
                        (2, CommandStatus::Accepted, vec![0]),
                    ],
                );
                assert_eq!(authority.lookups.get(), 1);
            }
            Ok(())
        })
    })
}

#[test]
fn command_gate_channel_replays_typed_house_transfer_refusal() -> Result<(), Box<dyn Error>> {
    replay_house_transfer_refusal(false)
}

#[test]
fn command_gate_house_replays_typed_house_transfer_refusal() -> Result<(), Box<dyn Error>> {
    replay_house_transfer_refusal(true)
}

fn replay_house_transfer_refusal(in_house: bool) -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::house_transfer::{
        COMMAND_TYPE_HOUSE_TRANSFER, HouseTransferRefusal, decode_house_transfer_refusal,
    };

    on_thread(move || {
        run(async {
            let authority = GateAuthority::default();
            let mut admitted = positioned()?;
            let scope = if in_house {
                RuntimeScopeRefV1::instance(admitted.world_id, uuid_v7(0x66))
                    .map_err(|error| format!("{error:?}"))?
            } else {
                RuntimeScopeRefV1::channel(admitted.world_id, admitted.channel_id)
            };
            admitted.item_fence = Some(fence(admitted, scope)?);
            assert!(
                !admitted
                    .continuity
                    .selected_capabilities
                    .command_selected(COMMAND_TYPE_HOUSE_TRANSFER)
            );
            let mut payload = Vec::new();
            scalar(&mut payload, 1, if in_house { 2 } else { 1 });
            bytes(&mut payload, 2, b"oteryn:content.house.fixture");
            let command = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_HOUSE_TRANSFER,
                    payload: &payload,
                },
            )?;
            let (_, frames) =
                drive_session(&authority, admitted, &[command.clone(), command]).await?;
            assert_eq!(authority.transfers.get(), 0);
            assert_eq!(
                results(&frames)?
                    .into_iter()
                    .map(|(id, status, payload)| (
                        id,
                        status,
                        decode_house_transfer_refusal(&payload)
                    ))
                    .collect::<Vec<_>>(),
                [
                    (
                        1,
                        CommandStatus::Rejected,
                        Some(HouseTransferRefusal::CapabilityRequired)
                    ),
                    (
                        1,
                        CommandStatus::DuplicateReplay,
                        Some(HouseTransferRefusal::CapabilityRequired),
                    ),
                ]
            );
            Ok(())
        })
    })
}
