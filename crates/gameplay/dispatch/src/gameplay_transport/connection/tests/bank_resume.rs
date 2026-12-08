use crate::gameplay_transport::connection::serve::run_connection_test;

/// Historical result fixture only: it supplies no NPC/current-fence or money authority.
/// Actual continuation admission/drain authority is qualified separately with native Root/PG.
struct RetainedBankOutcomeFixture {
    commands: RefCell<Vec<UseCommand>>,
    replacement_steps: RefCell<usize>,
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
    async fn replay_or_fence(
        &self,
        _: AdmittedSession,
        _: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Result<Option<crate::durability::command_replay::CommandReceipt>, crate::durability::DurabilityError> {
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

#[test]
fn fresh_receipt_read_failure_sequences_refusal_and_keeps_stream() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};

    run_connection_test(|| async {
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::default(),
            replacement_steps: RefCell::default(),
            unknown: Cell::new(false),
            ledger: Default::default(),
            closed_gate: false,
            guard_deferred: false,
        };
        let admitted = positioned()?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .command_selected(COMMAND_TYPE_USE_INTENT)
        );
        let input = use_command(
            ADMITTED_GENERATION,
            1,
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
            return Err("session should finish at client EOF".into());
        };
        let baseline = baseline_at(ADMITTED_GENERATION);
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
        assert_eq!(*authority.replacement_steps.borrow(), 1);
        assert_eq!(lost.continuity.next_command_id, 3);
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
        let admitted = positioned()?;
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::default(),
            replacement_steps: RefCell::default(),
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
