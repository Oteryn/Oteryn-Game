use super::*;
use crate::durability::item_transfer::{CommittedItemTransfer, ItemTransferOutcome, TransferShape};
use crate::foundation::{ChannelRuntimeV1, MovementPositionSnapshot, NodeId};
use crate::gameplay_transport::container_view::ContainerPlan;
use crate::gameplay_transport::item_move::CorpsePickupError;
use crate::gameplay_transport::item_view::UseItemTarget;
use oteryn_protocol_oteryn::item_view::{
    COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, encode_item_move_intent,
};
use std::cell::RefCell;
use std::num::NonZeroU32;

#[test]
fn expired_parked_hotkey_without_write_is_refused_in_sequence() -> TestResult {
    parked_hotkey_scenario(None)
}

// Routed PostgreSQL: only a live holder connection can return (see `parked_hotkey_scenario`).
#[test]
fn holder_return_wakes_parked_command_before_deadline() -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    parked_hotkey_scenario(Some(admin))
}

#[test]
fn committed_map_mint_is_replayed_before_retryable_preflight() {
    let pickup =
        include_str!("../../../../../dispatch-movement/src/gameplay_transport/loop_map_pickup.rs");
    let receipt = pickup.find("let committed_mint = match");
    let preflight = pickup.find("preflight_map_item_loop_pickup");
    assert!(receipt.is_some());
    assert!(preflight.is_some());
    assert!(receipt < preflight);
    assert!(pickup.contains("if committed_mint.is_none()"));
}

#[derive(Clone, Copy)]
enum FailedReceiptReader {
    Equipment,
    Loop,
}

#[derive(Default)]
struct MoveOwner {
    failed_receipt_reader: Option<FailedReceiptReader>,
    hotkey_read_failed: bool,
    hotkey_ack_lost: bool,
    receipt_read_failures: Cell<u32>,
    park_committed_move: bool,
    autowalk_position: Option<MovementPositionSnapshot>,
    autowalk_input_denied: bool,
    autowalk_activity_read_fails: bool,
    autowalk_retry_delay: Option<std::time::Duration>,
    autowalk_holder_deadline: Cell<Option<tokio::time::Instant>>,
    move_attempts: Cell<usize>,
    holder: Option<crate::durability::DurabilityRoot>,
    holder_released: Cell<bool>,
    guard_busy: Cell<bool>,
    guard_reads: Cell<usize>,
    pacing: RefCell<crate::gameplay_transport::attack::ChannelAttackStates>,
    step_calls: Cell<usize>,
    step_busy: Cell<bool>,
    hotkey_calls: Cell<usize>,
    hotkey_busy: Cell<bool>,
    input_delay: Cell<std::time::Duration>,
    sql_attempts: Option<Cell<usize>>,
    transport_only: bool,
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
    moved: Cell<bool>,
    mail_posted: Cell<bool>,
    purchases: Cell<u8>,
    npc_outcome_unknown: bool,
    npc_guard_failure: Cell<Option<crate::durability::DurabilityError>>,
    npc_commands: Option<crate::gameplay_transport::session_ingress::SessionCommands>,
    inventory_busy: Cell<bool>,
    corpse_busy: Cell<bool>,
    corpse_reads: Cell<usize>,
    refused: Cell<bool>,
    reads: Cell<usize>,
    background_operations: Cell<usize>,
}

fn item(tag: u8) -> ViewItem {
    ViewItem {
        appearance_id: 0,
        key: ItemKey::Instance([tag; 16]),
        item_definition_ref: NonZeroU32::MIN,
        count: NonZeroU32::MIN,
        sub_type: 0,
    }
}

const CORPSE: ItemKey =
    ItemKey::Entity([7; oteryn_protocol_oteryn::world_spatial_entities::ENTITY_IDENTITY_BYTES]);

fn corpse_observation(moved: bool) -> ItemTargetObservation {
    let position = observation().actor_position;
    ItemTargetObservation {
        actor: position,
        target: UseItemTarget::Corpse {
            position,
            contents: if moved { Vec::new() } else { vec![item(3)] },
        },
    }
}

impl FreshAdmissionAuthority for MoveOwner {
    async fn pending_activity_switch(
        &self,
        _: AdmittedSession,
    ) -> Result<Option<crate::gameplay_transport::activity_runtime::ActivityConnectionSwitch>, ()>
    {
        if self.autowalk_activity_read_fails && self.step_calls.get() == 1 {
            return Err(());
        }
        Ok(None)
    }

    async fn enter_input(
        &self,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::input_gate::InputPermit<'_>> {
        if self.autowalk_input_denied && self.step_calls.get() != 0 {
            return None;
        }
        if self.step_calls.get() != 0
            && let Some(delay) = self.autowalk_retry_delay
        {
            tokio::time::sleep(delay).await;
        }
        let delay = self.input_delay.get();
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        Some(crate::gameplay_transport::input_gate::InputPermit::ungated())
    }
    async fn item_walk_route(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: crate::gameplay_transport::AutoWalkTarget,
    ) -> Result<Option<crate::gameplay_transport::AutoWalkRoute>, ()> {
        Ok(self
            .autowalk_position
            .map(|expected| crate::gameplay_transport::AutoWalkRoute {
                deferred: false,
                follow: None,
                expected,
                steps: [StepDirection::East].into(),
            }))
    }

    async fn item_walk_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        expected: MovementPositionSnapshot,
        _: StepDirection,
        _: Option<(ExactActorRef, MovementPositionSnapshot)>,
    ) -> (
        StepOutcome,
        Option<std::time::Duration>,
        Option<MovementPositionSnapshot>,
    ) {
        assert_eq!(Some(expected), self.autowalk_position);
        self.autowalk_holder_deadline
            .set(crate::durability::holder_deadline());
        self.step_calls.set(self.step_calls.get() + 1);
        // Model the committed item relocation performed by the doorway STEP callback.
        crate::gameplay_transport::record_committed();
        let mut outcome = StepOutcome::rejected();
        outcome.disposition = StepDisposition::Moved;
        (outcome, None, Some(expected))
    }

    async fn item_walk_valid(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        expected: MovementPositionSnapshot,
    ) -> bool {
        Some(expected) == self.autowalk_position
    }

    async fn begin_actor_step(
        &self,
        actor: ExactActorRef,
        holder: &std::sync::Arc<()>,
    ) -> Option<tokio::time::Instant> {
        self.pacing
            .borrow_mut()
            .begin_step(actor, holder, tokio::time::Instant::now())
    }

    async fn record_actor_step_deadline(
        &self,
        actor: ExactActorRef,
        holder: &std::sync::Arc<()>,
        due: Option<tokio::time::Instant>,
    ) {
        self.pacing.borrow_mut().record_step_deadline(
            actor,
            holder,
            tokio::time::Instant::now(),
            due,
        );
    }

    async fn paced_step(
        &self,
        actor: ExactActorRef,
        _: GameSessionId,
        _: StepDirection,
    ) -> (StepOutcome, Option<std::time::Duration>) {
        self.step_calls.set(self.step_calls.get() + 1);
        if self.step_busy.get() {
            assert!(
                self.pacing
                    .borrow()
                    .step_deadline(actor, tokio::time::Instant::now())
                    .is_some()
            );
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
        }
        (StepOutcome::rejected(), None)
    }

    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.npc_commands
            .as_ref()
            .or_else(|| (!self.transport_only).then_some(&self.commands))
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.guard_reads.set(self.guard_reads.get() + 1);
        if let Some(error) = self.npc_guard_failure.take() {
            return Err(error);
        }
        if self.guard_busy.get() || (self.hotkey_ack_lost && self.guard_reads.get() == 1) {
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            return Err(crate::durability::DurabilityError::RootNotReady);
        }
        if self.holder_released.get() {
            return Err(crate::durability::DurabilityError::RootPassDeadlineExceeded);
        }
        Ok(())
    }

    async fn committed_equipment_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<ItemMoveOutcome> {
        if matches!(
            self.failed_receipt_reader,
            Some(FailedReceiptReader::Equipment)
        ) && !self.guard_busy.get()
        {
            self.receipt_read_failures
                .set(self.receipt_read_failures.get() + 1);
            return crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            );
        }
        if self.holder_released.get() {
            crate::gameplay_transport::ReceiptOutcome::Committed(ItemMoveOutcome::Moved)
        } else {
            crate::gameplay_transport::ReceiptOutcome::not_issued()
        }
    }

    async fn committed_loop_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<ItemMoveOutcome> {
        if matches!(self.failed_receipt_reader, Some(FailedReceiptReader::Loop))
            && !self.guard_busy.get()
        {
            self.receipt_read_failures
                .set(self.receipt_read_failures.get() + 1);
            return crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            );
        }
        crate::gameplay_transport::ReceiptOutcome::not_issued()
    }

    async fn hotkey_equip(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: oteryn_protocol_oteryn::hotkey_equip::Request,
    ) -> Result<
        crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
        crate::durability::HolderBusy,
    > {
        self.hotkey_calls.set(self.hotkey_calls.get() + 1);
        if self.hotkey_ack_lost {
            crate::gameplay_transport::record_unresolved();
            return Ok(crate::gameplay_transport::current_write()
                .observe(crate::gameplay_transport::WriteState::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                ))
                .map(|()| ItemMoveOutcome::Moved));
        }
        if self.hotkey_read_failed {
            self.receipt_read_failures
                .set(self.receipt_read_failures.get() + 1);
            return Ok(crate::gameplay_transport::current_write()
                .observe(crate::gameplay_transport::WriteState::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable,
                ))
                .map(|()| ItemMoveOutcome::Moved));
        }
        if self.hotkey_busy.get() {
            return Err(crate::durability::HolderBusy::for_test());
        }
        Ok(crate::gameplay_transport::ReceiptOutcome::Committed(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
        ))
    }

    fn item_move_holder_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        self.holder.as_ref()
    }

    async fn background_operation<F: Future>(&self, future: F) -> F::Output {
        self.background_operations
            .set(self.background_operations.get() + 1);
        future.await
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(observation())
    }

    async fn quick_loot_wire(
        &self,
        _: AdmittedSession,
        _: UseCommand,
        _: oteryn_protocol_oteryn::quick_loot::QuickLootRequest,
    ) -> Option<(CommandStatus, Vec<u8>)> {
        use oteryn_protocol_oteryn::quick_loot as wire;
        self.moved.set(true);
        Some((
            CommandStatus::Accepted,
            wire::encode_quick_loot_result(&wire::QuickLootResult {
                items: vec![wire::QuickLootItemResult {
                    item: [3; 16],
                    accepted: true,
                }],
                committed_corpse_count: None,
            })
            .ok()?,
        ))
    }

    async fn mail_command(
        &self,
        _: ExactActorRef,
        _: AdmittedSession,
        _: u64,
        _: &[u8],
        item: Option<ItemKey>,
        _: Option<ItemKey>,
    ) -> Option<oteryn_protocol_oteryn::mail::MailOutcome> {
        if item != Some(ItemKey::Instance([2; 16])) {
            return Some(oteryn_protocol_oteryn::mail::MailOutcome::Rejected);
        }
        self.mail_posted.set(true);
        Some(oteryn_protocol_oteryn::mail::MailOutcome::Posted)
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        if self.inventory_busy.get() {
            return None;
        }
        let mut entries = Vec::new();
        if !self.mail_posted.get() {
            entries.push(item(2));
        }
        if self.moved.get() {
            entries.push(item(3));
        }
        entries.extend((0..self.purchases.get()).map(|index| item(index + 4)));
        Some(InventoryItems {
            main_backpack: Some(item(1)),
            entries,
            equipment: Vec::new(),
        })
    }

    async fn observe_item_target(
        &self,
        _: ExactActorRef,
        target: ItemKey,
    ) -> Option<ItemTargetObservation> {
        assert_eq!(target, CORPSE);
        self.corpse_reads.set(self.corpse_reads.get() + 1);
        if self.moved.get() && self.corpse_busy.get() {
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            return None;
        }
        Some(corpse_observation(self.moved.get()))
    }

    async fn take_corpse_entry(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        corpse: ItemKey,
        entry: ItemKey,
    ) -> Result<ItemTransferOutcome, CorpsePickupError> {
        assert_eq!(corpse, CORPSE);
        assert_eq!(entry, item(3).key);
        assert!(!self.moved.replace(true));
        if self.park_committed_move {
            crate::gameplay_transport::record_committed();
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            return Err(CorpsePickupError::Transfer(
                crate::durability::item_transfer::ItemTransferError::Unavailable(
                    crate::durability::DurabilityError::Unavailable,
                ),
            ));
        }
        Ok(ItemTransferOutcome::Committed(CommittedItemTransfer {
            transaction_id: [1; 16],
            event_id: [2; 16],
            occurred_at_unix_ms: 0,
            envelope_sha256: [3; 32],
            shape: TransferShape::NewEntry,
            source_item_instance_id: [3; 16],
            source_quantity_before: 1,
            source_quantity_after: 0,
            receiver: None,
            destination: None,
        }))
    }

    async fn npc_trade_with_delivery(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        intent: oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        _: bool,
    ) -> NpcTradeStep {
        assert_eq!(
            intent.side,
            oteryn_protocol_oteryn::npc_service::NpcTradeSide::Buy
        );
        self.purchases.set(self.purchases.get() + 1);
        if self.npc_outcome_unknown {
            NpcTradeStep::Unknown
        } else {
            NpcTradeStep::Traded
        }
    }

    async fn observe_character_equipment(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
        Some(Vec::new())
    }

    async fn observe_container(
        &self,
        _: ExactActorRef,
        _: Option<CurrentCharacterItemFence>,
        target: ItemKey,
    ) -> Option<ContainerObservation> {
        assert_eq!(target, item(2).key);
        self.reads.set(self.reads.get() + 1);
        if self.refused.get() {
            return None;
        }
        Some(ContainerObservation::Container {
            carried: true,
            parent: Some(item(1).key),
            capacity: 20,
            entries: if self.moved.get() {
                Vec::new()
            } else {
                vec![item(3)]
            },
        })
    }

    async fn move_loop_item(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        request: crate::gameplay_transport::item_move::LoopMove,
    ) -> crate::gameplay_transport::item_move::LoopMoveResult {
        if self.autowalk_position.is_some() {
            use crate::gameplay_transport::item_move::LoopMoveResult;
            assert_eq!(request.item, item(2).key);
            let attempts = self.move_attempts.get();
            self.move_attempts.set(attempts + 1);
            return if attempts == 0 {
                LoopMoveResult::TooFar
            } else {
                LoopMoveResult::HolderBusy(crate::durability::HolderBusy::for_test())
            };
        }
        assert_eq!(request.item, item(3).key);
        if let Some(attempts) = &self.sql_attempts {
            attempts.set(attempts.get() + 1);
            // Exhaust the budget doing owner work, after the frame is dequeued.
            tokio::time::advance(crate::gameplay_transport::COMMAND_HOLDER_WINDOW).await;
            return crate::gameplay_transport::item_move::LoopMoveResult::Retry;
        }
        if let Some(root) = &self.holder {
            assert!(matches!(
                root.checkout_semantic_pass().checkout_outcome(),
                crate::durability::CheckoutOutcome::Busy(_)
            ));
            return crate::gameplay_transport::item_move::LoopMoveResult::HolderBusy(
                crate::durability::HolderBusy::for_test(),
            );
        }
        self.moved.set(true);
        self.refused.set(true);
        crate::gameplay_transport::item_move::LoopMoveResult::Committed
    }
}

#[test]
fn item_move_keeps_too_far_when_autowalk_arrives_without_input() -> TestResult {
    interrupted_item_move_autowalk(true, false, false)
}

#[test]
fn item_move_expiry_ignores_the_autowalk_steps_item_commit() -> TestResult {
    interrupted_item_move_autowalk(false, false, false)
}

#[test]
fn unavailable_read_after_autowalk_step_completes_unissued_item_move() -> TestResult {
    interrupted_item_move_autowalk(false, true, false)
}

#[test]
fn item_move_autowalk_retry_keeps_holder_deadline() -> TestResult {
    interrupted_item_move_autowalk(false, false, true)
}

fn interrupted_item_move_autowalk(
    input_denied: bool,
    activity_read_fails: bool,
    holder_parked: bool,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6])
                            .ok_or("item move capabilities")?;
                    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                        admitted.world_id,
                        admitted.channel_id,
                        NodeId::decode(&uuid_v7(1))?,
                        1,
                        1,
                        1,
                        "runtime-scope-assignment:1",
                        2,
                        crate::content::channel_content_pin::ChannelContentPin::test(
                            admitted.world_id,
                        ),
                    )
                    .map_err(|err| format!("{err:?}"))?;
                    let reserved = runtime
                        .reserve_fresh_session(admitted.game_session_id)
                        .map_err(|err| format!("{err:?}"))?;
                    let actor = runtime
                        .commit_fresh_session(reserved)
                        .map_err(|err| format!("{err:?}"))?;
                    runtime
                        .initialize_first_entry_position(actor)
                        .map_err(|err| format!("{err:?}"))?;
                    let position = runtime
                        .borrow_movement_position()
                        .read(actor)
                        .map_err(|err| format!("{err:?}"))?;
                    admitted.runtime_actor = Some(actor);
                    let authority = MoveOwner {
                        autowalk_position: Some(position),
                        autowalk_input_denied: input_denied,
                        autowalk_activity_read_fails: activity_read_fails,
                        guard_busy: Cell::new(holder_parked),
                        // Arrival acquires its permit under a new one-second window.
                        autowalk_retry_delay: holder_parked
                            .then_some(crate::gameplay_transport::COMMAND_HOLDER_WINDOW * 2),
                        ..MoveOwner::default()
                    };
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "item move setup")?;
                    let source = session
                        .item_view
                        .as_ref()
                        .ok_or("item view")?
                        .table()
                        .handle(&item(2).key)
                        .ok_or("move handle")?;
                    let payload = encode_item_move_intent(&ItemMoveIntent {
                        source,
                        destination: ItemMoveDestination::MainBackpack,
                    })
                    .map_err(|err| format!("{err:?}"))?;
                    let frame = command_frame(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?;
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::Held(frame, false, tokio::time::Instant::now()),
                    )
                    .await
                    .map_err(|_| "item move ingress")?
                    .ok_or("item move input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "item move dispatch")?;

                    if holder_parked {
                        let deadline = session
                            .buffered
                            .as_ref()
                            .ok_or("the guard must park")?
                            .admission
                            .execution_deadline
                            .ok_or("parked item move execution deadline")?;
                        authority.guard_busy.set(false);
                        tokio::time::advance(std::time::Duration::from_millis(600)).await;
                        let input = receive(
                            &mut stream,
                            &authority,
                            &mut session,
                            Next::StepDue(ParkWake::Turn),
                        )
                        .await
                        .map_err(|_| "item move wake")?
                        .ok_or("woken item move")?;
                        command::execute(&mut stream, &authority, &mut session, input)
                            .await
                            .map_err(|_| "woken item move dispatch")?;
                        assert_eq!(authority.autowalk_holder_deadline.get(), Some(deadline));
                    }
                    assert_eq!(authority.step_calls.get(), 1);
                    if input_denied || holder_parked {
                        assert_eq!(authority.move_attempts.get(), 1);
                        assert_move_replay(session, &authority, ItemMoveOutcome::TooFar)?;
                    } else if activity_read_fails {
                        assert_eq!(authority.move_attempts.get(), 1);
                        assert!(session.buffered.is_none());
                        assert_move_replay(session, &authority, ItemMoveOutcome::Rejected)?;
                    } else {
                        assert_eq!(authority.move_attempts.get(), 2);
                        assert!(session.buffered.is_some(), "the move retry must park");
                        let input = receive(
                            &mut stream,
                            &authority,
                            &mut session,
                            Next::StepDue(ParkWake::Expired),
                        )
                        .await
                        .map_err(|_| "expired item move ingress")?
                        .ok_or("expired item move input")?;
                        command::execute(&mut stream, &authority, &mut session, input)
                            .await
                            .map_err(|_| "expired item move dispatch")?;
                        // Nothing was written, so the expired move is told as busy.
                        assert_eq!(
                            replayed_move(session, &authority)?,
                            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
                        );
                    }
                    Ok(())
                })
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
}

#[test]
fn item_move_refused_container_without_browse_retries_next_visibility_tick() -> TestResult {
    command_nine_container_move(false, false, false)
}

#[test]
fn holder_fifo_exhaustion_buffers_non_mint_command_nine() -> TestResult {
    command_nine_container_move(true, false, true)
}

#[test]
fn holder_fifo_exhaustion_replays_committed_command_nine_before_guards() -> TestResult {
    command_nine_container_move(true, false, false)
}

#[test]
fn command_nine_expired_sql_retry_never_enters_holder_queue() -> TestResult {
    command_nine_container_move(false, true, false)
}

#[test]
fn corpse_pickup_busy_guard_and_projection_retry() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> TestResult {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = MoveOwner::default();
                    authority.guard_busy.set(true);
                    authority.corpse_busy.set(true);
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[
                            oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                        ],
                    )
                    .ok_or("select corpse capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "setup")?;
                    let view = session.item_view.as_mut().ok_or("item view")?;
                    view.open(CORPSE, corpse_observation(false))
                        .map_err(|error| format!("{error:?}"))?;
                    let revision = view.continuity().container_revision;
                    let source = view.table().handle(&item(3).key).ok_or("corpse entry")?;
                    let payload = encode_item_move_intent(&ItemMoveIntent {
                        source,
                        destination: ItemMoveDestination::MainBackpack,
                    })
                    .map_err(|error| format!("{error:?}"))?;
                    let frame = command_frame(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?;
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::Held(frame, false, tokio::time::Instant::now()),
                    )
                    .await
                    .map_err(|_| "receive pickup")?
                    .ok_or("pickup input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "park guarded pickup")?;
                    assert!(!authority.moved.get());
                    assert!(session.buffered.is_some());
                    authority.guard_busy.set(false);
                    let input = receive(&mut stream, &authority, &mut session, Next::StepDue(ParkWake::Turn))
                        .await
                        .map_err(|_| "receive guarded pickup retry")?
                        .ok_or("guarded pickup retry input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "execute pickup")?;
                    assert!(authority.moved.get());
                    assert!(session.buffered.is_none());
                    let view = session.item_view.as_ref().ok_or("item view")?;
                    assert!(view.corpse_refresh_pending);
                    assert_eq!(view.continuity().open_corpse, Some(CORPSE));
                    assert_eq!(view.continuity().container_revision, revision);
                    let reads = authority.corpse_reads.get();
                    authority.corpse_busy.set(false);
                    receive(&mut stream, &authority, &mut session, Next::Visibility)
                        .await
                        .map_err(|_| "corpse retry tick")?;
                    assert_eq!(authority.corpse_reads.get(), reads + 1);
                    let view = session.item_view.as_ref().ok_or("item view")?;
                    assert!(!view.corpse_refresh_pending);
                    assert_eq!(view.continuity().open_corpse, Some(CORPSE));
                    assert_eq!(view.continuity().container_revision, revision + 1);
                    assert_eq!(view.open_corpse_of(&item(3).key), None);
                    assert_move_replay(session, &authority, ItemMoveOutcome::Moved)
                })
        })?
        .join()
        .map_err(|_| "corpse retry test thread panicked")?
}

#[test]
fn fresh_item_receipt_read_failure_sequences_refusal_and_keeps_serving() -> TestResult {
    for (reader, hotkey) in [
        (Some(FailedReceiptReader::Equipment), false),
        (Some(FailedReceiptReader::Loop), false),
        (None, true),
    ] {
        item_receipt_serve_test(move || async move {
            use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;

            let authority = MoveOwner {
                failed_receipt_reader: reader,
                hotkey_read_failed: hotkey,
                ..MoveOwner::default()
            };
            let admitted = item_receipt_session()?;
            let mut client = tokio::io::duplex(1 << 20);
            let command = if hotkey {
                command_frame(1, COMMAND_TYPE_HOTKEY_EQUIP, &1u32.to_be_bytes())?
            } else {
                // Receipt lookup precedes resolution of the supplied handle.
                let wire = encode_item_move_intent(&ItemMoveIntent {
                    source: std::num::NonZeroU64::MIN,
                    destination: ItemMoveDestination::MainBackpack,
                })
                .map_err(|error| format!("{error:?}"))?;
                command_frame(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &wire)?
            };
            let drive = async {
                write_frame(&mut client.1, &command).await?;
                let (id, status, _, payload) = expired_command_result(&mut client.1).await?;
                assert_eq!((id, status), (1, CommandStatus::Rejected));
                assert_eq!(
                    oteryn_protocol_oteryn::item_view::decode_item_move_result(&payload)
                        .map_err(|error| format!("{error:?}"))?,
                    ItemMoveOutcome::Rejected,
                );
                write_frame(&mut client.1, &command_frame(2, u32::MAX, &[])?).await?;
                let (id, status, _, _) = expired_command_result(&mut client.1).await?;
                assert_eq!((id, status), (2, CommandStatus::Rejected));
                tokio::io::AsyncWriteExt::shutdown(&mut client.1).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            let (end, drove) = tokio::join!(
                serve_receipt_commands(client.0, admitted, &authority),
                drive
            );
            drove?;
            let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
                return Err("receipt refusal did not leave the transport in control".into());
            };
            assert_eq!(ended.continuity.next_command_id, 3);
            assert!(authority.commands.resumable(&ended));
            assert_eq!(authority.receipt_read_failures.get(), 1);
            assert!(!authority.moved.get());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn woken_hotkey_with_unknown_ack_retains_original_for_receipt_recovery() -> TestResult {
    item_receipt_serve_test(|| async {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::session_ingress::{ItemMutationReceipt, UseReceipt};
        use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;

        let authority = MoveOwner {
            hotkey_ack_lost: true,
            ..MoveOwner::default()
        };
        let mut admitted = item_receipt_session()?;
        let fence = CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(uuid_v7(0x55))?,
            game_session_id: admitted.game_session_id,
            connection_generation: crate::foundation::ConnectionGeneration::new(1)
                .map_err(|error| format!("{error:?}"))?,
            character_lease_generation: 1,
            runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(
                admitted.world_id,
                admitted.channel_id,
            ),
            scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1)
                .map_err(|error| format!("{error:?}"))?,
        };
        admitted.item_fence = Some(fence);
        let (server, mut client) = tokio::io::duplex(1 << 20);
        let wire = 1u32.to_be_bytes();
        let frame = command_frame(1, COMMAND_TYPE_HOTKEY_EQUIP, &wire)?;
        let drive = async {
            write_frame(&mut client, &frame).await?;
            while let Ok(raw) = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await {
                let envelope = decode_wire_envelope(&raw)?;
                assert_ne!(envelope.message_type(), MessageType::CommandResult);
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        let (end, drove) =
            tokio::join!(serve_receipt_commands(server, admitted, &authority), drive);
        drove?;
        let ConnectionEnd::AdmittedThenDisconnected(mut lost) = end else {
            return Err("issued hotkey must enter receipt recovery".into());
        };
        assert!(
            authority.guard_reads.get() >= 2,
            "the original must wake from the guard park"
        );
        assert_eq!(authority.hotkey_calls.get(), 1);
        let reference = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        assert!(authority.commands.pending_reconciliation(reference));
        let pending = authority
            .commands
            .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
            .flatten()
            .ok_or("issued hotkey lost its pending receipt binding")?;
        assert_eq!(pending.0, reference);
        assert_eq!(pending.1, wire);
        assert!(
            authority
                .commands
                .pending_use_receipt(admitted.game_session_id, None)
                .is_none()
        );
        assert!(
            authority
                .commands
                .pending_use_receipt(
                    admitted.game_session_id,
                    Some(CurrentCharacterItemFence {
                        character_lease_generation: 2,
                        ..fence
                    }),
                )
                .is_none()
        );
        let UseReceipt::ItemMutation(receipt) = pending.2 else {
            return Err("issued hotkey retained the wrong receipt owner".into());
        };
        assert!(matches!(*receipt, ItemMutationReceipt::Move));
        authority
            .commands
            .complete_item_move(reference, ItemMoveOutcome::Moved)
            .ok_or("finish the proved owner receipt")?;
        authority
            .commands
            .recover_trade_continuity(&mut lost)
            .ok_or("recover hotkey continuity")?;
        assert!(authority.commands.resumable(&lost));

        let (server, mut client) = tokio::io::duplex(1 << 20);
        let replay = async {
            write_frame(&mut client, &frame).await?;
            let (id, status, _, payload) = expired_command_result(&mut client).await?;
            assert_eq!((id, status), (1, CommandStatus::DuplicateReplay));
            assert_eq!(
                oteryn_protocol_oteryn::hotkey_equip::decode_reply(&payload)
                    .map_err(|error| format!("{error:?}"))?,
                ItemMoveOutcome::Moved,
            );
            tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        let (_, replayed) = tokio::join!(serve_receipt_commands(server, lost, &authority), replay);
        replayed?;
        assert_eq!(authority.hotkey_calls.get(), 1);
        Ok(())
    })
}

fn item_receipt_session() -> TestResult<AdmittedSession> {
    let mut admitted = admitted(false)?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14, 179])
            .ok_or("item receipt capabilities")?;
    Ok(admitted)
}

async fn serve_receipt_commands(
    mut server: tokio::io::DuplexStream,
    admitted: AdmittedSession,
    authority: &MoveOwner,
) -> ConnectionEnd {
    crate::gameplay_transport::connection::serve_admitted(
        &mut server,
        admitted,
        authority,
        IDLE_LIVENESS,
    )
    .await
}

fn item_receipt_serve_test<F>(test: impl FnOnce() -> F + Send + 'static) -> TestResult
where
    F: Future<Output = TestResult>,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(5), test()).await?
                })
        })?
        .join()
        .map_err(|_| "receipt serve test thread panicked")?
}

#[test]
fn parked_item_receipt_read_failure_sequences_refusal_without_issuing() -> TestResult {
    wake_move_scenario(Some(FailedReceiptReader::Equipment))?;
    wake_move_scenario(Some(FailedReceiptReader::Loop))
}

#[test]
fn expired_committed_move_sequences_moved_and_repairs_backpack_and_corpse() -> TestResult {
    wake_move_scenario(None)
}

fn wake_move_scenario(failed_receipt_reader: Option<FailedReceiptReader>) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{ItemMoveSelection, decode_item_move_result_for};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let park_committed_move = failed_receipt_reader.is_none();
                    let authority = MoveOwner {
                        failed_receipt_reader,
                        park_committed_move,
                        guard_busy: Cell::new(!park_committed_move),
                        ..MoveOwner::default()
                    };
                    let (mut stream, mut client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[4, 6, 12, 14, 179],
                    )
                    .ok_or("item capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "item setup")?;
                    let selection = ItemMoveSelection {
                        equip_drop: true,
                        container_tree: true,
                        ..ItemMoveSelection::default()
                    };
                    let frame =
                        if matches!(failed_receipt_reader, Some(FailedReceiptReader::Equipment)) {
                            command_frame(
                                1,
                                oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                                &1u32.to_be_bytes(),
                            )?
                        } else {
                            let view = session.item_view.as_mut().ok_or("item view")?;
                            view.open(CORPSE, corpse_observation(false))
                                .map_err(|error| format!("{error:?}"))?;
                            let source = view.table().handle(&item(3).key).ok_or("corpse entry")?;
                            let backpack = view.table().handle(&item(1).key).ok_or("backpack")?;
                            let payload =
                                oteryn_protocol_oteryn::item_view::encode_item_move_intent_for(
                                    &ItemMoveIntent {
                                        source,
                                        destination: ItemMoveDestination::Container(backpack, None),
                                    },
                                    selection,
                                )
                                .map_err(|error| format!("{error:?}"))?;
                            command_frame(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?
                        };
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::Held(frame, false, tokio::time::Instant::now()),
                    )
                    .await
                    .map_err(|_| "receive move")?
                    .ok_or("move input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "park move")?;
                    assert!(session.buffered.is_some());
                    assert_eq!(authority.moved.get(), park_committed_move);
                    assert_eq!(authority.hotkey_calls.get(), 0);
                    authority.guard_busy.set(false);
                    let wake = if park_committed_move {
                        ParkWake::Expired
                    } else {
                        ParkWake::Turn
                    };
                    let input = receive(&mut stream, &authority, &mut session, Next::StepDue(wake))
                        .await
                        .map_err(|_| "receive parked move")?
                        .ok_or("parked move input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "park wake closed before sequencing the item result")?;
                    let (id, status, _, payload) = expired_command_result(&mut client).await?;
                    assert_eq!(id, 1);
                    assert_eq!(session.commands.next_command_id(), 2);
                    assert_eq!(authority.hotkey_calls.get(), 0);
                    if !park_committed_move {
                        assert_eq!(authority.receipt_read_failures.get(), 1);
                        assert!(!authority.moved.get());
                        assert_eq!(status, CommandStatus::Rejected);
                        assert_eq!(
                            decode_item_move_result_for(&payload, selection)
                                .map_err(|error| format!("{error:?}"))?,
                            ItemMoveOutcome::Rejected,
                        );
                        return Ok(());
                    }
                    assert_eq!(status, CommandStatus::Accepted);
                    assert_eq!(
                        decode_item_move_result_for(&payload, selection)
                            .map_err(|error| format!("{error:?}"))?,
                        ItemMoveOutcome::Moved,
                    );
                    let view = session.item_view.as_ref().ok_or("item view")?;
                    assert!(
                        view.inventory_refresh_pending,
                        "a durable fallback must schedule inventory repair"
                    );
                    assert!(view.corpse_refresh_pending);
                    assert_eq!(view.open_corpse_of(&item(3).key), Some(CORPSE));
                    receive(&mut stream, &authority, &mut session, Next::Visibility)
                        .await
                        .map_err(|_| "repair durable move projection")?;
                    let view = session.item_view.as_ref().ok_or("item view")?;
                    assert!(!view.inventory_refresh_pending);
                    assert!(!view.corpse_refresh_pending);
                    assert!(view.is_backpack_entry(&item(3).key));
                    assert_eq!(view.open_corpse_of(&item(3).key), None);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "item wake test thread panicked")?
}

#[test]
fn holder_parked_step_releases_pacing_before_retry() -> TestResult {
    holder_parked_step(true)
}

#[test]
fn holder_parked_step_is_cancelled_for_resume() -> TestResult {
    holder_parked_step(false)
}

// Slice B (#3760): a STEP parked on a busy holder whose wait reaches
// `deadline - PARK_RESERVE` wakes `Expired`; with no write begun it is answered in sequence
// with the typed STEP refusal and no second authority call, never a disconnect.
#[test]
fn expired_parked_step_without_write_is_refused_in_sequence() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = MoveOwner {
                        step_busy: Cell::new(true),
                        ..MoveOwner::default()
                    };
                    let (mut stream, mut client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[13])
                            .ok_or("step capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "step setup")?;
                    let frame = command_frame(
                        1,
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                        &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                            StepDirection::East,
                        ),
                    )?;
                    let received_at = tokio::time::Instant::now();
                    let deadline = received_at + std::time::Duration::from_secs(1);
                    command::execute(
                        &mut stream,
                        &authority,
                        &mut session,
                        inbound::Input {
                            frame,
                            received_at,
                            dispatched_at: received_at,
                            buffered_original: false,
                            admission: None,
                            arrived_while_buffered: false,
                            deadline,
                            holder_waiter: None,
                            park: None,
                            write: crate::gameplay_transport::WriteState::not_issued(),
                        },
                    )
                    .await
                    .map_err(|_| "step dispatch")?;
                    assert_eq!(
                        session
                            .buffered
                            .as_ref()
                            .map(|step| (step.paced, step.deadline)),
                        Some((false, deadline)),
                    );
                    assert_eq!(authority.step_calls.get(), 1);
                    tokio::time::advance(
                        deadline - PARK_RESERVE - tokio::time::Instant::now()
                            + std::time::Duration::from_millis(1),
                    )
                    .await;
                    let Next::StepDue(wake) =
                        poll::next(&mut stream, &authority, &mut session).await
                    else {
                        return Err("parked STEP did not wake".into());
                    };
                    assert_eq!(wake, ParkWake::Expired);
                    let input = receive(&mut stream, &authority, &mut session, Next::StepDue(wake))
                        .await
                        .map_err(|_| "receive expired STEP")?
                        .ok_or("expired STEP input")?;
                    assert_eq!(input.park, Some(ParkWake::Expired));
                    assert_eq!(
                        input.write,
                        crate::gameplay_transport::WriteState::not_issued()
                    );
                    let sequence = session.sequence;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "expired STEP must be refused, not disconnected")?;
                    assert_eq!(authority.step_calls.get(), 1);
                    assert!(session.buffered.is_none());
                    assert_eq!(session.commands.next_command_id(), 2);
                    assert_eq!(session.sequence, sequence + 1);
                    let (command_id, status, server_sequence, payload) =
                        expired_command_result(&mut client).await?;
                    assert_eq!((command_id, status), (1, CommandStatus::Rejected));
                    assert_eq!(server_sequence, session.sequence);
                    assert_eq!(
                        payload,
                        oteryn_protocol_oteryn::world_spatial::encode_step_outcome(
                            session.selected_capabilities.as_slice(),
                            oteryn_protocol_oteryn::world_spatial::StepDisposition::TooEarly,
                            0,
                        ),
                    );
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "expired STEP test thread panicked")?
}

#[test]
fn hotkey_equip_holder_busy_parks_and_replays() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = MoveOwner {
                        hotkey_busy: Cell::new(true),
                        ..MoveOwner::default()
                    };
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[4, 6, 12, 14, 179],
                    )
                    .ok_or("hotkey capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "hotkey setup")?;
                    let frame = command_frame(
                        1,
                        oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                        &1u32.to_be_bytes(),
                    )?;
                    command::execute(
                        &mut stream,
                        &authority,
                        &mut session,
                        inbound::Input {
                            frame,
                            received_at: tokio::time::Instant::now(),
                            dispatched_at: tokio::time::Instant::now(),
                            buffered_original: false,
                            admission: None,
                            arrived_while_buffered: false,
                            deadline: tokio::time::Instant::now()
                                + std::time::Duration::from_secs(30),
                            holder_waiter: None,
                            park: None,
                            write: crate::gameplay_transport::WriteState::not_issued(),
                        },
                    )
                    .await
                    .map_err(|_| "hotkey dispatch")?;
                    assert!(session.buffered.as_ref().is_some_and(|entry| !entry.paced));
                    authority.hotkey_busy.set(false);
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::StepDue(ParkWake::Turn),
                    )
                    .await
                    .map_err(|_| "receive hotkey retry")?
                    .ok_or("hotkey retry input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "hotkey retry")?;
                    assert!(session.buffered.is_none());
                    assert_eq!(authority.hotkey_calls.get(), 2);
                    assert_eq!(session.commands.next_command_id(), 2);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "hotkey retry test thread panicked")?
}

// `admin` is `Some` for the returning-holder variant: only a live pool connection can come
// back to the holder queue. Without one, `wait_parked` takes its no-holder backoff and wakes
// `Turn` at the retry floor whether or not anything returned, so that variant needs routed
// PostgreSQL. The expired variant never connects: its root is the never-connected fixture
// and the hotkey still takes its FIFO ticket on it.
fn parked_hotkey_scenario(admin: Option<String>) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            // Real time while the database fixture connects and the holder is taken; paused
            // time from the park on (sqlx timeouts would fire at once under paused I/O).
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async move {
                    use crate::bestiary_postgres_harness::Harness;
                    use crate::durability::DurabilityRoot;

                    let harness = match admin {
                        Some(admin) => Some(
                            Harness::create(admin, "parked_hotkey_holder_return", false)
                                .await
                                .map_err(|error| error.to_string())?,
                        ),
                        None => None,
                    };
                    let (root, holder) = match &harness {
                        Some(harness) => (
                            harness.root.clone(),
                            Some(harness.root.issue_ready_semantic_pass().await?),
                        ),
                        None => (
                            DurabilityRoot::connect_test_runtime(
                                "postgresql://unused@localhost/unused?host=%2Fproc%2Foteryn-absolute-deadline",
                            )?,
                            None,
                        ),
                    };
                    tokio::time::pause();
                    let result = parked_hotkey_turn(root, holder).await;
                    tokio::time::resume();
                    let cleanup = match harness {
                        Some(harness) => harness.cleanup().await.map_err(|error| error.to_string()),
                        None => Ok(()),
                    };
                    result?;
                    cleanup?;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "parked hotkey test thread panicked")?
}

#[test]
fn parked_channel_item_command_refuses_when_input_acquisition_crosses_cutoff() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = MoveOwner {
                        hotkey_busy: Cell::new(true),
                        ..MoveOwner::default()
                    };
                    let (mut stream, mut client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[4, 6, 12, 14, 179],
                    )
                    .ok_or("hotkey capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "hotkey setup")?;
                    let frame = command_frame(
                        1,
                        oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                        &1u32.to_be_bytes(),
                    )?;
                    let received_at = tokio::time::Instant::now();
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::Held(frame, false, received_at),
                    )
                    .await
                    .map_err(|_| "first ingress")?
                    .ok_or("first input")?;
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "park")?;
                    assert_eq!(authority.hotkey_calls.get(), 1);
                    authority.hotkey_busy.set(false);
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::StepDue(ParkWake::Turn),
                    )
                    .await
                    .map_err(|_| "retry ingress")?
                    .ok_or("retry input")?;
                    authority
                        .input_delay
                        .set((input.deadline - tokio::time::Instant::now()) * 2);
                    command::execute(&mut stream, &authority, &mut session, input)
                        .await
                        .map_err(|_| "expiry")?;
                    assert_eq!(authority.hotkey_calls.get(), 1);
                    let (id, status, _, _) = expired_command_result(&mut client).await?;
                    assert_eq!((id, status), (1, CommandStatus::Rejected));
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "parked command thread panicked")?
}

// Runs under paused time and returns paused, on every path.
async fn parked_hotkey_turn(
    root: crate::durability::DurabilityRoot,
    mut holder: Option<crate::durability::IssuedSemanticPass>,
) -> TestResult {
    use crate::durability::DurabilityRoot;

    let holder_returns = holder.is_some();
    let authority = MoveOwner {
        holder: Some(root),
        hotkey_busy: Cell::new(true),
        ..MoveOwner::default()
    };
    let (mut stream, mut client) = tokio::io::duplex(1 << 20);
    let mut admitted = admitted(false)?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14, 179])
            .ok_or("hotkey capabilities")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let mut session = setup::prepare(
        &mut stream,
        &mut admitted,
        &authority,
        IDLE_LIVENESS,
        actor,
        observation(),
        integrity::Integrity::default(),
    )
    .await
    .map_err(|_| "hotkey setup")?;
    let first = command_frame(
        1,
        oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
        &1u32.to_be_bytes(),
    )?;
    let received_at = tokio::time::Instant::now();
    let input = receive(
        &mut stream,
        &authority,
        &mut session,
        Next::Held(first, false, received_at),
    )
    .await
    .map_err(|_| "receive first hotkey")?
    .ok_or("first hotkey input")?;
    DurabilityRoot::with_holder_owner(command::execute(
        &mut stream,
        &authority,
        &mut session,
        input,
    ))
    .await
    .map_err(|_| "park first hotkey")?;
    // A `HolderWaiter` exists only as a place taken in this root's holder FIFO queue.
    let deadline = session
        .buffered
        .as_ref()
        .filter(|step| step.holder_waiter.is_some() && !step.paced)
        .map(|step| step.deadline)
        .ok_or("hotkey was not parked on its holder ticket")?;

    let later = command_frame(
        2,
        oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
        &1u32.to_be_bytes(),
    )?;
    assert!(
        receive(
            &mut stream,
            &authority,
            &mut session,
            Next::Frame(Ok(later)),
        )
        .await
        .map_err(|_| "hold later hotkey")?
        .is_none()
    );
    assert_eq!(session.held.len(), 1);
    assert_eq!(authority.hotkey_calls.get(), 1);

    if let Some(holder) = holder.take() {
        authority.hotkey_busy.set(false);
        // The pass returns its connection over real I/O, so the clock runs only for that.
        tokio::time::resume();
        let returned = holder.run(|_, _| Box::pin(async { Ok(()) })).await;
        tokio::time::pause();
        returned?;
        assert!(
            authority
                .holder
                .as_ref()
                .is_some_and(DurabilityRoot::is_ready),
            "the returned holder must be back in the idle pool"
        );
        assert!(tokio::time::Instant::now() < deadline - PARK_RESERVE);
    } else {
        tokio::time::advance(
            deadline - PARK_RESERVE - tokio::time::Instant::now()
                + std::time::Duration::from_millis(1),
        )
        .await;
    }
    let polled_at = tokio::time::Instant::now();
    let wake = parked_wake(&mut stream, &authority, &mut session).await?;
    assert_eq!(
        wake,
        if holder_returns {
            ParkWake::Turn
        } else {
            ParkWake::Expired
        }
    );
    if holder_returns {
        // The returned holder is this ticket's turn: the park wakes on it at once, not
        // at its retry floor or after the reconcile backoff a busy or kept holder waits for.
        assert_eq!(tokio::time::Instant::now(), polled_at);
        println!("parked_hotkey_holder_return: woke Turn at once on the returned holder");
    }
    let input = receive(&mut stream, &authority, &mut session, Next::StepDue(wake))
        .await
        .map_err(|_| "receive parked hotkey")?
        .ok_or("parked hotkey input")?;
    assert_eq!(input.deadline, deadline);
    let sequence = session.sequence;
    let result = command::execute(&mut stream, &authority, &mut session, input).await;
    if holder_returns {
        result.map_err(|_| "redispatch returned hotkey")?;
        assert_eq!(authority.hotkey_calls.get(), 2);
        assert!(session.buffered.is_none());
        assert_eq!(session.commands.next_command_id(), 2);
    } else {
        // No write began, so an expired park is answered in sequence: the
        // hotkey is refused without a second authority call, not disconnected.
        result.map_err(|_| "expired hotkey must be refused, not disconnected")?;
        assert_eq!(authority.hotkey_calls.get(), 1);
        assert!(session.buffered.is_none());
        assert_eq!(session.held.len(), 1);
        assert_eq!(session.commands.next_command_id(), 2);
        assert_eq!(session.sequence, sequence + 1);
        let (command_id, status, server_sequence, _) = expired_command_result(&mut client).await?;
        assert_eq!(command_id, 1);
        assert_eq!(status, CommandStatus::Rejected);
        assert_eq!(server_sequence, session.sequence);
    }
    Ok(())
}

// Serves what `poll::next` selects until the parked command wakes, as the serve loop does. A
// periodic refresh already due wins the poll and gives input the next turn, so at most one
// refresh comes before the wake.
async fn parked_wake(
    stream: &mut tokio::io::DuplexStream,
    authority: &MoveOwner,
    session: &mut ServeState,
) -> TestResult<ParkWake> {
    let next = match poll::next(&mut *stream, authority, &mut *session).await {
        Next::StepDue(wake) => return Ok(wake),
        refresh @ (Next::Probe
        | Next::Serene
        | Next::QuestLog
        | Next::Chat
        | Next::Visibility
        | Next::Combat
        | Next::Npc) => {
            receive(&mut *stream, authority, &mut *session, refresh)
                .await
                .map_err(|_| "serve refresh before the parked wake")?;
            poll::next(&mut *stream, authority, &mut *session).await
        }
        _ => return Err("parked hotkey did not wake".into()),
    };
    match next {
        Next::StepDue(wake) => Ok(wake),
        _ => Err("parked hotkey did not wake on the input turn after a refresh".into()),
    }
}

// Reads the client side up to the first CommandResult: (command id, status, server
// sequence, result payload).
async fn expired_command_result(
    client: &mut tokio::io::DuplexStream,
) -> Result<(u64, CommandStatus, u64, Vec<u8>), Box<dyn std::error::Error + Send + Sync>> {
    loop {
        let bytes = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            crate::gameplay_transport::tcp_tls::read_frame(client),
        )
        .await??;
        let envelope = decode_wire_envelope(&bytes)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
            return Ok((
                result.command_id,
                result.status,
                envelope.server_sequence(),
                result.payload.to_vec(),
            ));
        }
    }
}

fn holder_parked_step(retry: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let authority = MoveOwner {
                        step_busy: Cell::new(true),
                        ..MoveOwner::default()
                    };
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[13])
                            .ok_or("step capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "step setup")?;
                    let frame = command_frame(
                        1,
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                        &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                            StepDirection::East,
                        ),
                    )?;
                    command::execute(
                        &mut stream,
                        &authority,
                        &mut session,
                        inbound::Input {
                            frame,
                            received_at: tokio::time::Instant::now(),
                            dispatched_at: tokio::time::Instant::now(),
                            buffered_original: false,
                            admission: None,
                            arrived_while_buffered: false,
                            deadline: tokio::time::Instant::now()
                                + std::time::Duration::from_secs(30),
                            holder_waiter: None,
                            park: None,
                            write: crate::gameplay_transport::WriteState::not_issued(),
                        },
                    )
                    .await
                    .map_err(|_| "step dispatch")?;
                    assert!(
                        session
                            .buffered
                            .as_ref()
                            .is_some_and(|step| { !step.paced && step.eof_recovery })
                    );
                    let contender = std::sync::Arc::new(());
                    let now = tokio::time::Instant::now();
                    assert_eq!(
                        authority
                            .pacing
                            .borrow_mut()
                            .begin_step(actor, &contender, now),
                        None
                    );
                    authority
                        .pacing
                        .borrow_mut()
                        .record_step_deadline(actor, &contender, now, None);
                    if retry {
                        authority.step_busy.set(false);
                        let input = receive(
                            &mut stream,
                            &authority,
                            &mut session,
                            Next::StepDue(ParkWake::Turn),
                        )
                        .await
                        .map_err(|_| "receive step retry")?
                        .ok_or("step retry input")?;
                        command::execute(&mut stream, &authority, &mut session, input)
                            .await
                            .map_err(|_| "step retry")?;
                        assert!(session.buffered.is_none());
                    }
                    let mut resumed = session.admitted;
                    drop(session);
                    authority
                        .commands
                        .recover_trade_continuity(&mut resumed)
                        .ok_or("recover STEP")?;
                    assert!(authority.commands.resumable(&resumed));
                    assert_eq!(resumed.continuity.next_command_id, 2);
                    assert_eq!(authority.step_calls.get(), if retry { 2 } else { 1 });
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "step retry test thread panicked")?
}

fn command_nine_container_move(
    holder_busy: bool,
    sql_retry: bool,
    buffer_only: bool,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(holder_busy || sql_retry)
                .build()?
                .block_on(async {
                    use crate::durability::DurabilityRoot;
                    let holder = if holder_busy {
                        Some(DurabilityRoot::connect_test_runtime(
                            "postgresql://unused@localhost/unused?host=%2Fproc%2Foteryn-holder-fifo",
                        )?)
                    } else {
                        None
                    };
                    let authority = MoveOwner {
                        holder,
                        sql_attempts: sql_retry.then(Cell::default),
                        transport_only: buffer_only,
                        ..MoveOwner::default()
                    };
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[4, 6, 12, 14],
                    )
                    .ok_or("select container capabilities")?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "setup")?;
                    assert!(session.selected_capabilities.contains(14));
                    assert!(!session.selected_capabilities.contains(230));
                    let view = session.item_view.as_mut().ok_or("item view")?;
                    let views = session.container_views.as_mut().ok_or("container views")?;
                    let handle = view.table().handle(&item(2).key).ok_or("bag handle")?;
                    let ContainerPlan::Observe(pending) = views
                        .plan(
                            view,
                            ContainerViewIntent::Open {
                                handle,
                                replace_view: None,
                            },
                        )
                        .map_err(|e| format!("{e:?}"))?
                    else {
                        return Err("open plan".into());
                    };
                    let observed = authority.observe_container(actor, None, item(2).key).await;
                    views
                        .apply(view, pending, observed)
                        .map_err(|e| format!("{e:?}"))?;
                    let revision = view.continuity().views_revision;
                    let source = view.table().handle(&item(3).key).ok_or("source handle")?;
                    let payload = encode_item_move_intent(&ItemMoveIntent {
                        source,
                        destination: ItemMoveDestination::MainBackpack,
                    })
                    .map_err(|e| format!("{e:?}"))?;
                    let frame = command_frame(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?;
                    let received_at = tokio::time::Instant::now();
                    let input = receive(
                        &mut stream,
                        &authority,
                        &mut session,
                        Next::Held(frame, false, received_at),
                    )
                    .await
                    .map_err(|_| "receive move")?
                    .ok_or("move input")?;
                    let registered = std::sync::Arc::new(tokio::sync::Notify::new());
                    let next_command = session.commands.next_command_id();
                    let started = tokio::time::Instant::now();
                    let execution = DurabilityRoot::with_holder_owner(crate::gameplay_transport::HOLDER_TICKET_REGISTERED.scope(
                        std::sync::Arc::clone(&registered),
                        command::execute(&mut stream, &authority, &mut session, input),
                    ))
                    .await;
                    execution.map_err(|_| "execute move")?;
                    if let Some(attempts) = &authority.sql_attempts {
                        assert!(session.buffered.is_none());
                        assert_eq!(attempts.get(), 1);
                        assert_eq!(
                            tokio::time::Instant::now(),
                            started + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                        );
                        assert!(tokio::time::timeout(std::time::Duration::ZERO, registered.notified()).await.is_err());
                        assert_eq!(session.commands.next_command_id(), next_command + 1);
                        assert_move_replay(session, &authority, ItemMoveOutcome::Rejected)?;
                        assert_eq!(attempts.get(), 1);
                        return Ok(());
                    }
                    if holder_busy {
                        let queued = tokio::time::timeout(std::time::Duration::ZERO, registered.notified());
                        assert!(queued.await.is_ok(), "command did not register a FIFO ticket");
                        assert!(tokio::time::Instant::now() > started);
                        assert!(!authority.moved.get());
                        assert!(session.buffered.is_some(), "exhaustion lost the original command");
                        if buffer_only {
                            assert_eq!(session.commands.next_command_id(), next_command);
                            return Ok(());
                        }
                        assert_eq!(session.commands.next_command_id(), next_command + 1);
                        let guard_reads = authority.guard_reads.get();
                        authority.holder_released.set(true);
                        let input = receive(&mut stream, &authority, &mut session, Next::StepDue(ParkWake::Turn))
                            .await.map_err(|_| "receive retry")?.ok_or("retry input")?;
                        command::execute(&mut stream, &authority, &mut session, input)
                            .await.map_err(|_| "execute retry")?;
                        assert_eq!(authority.guard_reads.get(), guard_reads);
                        assert!(!authority.moved.get(), "receipt replay must not write again");
                        assert!(session.buffered.is_none());
                        return assert_move_replay(session, &authority, ItemMoveOutcome::Moved);
                    }
                    assert!(
                        authority.moved.get(),
                        "ITEM_MOVE must commit through dispatch"
                    );
                    assert_eq!(authority.background_operations.get(), 0);
                    assert_eq!(
                        session.container_views.as_ref().map(|v| v.open_views()),
                        Some(1)
                    );
                    assert!(
                        session
                            .item_view
                            .as_ref()
                            .ok_or("view")?
                            .inventory_refresh_pending,
                        "refused ITEM_MOVE follow-up must schedule a retry"
                    );
                    // A failed retry must also survive the inventory helper's completion.
                    receive(&mut stream, &authority, &mut session, Next::Visibility)
                        .await
                        .map_err(|_| "refused tick")?;
                    assert!(
                        session
                            .item_view
                            .as_ref()
                            .ok_or("view")?
                            .inventory_refresh_pending
                    );
                    let reads = authority.reads.get();
                    authority.refused.set(false);
                    receive(&mut stream, &authority, &mut session, Next::Visibility)
                        .await
                        .map_err(|_| "retry tick")?;
                    assert_eq!(authority.reads.get(), reads + 1);
                    let view = session.item_view.as_ref().ok_or("view")?;
                    assert!(!view.inventory_refresh_pending);
                    assert_eq!(authority.background_operations.get(), 2);
                    assert_eq!(
                        view.continuity().views_revision,
                        revision + 1,
                        "next tick updates the open container"
                    );
                    assert_eq!(
                        session.container_views.as_ref().map(|v| v.open_views()),
                        Some(1)
                    );
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "container retry test thread panicked")?
}

fn assert_move_replay(
    session: ServeState,
    authority: &MoveOwner,
    expected: ItemMoveOutcome,
) -> TestResult {
    assert_eq!(
        oteryn_protocol_oteryn::item_view::decode_item_move_result(&replayed_move(
            session, authority,
        )?)
        .map_err(|error| format!("{error:?}"))?,
        expected,
    );
    Ok(())
}

/// The payload a resumed session is sent again for its first command.
fn replayed_move(
    session: ServeState,
    authority: &MoveOwner,
) -> Result<Vec<u8>, Box<dyn std::error::Error + Send + Sync>> {
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};

    let mut resumed = session.admitted;
    drop(session);
    authority
        .commands
        .recover_trade_continuity(&mut resumed)
        .ok_or("recover command result")?;
    let mut commands = SessionCommandStream::open(Some(&authority.commands), &resumed)
        .ok_or("reopen command stream")?;
    let CommandAction::Replay(reply, _) = commands
        .begin(
            1,
            resumed.continuity.connection_generation,
            resumed.continuity.server_sequence,
            false,
        )
        .map_err(|error| format!("{error:?}"))?
    else {
        return Err("result missing from resumed stream".into());
    };
    let reply = decode_wire_envelope(&reply)?;
    let reply = oteryn_protocol_oteryn::decode_command_result(reply.payload())?;
    assert_eq!(reply.status, CommandStatus::DuplicateReplay);
    Ok(reply.payload.to_vec())
}

#[test]
fn committed_mail_and_trade_results_invalidate_capacity() -> TestResult {
    use oteryn_protocol_oteryn::{mail, player_trade};
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let authority = MoveOwner::default();
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "setup")?;
                    for (command_type, payload, invalidates) in [
                        (
                            u32::from(mail::COMMAND_TYPE_MAIL),
                            vec![mail::MailOutcome::Posted as u8],
                            true,
                        ),
                        (
                            u32::from(mail::COMMAND_TYPE_MAIL),
                            vec![mail::MailOutcome::TextWritten as u8],
                            false,
                        ),
                        (
                            player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
                            player_trade::ResultCode::Completed.payload(),
                            true,
                        ),
                        (
                            player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
                            player_trade::ResultCode::Accepted.payload(),
                            false,
                        ),
                    ] {
                        let deadline =
                            tokio::time::Instant::now() + std::time::Duration::from_secs(5);
                        session.inventory_capacity_refresh_at = Some(deadline);
                        session.sequence += 1;
                        let mut dispatch = Dispatch::Reply(CommandStatus::Accepted, payload);
                        result::encode(
                            &mut session,
                            oteryn_protocol_oteryn::ClientCommandView {
                                command_id: 1,
                                command_type,
                                payload: &[],
                            },
                            &mut dispatch,
                        )
                        .map_err(|_| "command result")?;
                        assert_eq!(
                            session.inventory_capacity_refresh_at,
                            (!invalidates).then_some(deadline)
                        );
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "capacity result thread")?
}

/// The publication after the result decides from the reply whether the backpack changed.
#[test]
fn a_placed_imbuement_still_names_its_backpack_change_after_the_result() -> TestResult {
    use oteryn_protocol_oteryn::imbuement as wire;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let authority = MoveOwner::default();
                    let (mut stream, _client) = tokio::io::duplex(1 << 20);
                    let mut admitted = admitted(false)?;
                    let actor = admitted.runtime_actor.ok_or("actor")?;
                    let mut session = setup::prepare(
                        &mut stream,
                        &mut admitted,
                        &authority,
                        IDLE_LIVENESS,
                        actor,
                        observation(),
                        integrity::Integrity::default(),
                    )
                    .await
                    .map_err(|_| "setup")?;
                    let command = oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: wire::COMMAND_TYPE_IMBUEMENT,
                        payload: &[],
                    };
                    for (result, changes) in [
                        (wire::ImbuementResult::Ok, true),
                        (wire::ImbuementResult::MaterialsMissing, false),
                    ] {
                        let reply = wire::encode_imbuement_reply(&wire::ImbuementReply {
                            result,
                            window: None,
                        })
                        .map_err(|error| format!("{error:?}"))?;
                        session.sequence += 1;
                        let mut dispatch = Dispatch::Reply(CommandStatus::Accepted, reply);
                        result::encode(&mut session, command, &mut dispatch)
                            .map_err(|_| "command result")?;
                        let Dispatch::Reply(_, payload) = &dispatch else {
                            return Err("imbuement reply".into());
                        };
                        assert_eq!(forge::imbuement_committed(command, payload), changes);
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "imbuement result thread")?
}

#[test]
fn committed_npc_purchases_keep_command_attribution_through_inventory_read_retry() -> TestResult {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::{
        decode_command_result, decode_state_delta, npc_service as wire,
        world_spatial_entities::EntityRef,
    };
    use std::time::Duration;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    for caps in [
                        &[3, 4, 6][..],
                        &[3, 4, 6, wire::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1],
                    ] {
                        let selected = caps.contains(&wire::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1);
                        let authority = MoveOwner::default();
                        let (mut stream, mut client) = tokio::io::duplex(1 << 20);
                        let mut admitted = admitted(false)?;
                        admitted.continuity.selected_capabilities =
                            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, caps)
                                .ok_or("select NPC purchase capabilities")?;
                        assert_eq!(admitted.continuity.selected_capabilities.contains(
                            wire::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1
                        ), selected);
                        let actor = admitted.runtime_actor.ok_or("actor")?;
                        let mut session = setup::prepare(
                            &mut stream, &mut admitted, &authority, IDLE_LIVENESS,
                            actor, observation(), integrity::Integrity::default(),
                        ).await.map_err(|_| "setup")?;
                        let payload = wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
                            npc_actor: EntityRef { identity: [1; oteryn_protocol_oteryn::world_spatial_entities::ENTITY_IDENTITY_BYTES], generation: 1 },
                            catalogue_revision: 1,
                            offer_index: 0,
                            side: wire::NpcTradeSide::Buy,
                            quantity: 1,
                            expected_unit_price: 10,
                        }).map_err(|error| format!("{error:?}"))?;
                        let mut ids = Vec::new();
                        authority.inventory_busy.set(true);
                        for id in 1..=2 {
                            let frame = command_frame(id, wire::COMMAND_TYPE_NPC_TRADE_INTENT, &payload)?;
                            let input = receive(
                                &mut stream, &authority, &mut session,
                                Next::Held(frame, false, tokio::time::Instant::now()),
                            ).await.map_err(|_| "receive NPC purchase")?.ok_or("purchase input")?;
                            assert!(
                                command::execute(&mut stream, &authority, &mut session, input).await.is_ok(),
                                "committed NPC purchase must answer OK when the inventory read fails",
                            );
                            loop {
                                let bytes = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut client)).await??;
                                let envelope = decode_wire_envelope(&bytes)?;
                                if envelope.message_type() == MessageType::CommandResult {
                                    let result = decode_command_result(envelope.payload())?;
                                    assert_eq!((result.command_id, result.status), (id, CommandStatus::Accepted));
                                    assert_eq!(
                                        wire::decode_npc_intent_result(result.payload),
                                        Ok(wire::NpcIntentDisposition::Ok),
                                    );
                                    break;
                                }
                                assert_ne!(envelope.message_type(), MessageType::StateDelta);
                            }
                            ids.push(id);
                        }
                        assert_eq!(authority.purchases.get(), 2);
                        assert!(session.item_view.as_ref().ok_or("item view")?.inventory_refresh_pending);
                        authority.inventory_busy.set(false);
                        receive(&mut stream, &authority, &mut session, Next::Visibility)
                            .await.map_err(|_| "inventory retry tick")?;
                        let bytes = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut client)).await??;
                        let envelope = decode_wire_envelope(&bytes)?;
                        assert_eq!(envelope.message_type(), MessageType::StateDelta);
                        let delta = decode_state_delta(envelope.payload())?;
                        assert_eq!(delta.domain_id, oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY);
                        let attributed = delta.npc_purchase_attribution.map(|field| field.command_ids().collect::<Vec<_>>());
                        assert_eq!(attributed, selected.then_some(ids));
                        if !selected {
                            assert_eq!(bytes, encode_state_delta(
                                envelope.connection_generation(), envelope.server_sequence(),
                                delta.domain_id, delta.base_revision, delta.new_revision, delta.delta_type, delta.payload,
                            )?);
                        }
                        assert!(!session.item_view.as_ref().ok_or("item view")?.inventory_refresh_pending);
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "NPC purchase retry test thread panicked")?
}

#[test]
fn packed_npc_unavailability_sequences_a_typed_refusal() -> TestResult {
    packed_npc_guard_failure(Some(crate::durability::DurabilityError::Unavailable), false)
}

#[test]
fn packed_npc_activity_read_failure_sequences_a_typed_refusal() -> TestResult {
    packed_npc_guard_failure(Some(sqlx::Error::PoolClosed.into()), false)
}

#[test]
fn packed_npc_stale_activity_proof_loses_control_without_sequencing() -> TestResult {
    packed_npc_guard_failure(
        Some(crate::durability::DurabilityError::SessionUseAuthorization(
            crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1::StaleAuthority,
        )),
        true,
    )
}

#[test]
fn packed_npc_issued_unknown_retains_the_original_for_receipt_recovery() -> TestResult {
    packed_npc_guard_failure(None, false)
}

fn packed_npc_guard_failure(
    failure: Option<crate::durability::DurabilityError>,
    lost_control: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    use oteryn_protocol_oteryn::{decode_command_result, npc_service as wire};
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
            let issued_unknown = failure.is_none();
            let authority = MoveOwner {
                npc_guard_failure: Cell::new(failure),
                npc_commands: (lost_control || issued_unknown).then(Default::default),
                npc_outcome_unknown: issued_unknown,
                transport_only: true,
                ..Default::default()
            };
            let (mut stream, mut client) = tokio::io::duplex(1 << 20);
            let mut admitted = admitted(false)?;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES, &[3, 4, 6, 589],
            ).ok_or("pack capability")?;
            let actor = admitted.runtime_actor.ok_or("actor")?;
            let mut session = setup::prepare(
                &mut stream, &mut admitted, &authority, IDLE_LIVENESS, actor,
                observation(), integrity::Integrity::default(),
            ).await.map_err(|_| "setup")?;
            let payload = wire::encode_npc_trade_intent_for(&wire::NpcTradeIntent {
                npc_actor: EntityRef { identity: [1; oteryn_protocol_oteryn::world_spatial_entities::ENTITY_IDENTITY_BYTES], generation: 1 },
                catalogue_revision: 1, offer_index: 0, side: wire::NpcTradeSide::Buy,
                quantity: 1, expected_unit_price: 10,
            }, true).map_err(|error| format!("{error:?}"))?;
            let frame = command_frame(1, wire::COMMAND_TYPE_NPC_TRADE_INTENT, &payload)?;
            let input = receive(
                &mut stream, &authority, &mut session,
                Next::Held(frame, false, tokio::time::Instant::now()),
            ).await.map_err(|_| "receive NPC purchase")?.ok_or("purchase input")?;
            let before = session.sequence;
            let result = command::execute(&mut stream, &authority, &mut session, input).await;
            if issued_unknown {
                assert!(matches!(result, Err(ServeEnd::Disconnected)));
                assert_eq!(authority.purchases.get(), 1);
                assert_eq!(session.sequence, before);
                let mut lost = session.admitted;
                drop(session);
                let ledger = authority.npc_commands.as_ref().ok_or("command ledger")?;
                assert!(!ledger.resumable(&lost));
                let (reference, wire, _) = ledger
                    .pending_use_receipt(lost.game_session_id, lost.item_fence)
                    .flatten()
                    .ok_or("issued purchase must retain its owner receipt and original wire")?;
                assert_eq!(reference.command_id().get(), 1);
                assert_eq!(wire, payload);

                use crate::durability::npc_trade::{NpcTradeError, NpcTradeReceipt, NpcTradeSide};
                use crate::gameplay_transport::npc_trade_command::{occurrence, reconcile_packed_trade};
                assert!(reconcile_packed_trade(ledger, lost.game_session_id, lost.item_fence, async |_, _| {
                    Err(NpcTradeError::Unavailable(sqlx::Error::PoolClosed.into()))
                }).await.is_none());
                assert!(!ledger.resumable(&lost), "a failed recovery read cannot settle the ordinal");

                let (intent, _) = wire::decode_npc_trade_intent_for(&payload, true)
                    .map_err(|error| format!("{error:?}"))?;
                reconcile_packed_trade(ledger, lost.game_session_id, lost.item_fence, async |original, original_occurrence| {
                    assert_eq!(original, reference);
                    assert_eq!(original_occurrence, occurrence(lost.game_session_id, 1, intent.npc_actor));
                    Ok(Some(NpcTradeReceipt {
                        item_currency: false,
                        packed: true,
                        include_equipped: false,
                        npc_key: "fixture merchant".into(),
                        catalogue_revision: intent.catalogue_revision,
                        offer_index: intent.offer_index,
                        side: NpcTradeSide::Buy,
                        quantity: intent.quantity,
                        unit_price: u64::from(intent.expected_unit_price),
                        sell_all: false,
                    }))
                }).await.ok_or("reconciled purchase receipt")?;
                ledger.recover_trade_continuity(&mut lost).ok_or("resume counters")?;
                assert!(ledger.resumable(&lost));
                assert_eq!(lost.continuity.next_command_id, 2);
                assert_eq!(lost.continuity.server_sequence, before + 1);
                let mut replacement = crate::gameplay_transport::session_ingress::SessionCommandStream::open(Some(ledger), &lost)
                    .ok_or("replacement stream")?;
                let Ok(crate::gameplay_transport::session_ingress::CommandAction::Replay(frame, _)) =
                    replacement.begin(1, 2, lost.continuity.server_sequence, false)
                else {
                    return Err("replacement must replay the receipt-backed result".into());
                };
                let envelope = decode_wire_envelope(&frame)?;
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!((reply.command_id, reply.status), (1, CommandStatus::DuplicateReplay));
                assert_eq!(wire::decode_npc_intent_result(reply.payload), Ok(wire::NpcIntentDisposition::Ok));
                return Ok(());
            }
            assert_eq!(authority.purchases.get(), 0, "the guard must prevent issuance");
            if lost_control {
                assert!(matches!(result, Err(ServeEnd::ControlLost("activity_transfer_input"))));
                assert_eq!(session.sequence, before, "a stale stream has no next result");
                let mut lost = session.admitted;
                drop(session);
                let ledger = authority.npc_commands.as_ref().ok_or("command ledger")?;
                ledger.recover_trade_continuity(&mut lost).ok_or("retained rejection")?;
                assert!(ledger.resumable(&lost), "an unissued buy must not block the replacement");

                return Ok(());
            }
            assert!(result.is_ok(),
                "a packed purchase must sequence a result during temporary storage unavailability");
            loop {
                let frame = tokio::time::timeout(std::time::Duration::from_secs(2),
                    crate::gameplay_transport::tcp_tls::read_frame(&mut client)).await??;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(envelope.payload())?;
                    assert_eq!((reply.command_id, reply.status), (1, CommandStatus::Rejected));
                    assert_eq!(wire::decode_npc_intent_result(reply.payload),
                        Ok(wire::NpcIntentDisposition::RateLimited));
                    return Ok(());
                }
            }
        })
    })?.join().map_err(|_| "packed NPC refusal test thread")?
}

#[test]
fn views_regression_quick_loot_refreshes_open_corpse() -> TestResult {
    committed_view_refresh(false)
}

#[test]
fn views_regression_direct_mail_post_refreshes_open_backpack() -> TestResult {
    committed_view_refresh(true)
}

fn committed_view_refresh(mail: bool) -> TestResult {
    item_receipt_serve_test(move || async move {
        use oteryn_protocol_oteryn::{mail as post, quick_loot as loot};
        let mut admitted = admitted(false)?;
        let actor = admitted.runtime_actor.ok_or("actor")?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 12, 14, 98, 115, 179],
        )
        .ok_or("view capabilities")?;
        let authority = MoveOwner::default();
        let (mut stream, _client) = tokio::io::duplex(1 << 16);
        let mut session = setup::prepare(
            &mut stream,
            &mut admitted,
            &authority,
            IDLE_LIVENESS,
            actor,
            observation(),
            integrity::Integrity::default(),
        )
        .await
        .map_err(|_| "setup")?;
        let view = session.item_view.as_mut().ok_or("item view")?;
        let letter = view.table().handle(&item(2).key).ok_or("letter")?;
        let (kind, payload) = if mail {
            (
                u32::from(post::COMMAND_TYPE_MAIL),
                post::encode_intent(&post::MailIntent::Post {
                    item_handle: letter.get(),
                    mailbox_handle: 200,
                })
                .map_err(|e| format!("{e:?}"))?,
            )
        } else {
            view.open(CORPSE, corpse_observation(false))
                .map_err(|e| format!("{e:?}"))?;
            (
                loot::COMMAND_TYPE_QUICK_LOOT,
                loot::encode_quick_loot_request(&loot::QuickLootRequest {
                    action: loot::QuickLootAction::LootAll,
                    corpse: None,
                    category: None,
                    recipient: None,
                    recipient_id: None,
                    fallback_to_main: false,
                    filter_mode: None,
                    filter_definition_ref: None,
                })
                .map_err(|e| format!("{e:?}"))?,
            )
        };
        let frame = command_frame(1, kind, &payload)?;
        let input = receive(
            &mut stream,
            &authority,
            &mut session,
            Next::Held(frame, false, tokio::time::Instant::now()),
        )
        .await
        .map_err(|_| "receive")?
        .ok_or("input")?;
        command::execute(&mut stream, &authority, &mut session, input)
            .await
            .map_err(|_| "execute")?;
        let view = session.item_view.as_ref().ok_or("item view")?;
        if mail {
            assert!(authority.mail_posted.get(), "mail reached the owner");
            assert_eq!(
                view.resolve(letter),
                None,
                "posted letter handle remained live"
            );
        } else {
            assert!(authority.moved.get(), "loot reached the owner");
            assert_eq!(
                view.open_corpse_of(&item(3).key),
                None,
                "looted entry remained visible"
            );
        }
        Ok(())
    })
}
