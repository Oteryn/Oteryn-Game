//! ITEM-MOVE-1: the WIRE-0 §5 mapping, one test per row, and command 9 through the connection.

#![allow(clippy::expect_used)]

use super::super::capabilities::{OfferedCapability, SelectedCapabilities};
use super::super::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
    IDLE_LIVENESS, SessionContinuity, StepOutcome, serve_admitted,
};
use super::super::item_view::{InventoryItems, ItemKey, ItemViewContinuity, ViewItem};
use super::super::world_spatial::{
    ActorPosition, ENTITY_IDENTITY_BYTES, StepDirection, StepDisposition, WorldSpatialObservation,
};
use super::*;
use crate::combat_pickup::PickupContentError;
use crate::durability::DurabilityError;
use crate::durability::item_transfer::{CommittedItemTransfer, TransferShape};
use crate::foundation::{
    ChannelId, CommandStatus, GameSessionId, WorldId, decode_wire_envelope, encode_command_result,
    encode_state_delta,
};
use oteryn_protocol_oteryn::container_tree::{
    CAPABILITY_CONTAINER_TREE_V1, CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
};
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES, COMMAND_TYPE_ITEM_MOVE_INTENT, EquipmentSlot,
    ItemHandle, ItemMoveIntent, decode_open_container, encode_item_move_intent,
    encode_item_move_intent_for, encode_item_move_result, encode_item_move_result_with_equip_drop,
};
use oteryn_protocol_oteryn::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, encode_use_item_intent, encode_use_result,
};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::error::Error;
use std::num::NonZeroU32;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

type TestResult = Result<(), Box<dyn Error>>;

fn fault(error: impl std::fmt::Debug) -> Box<dyn Error> {
    format!("{error:?}").into()
}

const HERE: ActorPosition = at(10, 10, 7);
const NEAR: ActorPosition = at(11, 10, 7);

const fn at(x: i32, y: i32, floor: i16) -> ActorPosition {
    ActorPosition { x, y, floor }
}

const fn uuid_v7(tag: u8) -> [u8; 16] {
    let mut bytes = [tag; 16];
    bytes[6] = 0x70 | (tag & 0x0f);
    bytes[8] = 0x80 | (tag & 0x3f);
    bytes
}

fn instance(n: u16) -> ItemKey {
    let mut id = [0xA5; 16];
    id[..2].copy_from_slice(&n.to_be_bytes());
    ItemKey::Instance(id)
}

fn corpse(n: u8) -> ItemKey {
    ItemKey::Entity([n; ENTITY_IDENTITY_BYTES])
}

fn item(key: ItemKey) -> ViewItem {
    ViewItem {
        appearance_id: 0,
        key,
        item_definition_ref: NonZeroU32::new(2854).expect("fixture"),
        count: NonZeroU32::MIN,
        sub_type: 0,
    }
}

fn inventory(entries: &[u16]) -> InventoryItems {
    InventoryItems {
        main_backpack: Some(item(instance(0))),
        entries: entries.iter().map(|n| item(instance(*n))).collect(),
        equipment: Vec::new(),
    }
}

/// Backpack entries `entries` and the occupied slots `worn`, in ascending slot order.
fn worn(entries: &[u16], worn: &[(EquipmentSlot, u16)]) -> InventoryItems {
    InventoryItems {
        equipment: worn
            .iter()
            .map(|(slot, n)| (*slot, item(instance(*n))))
            .collect(),
        ..inventory(entries)
    }
}

fn observe(
    actor: ActorPosition,
    position: ActorPosition,
    contents: &[u16],
) -> ItemTargetObservation {
    ItemTargetObservation {
        actor,
        target: UseItemTarget::Corpse {
            position,
            contents: contents.iter().map(|n| item(instance(*n))).collect(),
        },
    }
}

fn handle(n: u64) -> ItemHandle {
    ItemHandle::new(n).expect("fixture")
}

fn committed() -> CommittedItemTransfer {
    CommittedItemTransfer {
        transaction_id: [1; 16],
        event_id: [2; 16],
        occurred_at_unix_ms: 0,
        envelope_sha256: [3; 32],
        shape: TransferShape::NewEntry,
        source_item_instance_id: [0xA5; 16],
        source_quantity_before: 1,
        source_quantity_after: 0,
        receiver: None,
        destination: None,
    }
}

fn refused(refusal: ItemTransferRefusal) -> Result<ItemTransferOutcome, CorpsePickupError> {
    Err(CorpsePickupError::Transfer(ItemTransferError::Refused(
        refusal,
    )))
}

fn transfer(error: ItemTransferError) -> Result<ItemTransferOutcome, CorpsePickupError> {
    Err(CorpsePickupError::Transfer(error))
}

fn maps(results: Vec<Result<ItemTransferOutcome, CorpsePickupError>>, outcome: ItemMoveOutcome) {
    for result in results {
        assert_eq!(outcome_of(&result), outcome, "{result:?}");
    }
}

// WIRE-0 §5, one test per row.

#[test]
fn moved_is_a_committed_or_already_committed_transfer() {
    maps(
        vec![
            Ok(ItemTransferOutcome::Committed(committed())),
            Ok(ItemTransferOutcome::AlreadyCommitted(committed())),
        ],
        ItemMoveOutcome::Moved,
    );
}

#[test]
fn stale_is_a_source_no_longer_on_the_corpse_or_another_source() {
    maps(
        vec![
            refused(ItemTransferRefusal::SourceNotOnGround),
            Err(CorpsePickupError::SourceMismatch),
        ],
        ItemMoveOutcome::Stale,
    );
}

#[test]
fn no_backpack_is_no_main_backpack() {
    maps(
        vec![refused(ItemTransferRefusal::NoMainBackpack)],
        ItemMoveOutcome::NoBackpack,
    );
}

#[test]
fn no_room_is_a_full_main_backpack() {
    maps(
        vec![refused(ItemTransferRefusal::MainBackpackFull)],
        ItemMoveOutcome::NoRoom,
    );
}

#[test]
fn not_owner_is_the_corpse_exclusivity_window() {
    maps(
        vec![refused(ItemTransferRefusal::CorpseExclusiveWindow)],
        ItemMoveOutcome::NotOwner,
    );
}

#[test]
fn not_pickupable_is_a_corpse_source() {
    maps(
        vec![refused(ItemTransferRefusal::CorpseNotPickupable)],
        ItemMoveOutcome::NotPickupable,
    );
}

#[test]
fn not_supported_is_a_non_empty_container() {
    maps(
        vec![refused(ItemTransferRefusal::ContainerNotEmpty)],
        ItemMoveOutcome::NotSupported,
    );
}

/// PARITY-REFUSAL-DETAIL-1: of the corpse refusals folded into `REJECTED`, only `Overweight`
/// names its Canary cause (`RETURNVALUE_NOTENOUGHCAPACITY`).
#[test]
fn an_overweight_corpse_pickup_details_not_enough_capacity() {
    assert_eq!(
        detail_of(&refused(ItemTransferRefusal::Overweight)),
        Some(RefusalDetail::NotEnoughCapacity)
    );
    for other in [
        refused(ItemTransferRefusal::WeightUnknown),
        refused(ItemTransferRefusal::MainBackpackFull),
        transfer(ItemTransferError::CapacityExceeded),
        Ok(ItemTransferOutcome::Committed(committed())),
    ] {
        assert_eq!(detail_of(&other), None, "{other:?}");
    }
    assert_eq!(
        loop_detail(LoopMoveRefusal::Overweight),
        Some(RefusalDetail::NotEnoughCapacity)
    );
    assert_eq!(loop_detail(LoopMoveRefusal::WeightUnknown), None);
}

#[test]
fn rejected_is_every_other_refusal_and_error() {
    maps(
        vec![
            refused(ItemTransferRefusal::WeightUnknown),
            refused(ItemTransferRefusal::WeightGenerationMismatch),
            refused(ItemTransferRefusal::WeightDefinitionMismatch),
            refused(ItemTransferRefusal::Overweight),
            refused(ItemTransferRefusal::DefinitionMismatch),
            refused(ItemTransferRefusal::UnknownStackClass),
            refused(ItemTransferRefusal::UnsupportedStackMaximum),
            refused(ItemTransferRefusal::QuantityAboveStackMaximum),
            refused(ItemTransferRefusal::UnsupportedContainerCapacity),
            refused(ItemTransferRefusal::NotContainerSlotEquippable),
            refused(ItemTransferRefusal::ContainerSlotOccupied),
            transfer(ItemTransferError::ConflictingCause),
            transfer(ItemTransferError::ConflictingCandidate),
            transfer(ItemTransferError::InvalidInput),
            transfer(ItemTransferError::CapacityExceeded),
            transfer(ItemTransferError::AuthorityRejected),
            transfer(ItemTransferError::Unavailable(DurabilityError::Unavailable)),
            Err(CorpsePickupError::Content(
                PickupContentError::DefinitionNotFound,
            )),
            Err(CorpsePickupError::Content(PickupContentError::NotAnItem)),
        ],
        ItemMoveOutcome::Rejected,
    );
}

// Command 9 against a Channel owner fixture.

#[derive(Debug, Clone, Copy)]
enum Replay {
    Nothing,
    Committed,
    Unavailable,
    Conflicting,
}

/// The occupied slots of one equipment read.
type Slots = Vec<(EquipmentSlot, ViewItem)>;

/// The Channel owner as command 9 sees it: the replay read, one TRANSFER result, the backpack and
/// one observation per item target read.
struct MoveAuthority {
    replay: Replay,
    take: RefCell<Option<Result<ItemTransferOutcome, CorpsePickupError>>>,
    splits: RefCell<Vec<(u64, ItemKey, ItemKey)>>,
    takes: RefCell<Vec<(u64, ItemKey, ItemKey)>>,
    replays: Cell<u32>,
    inventory: RefCell<Option<InventoryItems>>,
    after_take: Option<InventoryItems>,
    targets: RefCell<VecDeque<Option<ItemTargetObservation>>>,
    /// EQUIP-WIRE-1: the equipment replay read, move results and the inventory
    /// (with its slots) the owner shows after it commits.
    equip_replay: Option<EquipmentMoveReplay>,
    equip_results: RefCell<VecDeque<EquipmentMoveResult>>,
    equip_moves: RefCell<Vec<(u64, EquipmentMove)>>,
    equipment: RefCell<Option<Vec<(EquipmentSlot, ViewItem)>>>,
    after_equip: Option<InventoryItems>,
    /// Equipment reads answered in order before `equipment`, and the inventory reads counted.
    equipment_reads: RefCell<VecDeque<Option<Slots>>>,
    inventory_reads: Cell<u32>,
    /// ITEM-LOOP-1: the loop replay read, one loop move result and the inventory the owner
    /// shows after it commits.
    loop_replay: Option<LoopMoveReplay>,
    loop_result: Cell<Option<LoopMoveResult>>,
    loop_moves: RefCell<Vec<(u64, LoopMove)>>,
    after_loop: Option<InventoryItems>,
    /// What the memory of the Channel answers, the moves it was asked for, and the last command
    /// that it answered.
    memory: Cell<Option<LoopMoveResult>>,
    memory_moves: RefCell<Vec<(u64, LoopMove)>>,
    memory_loot: RefCell<Vec<(u64, ItemKey, ItemKey)>>,
    memory_gear: RefCell<Vec<EquipmentMove>>,
    remembered: Cell<Option<u64>>,
}

impl MoveAuthority {
    fn new(replay: Replay, targets: Vec<Option<ItemTargetObservation>>) -> Self {
        Self {
            replay,
            take: RefCell::new(None),
            splits: RefCell::new(Vec::new()),
            takes: RefCell::new(Vec::new()),
            replays: Cell::new(0),
            inventory: RefCell::new(Some(inventory(&[1]))),
            after_take: None,
            targets: RefCell::new(targets.into()),
            equip_replay: Some(EquipmentMoveReplay::Absent),
            equip_results: RefCell::new(VecDeque::new()),
            equip_moves: RefCell::new(Vec::new()),
            equipment: RefCell::new(Some(Vec::new())),
            after_equip: None,
            equipment_reads: RefCell::new(VecDeque::new()),
            inventory_reads: Cell::new(0),
            loop_replay: Some(LoopMoveReplay::Absent),
            loop_result: Cell::new(None),
            loop_moves: RefCell::new(Vec::new()),
            after_loop: None,
            memory: Cell::new(None),
            memory_moves: RefCell::new(Vec::new()),
            memory_loot: RefCell::new(Vec::new()),
            memory_gear: RefCell::new(Vec::new()),
            remembered: Cell::new(None),
        }
    }

    /// Memory answers the next move with `result` and shows `after` once it is made.
    fn remembering(mut self, result: LoopMoveResult, after: Option<InventoryItems>) -> Self {
        self.memory = Cell::new(Some(result));
        self.after_loop = after;
        self
    }

    /// The owner shows `shown` and answers the next loop move with `result`, showing `after`
    /// once it commits.
    fn looping(
        mut self,
        shown: InventoryItems,
        result: LoopMoveResult,
        after: Option<InventoryItems>,
    ) -> Self {
        self.show(Some(shown));
        self.loop_result = Cell::new(Some(result));
        self.after_loop = after;
        self
    }

    /// The owner shows `shown` (backpack and slots) and answers the next move with `result`,
    /// showing `after` once it commits.
    fn equipping(
        mut self,
        shown: InventoryItems,
        result: EquipmentMoveResult,
        after: Option<InventoryItems>,
    ) -> Self {
        self.show(Some(shown));
        self.equip_results.get_mut().push_back(result);
        self.after_equip = after;
        self
    }

    fn show(&self, shown: Option<InventoryItems>) {
        *self.equipment.borrow_mut() = shown.as_ref().map(|shown| shown.equipment.clone());
        *self.inventory.borrow_mut() = shown.map(|shown| InventoryItems {
            equipment: Vec::new(),
            ..shown
        });
    }

    fn taking(
        mut self,
        result: Result<ItemTransferOutcome, CorpsePickupError>,
        after: Option<InventoryItems>,
    ) -> Self {
        self.take = RefCell::new(Some(result));
        self.after_take = after;
        self
    }
}

impl FreshAdmissionAuthority for MoveAuthority {
    async fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: HERE,
        })
    }

    async fn step(&self, _actor: ExactActorRef, _direction: StepDirection) -> StepOutcome {
        StepOutcome {
            disposition: StepDisposition::Blocked,
            moved_to: None,
        }
    }

    async fn observe_character_inventory(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> Option<InventoryItems> {
        self.inventory_reads.set(self.inventory_reads.get() + 1);
        self.inventory.borrow().clone()
    }

    async fn observe_character_equipment(
        &self,
        _actor: ExactActorRef,
        _game_session_id: GameSessionId,
    ) -> Option<Vec<(EquipmentSlot, ViewItem)>> {
        if let Some(read) = self.equipment_reads.borrow_mut().pop_front() {
            return read;
        }
        self.equipment.borrow().clone()
    }

    async fn committed_equipment_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>
    {
        match self.equip_replay {
            Some(EquipmentMoveReplay::Moved) => {
                crate::gameplay_transport::ReceiptOutcome::Committed(ItemMoveOutcome::Moved)
            }
            Some(EquipmentMoveReplay::Conflicting) => {
                crate::gameplay_transport::ReceiptOutcome::Committed(ItemMoveOutcome::Rejected)
            }
            Some(EquipmentMoveReplay::Absent) => {
                crate::gameplay_transport::ReceiptOutcome::not_issued()
            }
            None => crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            ),
        }
    }

    async fn move_equipment(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> EquipmentMoveResult {
        self.equip_moves
            .borrow_mut()
            .push((command.command_id, request));
        let result = self
            .equip_results
            .borrow_mut()
            .pop_front()
            .expect("equipment move result");
        if result == EquipmentMoveResult::Committed {
            self.show(self.after_equip.clone());
        }
        result
    }

    async fn committed_loop_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> crate::gameplay_transport::ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>
    {
        match self.loop_replay {
            Some(LoopMoveReplay::Moved) => {
                crate::gameplay_transport::ReceiptOutcome::Committed(ItemMoveOutcome::Moved)
            }
            Some(LoopMoveReplay::Conflicting) => {
                crate::gameplay_transport::ReceiptOutcome::Committed(ItemMoveOutcome::Rejected)
            }
            Some(LoopMoveReplay::Absent) => crate::gameplay_transport::ReceiptOutcome::not_issued(),
            None => crate::gameplay_transport::ReceiptOutcome::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            ),
        }
    }

    async fn move_from_memory(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
    ) -> Option<LoopMoveResult> {
        self.memory_moves
            .borrow_mut()
            .push((command.command_id, request));
        let result = self.memory.take()?;
        if result == LoopMoveResult::Committed {
            self.remembered.set(Some(command.command_id));
            self.show(self.after_loop.clone());
        }
        Some(result)
    }

    async fn loot_from_memory(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        corpse: ItemKey,
        entry: ItemKey,
    ) -> Option<LoopMoveResult> {
        self.memory_loot
            .borrow_mut()
            .push((command.command_id, corpse, entry));
        let result = self.memory.take()?;
        if result == LoopMoveResult::Committed {
            self.remembered.set(Some(command.command_id));
            self.show(self.after_loop.clone());
        }
        Some(result)
    }

    async fn equip_from_memory(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> Option<LoopMoveResult> {
        self.memory_gear.borrow_mut().push(request);
        let result = self.memory.take()?;
        if result == LoopMoveResult::Committed {
            self.remembered.set(Some(command.command_id));
            self.show(self.after_loop.clone());
        }
        Some(result)
    }

    async fn moved_from_memory(&self, _actor: ExactActorRef, command: UseCommand) -> bool {
        self.remembered.get() == Some(command.command_id)
    }

    async fn move_loop_item(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
    ) -> LoopMoveResult {
        self.loop_moves
            .borrow_mut()
            .push((command.command_id, request));
        let result = self.loop_result.take().expect("one loop move");
        if result == LoopMoveResult::Committed {
            self.show(self.after_loop.clone());
        }
        result
    }

    async fn observe_item_target(
        &self,
        _actor: ExactActorRef,
        _target: ItemKey,
    ) -> Option<ItemTargetObservation> {
        self.targets.borrow_mut().pop_front().flatten()
    }

    async fn committed_item_move(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
    ) -> Result<Option<CommittedItemTransfer>, ItemTransferError> {
        self.replays.set(self.replays.get() + 1);
        match self.replay {
            Replay::Nothing => Ok(None),
            Replay::Committed => Ok(Some(committed())),
            Replay::Unavailable => {
                Err(ItemTransferError::Unavailable(DurabilityError::Unavailable))
            }
            Replay::Conflicting => Err(ItemTransferError::ConflictingCause),
        }
    }

    async fn split_corpse_entry(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        corpse: ItemKey,
        entry: ItemKey,
    ) -> Result<Result<(), LoopMoveRefusal>, CorpsePickupError> {
        self.splits
            .borrow_mut()
            .push((command.command_id, corpse, entry));
        *self.inventory.borrow_mut() = Some(inventory(&[1, 8]));
        Ok(Ok(()))
    }

    async fn take_corpse_entry(
        &self,
        _actor: ExactActorRef,
        command: UseCommand,
        corpse: ItemKey,
        entry: ItemKey,
    ) -> Result<ItemTransferOutcome, CorpsePickupError> {
        self.takes
            .borrow_mut()
            .push((command.command_id, corpse, entry));
        let result = self.take.borrow_mut().take().expect("one TRANSFER");
        if result.is_ok()
            && let Some(after) = &self.after_take
        {
            *self.inventory.borrow_mut() = Some(after.clone());
        }
        result
    }
}

fn actor() -> ExactActorRef {
    let world_id = WorldId::decode(&uuid_v7(0x33)).expect("world");
    let channel_id = ChannelId::decode(&uuid_v7(0x44)).expect("channel");
    ExactActorRef::transport_fixture(world_id, channel_id)
}

fn use_command(command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: GameSessionId::decode(&uuid_v7(0x22)).expect("session"),
        command_id,
        item_fence: None,
    }
}

const CORPSE_ONLY: ItemMoveSelection = ItemMoveSelection {
    equip_drop: false,
    container_tree: false,
    world_interaction: false,
    manual_sort: false,
};

fn into_backpack(source: ItemHandle) -> Vec<u8> {
    encode_item_move_intent(&ItemMoveIntent {
        source,
        destination: ItemMoveDestination::MainBackpack,
    })
    .expect("intent")
}

/// The view after a snapshot that reopened corpse 7 (entries 5 and 6) in reach, backpack entry 1.
fn opened() -> SessionItemView {
    let mut view = SessionItemView::resume(ItemViewContinuity {
        open_corpse: Some(corpse(7)),
        ..ItemViewContinuity::default()
    });
    view.snapshot(inventory(&[1]), Some(observe(HERE, NEAR, &[5, 6])))
        .expect("snapshot");
    view
}

fn entry(view: &SessionItemView, n: u16) -> ItemHandle {
    view.table().handle(&instance(n)).expect("live")
}

fn run(test: impl std::future::Future<Output = TestResult>) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(test)
}

async fn step(
    authority: &MoveAuthority,
    view: &mut SessionItemView,
    payload: &[u8],
    selection: ItemMoveSelection,
) -> ItemMoveStep {
    item_move(
        authority,
        actor(),
        use_command(1),
        payload,
        selection,
        false,
        view,
    )
    .await
}

fn result(outcome: ItemMoveOutcome) -> ItemMoveStep {
    ItemMoveStep::Result(outcome, Vec::new())
}

#[test]
fn a_committed_take_answers_moved_then_the_corpse_and_backpack_deltas_keeping_the_handle()
-> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority = MoveAuthority::new(
            Replay::Nothing,
            vec![
                Some(observe(HERE, NEAR, &[5, 6])),
                Some(observe(HERE, NEAR, &[6])),
            ],
        )
        .taking(
            Ok(ItemTransferOutcome::Committed(committed())),
            Some(inventory(&[1, 5])),
        );
        let moved = step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await;
        let mut mirror = opened();
        let backpack_delta = mirror
            .inventory_committed(inventory(&[1, 5]))
            .map_err(fault)?
            .expect("domain 9");
        let corpse_delta = mirror
            .open_corpse_committed(Some(observe(HERE, NEAR, &[6])))
            .map_err(fault)?
            .expect("domain 11");
        assert_eq!(
            moved,
            ItemMoveStep::Result(ItemMoveOutcome::Moved, vec![corpse_delta, backpack_delta])
        );
        assert_eq!(*authority.takes.borrow(), [(1, corpse(7), instance(5))]);
        // The entry keeps its ItemKey from the corpse into the backpack, so it keeps its handle.
        assert_eq!(view.table().handle(&instance(5)), Some(source));
        assert_eq!(view.table().resolve(source), Some(instance(5)));
        assert_eq!(view.continuity(), mirror.continuity());
        Ok(())
    })
}

#[test]
fn a_corpse_out_of_reach_at_admission_answers_too_far() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority =
            MoveAuthority::new(Replay::Nothing, vec![Some(observe(HERE, NEAR, &[5, 6]))])
                .taking(Err(CorpsePickupError::TooFar), None);
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            result(ItemMoveOutcome::TooFar)
        );
        assert_eq!(*authority.takes.borrow(), [(1, corpse(7), instance(5))]);
        Ok(())
    })
}

#[test]
fn replay_first_answers_moved_for_a_stale_handle_without_a_transfer() -> TestResult {
    run(async {
        let mut view = opened();
        let authority =
            MoveAuthority::new(Replay::Committed, vec![Some(observe(HERE, NEAR, &[5, 6]))]);
        let moved = step(
            &authority,
            &mut view,
            &into_backpack(handle(999)),
            CORPSE_ONLY,
        )
        .await;
        assert_eq!(moved, result(ItemMoveOutcome::Moved));
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn unavailable_and_conflicting_receipt_reads_have_distinct_outcomes() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority = MoveAuthority::new(Replay::Unavailable, Vec::new());
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            ItemMoveStep::ReceiptUnavailable
        );
        let authority = MoveAuthority::new(Replay::Conflicting, Vec::new());
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            result(ItemMoveOutcome::Rejected)
        );
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn a_malformed_intent_is_rejected_before_any_read() -> TestResult {
    run(async {
        let mut view = opened();
        let authority = MoveAuthority::new(Replay::Committed, Vec::new());
        assert_eq!(
            step(&authority, &mut view, &[0xff], CORPSE_ONLY).await,
            result(ItemMoveOutcome::Rejected)
        );
        assert_eq!(authority.replays.get(), 0);
        Ok(())
    })
}

#[test]
fn a_corpse_entry_never_enters_a_slot() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new());
        let selection = ItemMoveSelection {
            equip_drop: true,
            container_tree: false,
            world_interaction: false,
            manual_sort: false,
        };
        let to_head = encode_item_move_intent_for(
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::Equipment(EquipmentSlot::Head),
            },
            selection,
        )
        .map_err(fault)?;
        assert_eq!(
            step(&authority, &mut view, &to_head, selection).await,
            result(ItemMoveOutcome::NotSupported)
        );
        assert!(authority.takes.borrow().is_empty());
        assert!(authority.loop_moves.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn a_dead_handle_a_gone_corpse_or_a_taken_entry_is_stale() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority = MoveAuthority::new(
            Replay::Nothing,
            vec![
                None,
                Some(ItemTargetObservation {
                    actor: HERE,
                    target: UseItemTarget::Gone,
                }),
                Some(observe(HERE, NEAR, &[6])),
            ],
        );
        assert_eq!(
            step(
                &authority,
                &mut view,
                &into_backpack(handle(999)),
                CORPSE_ONLY
            )
            .await,
            result(ItemMoveOutcome::Stale)
        );
        for _ in 0..3 {
            assert_eq!(
                step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
                result(ItemMoveOutcome::Stale)
            );
        }
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn reach_is_checked_before_the_transfer() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority = MoveAuthority::new(
            Replay::Nothing,
            vec![Some(observe(at(13, 10, 7), NEAR, &[5, 6]))],
        );
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            result(ItemMoveOutcome::TooFar)
        );
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn a_refused_transfer_answers_its_outcome_without_deltas() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority =
            MoveAuthority::new(Replay::Nothing, vec![Some(observe(HERE, NEAR, &[5, 6]))])
                .taking(refused(ItemTransferRefusal::MainBackpackFull), None);
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            result(ItemMoveOutcome::NoRoom)
        );
        assert_eq!(authority.takes.borrow().len(), 1);
        Ok(())
    })
}

#[test]
fn unknown_transfer_disconnects_but_unreadable_backpack_preserves_commit() -> TestResult {
    run(async {
        let mut view = opened();
        let source = entry(&view, 5);
        let authority =
            MoveAuthority::new(Replay::Nothing, vec![Some(observe(HERE, NEAR, &[5, 6]))]).taking(
                transfer(ItemTransferError::Unavailable(DurabilityError::Unavailable)),
                None,
            );
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            ItemMoveStep::IssuedUnknown
        );
        let authority = MoveAuthority::new(
            Replay::Nothing,
            vec![
                Some(observe(HERE, NEAR, &[5, 6])),
                Some(observe(HERE, NEAR, &[6])),
            ],
        )
        .taking(Ok(ItemTransferOutcome::Committed(committed())), None);
        *authority.inventory.borrow_mut() = None;
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            result(ItemMoveOutcome::Moved)
        );
        Ok(())
    })
}

// EQUIP-WIRE-1 (ITEM-MOVE-WIRE-1 §4): equip and unequip under capability 12.

const EQUIP: ItemMoveSelection = ItemMoveSelection {
    equip_drop: true,
    container_tree: false,
    world_interaction: false,
    manual_sort: false,
};

/// The view after a capability 12 snapshot showing `shown`.
fn wearing(shown: InventoryItems) -> SessionItemView {
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_equip_drop();
    view.snapshot(shown, None).expect("snapshot");
    view
}

fn into_slot(source: ItemHandle, slot: EquipmentSlot) -> Vec<u8> {
    encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Equipment(slot),
        },
        EQUIP,
    )
    .expect("intent")
}

#[test]
fn every_equipment_refusal_answers_its_section_4_outcome() {
    use EquipmentMoveRefusal as Refusal;
    for (refusal, outcome) in [
        (Refusal::Stale, ItemMoveOutcome::Stale),
        (Refusal::NoBackpack, ItemMoveOutcome::NoBackpack),
        (Refusal::NoRoom, ItemMoveOutcome::NoRoom),
        (Refusal::SlotMismatch, ItemMoveOutcome::SlotMismatch),
        (
            Refusal::RequirementNotMet,
            ItemMoveOutcome::RequirementNotMet,
        ),
        // Swap is the next ITEM-MOVE-2a slice.
        (Refusal::Occupied, ItemMoveOutcome::NotSupported),
        (Refusal::TimedNotHosted, ItemMoveOutcome::NotSupported),
        (Refusal::Rejected, ItemMoveOutcome::Rejected),
    ] {
        assert_eq!(equipment_outcome(refusal), outcome, "{refusal:?}");
    }
}

#[test]
fn an_equip_commits_moved_then_the_domain_9_delta_keeping_the_handle() -> TestResult {
    run(async {
        let shown = inventory(&[1, 2]);
        let after = worn(&[1], &[(EquipmentSlot::RightHand, 2)]);
        let mut view = wearing(shown.clone());
        let source = entry(&view, 2);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown.clone(),
            EquipmentMoveResult::Committed,
            Some(after.clone()),
        );
        let moved = step(
            &authority,
            &mut view,
            &into_slot(source, EquipmentSlot::RightHand),
            EQUIP,
        )
        .await;
        let mut mirror = wearing(shown);
        let delta = mirror
            .inventory_committed(after)
            .map_err(fault)?
            .expect("domain 9");
        assert_eq!(
            moved,
            ItemMoveStep::Result(ItemMoveOutcome::Moved, vec![delta])
        );
        assert_eq!(
            *authority.equip_moves.borrow(),
            [(
                1,
                EquipmentMove::Equip {
                    item: instance(2),
                    to: EquipmentSlot::RightHand
                }
            )]
        );
        assert_eq!(
            view.equipped_slot(&instance(2)),
            Some(EquipmentSlot::RightHand)
        );
        assert_eq!(view.table().handle(&instance(2)), Some(source));
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn an_unequip_commits_moved_into_the_main_backpack() -> TestResult {
    run(async {
        let shown = worn(&[1], &[(EquipmentSlot::Armor, 3)]);
        let after = inventory(&[1, 3]);
        let mut view = wearing(shown.clone());
        let source = entry(&view, 3);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown,
            EquipmentMoveResult::Committed,
            Some(after),
        );
        let moved = step(&authority, &mut view, &into_backpack(source), EQUIP).await;
        assert!(matches!(
            moved,
            ItemMoveStep::Result(ItemMoveOutcome::Moved, ref deltas) if deltas.len() == 1
        ));
        assert_eq!(
            *authority.equip_moves.borrow(),
            [(
                1,
                EquipmentMove::Unequip {
                    item: instance(3),
                    from: EquipmentSlot::Armor
                }
            )]
        );
        assert_eq!(view.equipped_slot(&instance(3)), None);
        assert!(view.is_backpack_entry(&instance(3)));
        assert_eq!(view.table().handle(&instance(3)), Some(source));
        Ok(())
    })
}

#[test]
fn a_refused_equipment_move_answers_its_outcome_without_deltas() -> TestResult {
    run(async {
        for (refusal, outcome) in [
            (
                EquipmentMoveRefusal::SlotMismatch,
                ItemMoveOutcome::SlotMismatch,
            ),
            (
                EquipmentMoveRefusal::RequirementNotMet,
                ItemMoveOutcome::RequirementNotMet,
            ),
            (EquipmentMoveRefusal::NoRoom, ItemMoveOutcome::NoRoom),
            (EquipmentMoveRefusal::Stale, ItemMoveOutcome::Stale),
        ] {
            let shown = worn(&[1, 2], &[(EquipmentSlot::Head, 4)]);
            let mut view = wearing(shown.clone());
            let equip = into_slot(entry(&view, 2), EquipmentSlot::Feet);
            let unequip = into_backpack(entry(&view, 4));
            for payload in [equip, unequip] {
                let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
                    shown.clone(),
                    EquipmentMoveResult::Refused(refusal),
                    None,
                );
                assert_eq!(
                    step(&authority, &mut view, &payload, EQUIP).await,
                    result(outcome)
                );
                assert_eq!(authority.equip_moves.borrow().len(), 1);
            }
        }
        // Results 10 to 12 are never sent without capability 12.
        let shown = worn(&[1], &[(EquipmentSlot::Head, 4)]);
        let mut view = wearing(shown.clone());
        let source = entry(&view, 4);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown,
            EquipmentMoveResult::Refused(EquipmentMoveRefusal::SlotMismatch),
            None,
        );
        assert_eq!(
            step(&authority, &mut view, &into_backpack(source), CORPSE_ONLY).await,
            result(ItemMoveOutcome::Rejected)
        );
        Ok(())
    })
}

/// ITEM-MOVE-2a: an equip into an occupied slot reaches the equipment owner, which swaps the
/// whole items atomically; both items keep their handles across the domain 9 delta.
#[test]
fn an_equip_into_an_occupied_slot_swaps_through_the_owner() -> TestResult {
    run(async {
        let shown = worn(&[1, 2], &[(EquipmentSlot::RightHand, 4)]);
        let after = worn(&[1, 4], &[(EquipmentSlot::RightHand, 2)]);
        let mut view = wearing(shown.clone());
        let incoming = entry(&view, 2);
        let occupant = entry(&view, 4);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown.clone(),
            EquipmentMoveResult::Committed,
            Some(after.clone()),
        );
        let moved = step(
            &authority,
            &mut view,
            &into_slot(incoming, EquipmentSlot::RightHand),
            EQUIP,
        )
        .await;
        let mut mirror = wearing(shown);
        let delta = mirror
            .inventory_committed(after)
            .map_err(fault)?
            .expect("domain 9");
        assert_eq!(
            moved,
            ItemMoveStep::Result(ItemMoveOutcome::Moved, vec![delta])
        );
        assert_eq!(
            *authority.equip_moves.borrow(),
            [(
                1,
                EquipmentMove::Equip {
                    item: instance(2),
                    to: EquipmentSlot::RightHand
                }
            )]
        );
        assert_eq!(
            view.equipped_slot(&instance(2)),
            Some(EquipmentSlot::RightHand)
        );
        assert_eq!(view.equipped_slot(&instance(4)), None);
        assert!(view.is_backpack_entry(&instance(4)));
        assert_eq!(view.table().handle(&instance(2)), Some(incoming));
        assert_eq!(view.table().handle(&instance(4)), Some(occupant));
        Ok(())
    })
}

/// A swap the owner refuses (for example same-definition stack semantics) answers its outcome
/// without deltas.
#[test]
fn a_refused_swap_answers_its_outcome_without_deltas() -> TestResult {
    run(async {
        for (refusal, outcome) in [
            (EquipmentMoveRefusal::Rejected, ItemMoveOutcome::Rejected),
            (
                EquipmentMoveRefusal::SlotMismatch,
                ItemMoveOutcome::SlotMismatch,
            ),
            (EquipmentMoveRefusal::Stale, ItemMoveOutcome::Stale),
        ] {
            let shown = worn(&[1, 2], &[(EquipmentSlot::RightHand, 4)]);
            let mut view = wearing(shown.clone());
            let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
                shown,
                EquipmentMoveResult::Refused(refusal),
                None,
            );
            let swap = into_slot(entry(&view, 2), EquipmentSlot::RightHand);
            assert_eq!(
                step(&authority, &mut view, &swap, EQUIP).await,
                result(outcome)
            );
            assert_eq!(authority.equip_moves.borrow().len(), 1);
            assert_eq!(
                view.equipped_slot(&instance(4)),
                Some(EquipmentSlot::RightHand)
            );
        }
        Ok(())
    })
}

#[test]
fn a_slot_to_slot_move_or_the_main_backpack_never_reaches_the_owner() -> TestResult {
    run(async {
        let shown = worn(&[1, 2], &[(EquipmentSlot::RightHand, 4)]);
        let mut view = wearing(shown.clone());
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown,
            EquipmentMoveResult::Committed,
            None,
        );
        // The main backpack never enters a slot of its own.
        let backpack = into_slot(entry(&view, 0), EquipmentSlot::Armor);
        assert_eq!(
            step(&authority, &mut view, &backpack, EQUIP).await,
            result(ItemMoveOutcome::SlotMismatch)
        );
        // Slot to slot is not a move of this slice.
        let slot_to_slot = into_slot(entry(&view, 4), EquipmentSlot::LeftHand);
        assert_eq!(
            step(&authority, &mut view, &slot_to_slot, EQUIP).await,
            result(ItemMoveOutcome::NotSupported)
        );
        assert!(authority.equip_moves.borrow().is_empty());
        Ok(())
    })
}

const TILE: WorldTilePosition = WorldTilePosition {
    x: 10,
    y: 10,
    floor: 7,
};
const BUNDLE_TILE: WorldTilePosition = WorldTilePosition {
    floor: -TILE.floor,
    ..TILE
};

fn onto_ground(source: ItemHandle, selection: ItemMoveSelection) -> Vec<u8> {
    encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Ground(TILE),
        },
        selection,
    )
    .expect("intent")
}

/// ITEM-LOOP-1: capability 14 with its requirement 12.
const TREE: ItemMoveSelection = ItemMoveSelection {
    equip_drop: true,
    container_tree: true,
    world_interaction: false,
    manual_sort: false,
};

fn into_container(source: ItemHandle, container: ItemHandle) -> Vec<u8> {
    encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Container(container, None),
        },
        TREE,
    )
    .expect("intent")
}

/// ITEM-MOVE-2b: a backpack entry onto the Ground goes to the loop owner; an equipped item
/// never does (it is unequipped first).
#[test]
fn a_ground_drop_goes_to_the_loop_owner_and_an_equipped_item_is_not_supported() -> TestResult {
    run(async {
        let shown = worn(&[1, 2], &[(EquipmentSlot::Head, 4)]);
        let after = worn(&[1], &[(EquipmentSlot::Head, 4)]);
        let mut view = wearing(shown.clone());
        let source = entry(&view, 2);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
            shown.clone(),
            LoopMoveResult::Committed,
            Some(after.clone()),
        );
        let equipped = entry(&view, 4);
        assert_eq!(
            step(&authority, &mut view, &onto_ground(equipped, EQUIP), EQUIP).await,
            result(ItemMoveOutcome::NotSupported)
        );
        assert!(authority.loop_moves.borrow().is_empty());
        let moved = step(&authority, &mut view, &onto_ground(source, EQUIP), EQUIP).await;
        let mut mirror = wearing(shown);
        let delta = mirror
            .inventory_committed(after)
            .map_err(fault)?
            .expect("domain 9");
        assert_eq!(
            moved,
            ItemMoveStep::Result(ItemMoveOutcome::Moved, vec![delta])
        );
        assert_eq!(
            *authority.loop_moves.borrow(),
            [(
                1,
                LoopMove {
                    item: instance(2),
                    count: None,
                    target: LoopTarget::Ground(BUNDLE_TILE),
                    slot: None,
                }
            )]
        );
        assert!(!view.is_backpack_entry(&instance(2)));
        assert!(authority.equip_moves.borrow().is_empty());
        Ok(())
    })
}

/// CONTAINER-MANUAL-SORT-1 (capability 510): a slotted container move reaches the loop owner
/// with its slot, into a nested container and into the main backpack by its own handle. Without
/// 510 the slot field is malformed and nothing reaches the owner.
#[test]
fn a_slotted_container_move_carries_its_slot_only_with_capability_510() -> TestResult {
    const SORT: ItemMoveSelection = ItemMoveSelection {
        manual_sort: true,
        ..TREE
    };
    run(async {
        let shown = inventory(&[1, 2]);
        for (container, target) in [
            (2_u16, LoopTarget::Container(instance(2))),
            (0, LoopTarget::MainBackpack),
        ] {
            let mut view = wearing(shown.clone());
            let source = entry(&view, 1);
            let slotted = |selection| {
                encode_item_move_intent_for(
                    &ItemMoveIntent {
                        source,
                        destination: ItemMoveDestination::Container(
                            entry(&view, container),
                            Some(3),
                        ),
                    },
                    selection,
                )
            };
            let payload = slotted(SORT).expect("intent");
            assert!(slotted(TREE).is_err());
            let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
                shown.clone(),
                LoopMoveResult::Committed,
                Some(inventory(&[2])),
            );
            assert_eq!(
                step(&authority, &mut view, &payload, TREE).await,
                result(ItemMoveOutcome::Rejected)
            );
            assert!(authority.loop_moves.borrow().is_empty());
            let moved = step(&authority, &mut view, &payload, SORT).await;
            assert!(
                matches!(moved, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
                "{target:?}"
            );
            assert_eq!(
                *authority.loop_moves.borrow(),
                [(
                    1,
                    LoopMove {
                        item: instance(1),
                        count: None,
                        target,
                        slot: Some(3),
                    }
                )]
            );
        }
        Ok(())
    })
}

/// ITEM-MOVE-2a, BAGS-1, STACK-1: a backpack entry into a container of the tree, into the main
/// backpack by its own handle, and a nested entry back into the main backpack, each through
/// the loop owner; the owner decides the merge.
#[test]
fn a_container_move_goes_to_the_loop_owner_by_its_server_internal_keys() -> TestResult {
    run(async {
        let shown = inventory(&[1, 2]);
        for (payload, target) in [
            ((1_u16, Some(2_u16)), LoopTarget::Container(instance(2))),
            ((1, Some(0)), LoopTarget::MainBackpack),
            ((1, None), LoopTarget::MainBackpack),
        ] {
            let mut view = wearing(shown.clone());
            let source = entry(&view, payload.0);
            let intent = match payload.1 {
                Some(container) => into_container(source, entry(&view, container)),
                None => into_backpack(source),
            };
            let after = inventory(&[2]);
            let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
                shown.clone(),
                LoopMoveResult::Committed,
                Some(after.clone()),
            );
            let moved = step(&authority, &mut view, &intent, TREE).await;
            let mut mirror = wearing(shown.clone());
            let delta = mirror
                .inventory_committed(after)
                .map_err(fault)?
                .expect("domain 9");
            assert_eq!(
                moved,
                ItemMoveStep::Result(ItemMoveOutcome::Moved, vec![delta]),
                "{target:?}"
            );
            assert_eq!(
                *authority.loop_moves.borrow(),
                [(
                    1,
                    LoopMove {
                        item: instance(1),
                        count: None,
                        target,
                        slot: None,
                    }
                )]
            );
        }
        Ok(())
    })
}

/// The main backpack and a stale container never reach the loop owner.
#[test]
fn the_main_backpack_itself_or_a_stale_container_never_reaches_the_loop_owner() -> TestResult {
    run(async {
        let shown = inventory(&[1, 2]);
        let mut view = wearing(shown.clone());
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
            shown,
            LoopMoveResult::Committed,
            None,
        );
        let backpack = into_container(entry(&view, 0), entry(&view, 2));
        assert_eq!(
            step(&authority, &mut view, &backpack, TREE).await,
            result(ItemMoveOutcome::NotSupported)
        );
        let stale = into_container(entry(&view, 1), handle(999));
        assert_eq!(
            step(&authority, &mut view, &stale, TREE).await,
            result(ItemMoveOutcome::Stale)
        );
        assert!(authority.loop_moves.borrow().is_empty());
        Ok(())
    })
}

/// Every refusal of the loop owner answers its section 4 outcome without deltas: the wire has
/// no weight result, so an over-capacity or unknown-weight pickup is `REJECTED`; `BLOCKED` needs
/// capability 12 or 11; a cell out of reach is `TOO_FAR`; an unknown outcome disconnects.
/// PARITY-REFUSAL-DETAIL-1: the over-capacity `REJECTED` alone carries the
/// `NOT_ENOUGH_CAPACITY` detail.
#[test]
fn a_refused_loop_move_answers_its_outcome_without_deltas() -> TestResult {
    run(async {
        use LoopMoveRefusal as Refusal;
        for (selection, answer, outcome) in [
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::Overweight),
                Some(ItemMoveOutcome::Rejected),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::WeightUnknown),
                Some(ItemMoveOutcome::Rejected),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::NoRoom),
                Some(ItemMoveOutcome::NoRoom),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::Stale),
                Some(ItemMoveOutcome::Stale),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::NoBackpack),
                Some(ItemMoveOutcome::NoBackpack),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::NotSupported),
                Some(ItemMoveOutcome::NotSupported),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::Blocked),
                Some(ItemMoveOutcome::Blocked),
            ),
            (
                CORPSE_ONLY,
                LoopMoveResult::Refused(Refusal::Blocked),
                Some(ItemMoveOutcome::Rejected),
            ),
            (
                EQUIP,
                LoopMoveResult::Refused(Refusal::Rejected),
                Some(ItemMoveOutcome::Rejected),
            ),
            (EQUIP, LoopMoveResult::TooFar, Some(ItemMoveOutcome::TooFar)),
            (EQUIP, LoopMoveResult::Unknown, None),
        ] {
            let shown = inventory(&[1, 2]);
            let mut view = wearing(shown.clone());
            let authority =
                MoveAuthority::new(Replay::Nothing, Vec::new()).looping(shown, answer, None);
            let payload = into_backpack(entry(&view, 1));
            let expected = match (answer, outcome) {
                (LoopMoveResult::Refused(Refusal::Overweight), Some(outcome)) => {
                    ItemMoveStep::Refused(outcome, RefusalDetail::NotEnoughCapacity)
                }
                (_, outcome) => outcome.map_or(ItemMoveStep::IssuedUnknown, result),
            };
            assert_eq!(
                step(&authority, &mut view, &payload, selection).await,
                expected,
                "{answer:?}"
            );
            assert_eq!(authority.loop_moves.borrow().len(), 1);
            assert!(view.is_backpack_entry(&instance(1)));
        }
        Ok(())
    })
}

/// Replay first: a committed loop receipt answers `MOVED` for a stale handle without a move, a
/// receipt of another Character is `REJECTED`, and an unreadable one reports a failed read.
#[test]
fn the_loop_replay_answers_moved_for_a_stale_handle_without_a_move() -> TestResult {
    run(async {
        for (replay, expected) in [
            (
                Some(LoopMoveReplay::Conflicting),
                result(ItemMoveOutcome::Rejected),
            ),
            (None, ItemMoveStep::ReceiptUnavailable),
        ] {
            let mut view = wearing(inventory(&[1]));
            let mut authority = MoveAuthority::new(Replay::Nothing, Vec::new());
            authority.loop_replay = replay;
            assert_eq!(
                step(&authority, &mut view, &into_backpack(handle(999)), EQUIP).await,
                expected
            );
            assert!(authority.loop_moves.borrow().is_empty());
        }
        let shown = inventory(&[1]);
        let mut view = wearing(shown.clone());
        let mut authority = MoveAuthority::new(Replay::Nothing, Vec::new());
        authority.show(Some(shown));
        authority.loop_replay = Some(LoopMoveReplay::Moved);
        assert_eq!(
            step(&authority, &mut view, &into_backpack(handle(999)), EQUIP).await,
            result(ItemMoveOutcome::Moved)
        );
        assert!(authority.loop_moves.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn the_equipment_replay_answers_moved_for_a_stale_handle_without_a_move() -> TestResult {
    run(async {
        let shown = worn(&[1], &[(EquipmentSlot::RightHand, 2)]);
        let mut view = wearing(shown.clone());
        let mut authority = MoveAuthority::new(Replay::Nothing, Vec::new());
        authority.show(Some(shown));
        authority.equip_replay = Some(EquipmentMoveReplay::Moved);
        assert_eq!(
            step(
                &authority,
                &mut view,
                &into_slot(handle(999), EquipmentSlot::Head),
                EQUIP
            )
            .await,
            result(ItemMoveOutcome::Moved)
        );
        let worn_two = into_backpack(entry(&view, 2));
        authority.equip_replay = Some(EquipmentMoveReplay::Conflicting);
        assert_eq!(
            step(&authority, &mut view, &worn_two, EQUIP).await,
            result(ItemMoveOutcome::Rejected)
        );
        authority.equip_replay = None;
        assert_eq!(
            step(&authority, &mut view, &worn_two, EQUIP).await,
            ItemMoveStep::ReceiptUnavailable
        );
        assert!(authority.equip_moves.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn unknown_equipment_move_disconnects_but_unreadable_slots_preserve_commit() -> TestResult {
    run(async {
        let shown = inventory(&[1, 2]);
        let mut view = wearing(shown.clone());
        let source = entry(&view, 2);
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown.clone(),
            EquipmentMoveResult::Unknown,
            None,
        );
        assert_eq!(
            step(
                &authority,
                &mut view,
                &into_slot(source, EquipmentSlot::Ring),
                EQUIP
            )
            .await,
            ItemMoveStep::IssuedUnknown
        );
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown,
            EquipmentMoveResult::Committed,
            None,
        );
        assert_eq!(
            step(
                &authority,
                &mut view,
                &into_slot(source, EquipmentSlot::Ring),
                EQUIP
            )
            .await,
            result(ItemMoveOutcome::Moved)
        );
        Ok(())
    })
}

// Through the connection, with capabilities 4 and 6 selected.

/// Capability 4 is not offered in production until domain 9 can be read there (CP D738); this
/// offered set is the one that flip will add to.
const ITEM_MOVE_OFFERED: &[OfferedCapability] = &[
    OfferedCapability {
        id: CAPABILITY_ITEM_VIEW_MOVE_V1,
        requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
    },
    OfferedCapability {
        id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
        requires: &[],
    },
];

fn item_move_selected() -> SelectedCapabilities {
    SelectedCapabilities::select(ITEM_MOVE_OFFERED, &[4, 6]).expect("select")
}

fn session(item_view: ItemViewContinuity) -> Result<AdmittedSession, Box<dyn Error>> {
    let world_id = WorldId::decode(&uuid_v7(0x33))?;
    let channel_id = ChannelId::decode(&uuid_v7(0x44))?;
    Ok(AdmittedSession {
        game_session_id: GameSessionId::decode(&uuid_v7(0x22))?,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: FirstEntryOutcome::Positioned,
        controller: None,
        continuity: SessionContinuity {
            selected_capabilities: item_move_selected(),
            item_view,
            ..SessionContinuity::FRESH
        },
        item_fence: None,
    })
}

fn command(id: u64, command_type: u32, payload: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(encode_client_command(
        1,
        &ClientCommandValue {
            command_id: id,
            command_type,
            payload,
        },
    )?)
}

fn move_result(
    sequence: u64,
    id: u64,
    outcome: ItemMoveOutcome,
) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(encode_command_result(
        1,
        sequence,
        id,
        CommandStatus::Accepted,
        &encode_item_move_result(outcome).map_err(fault)?,
    )?)
}

fn delta_frame(sequence: u64, delta: &ItemViewDelta) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(encode_state_delta(
        1,
        sequence,
        delta.domain_id,
        delta.from,
        delta.to,
        delta.delta_type,
        &delta.payload,
    )?)
}

async fn serve(
    authority: &MoveAuthority,
    admitted: AdmittedSession,
    frames: &[Vec<u8>],
) -> Result<(ConnectionEnd, Vec<Vec<u8>>), Box<dyn Error>> {
    let (mut server, mut client): (DuplexStream, DuplexStream) = tokio::io::duplex(1 << 20);
    for frame in frames {
        let mut framed = (frame.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(frame);
        client.write_all(&framed).await?;
    }
    client.shutdown().await?;
    let end = serve_admitted(&mut server, admitted, authority, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut frames = Vec::new();
    let mut cursor = 0;
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        frames.push(output[cursor + 4..cursor + 4 + length].to_vec());
        cursor += 4 + length;
    }
    Ok((end, frames))
}

fn ended(end: ConnectionEnd) -> Result<SessionContinuity, Box<dyn Error>> {
    match end {
        ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted.continuity),
        other => Err(format!("unexpected end {other:?}").into()),
    }
}

#[test]
fn capabilities_4_and_6_open_a_corpse_and_loot_it_by_command_9() -> TestResult {
    run(async {
        assert_eq!(item_move_selected().as_slice(), [4, 6]);
        assert!(item_move_selected().command_selected(COMMAND_TYPE_ITEM_MOVE_INTENT));
        let carried = ItemViewContinuity {
            open_corpse: Some(corpse(7)),
            ..ItemViewContinuity::default()
        };
        let near = observe(HERE, NEAR, &[5, 6]);
        let mut mirror = SessionItemView::resume(carried);
        let domains = mirror
            .snapshot(inventory(&[1]), Some(near.clone()))
            .map_err(fault)?;
        let container = decode_open_container(&domains[1].payload)
            .map_err(fault)?
            .container_handle
            .expect("reopened");
        let (_, opened) = mirror.open(corpse(7), near.clone()).map_err(fault)?;
        let opened = opened.expect("opened");
        let source = entry(&mirror, 5);
        let backpack_delta = mirror
            .inventory_committed(inventory(&[1, 5]))
            .map_err(fault)?
            .expect("domain 9");
        let corpse_delta = mirror
            .open_corpse_committed(Some(observe(HERE, NEAR, &[6])))
            .map_err(fault)?
            .expect("domain 11");

        let authority = MoveAuthority::new(
            Replay::Nothing,
            vec![
                Some(near.clone()),
                Some(near.clone()),
                Some(near),
                Some(observe(HERE, NEAR, &[6])),
            ],
        )
        .taking(
            Ok(ItemTransferOutcome::Committed(committed())),
            Some(inventory(&[1, 5])),
        );
        let (end, frames) = serve(
            &authority,
            session(carried)?,
            &[
                command(
                    1,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_use_item_intent(container),
                )?,
                command(2, COMMAND_TYPE_ITEM_MOVE_INTENT, &into_backpack(source))?,
            ],
        )
        .await?;
        let expected = [
            encode_command_result(
                1,
                1,
                1,
                CommandStatus::Accepted,
                &encode_use_result(UseDisposition::Committed).unwrap_or_default(),
            )?,
            delta_frame(2, &opened)?,
            move_result(3, 2, ItemMoveOutcome::Moved)?,
            delta_frame(4, &corpse_delta)?,
            delta_frame(5, &backpack_delta)?,
        ];
        assert!(frames.len() > expected.len());
        assert_eq!(frames[frames.len() - expected.len()..], expected);
        assert_eq!(*authority.takes.borrow(), [(2, corpse(7), instance(5))]);
        assert_eq!(mirror.table().handle(&instance(5)), Some(source));
        let ended = ended(end)?;
        assert_eq!(ended.next_command_id, 3);
        assert_eq!(ended.item_view, mirror.continuity());
        Ok(())
    })
}

#[test]
fn a_command_that_committed_before_a_reconnect_answers_moved_with_its_stale_handle() -> TestResult {
    run(async {
        let carried = ItemViewContinuity {
            handle_counter: 40,
            open_corpse: Some(corpse(7)),
            ..ItemViewContinuity::default()
        };
        let authority = MoveAuthority::new(
            Replay::Committed,
            vec![
                Some(observe(HERE, NEAR, &[6])),
                Some(observe(HERE, NEAR, &[6])),
            ],
        );
        let (end, frames) = serve(
            &authority,
            session(carried)?,
            &[command(
                1,
                COMMAND_TYPE_ITEM_MOVE_INTENT,
                &into_backpack(handle(40)),
            )?],
        )
        .await?;
        assert_eq!(
            frames.last(),
            Some(&move_result(1, 1, ItemMoveOutcome::Moved)?)
        );
        assert!(authority.takes.borrow().is_empty());
        assert_eq!(ended(end)?.next_command_id, 2);
        Ok(())
    })
}

/// Channel memory save design 8.3: memory is asked first, and what it answers reads no receipt
/// and reaches no owner. The answer is lost, and the same command is not a second move.
#[test]
fn a_move_answered_from_memory_asks_no_owner_and_is_not_repeated() -> TestResult {
    run(async {
        let shown = inventory(&[1, 2]);
        let after = inventory(&[2, 1]);
        let mut mirror = SessionItemView::resume(ItemViewContinuity::default());
        mirror.snapshot(shown.clone(), None).map_err(fault)?;
        let payload = into_backpack(entry(&mirror, 1));
        let delta = mirror
            .inventory_committed(after.clone())
            .map_err(fault)?
            .ok_or("the order of the backpack is shown")?;
        let authority = MoveAuthority::new(Replay::Unavailable, Vec::new())
            .remembering(LoopMoveResult::Committed, Some(after));
        authority.show(Some(shown));
        let wire = command(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?;
        let (end, frames) = serve(
            &authority,
            session(ItemViewContinuity::default())?,
            std::slice::from_ref(&wire),
        )
        .await?;
        assert_eq!(
            frames[frames.len() - 2..],
            [
                move_result(1, 1, ItemMoveOutcome::Moved)?,
                delta_frame(2, &delta)?
            ]
        );
        assert_eq!(ended(end)?.next_command_id, 2);

        // The connection broke before the answer: the resumed session sends the command again.
        let (end, frames) = serve(
            &authority,
            session(ItemViewContinuity {
                handle_counter: 40,
                ..ItemViewContinuity::default()
            })?,
            &[wire],
        )
        .await?;
        assert_eq!(
            frames.last(),
            Some(&move_result(1, 1, ItemMoveOutcome::Moved)?)
        );
        assert_eq!(ended(end)?.next_command_id, 2);
        assert_eq!(
            *authority.memory_moves.borrow(),
            [(
                1,
                LoopMove {
                    item: instance(1),
                    count: None,
                    target: LoopTarget::MainBackpack,
                    slot: None,
                }
            )]
        );
        assert_eq!(authority.replays.get(), 0, "no receipt is read");
        assert!(authority.loop_moves.borrow().is_empty());
        Ok(())
    })
}

/// Memory is asked for a change of gear as the owner of the gear would be, and the player sees the
/// slots that it leaves. Only the whole item of the view goes this way.
#[test]
fn a_change_of_gear_is_answered_from_memory() -> TestResult {
    run(async {
        let slot = EquipmentSlot::Head;
        let bare = inventory(&[1, 2]);
        let dressed = worn(&[1], &[(slot, 2)]);
        let ask = async |shown: &InventoryItems, after: &InventoryItems, payload: &[u8], count| {
            let authority = MoveAuthority::new(Replay::Unavailable, Vec::new())
                .remembering(LoopMoveResult::Committed, Some(after.clone()));
            authority.show(Some(shown.clone()));
            let mut view = wearing(shown.clone());
            let (intent, _) = decode_move(payload, EQUIP, false).map_err(fault)?;
            let step = move_from_memory(
                &authority,
                actor(),
                use_command(1),
                EQUIP,
                (&intent, count),
                &mut view,
            )
            .await;
            assert_eq!(authority.replays.get(), 0, "no receipt is read");
            assert!(authority.equip_moves.borrow().is_empty());
            Ok::<_, Box<dyn Error>>((step, authority.memory_gear.take(), view))
        };
        let source = entry(&wearing(bare.clone()), 2);
        let (step, asked, view) = ask(&bare, &dressed, &into_slot(source, slot), None).await?;
        assert!(matches!(
            step,
            Some(ItemMoveStep::Result(ItemMoveOutcome::Moved, ref deltas)) if deltas.len() == 1
        ));
        assert_eq!(
            asked,
            [EquipmentMove::Equip {
                item: instance(2),
                to: slot
            }]
        );
        assert_eq!(view.equipped_slot(&instance(2)), Some(slot));

        let source = entry(&wearing(dressed.clone()), 2);
        let (step, asked, view) = ask(&dressed, &bare, &into_backpack(source), None).await?;
        assert!(matches!(
            step,
            Some(ItemMoveStep::Result(ItemMoveOutcome::Moved, ref deltas)) if deltas.len() == 1
        ));
        assert_eq!(
            asked,
            [EquipmentMove::Unequip {
                item: instance(2),
                from: slot
            }]
        );
        assert_eq!(view.equipped_slot(&instance(2)), None);

        // A part of a stack is for the owner of the gear.
        let source = entry(&wearing(bare.clone()), 2);
        let (step, asked, _) = ask(&bare, &dressed, &into_slot(source, slot), Some(1)).await?;
        assert!(step.is_none() && asked.is_empty());
        Ok(())
    })
}

/// As above for loot. The corpse is shown without the item, also after the repeat.
#[test]
fn loot_answered_from_memory_asks_no_owner_and_is_not_repeated() -> TestResult {
    run(async {
        let carried = ItemViewContinuity {
            open_corpse: Some(corpse(7)),
            ..ItemViewContinuity::default()
        };
        let mut mirror = opened();
        let payload = into_backpack(entry(&mirror, 5));
        let backpack_delta = mirror
            .inventory_committed(inventory(&[1, 5]))
            .map_err(fault)?
            .ok_or("the item is in the backpack")?;
        let corpse_delta = mirror
            .open_corpse_committed(Some(observe(HERE, NEAR, &[6])))
            .map_err(fault)?
            .ok_or("the item left the corpse")?;
        let left = || Some(observe(HERE, NEAR, &[6]));
        let authority = MoveAuthority::new(
            Replay::Unavailable,
            vec![Some(observe(HERE, NEAR, &[5, 6])), left(), left(), left()],
        )
        .remembering(LoopMoveResult::Committed, Some(inventory(&[1, 5])));
        let wire = command(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?;
        let (end, frames) =
            serve(&authority, session(carried)?, std::slice::from_ref(&wire)).await?;
        assert_eq!(
            frames[frames.len() - 3..],
            [
                move_result(1, 1, ItemMoveOutcome::Moved)?,
                delta_frame(2, &corpse_delta)?,
                delta_frame(3, &backpack_delta)?,
            ]
        );
        assert_eq!(ended(end)?.next_command_id, 2);

        let resumed = ItemViewContinuity {
            handle_counter: 40,
            ..carried
        };
        let (end, frames) = serve(&authority, session(resumed)?, &[wire]).await?;
        assert_eq!(
            frames.last(),
            Some(&move_result(1, 1, ItemMoveOutcome::Moved)?)
        );
        assert_eq!(ended(end)?.next_command_id, 2);
        assert_eq!(
            *authority.memory_loot.borrow(),
            [(1, corpse(7), instance(5))]
        );
        assert!(authority.memory_moves.borrow().is_empty());
        assert_eq!(authority.replays.get(), 0, "no receipt is read");
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn a_move_that_memory_refuses_is_answered_and_one_it_cannot_judge_goes_to_the_owner() -> TestResult
{
    run(async {
        for (memory, stored, outcome) in [
            (
                Some(LoopMoveResult::Refused(LoopMoveRefusal::NoRoom)),
                None,
                ItemMoveOutcome::NoRoom,
            ),
            (
                None,
                Some(LoopMoveResult::Refused(LoopMoveRefusal::Stale)),
                ItemMoveOutcome::Stale,
            ),
        ] {
            let shown = inventory(&[1, 2]);
            let mut mirror = SessionItemView::resume(ItemViewContinuity::default());
            mirror.snapshot(shown.clone(), None).map_err(fault)?;
            let mut authority = MoveAuthority::new(Replay::Nothing, Vec::new());
            authority.show(Some(shown));
            authority.memory = Cell::new(memory);
            authority.loop_result = Cell::new(stored);
            let (end, frames) = serve(
                &authority,
                session(ItemViewContinuity::default())?,
                &[command(
                    1,
                    COMMAND_TYPE_ITEM_MOVE_INTENT,
                    &into_backpack(entry(&mirror, 1)),
                )?],
            )
            .await?;
            assert_eq!(frames.last(), Some(&move_result(1, 1, outcome)?));
            assert_eq!(ended(end)?.next_command_id, 2);
            assert_eq!(authority.memory_moves.borrow().len(), 1);
            assert_eq!(
                authority.loop_moves.borrow().len(),
                usize::from(stored.is_some())
            );
        }
        Ok(())
    })
}

#[test]
fn an_unreadable_receipt_returns_a_sequenced_refusal() -> TestResult {
    run(async {
        let carried = ItemViewContinuity {
            open_corpse: Some(corpse(7)),
            ..ItemViewContinuity::default()
        };
        let authority = MoveAuthority::new(
            Replay::Unavailable,
            vec![
                Some(observe(HERE, NEAR, &[5, 6])),
                Some(observe(HERE, NEAR, &[5, 6])),
            ],
        );
        let (end, frames) = serve(
            &authority,
            session(carried)?,
            &[command(
                1,
                COMMAND_TYPE_ITEM_MOVE_INTENT,
                &into_backpack(handle(1)),
            )?],
        )
        .await?;
        assert_eq!(ended(end)?.next_command_id, 2);
        let frame = decode_wire_envelope(frames.last().ok_or("sequenced refusal")?)?;
        let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
        assert_eq!(result.command_id, 1);
        assert_eq!(result.status, CommandStatus::Rejected);
        assert_eq!(
            oteryn_protocol_oteryn::item_view::decode_item_move_result(result.payload)
                .map_err(fault)?,
            ItemMoveOutcome::Rejected,
        );
        assert!(authority.takes.borrow().is_empty());
        Ok(())
    })
}

const EQUIP_OFFERED: &[OfferedCapability] = &[
    OfferedCapability {
        id: CAPABILITY_ITEM_VIEW_MOVE_V1,
        requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
    },
    OfferedCapability {
        id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
        requires: &[],
    },
    OfferedCapability {
        id: CAPABILITY_ITEM_EQUIP_DROP_V1,
        requires: &[CAPABILITY_ITEM_VIEW_MOVE_V1],
    },
];

/// EQUIP-WIRE-1: capabilities 4, 6 and 12 equip one backpack entry by command 9, and its
/// result and domain 9 delta carry the capability 12 encoding.
#[test]
fn capability_12_equips_a_backpack_entry_by_command_9() -> TestResult {
    run(async {
        let selected = SelectedCapabilities::select(EQUIP_OFFERED, &[4, 6, 12]).expect("select");
        assert_eq!(selected.as_slice(), [4, 6, 12]);
        let shown = inventory(&[1, 2]);
        let after = worn(&[1], &[(EquipmentSlot::Armor, 2)]);
        let mut mirror = wearing(shown.clone());
        let source = entry(&mirror, 2);
        let delta = mirror
            .inventory_committed(after.clone())
            .map_err(fault)?
            .expect("domain 9");
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown,
            EquipmentMoveResult::Committed,
            Some(after),
        );
        let mut admitted = session(ItemViewContinuity::default())?;
        admitted.continuity.selected_capabilities = selected;
        let (end, frames) = serve(
            &authority,
            admitted,
            &[command(
                1,
                COMMAND_TYPE_ITEM_MOVE_INTENT,
                &into_slot(source, EquipmentSlot::Armor),
            )?],
        )
        .await?;
        let expected = [
            encode_command_result(
                1,
                1,
                1,
                CommandStatus::Accepted,
                &encode_item_move_result_with_equip_drop(ItemMoveOutcome::Moved, true)
                    .map_err(fault)?,
            )?,
            delta_frame(2, &delta)?,
        ];
        assert!(frames.len() > expected.len());
        assert_eq!(frames[frames.len() - expected.len()..], expected);
        assert_eq!(
            *authority.equip_moves.borrow(),
            [(
                1,
                EquipmentMove::Equip {
                    item: instance(2),
                    to: EquipmentSlot::Armor
                }
            )]
        );
        let ended = ended(end)?;
        assert_eq!(ended.next_command_id, 2);
        assert_eq!(ended.item_view, mirror.continuity());
        Ok(())
    })
}

#[test]
fn extra_unequip_retries_reward_deferral_on_the_same_wire_command() -> TestResult {
    run(async {
        let shown = worn(&[1], &[(EquipmentSlot::Ammo, 2)]);
        let view = wearing(shown.clone());
        let mut authority = MoveAuthority::new(Replay::Nothing, Vec::new()).equipping(
            shown,
            EquipmentMoveResult::Deferred,
            Some(inventory(&[1, 2])),
        );
        authority
            .equip_results
            .get_mut()
            .push_back(EquipmentMoveResult::Committed);
        let mut admitted = session(ItemViewContinuity::default())?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(EQUIP_OFFERED, &[4, 6, 12]).expect("select");
        let (end, frames) = serve(
            &authority,
            admitted,
            &[command(
                1,
                COMMAND_TYPE_ITEM_MOVE_INTENT,
                &into_backpack(entry(&view, 2)),
            )?],
        )
        .await?;
        let attempt = (
            1,
            EquipmentMove::Unequip {
                item: instance(2),
                from: EquipmentSlot::Ammo,
            },
        );
        assert_eq!(*authority.equip_moves.borrow(), [attempt, attempt]);
        let mut results = Vec::new();
        for frame in &frames {
            let envelope = decode_wire_envelope(frame)?;
            if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
                results.push(oteryn_protocol_oteryn::decode_command_result(
                    envelope.payload(),
                )?);
            }
        }
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].command_id, 1);
        assert_eq!(results[0].status, CommandStatus::Accepted);
        assert_eq!(
            results[0].payload,
            encode_item_move_result_with_equip_drop(ItemMoveOutcome::Moved, true).map_err(fault)?,
        );
        assert_eq!(ended(end)?.next_command_id, 2);
        Ok(())
    })
}

/// ITEM-LOOP-1 (CP D1438) through the live dispatch: with capabilities 12 and 14 a backpack
/// entry nests into a container of the tree, then drops onto the Ground, each by command 9,
/// each answered `MOVED` and the domain 9 delta; an overweight pickup answers `REJECTED`.
#[test]
fn capabilities_12_and_14_nest_drop_and_refuse_by_command_9() -> TestResult {
    run(async {
        const TREE_OFFERED: &[OfferedCapability] = &[
            OfferedCapability {
                id: CAPABILITY_ITEM_VIEW_MOVE_V1,
                requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
            },
            OfferedCapability {
                id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_ITEM_EQUIP_DROP_V1,
                requires: &[CAPABILITY_ITEM_VIEW_MOVE_V1],
            },
            OfferedCapability {
                id: CAPABILITY_CONTAINER_TREE_V1,
                requires: CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
            },
        ];
        let selected = SelectedCapabilities::select(TREE_OFFERED, &[4, 6, 12, 14]).expect("select");
        assert_eq!(selected.as_slice(), [4, 6, 12, 14]);
        for (answer, after, outcome) in [
            (
                LoopMoveResult::Committed,
                Some(inventory(&[2])),
                ItemMoveOutcome::Moved,
            ),
            (
                LoopMoveResult::Refused(LoopMoveRefusal::Overweight),
                None,
                ItemMoveOutcome::Rejected,
            ),
        ] {
            for nest in [true, false] {
                let shown = inventory(&[1, 2]);
                let mut mirror = wearing(shown.clone());
                // Capability 14 opens the connection with the domain 14 snapshot.
                mirror.views_snapshot().map_err(fault)?;
                let source = entry(&mirror, 1);
                let (payload, target) = if nest {
                    (
                        into_container(source, entry(&mirror, 2)),
                        LoopTarget::Container(instance(2)),
                    )
                } else {
                    (onto_ground(source, TREE), LoopTarget::Ground(BUNDLE_TILE))
                };
                let delta = match &after {
                    Some(after) => mirror.inventory_committed(after.clone()).map_err(fault)?,
                    None => None,
                };
                let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
                    shown,
                    answer,
                    after.clone(),
                );
                let mut admitted = session(ItemViewContinuity::default())?;
                admitted.continuity.selected_capabilities = selected;
                let (end, frames) = serve(
                    &authority,
                    admitted,
                    &[command(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?],
                )
                .await?;
                let mut expected = vec![encode_command_result(
                    1,
                    1,
                    1,
                    CommandStatus::Accepted,
                    &encode_item_move_result_with_equip_drop(outcome, true).map_err(fault)?,
                )?];
                if let Some(delta) = &delta {
                    expected.push(delta_frame(2, delta)?);
                }
                assert!(frames.len() > expected.len());
                assert_eq!(frames[frames.len() - expected.len()..], expected[..]);
                assert_eq!(
                    *authority.loop_moves.borrow(),
                    [(
                        1,
                        LoopMove {
                            item: instance(1),
                            count: None,
                            target,
                            slot: None,
                        }
                    )]
                );
                let ended = ended(end)?;
                assert_eq!(ended.next_command_id, 2);
                assert_eq!(ended.item_view, mirror.continuity());
            }
        }
        Ok(())
    })
}

/// PARITY-REFUSAL-DETAIL-1 through the live dispatch: an overweight drop answers `REJECTED`;
/// with capability 66 field 15 names `NOT_ENOUGH_CAPACITY`, without it the bytes are unchanged.
#[test]
fn capability_66_details_an_overweight_move_and_its_absence_keeps_the_bytes() -> TestResult {
    run(async {
        const OFFERED: &[OfferedCapability] = &[
            OfferedCapability {
                id: CAPABILITY_ITEM_VIEW_MOVE_V1,
                requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
            },
            OfferedCapability {
                id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_ITEM_EQUIP_DROP_V1,
                requires: &[CAPABILITY_ITEM_VIEW_MOVE_V1],
            },
            OfferedCapability {
                id: CAPABILITY_CONTAINER_TREE_V1,
                requires: CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
            },
            OfferedCapability {
                id: CAPABILITY_REFUSAL_DETAIL_V1,
                requires: &[],
            },
        ];
        let plain = encode_item_move_result_with_equip_drop(ItemMoveOutcome::Rejected, true)
            .map_err(fault)?;
        for (requested, suffix) in [
            (&[4, 6, 12, 14][..], &[][..]),
            (&[4, 6, 12, 14, 66][..], &[0x78, 0x04][..]),
        ] {
            let selected = SelectedCapabilities::select(OFFERED, requested).expect("select");
            assert_eq!(selected.as_slice(), requested);
            let shown = inventory(&[1, 2]);
            let mut mirror = wearing(shown.clone());
            mirror.views_snapshot().map_err(fault)?;
            let payload = onto_ground(entry(&mirror, 1), TREE);
            let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
                shown,
                LoopMoveResult::Refused(LoopMoveRefusal::Overweight),
                None,
            );
            let mut admitted = session(ItemViewContinuity::default())?;
            admitted.continuity.selected_capabilities = selected;
            let (end, frames) = serve(
                &authority,
                admitted,
                &[command(1, COMMAND_TYPE_ITEM_MOVE_INTENT, &payload)?],
            )
            .await?;
            let mut result = plain.clone();
            result.extend_from_slice(suffix);
            let expected = encode_command_result(1, 1, 1, CommandStatus::Accepted, &result)?;
            assert_eq!(frames.last(), Some(&expected));
            assert_eq!(ended(end)?.next_command_id, 2);
        }
        assert_eq!(plain, [0x08, 0x09]);
        Ok(())
    })
}

// EQUIP-WIRE-1 (#2009 thread 4246911927): domain 9's two custody halves describe one committed
// state.

fn equip_view() -> SessionItemView {
    SessionItemView::resume(ItemViewContinuity::default()).with_equip_drop()
}

fn slots(worn: &[(EquipmentSlot, u16)]) -> Option<Slots> {
    Some(
        worn.iter()
            .map(|(slot, n)| (*slot, item(instance(*n))))
            .collect(),
    )
}

#[test]
fn an_equipment_move_between_the_two_halves_is_read_again() -> TestResult {
    run(async {
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new());
        authority.show(Some(worn(&[1], &[(EquipmentSlot::RightHand, 2)])));
        // Entry 2 was equipped while the backpack was read: the slots changed around it.
        *authority.equipment_reads.borrow_mut() =
            VecDeque::from([slots(&[]), slots(&[(EquipmentSlot::RightHand, 2)])]);
        let shown = observe_inventory(
            &authority,
            actor(),
            use_command(1).game_session_id,
            &equip_view(),
        )
        .await
        .ok_or("a consistent pair")?;
        assert_eq!(shown, worn(&[1], &[(EquipmentSlot::RightHand, 2)]));
        assert_eq!(authority.inventory_reads.get(), 2);
        Ok(())
    })
}

#[test]
fn an_item_in_both_halves_is_never_shown() -> TestResult {
    run(async {
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new());
        // Entry 1 is in the backpack and in a slot on every read: no committed state has both.
        authority.show(Some(worn(&[1], &[(EquipmentSlot::RightHand, 1)])));
        assert_eq!(
            observe_inventory(
                &authority,
                actor(),
                use_command(1).game_session_id,
                &equip_view()
            )
            .await,
            None
        );
        assert_eq!(
            authority.inventory_reads.get(),
            INVENTORY_SNAPSHOT_ATTEMPTS as u32
        );
        Ok(())
    })
}

#[test]
fn without_capability_12_the_backpack_is_read_once_and_no_slot_is_read() -> TestResult {
    run(async {
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new());
        authority.show(Some(worn(&[1], &[(EquipmentSlot::RightHand, 1)])));
        *authority.equipment_reads.borrow_mut() = VecDeque::from([None]);
        let view = SessionItemView::resume(ItemViewContinuity::default());
        let shown = observe_inventory(&authority, actor(), use_command(1).game_session_id, &view)
            .await
            .ok_or("the backpack")?;
        assert_eq!(shown, inventory(&[1]));
        assert_eq!(authority.inventory_reads.get(), 1);
        assert_eq!(authority.equipment_reads.borrow().len(), 1);
        Ok(())
    })
}

#[test]
fn map_base_and_map_added_pickup_route_to_the_real_loop_owner() -> TestResult {
    run(async {
        let source = ItemKey::MapBase {
            bundle_digest: [7; 32],
            placement_key: 1,
            reset_epoch: 0,
        };
        for (key, target, supported) in [
            (source, LoopTarget::MainBackpack, true),
            (source, LoopTarget::Container(instance(2)), true),
            // Native map-base dragging reaches the same owner as pickup; its refusal
            // must stay NoRoom rather than becoming a transport NotSupported result.
            (source, LoopTarget::Ground(BUNDLE_TILE), true),
            // Crystal data/scripts/movements/trap.lua:39-42 creates caught wolf 12369;
            // data/scripts/movements/thornfire_wolf.lua leaves that created item movable.
            (ItemKey::MapAdded(1), LoopTarget::MainBackpack, true),
            // The map-base route does not widen created map items to ground dragging.
            (ItemKey::MapAdded(1), LoopTarget::Ground(BUNDLE_TILE), false),
        ] {
            let shown = inventory(&[2]);
            let mut view = wearing(shown.clone()).with_map_view();
            view.map_view(&[key], |_| Ok(())).map_err(fault)?;
            let handle = view.table().handle(&key).ok_or("handle")?;
            let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
                shown,
                LoopMoveResult::Refused(LoopMoveRefusal::NoRoom),
                None,
            );
            let payload = match target {
                LoopTarget::MainBackpack => into_backpack(handle),
                LoopTarget::Container(_) => into_container(handle, entry(&view, 2)),
                LoopTarget::Ground(_) => onto_ground(handle, TREE),
            };
            assert_eq!(
                step(&authority, &mut view, &payload, TREE).await,
                result(if supported {
                    ItemMoveOutcome::NoRoom
                } else {
                    ItemMoveOutcome::NotSupported
                })
            );
            assert_eq!(authority.loop_moves.borrow().len(), usize::from(supported));
            assert_eq!(view.resolve(handle), Some(key));
            if supported {
                assert_eq!(
                    authority.loop_moves.borrow()[0].1,
                    LoopMove {
                        item: key,
                        count: None,
                        target,
                        slot: None,
                    }
                );
            }
        }
        Ok(())
    })
}

#[test]
fn stack_quantity_refuses_equipment_destination_and_oversized_corpse_count() -> TestResult {
    run(async {
        let authority =
            MoveAuthority::new(Replay::Nothing, vec![Some(observe(HERE, NEAR, &[5, 6]))]);
        let mut view = opened();
        // The corpse stack holds one item.
        for (source, destination, count) in [
            (
                entry(&view, 1),
                ItemMoveDestination::Equipment(EquipmentSlot::Head),
                1,
            ),
            (entry(&view, 5), ItemMoveDestination::MainBackpack, 2),
        ] {
            let mut payload = encode_item_move_intent_for(
                &ItemMoveIntent {
                    source,
                    destination,
                },
                TREE,
            )
            .map_err(fault)?;
            payload.extend([0x30, count]);
            assert_eq!(
                item_move(
                    &authority,
                    actor(),
                    use_command(1),
                    &payload,
                    TREE,
                    true,
                    &mut view
                )
                .await,
                result(ItemMoveOutcome::NotSupported)
            );
        }
        assert!(authority.takes.borrow().is_empty());
        assert!(authority.equip_moves.borrow().is_empty());
        assert!(authority.loop_moves.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn shift_drag_takes_one_unit_and_keeps_corpse_stack_handle() -> TestResult {
    run(async {
        let stack = |amount| {
            let mut shown = observe(HERE, NEAR, &[5, 6]);
            if let UseItemTarget::Corpse { contents, .. } = &mut shown.target {
                contents[0].count = NonZeroU32::new(amount).expect("positive stack");
            }
            shown
        };
        let mut view = opened();
        view.open_corpse_committed(Some(stack(7))).map_err(fault)?;
        let source = entry(&view, 5);
        let mut payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            },
            TREE,
        )
        .map_err(fault)?;
        payload.extend([0x30, 1]);
        let authority = MoveAuthority::new(Replay::Nothing, vec![Some(stack(7)), Some(stack(6))]);
        let result = item_move(
            &authority,
            actor(),
            use_command(1),
            &payload,
            TREE,
            true,
            &mut view,
        )
        .await;
        assert!(
            matches!(result,ItemMoveStep::Result(ItemMoveOutcome::Moved,ref deltas) if deltas.len()==2),
            "{result:?}"
        );
        assert_eq!(*authority.splits.borrow(), [(1, corpse(7), instance(5))]);
        assert!(authority.takes.borrow().is_empty());
        assert_eq!(view.table().resolve(source), Some(instance(5)));
        assert!(view.table().handle(&instance(8)).is_some());
        Ok(())
    })
}

/// A client that names the whole stack, or a slot of the shown main backpack, still takes the
/// entry out of the corpse through its TRANSFER.
#[test]
fn a_whole_count_or_a_backpack_slot_takes_the_corpse_entry() -> TestResult {
    run(async {
        for (slot, count) in [(false, Some(1)), (true, None), (true, Some(1))] {
            let mut view = opened();
            let source = entry(&view, 5);
            let destination = if slot {
                ItemMoveDestination::Container(entry(&view, 0), Some(1))
            } else {
                ItemMoveDestination::MainBackpack
            };
            let selection = ItemMoveSelection {
                manual_sort: slot,
                ..TREE
            };
            let mut payload = encode_item_move_intent_for(
                &ItemMoveIntent {
                    source,
                    destination,
                },
                selection,
            )
            .map_err(fault)?;
            if let Some(count) = count {
                payload.extend([0x30, count]);
            }
            let authority = MoveAuthority::new(
                Replay::Nothing,
                vec![
                    Some(observe(HERE, NEAR, &[5, 6])),
                    Some(observe(HERE, NEAR, &[6])),
                ],
            )
            .taking(
                Ok(ItemTransferOutcome::Committed(committed())),
                Some(inventory(&[1, 5])),
            );
            let moved = item_move(
                &authority,
                actor(),
                use_command(1),
                &payload,
                selection,
                true,
                &mut view,
            )
            .await;
            assert!(
                matches!(moved, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
                "{moved:?}"
            );
            assert_eq!(*authority.takes.borrow(), [(1, corpse(7), instance(5))]);
            assert!(authority.loop_moves.borrow().is_empty());
        }
        Ok(())
    })
}

#[test]
fn a_counted_map_stack_reaches_its_owner() -> TestResult {
    run(async {
        let key = ItemKey::MapBase {
            bundle_digest: [7; 32],
            placement_key: 1,
            reset_epoch: 0,
        };
        let shown = inventory(&[2]);
        let mut view = wearing(shown.clone()).with_map_view();
        view.map_view(&[key], |_| Ok(())).map_err(fault)?;
        let source = view.table().handle(&key).ok_or("handle")?;
        let authority = MoveAuthority::new(Replay::Nothing, Vec::new()).looping(
            shown,
            LoopMoveResult::Refused(LoopMoveRefusal::NoRoom),
            None,
        );
        let mut payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source,
                destination: ItemMoveDestination::MainBackpack,
            },
            TREE,
        )
        .map_err(fault)?;
        payload.extend([0x30, 2]);
        assert_eq!(
            item_move(
                &authority,
                actor(),
                use_command(1),
                &payload,
                TREE,
                true,
                &mut view
            )
            .await,
            result(ItemMoveOutcome::NoRoom)
        );
        assert_eq!(authority.loop_moves.borrow()[0].1.count, Some(2));
        Ok(())
    })
}
