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
fn original_bank_command_precedes_replacement_text_npc_and_command_type()
-> Result<(), Box<dyn Error>> {
    run_connection_test(|| async {
        // A selected replacement cannot orphan accepted work at the same ordinal.
        // An unselected replacement leaves that ordinal available for reconciliation.
        for (kind, payload) in [
            (COMMAND_TYPE_NPC_TALK_INTENT, b"no".as_slice()),
            (
                COMMAND_TYPE_NPC_TALK_INTENT,
                b"different NPC bytes".as_slice(),
            ),
            (
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                b"replacement step".as_slice(),
            ),
            (
                oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                b"replacement use".as_slice(),
            ),
            (
                oteryn_protocol_oteryn::forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN,
                b"malformed replacement Forge request".as_slice(),
            ),
            (999, b"".as_slice()),
        ] {
            for guard_deferred in [false, true] {
                let authority = RetainedBankOutcomeFixture {
                    commands: RefCell::new(Vec::new()),
                    replacement_steps: RefCell::new(0),
                    unknown: Cell::new(false),
                    ledger: Default::default(),
                    closed_gate: false,
                    guard_deferred,
                };
                let mut command = Vec::new();
                scalar(&mut command, 1, 1);
                scalar(&mut command, 2, u64::from(kind));
                bytes(&mut command, 4, payload);
                let resumed = resumed_positioned()?;
                let (end, frames) = drive_session(
                    &authority,
                    resumed,
                    &[envelope(7, RESUMED_GENERATION, &command)],
                )
                .await?;
                assert_eq!(*authority.replacement_steps.borrow(), 0);
                if !resumed.continuity.selected_capabilities.command_selected(kind) {
                    assert!(authority.commands.borrow().is_empty());
                    assert_eq!(frames, baseline_at(RESUMED_GENERATION));
                    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(admitted)
                        if admitted.continuity.next_command_id == 1));
                    continue;
                }
                assert_eq!(authority.commands.borrow().len(), 1);
                assert_eq!(authority.commands.borrow()[0].command_id, 1);
                assert_eq!(
                    authority.commands.borrow()[0].game_session_id,
                    GameSessionId::decode(&SESSION)?
                );
                let mut expected = baseline_at(RESUMED_GENERATION);
                expected.push(encode_command_result(
                    RESUMED_GENERATION,
                    1,
                    1,
                    CommandStatus::Accepted,
                    &encode_npc_intent_result(NpcIntentDisposition::Ok),
                )?);
                assert_eq!(frames, expected);
                assert!(
                    matches!(end,ConnectionEnd::AdmittedThenDisconnected(admitted) if admitted.continuity.next_command_id==2)
                );
            }
        }
        Ok(())
    })
}

#[test]
fn unresolved_original_bank_work_disconnects_without_dispatching_replacement()
-> Result<(), Box<dyn Error>> {
    run_connection_test(|| async {
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::new(Vec::new()),
            replacement_steps: RefCell::new(0),
            unknown: Cell::new(true),
            ledger: Default::default(),
            closed_gate: false,
            guard_deferred: false,
        };
        let (end, frames) = drive_session(
            &authority,
            resumed_positioned()?,
            &[command(
                RESUMED_GENERATION,
                1,
                u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                StepDirection::East,
            )],
        )
        .await?;
        assert_eq!(frames, baseline_at(RESUMED_GENERATION));
        assert_eq!(*authority.replacement_steps.borrow(), 0);
        assert!(
            matches!(end,ConnectionEnd::AdmittedThenDisconnected(admitted) if admitted.continuity.next_command_id==1)
        );
        let ConnectionEnd::AdmittedThenDisconnected(mut lost) = end else {
            return Err("expected recovery disconnect".into());
        };
        assert!(authority.ledger.resumable(&lost));
        lost.continuity.connection_generation += 1;
        authority.unknown.set(false);
        let (_, frames) = drive_session(
            &authority,
            lost,
            &[command(
                lost.continuity.connection_generation,
                1,
                u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                StepDirection::East,
            )],
        ).await?;
        let reply = decode_wire_envelope(frames.last().ok_or("recovered Bank reply")?)?;
        let reply = oteryn_protocol_oteryn::decode_command_result(reply.payload())?;
        assert_eq!(reply.command_id, 1);
        assert_eq!(reply.status, CommandStatus::Accepted);
        assert_eq!(reply.payload, encode_npc_intent_result(NpcIntentDisposition::Ok));
        assert_eq!(authority.commands.borrow().len(), 2);
        assert_eq!(*authority.replacement_steps.borrow(), 0);
        Ok(())
    })
}

#[test]
fn closed_input_gate_leaves_original_bank_command_unanswered() -> Result<(), Box<dyn Error>> {
    run_connection_test(|| async {
        let authority = RetainedBankOutcomeFixture {
            commands: RefCell::new(Vec::new()),
            replacement_steps: RefCell::new(0),
            unknown: Cell::new(false),
            ledger: Default::default(),
            closed_gate: true,
            guard_deferred: false,
        };
        let (end, frames) = drive_session(
            &authority,
            resumed_positioned()?,
            &[command(
                RESUMED_GENERATION,
                1,
                u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT),
                StepDirection::East,
            )],
        )
        .await?;
        assert_eq!(frames, baseline_at(RESUMED_GENERATION));
        assert!(authority.commands.borrow().is_empty());
        assert_eq!(*authority.replacement_steps.borrow(), 0);
        assert!(
            matches!(end,ConnectionEnd::AdmittedThenDisconnected(admitted) if admitted.continuity.next_command_id==1)
        );
        Ok(())
    })
}

#[test]
fn unreadable_owner_receipt_disconnects_before_reserving_an_ordinal()
-> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let authority = RetainedBankOutcomeFixture {
                    commands: RefCell::default(),
                    replacement_steps: RefCell::default(),
                    unknown: Cell::new(false),
                    ledger: Default::default(),
                    closed_gate: false,
                    guard_deferred: false,
                };
                let admitted = positioned()?;
                let kind = oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
                assert!(admitted.continuity.selected_capabilities.command_selected(kind));
                let input = use_command(ADMITTED_GENERATION, 1, u64::from(kind), b"oteryn:placement/entry-chest", 0);
                let (end, frames) = drive_session(&authority, admitted, &[input]).await?;
                let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                    return Err("receipt read failure must close for recovery".into());
                };
                assert_eq!(frames, baseline_at(ADMITTED_GENERATION));
                assert_eq!(lost.continuity.next_command_id, 1);
                assert!(authority.ledger.resumable(&lost));
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "receipt probe test thread panicked")?
        .map_err(Into::into)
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
