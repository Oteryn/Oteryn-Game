use crate::gameplay_transport::connection::serve::run_connection_test;
use std::num::NonZeroU32;

// The fixture's definition index models one covered food item.
const FOOD_DEFINITION: NonZeroU32 = NonZeroU32::MIN;

/// Historical result fixture only: it supplies no NPC/current-fence or money authority.
/// Actual continuation admission/drain authority is qualified separately with native Root/PG.
struct RetainedBankOutcomeFixture {
    commands: RefCell<Vec<UseCommand>>,
    replacement_steps: RefCell<usize>,
    receipt_reads: Cell<usize>,
    unknown: Cell<bool>,
    ledger: crate::gameplay_transport::session_ingress::SessionCommands,
    closed_gate: bool,
    guard_deferred: bool,
}
impl FreshAdmissionAuthority for RetainedBankOutcomeFixture {
    fn session_commands(&self) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.ledger)
    }

    async fn enter_input(&self, _session: GameSessionId) -> Option<InputPermit<'_>> {
        if self.closed_gate {
            None
        } else {
            Some(InputPermit::ungated())
        }
    }
    async fn house_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        if self.guard_deferred {
            Err(crate::durability::DurabilityError::RootNotReady)
        } else {
            Ok(())
        }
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
    async fn step(&self, _: ExactActorRef, _: StepDirection) -> StepOutcome {
        *self.replacement_steps.borrow_mut() += 1;
        StepOutcome::rejected()
    }
    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        Some(Default::default())
    }

    async fn use_receipt_read_failure_is_terminal(&self, definition: NonZeroU32) -> bool {
        definition == FOOD_DEFINITION
    }

    async fn replay_or_fence(
        &self,
        _: AdmittedSession,
        _: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Result<
        Option<crate::durability::command_replay::CommandReceipt>,
        crate::durability::DurabilityError,
    > {
        self.receipt_reads.set(self.receipt_reads.get() + 1);
        Err(crate::durability::DurabilityError::Unavailable)
    }

    async fn resume_npc_bank(
        &self,
        _: ExactActorRef,
        command: UseCommand,
    ) -> Option<NpcTalkOutcome> {
        self.commands.borrow_mut().push(command);
        Some(NpcTalkOutcome {
            unknown: self.unknown.get(),
            inventory_changed: false,
            disposition: NpcIntentDisposition::Ok,
            conversation: None,
            window: None,
        })
    }
}

#[test]
fn pending_bank_ordinal_must_settle_before_a_replacement_stream_opens()
-> Result<(), Box<dyn Error>> {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::session_ingress::{
        CommandAction, SessionCommandStream, UseReceipt, WriteState,
    };
    use oteryn_protocol_oteryn::npc_service::{
        CAPABILITY_NPC_SERVICE_V1, NpcTalkIntent, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    run_connection_test(|| async {
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::default(),
            replacement_steps: RefCell::default(),
            receipt_reads: Cell::default(),
            unknown: Cell::new(true),
            ledger: Default::default(),
            closed_gate: false,
            guard_deferred: false,
        };
        let mut admitted = positioned()?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &[OfferedCapability { id: CAPABILITY_NPC_SERVICE_V1, requires: &[] }],
            &[CAPABILITY_NPC_SERVICE_V1],
        )
        .ok_or("Bank capability")?;
        let payload = encode_npc_talk_intent(&NpcTalkIntent {
            npc_actor: EntityRef { identity: [7; 16], generation: 1 },
            text: "yes".into(),
        })
        .map_err(|error| format!("{error:?}"))?;
        let mut stream = SessionCommandStream::open(Some(&authority.ledger), &admitted)
            .ok_or("original command stream")?;
        assert!(matches!(stream.begin_command(
            oteryn_protocol_oteryn::ClientCommandView {
                command_id: 1,
                command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                payload: &payload,
            },
            &admitted,
            0,
            false,
        ), Ok(CommandAction::Execute)));
        let original = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        authority.ledger.remember_use_wire(original, &payload).ok_or("original Bank wire")?;
        authority.ledger.set_use_receipt(original, Some(UseReceipt::BankTalk));
        authority.ledger.record_write(original, WriteState::IssuedUnknown);
        drop(stream);
        assert!(!authority.ledger.resumable(&admitted));
        assert!(SessionCommandStream::open(Some(&authority.ledger), &admitted).is_none());
        assert!(authority.ledger.pending_reconciliation(original));

        authority.ledger.complete_npc(original, NpcIntentDisposition::Ok).ok_or("Bank receipt")?;
        authority.ledger.recover_trade_continuity(&mut admitted).ok_or("Bank continuity")?;
        admitted.continuity.connection_generation = RESUMED_GENERATION;
        let (_, frames) = drive_session(
            &authority, admitted,
            &[command(RESUMED_GENERATION, 1, u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT), StepDirection::East)],
        ).await?;
        let reply = decode_wire_envelope(frames.last().ok_or("recovered Bank reply")?)?;
        let reply = oteryn_protocol_oteryn::decode_command_result(reply.payload())?;
        assert_eq!(reply.command_id, 1);
        assert_eq!(reply.status, CommandStatus::DuplicateReplay);
        assert_eq!(reply.payload, encode_npc_intent_result(NpcIntentDisposition::Ok));
        assert!(authority.commands.borrow().is_empty());
        assert_eq!(*authority.replacement_steps.borrow(), 0);
        Ok(())
    })
}

/// A resumed client may resend the original Bank command ID as a Forge world open,
/// well-formed or not. The original Bank outcome is replayed before any Forge
/// refusal, and the replacement bytes never run.
#[test]
fn resumed_forge_replacement_replays_the_original_bank_outcome() -> Result<(), Box<dyn Error>> {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::session_ingress::{
        CommandAction, SessionCommandStream, UseReceipt, WriteState,
    };
    use oteryn_protocol_oteryn::forge_world_open::{
        COMMAND_TYPE_FORGE_WORLD_OPEN, FORGE_ITEM_TYPE_IDS, Request,
    };
    use oteryn_protocol_oteryn::npc_service::{
        CAPABILITY_NPC_SERVICE_V1, NpcTalkIntent, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    let forge = Request {
        x: 1,
        y: 1,
        z: 7,
        stack_index: 0,
        item_type_id: FORGE_ITEM_TYPE_IDS[0],
    }
    .encode();
    for replacement in [forge.to_vec(), forge[..7].to_vec()] {
        run_connection_test(move || async move {
            let authority = RetainedBankOutcomeFixture {
                commands: RefCell::default(),
                replacement_steps: RefCell::default(),
                receipt_reads: Cell::default(),
                unknown: Cell::new(true),
                ledger: Default::default(),
                closed_gate: false,
                guard_deferred: false,
            };
            let mut admitted = positioned()?;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                &[OfferedCapability { id: CAPABILITY_NPC_SERVICE_V1, requires: &[] }],
                &[CAPABILITY_NPC_SERVICE_V1],
            )
            .ok_or("Bank capability")?;
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: EntityRef { identity: [7; 16], generation: 1 },
                text: "yes".into(),
            })
            .map_err(|error| format!("{error:?}"))?;
            let mut stream = SessionCommandStream::open(Some(&authority.ledger), &admitted)
                .ok_or("original command stream")?;
            assert!(matches!(
                stream.begin_command(
                    oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                        payload: &payload,
                    },
                    &admitted,
                    0,
                    false,
                ),
                Ok(CommandAction::Execute)
            ));
            let original = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
            authority.ledger.remember_use_wire(original, &payload).ok_or("original Bank wire")?;
            authority.ledger.set_use_receipt(original, Some(UseReceipt::BankTalk));
            authority.ledger.record_write(original, WriteState::IssuedUnknown);
            drop(stream);
            authority.ledger.complete_npc(original, NpcIntentDisposition::Ok).ok_or("Bank receipt")?;
            authority.ledger.recover_trade_continuity(&mut admitted).ok_or("Bank continuity")?;
            admitted.continuity.connection_generation = RESUMED_GENERATION;

            let mut frame = Vec::new();
            scalar(&mut frame, 1, 1);
            scalar(&mut frame, 2, u64::from(COMMAND_TYPE_FORGE_WORLD_OPEN));
            bytes(&mut frame, 4, &replacement);
            let (_, frames) =
                drive_session(&authority, admitted, &[envelope(7, RESUMED_GENERATION, &frame)])
                    .await?;
            let reply = decode_wire_envelope(frames.last().ok_or("recovered Bank reply")?)?;
            let reply = oteryn_protocol_oteryn::decode_command_result(reply.payload())?;
            assert_eq!(reply.command_id, 1);
            assert_eq!(reply.status, CommandStatus::DuplicateReplay);
            assert_eq!(reply.payload, encode_npc_intent_result(NpcIntentDisposition::Ok));
            assert!(authority.commands.borrow().is_empty());
            assert_eq!(*authority.replacement_steps.borrow(), 0);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn fresh_receipt_read_failure_sequences_refusal_and_keeps_stream() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
    use oteryn_protocol_oteryn::world_object::{
        CAPABILITY_ITEM_USE_V1, COMMAND_TYPE_USE_INTENT, UseIntent, UseTarget, decode_use_result,
        encode_item_use_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};

    run_connection_test(|| async {
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::default(),
            replacement_steps: RefCell::default(),
            receipt_reads: Cell::default(),
            unknown: Cell::new(false),
            ledger: Default::default(),
            closed_gate: false,
            guard_deferred: false,
        };
        let mut admitted = positioned()?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_ITEM_USE_V1,
            ],
        )
        .ok_or("item use capabilities")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .command_selected(COMMAND_TYPE_USE_INTENT)
        );
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(FOOD_DEFINITION),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        let input = encode_client_command(
            ADMITTED_GENERATION,
            &ClientCommandValue {
                command_id: 1,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        let next = command(
            ADMITTED_GENERATION,
            2,
            u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
            StepDirection::East,
        );
        let (end, frames) = drive_session(&authority, admitted, &[input, next]).await?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err("session should finish at client EOF".into());
        };
        let baseline = item_use_baseline(admitted)?;
        assert_eq!(frames.len(), baseline.len() + 2);
        assert_eq!(frames[..baseline.len()], baseline);
        let reply = decode_wire_envelope(&frames[baseline.len()])?;
        let reply = oteryn_protocol_oteryn::decode_command_result(reply.payload())?;
        assert_eq!(
            (reply.command_id, reply.status),
            (1, CommandStatus::Rejected)
        );
        assert_eq!(
            decode_use_result(reply.payload).map_err(|error| format!("{error:?}"))?,
            UseDisposition::Rejected
        );
        let next = decode_wire_envelope(&frames[baseline.len() + 1])?;
        let next = oteryn_protocol_oteryn::decode_command_result(next.payload())?;
        assert_eq!(next.command_id, 2);
        assert_eq!(authority.receipt_reads.get(), 1);
        assert_eq!(*authority.replacement_steps.borrow(), 1);
        assert_eq!(lost.continuity.next_command_id, 3);
        assert!(authority.ledger.resumable(&lost));
        Ok(())
    })
}

// Selecting ITEM_USE also selects the inventory and entity projections at join.
fn item_use_baseline(admitted: AdmittedSession) -> Result<[Vec<u8>; 3], Box<dyn Error>> {
    use crate::gameplay_transport::world_spatial::{
        PLACEHOLDER_ACTOR_DIRECTION, PLACEHOLDER_APPEARANCE_REF, PLACEHOLDER_HEALTH_PERCENT,
        encode_visibility_snapshot,
    };
    use oteryn_protocol_oteryn::item_view::{
        SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1, SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
        STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    };

    let actor = admitted.runtime_actor.ok_or("fixture actor")?;
    let observation = at(0);
    let (snapshot_type, spatial) = encode_visibility_snapshot(
        admitted.continuity.selected_capabilities.as_slice(),
        &WorldSpatialEntitiesSnapshot {
            content_generation: observation.content_generation,
            actor_position: observation.actor_position,
            own_identity: actor.placement_identity(),
            entities: vec![WorldSpatialEntity {
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                },
                position: observation.actor_position,
                detail: EntityDetail::Actor {
                    direction: PLACEHOLDER_ACTOR_DIRECTION,
                    appearance_ref: PLACEHOLDER_APPEARANCE_REF,
                    health_percent: PLACEHOLDER_HEALTH_PERCENT,
                },
                display_name: None,
                motion: None,
            }],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok(encode_single_chunk_snapshot(
        ADMITTED_GENERATION,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type,
                payload: &spatial,
            },
            empty_overlay_snapshot(),
            DomainSnapshot {
                domain_id: STATE_DOMAIN_CHARACTER_INVENTORY,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                payload: &[],
            },
            DomainSnapshot {
                domain_id: STATE_DOMAIN_OPEN_CONTAINER,
                revision: 1,
                snapshot_type: SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
                payload: &[],
            },
        ],
    )?)
}

#[test]
fn fresh_receipt_read_failure_disconnects_with_unresolved_source() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;

    run_connection_test(|| async {
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::default(),
            replacement_steps: RefCell::default(),
            receipt_reads: Cell::default(),
            unknown: Cell::new(false),
            ledger: Default::default(),
            closed_gate: false,
            guard_deferred: false,
        };
        let admitted = positioned()?;
        let input = use_command(
            ADMITTED_GENERATION,
            admitted.continuity.next_command_id,
            u64::from(COMMAND_TYPE_USE_INTENT),
            b"oteryn:placement/entry-chest",
            0,
        );
        let next = command(
            ADMITTED_GENERATION,
            2,
            u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
            StepDirection::East,
        );
        let (end, frames) = drive_session(&authority, admitted, &[input, next]).await?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("unresolved USE should disconnect, got {end:?}").into());
        };
        assert_eq!(authority.receipt_reads.get(), 1);
        assert_eq!(
            lost.continuity.next_command_id,
            admitted.continuity.next_command_id
        );
        assert_eq!(frames, baseline_at(ADMITTED_GENERATION));
        assert_eq!(*authority.replacement_steps.borrow(), 0);
        assert!(authority.ledger.resumable(&lost));
        Ok(())
    })
}

/// NPC-ECON-1: a fresh admission is the GameSession's first connection, so no original Bank
/// command can be retained. Its first command dispatches without a Bank journal lookup, even
/// when that lookup would be unknown (Bank storage unavailable), and a closed input gate
/// refuses it as usual instead of holding it.
#[test]
fn fresh_session_first_command_skips_retained_bank_lookup() -> Result<(), Box<dyn Error>> {
    run_connection_test(|| async {
        for closed_gate in [false, true] {
            let authority = RetainedBankOutcomeFixture {
                commands: RefCell::new(Vec::new()),
                replacement_steps: RefCell::new(0),
                receipt_reads: Cell::default(),
                unknown: Cell::new(true),
                ledger: Default::default(),
                closed_gate,
                guard_deferred: false,
            };
            let (end, frames) = drive_session(
                &authority,
                positioned()?,
                &[command(
                    ADMITTED_GENERATION,
                    1,
                    u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                    StepDirection::East,
                )],
            )
            .await?;
            assert!(authority.commands.borrow().is_empty());
            assert_eq!(
                *authority.replacement_steps.borrow(),
                usize::from(!closed_gate)
            );
            assert_eq!(frames.len(), baseline().len() + 1);
            assert_eq!(frames[..baseline().len()], baseline()[..]);
            assert!(
                matches!(end,ConnectionEnd::AdmittedThenDisconnected(admitted) if admitted.continuity.next_command_id==2)
            );
        }
        Ok(())
    })
}

/// A busy transfer fence refuses the input before the movement authority runs.
#[test]
fn deferred_step_reaches_session_as_typed_refusal() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::{ServerAcceptedValue, encode_server_accepted};
    use oteryn_session::{Admission, Session};

    run_connection_test(|| async {
        let mut admitted = positioned()?;
        admitted.continuity.house_input_pending = Some(true);
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::default(),
            replacement_steps: RefCell::default(),
            receipt_reads: Cell::default(),
            unknown: Cell::new(false),
            ledger: Default::default(),
            closed_gate: false,
            guard_deferred: true,
        };
        let (_, frames) = drive_session(
            &authority,
            admitted,
            &[command(
                ADMITTED_GENERATION,
                1,
                u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                StepDirection::East,
            )],
        )
        .await?;
        assert_eq!(*authority.replacement_steps.borrow(), 0);
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: ADMITTED_GENERATION,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })?;
        let (stream, mut peer) = tokio::io::duplex(65536);
        for frame in std::iter::once(accepted).chain(frames) {
            peer.write_all(&framed(&frame)).await?;
        }
        let mut session = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&CHARACTER)?,
                admission_material: b"deferred step",
                client_build_id: "node-boot",
                supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: std::time::Duration::from_secs(5),
            },
        )
        .await?;
        let response = session.step(StepDirection::East).await?;
        assert_eq!(response.status, CommandStatus::Rejected);
        assert_eq!(response.disposition, StepDisposition::Rejected);
        Ok(())
    })
}
