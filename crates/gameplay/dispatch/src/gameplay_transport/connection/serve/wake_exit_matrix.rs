//! Exercise wake exits and fresh USE receipt failures through production ingress.
use super::*;
use crate::durability::{DurabilityError, command_replay::CommandReceipt};
use crate::gameplay_transport::session_ingress::{SessionCommands, UseReceipt};
use crate::gameplay_transport::{PendingCommand, ReceiptOutcome, ReceiptReadFailure, WriteState};
use oteryn_protocol_oteryn::{
    ClientCommandValue, ClientCommandView,
    cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        achievements::{
            CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER, Completion, FilteredRequest,
        },
    },
    encode_client_command,
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    weapon_proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
    weapon_proficiency_receipt::{
        self, CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1, COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
    },
    weapon_proficiency_state::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
    world_object::{
        CAPABILITY_ITEM_USE_V1, COMMAND_TYPE_USE_INTENT, UseIntent, UseTarget, WorldObjectTarget,
        decode_use_intent_target, encode_item_use_intent,
    },
};

#[derive(Clone, Copy, Debug)]
enum Fault {
    NotIssued,
    ReadFailed,
    IssuedUnknown,
    UseReadFailed(UseSource),
}

#[derive(Clone, Copy, Debug)]
enum UseSource {
    Covered,
    Unresolved,
    TempleScroll,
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
        Fault::UseReadFailed(_) => return None,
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
    use_receipt_reads: std::cell::Cell<usize>,
    use_classification: std::cell::Cell<Option<(std::num::NonZeroU32, bool)>>,
    unavailable_calls: std::cell::Cell<u32>,
    podium_approach_ready: bool,
    busy_guard: Option<tokio::sync::Notify>,
    busy_sale_owner: Option<tokio::sync::Notify>,
    busy_guard_once: std::cell::Cell<bool>,
    busy_item_receipt: Option<tokio::sync::Notify>,
    issued_move: Option<IssuedMove>,
    storage_receipt: Option<Vec<u8>>,
    storage_receipt_at: std::cell::Cell<Option<tokio::time::Instant>>,
    opaque_write_issued: bool,
    catalogue_holder_refused: bool,
    lost_vip_ack: bool,
    door: Option<DoorFixture>,
    owner_park: Option<OwnerPark>,
    guard_park: Option<std::cell::Cell<usize>>,
    receipt_busy_until: std::cell::Cell<Option<tokio::time::Instant>>,
    observed_activity: std::cell::Cell<Option<tokio::time::Instant>>,
}

#[derive(Default)]
struct IssuedMove {
    writes: std::cell::Cell<usize>,
    reads: std::cell::Cell<usize>,
    busy: bool,
}

const MATRIX_USE_DEFINITION: std::num::NonZeroU32 = std::num::NonZeroU32::MIN;
// Fixture definition index for the Temple Scroll, which requires a readable receipt.
const TEMPLE_SCROLL_DEFINITION: std::num::NonZeroU32 = MATRIX_USE_DEFINITION.saturating_add(1);

const ENTRY_DOOR: &[u8] = b"oteryn:cell/entry-door";

#[derive(Clone, Copy)]
enum KeyPark {
    LateMiss,
    BusyRead,
    Issued,
}

struct OwnerPark {
    case: KeyPark,
    admitted_at: std::cell::Cell<Option<tokio::time::Instant>>,
    receipt_reads: std::cell::Cell<usize>,
    owner_calls: std::cell::Cell<usize>,
}

struct DoorFixture {
    first_read_error: std::cell::Cell<Option<DurabilityError>>,
    reads: std::cell::Cell<usize>,
    closed: std::cell::Cell<bool>,
}

impl DoorFixture {
    fn overlay(&self) -> WorldObjectOverlayEntry {
        let (state, revision) = if self.closed.get() {
            ("oteryn:reference.state.closed", 2)
        } else {
            ("oteryn:reference.state.open", 1)
        };
        WorldObjectOverlayEntry {
            content_generation: [1; 32],
            placement: ENTRY_DOOR.to_vec(),
            state: state.as_bytes().to_vec(),
            revision,
        }
    }
}

impl Authority {
    async fn observe_storage_exit(&self) {
        if self.storage_receipt.is_some() {
            use std::time::Duration;
            tokio::time::sleep(Duration::from_millis(700)).await;
            self.storage_receipt_at.set(Some(
                tokio::time::Instant::now() + Duration::from_millis(400),
            ));
        }
        self.observe_opaque_exit();
    }

    fn observe_opaque_exit(&self) {
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        if self.opaque_write_issued {
            crate::gameplay_transport::record_unresolved();
        }
    }
}

impl FreshAdmissionAuthority for Authority {
    async fn use_receipt_read_failure_is_terminal(&self, definition: std::num::NonZeroU32) -> bool {
        let terminal = definition == MATRIX_USE_DEFINITION;
        assert_eq!(
            self.use_classification
                .replace(Some((definition, terminal))),
            None
        );
        terminal
    }

    async fn replay_or_fence(
        &self,
        _: AdmittedSession,
        command: ClientCommandView<'_>,
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
        if command.command_id == 1
            && matches!(FAULT.try_with(|fault| *fault), Ok(Fault::UseReadFailed(_)))
        {
            assert_eq!(command.command_type, COMMAND_TYPE_USE_INTENT);
            self.use_receipt_reads.set(self.use_receipt_reads.get() + 1);
            return Err(DurabilityError::Unavailable);
        }
        if let Some(ready) = self.storage_receipt_at.get() {
            return if tokio::time::Instant::now() < ready {
                Err(DurabilityError::RootNotReady)
            } else {
                Ok(self.storage_receipt.clone().map(CommandReceipt::Payload))
            };
        }
        if let Some(park) = &self.owner_park {
            let reads = park.receipt_reads.get();
            park.receipt_reads.set(reads + 1);
            let now = tokio::time::Instant::now();
            if reads == 0 {
                park.admitted_at.set(Some(now));
            } else if matches!(park.case, KeyPark::BusyRead) {
                if park
                    .admitted_at
                    .get()
                    .is_some_and(|started| now - started < std::time::Duration::from_millis(800))
                {
                    return Err(DurabilityError::RootNotReady);
                }
            } else {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                if matches!(park.case, KeyPark::Issued) {
                    return Ok(Some(CommandReceipt::Committed));
                }
            }
        }
        if let Some(until) = self.receipt_busy_until.get() {
            return if tokio::time::Instant::now() < until {
                Err(DurabilityError::RootNotReady)
            } else if self.door.is_none() {
                Ok(Some(CommandReceipt::Committed))
            } else {
                Ok(None)
            };
        }
        if let Some(door) = &self.door {
            assert_eq!(command.command_type, COMMAND_TYPE_USE_INTENT);
            door.reads.set(door.reads.get() + 1);
            if let Some(error) = door.first_read_error.take() {
                return Err(error);
            }
        }
        Ok(None)
    }

    async fn observe_world_object_overlay(&self) -> Option<WorldObjectOverlayEntry> {
        // Key USE selects the map view, which supersedes the legacy overlay.
        if self.owner_park.is_some() {
            None
        } else {
            self.door.as_ref().map(DoorFixture::overlay)
        }
    }

    fn observe_gameplay_idle(&self, admitted: AdmittedSession) {
        self.observed_activity
            .set(admitted.continuity.gameplay_idle.last_activity());
    }

    async fn use_object(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> UseOutcome {
        let Some(door) = &self.door else {
            return UseOutcome::rejected();
        };
        assert_eq!(target.placement, ENTRY_DOOR);
        assert_eq!(target.expected_revision, 1);
        assert!(!door.closed.replace(true));
        UseOutcome {
            disposition: UseDisposition::Committed,
            committed: Some(door.overlay()),
            ..UseOutcome::rejected()
        }
    }

    async fn observe_world_map(
        &self,
        _: ExactActorRef,
        view: &mut SessionMapView,
        _: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        use crate::gameplay_transport::item_view::ItemViewSnapshotDomain;
        use oteryn_protocol_oteryn::world_map::{
            MapViewHeader, STATE_DOMAIN_WORLD_MAP_VIEW, WorldMapViewSnapshot,
            encode_world_map_snapshot,
        };
        if view.revision() != 0 {
            return Some(Ok(None));
        }
        let payload = encode_world_map_snapshot(&WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [1; 32],
                bundle_digest: [8; 32],
                reset_epoch: 0,
                origin: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
                first_visible_floor: 7,
            },
            tiles: Vec::new(),
        })
        .ok()?;
        *view = SessionMapView::starting_after(1);
        Some(Ok(Some(MapUpdate::Snapshot(ItemViewSnapshotDomain {
            domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
            revision: 1,
            snapshot_type: 1,
            payload,
        }))))
    }

    async fn observe_house_map(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        self.observe_world_map(admitted.runtime_actor?, view, items)
            .await
    }

    async fn use_key_on_door(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        key: ItemKey,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let park = self.owner_park.as_ref()?;
        assert_eq!(key, ItemKey::Instance([7; 16]));
        let calls = park.owner_calls.get();
        park.owner_calls.set(calls + 1);
        if calls == 0 {
            // The key inventory checkout fails before the door owner runs.
            tokio::time::sleep(std::time::Duration::from_millis(550)).await;
            if matches!(park.case, KeyPark::Issued) {
                crate::gameplay_transport::record_unresolved();
                let reference = crate::foundation::CommandRef::new(
                    command.game_session_id,
                    crate::foundation::CommandId::new(command.command_id).ok()?,
                );
                let wire = routing::receipt::original_wire(reference, COMMAND_TYPE_USE_INTENT)?;
                self.commands.remember_use_wire(reference, &wire)?;
                self.commands.wait_for_use_receipt(reference);
            }
            crate::gameplay_transport::park_command(crate::durability::HolderBusy::for_test());
            return Some(UseOutcome::rejected());
        }
        let mut outcome = self.use_object(actor, command, target).await;
        outcome.committed = None;
        Some(outcome)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn observe_combat_state(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::attack::ActorCombatState> {
        use oteryn_protocol_oteryn::attack::{ActorCombatState, FightModes};
        Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        })
    }

    async fn observe_expert_modes(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes> {
        use oteryn_protocol_oteryn::{
            attack::FightModes,
            pvp_expert::{ExpertFightModes, ExpertMode},
        };
        Some(ExpertFightModes {
            modes: FightModes::DEFAULT,
            expert: ExpertMode::Dove,
        })
    }

    async fn cyclopedia_tracker_snapshot(&self, _: AdmittedSession) -> Option<Vec<u8>> {
        use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerSnapshot, encode_domain_snapshot};
        encode_domain_snapshot(
            &TrackerSnapshot {
                boss: false,
                entries: Vec::new(),
            },
            &TrackerSnapshot {
                boss: true,
                entries: Vec::new(),
            },
        )
    }

    async fn appearance_observation(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        entities: Vec<WireEntityRef>,
    ) -> Option<crate::gameplay_transport::appearance_change::observation::Observation> {
        use crate::gameplay_transport::appearance_change::observation::Observation;
        use oteryn_protocol_oteryn::appearance::{Binding, Catalogue, Context, Look, OutfitOption};
        let context = Context {
            content_generation: [1; 32],
            cosmetics_digest: [7; 32],
        };
        Some(Observation {
            content_revision: "r1".into(),
            catalogue: Catalogue {
                context,
                root_revision: 1,
                selected: None,
                palette: vec![[0; 3]; 133],
                outfits: vec![OutfitOption {
                    key: "oteryn:outfit.citizen".into(),
                    look_type: 128,
                    permitted_addons: 0,
                }],
                mounts: Vec::new(),
            },
            bindings: entities
                .into_iter()
                .map(|entity| Binding {
                    context,
                    appearance_ref: 1,
                    entity,
                    root_revision: 1,
                    condition_revision: 1,
                    owner_time_us: 1,
                    look: Look::Outfit {
                        look_type: 128,
                        colours: [0; 4],
                        addons: 0,
                    },
                    selection_revision: None,
                    forge_stacks: None,
                })
                .collect(),
            skipped: Vec::new(),
        })
    }

    async fn player_trade_open(&self, _: AdmittedSession) -> Option<()> {
        Some(())
    }

    async fn player_trade_observation(
        &self,
        _: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)> {
        Some((
            1,
            oteryn_protocol_oteryn::player_trade::State::default(),
            false,
        ))
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        if let Some(guard) = &self.guard_park {
            let calls = guard.get();
            guard.set(calls + 1);
            if calls == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(550)).await;
                return Err(DurabilityError::HolderBusy(
                    crate::durability::HolderBusy::for_test(),
                ));
            }
            if calls == 1 {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                guard.set(3);
            }
        }
        let busy_once = self.busy_guard_once.replace(false);
        if busy_once || self.busy_guard.is_some() {
            if let Some(entered) = &self.busy_guard {
                entered.notify_one();
            }
            return Err(crate::durability::DurabilityError::HolderBusy(
                crate::durability::HolderBusy::for_test(),
            ));
        }
        Ok(())
    }

    async fn vip_command(&self, _: AdmittedSession, _: u64, _: u32, _: &[u8]) -> Option<Vec<u8>> {
        assert!(self.lost_vip_ack);
        self.unavailable_calls.set(self.unavailable_calls.get() + 1);
        None
    }

    async fn enter_input(
        &self,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::input_gate::InputPermit<'_>> {
        if self
            .issued_move
            .as_ref()
            .is_some_and(|move_| move_.writes.get() != 0)
        {
            // The prerequisite permit becomes available after the live deadline.
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        Some(crate::gameplay_transport::input_gate::InputPermit::ungated())
    }

    async fn move_loop_item(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: crate::gameplay_transport::item_move::LoopMove,
    ) -> crate::gameplay_transport::item_move::LoopMoveResult {
        use crate::gameplay_transport::item_move::LoopMoveResult;
        let Some(move_) = &self.issued_move else {
            return LoopMoveResult::Unknown;
        };
        assert_eq!(move_.writes.replace(1), 0, "the writer must run only once");
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        crate::gameplay_transport::record_unresolved();
        LoopMoveResult::HolderBusy(crate::durability::HolderBusy::for_test())
    }

    async fn probe_loop_move_receipt(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> Result<
        ReceiptOutcome<oteryn_protocol_oteryn::item_view::ItemMoveOutcome>,
        crate::durability::HolderBusy,
    > {
        use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
        if let Some(move_) = &self.issued_move
            && move_.writes.get() != 0
        {
            if move_.busy {
                return Err(crate::durability::HolderBusy::for_test());
            }
            crate::gameplay_transport::record_committed();
            return Ok(ReceiptOutcome::Committed(ItemMoveOutcome::Moved));
        }
        Ok(ReceiptOutcome::NotIssued)
    }

    async fn committed_item_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> Result<
        Option<crate::durability::item_transfer::CommittedItemTransfer>,
        crate::durability::item_transfer::ItemTransferError,
    > {
        use crate::durability::{DurabilityError, HolderBusy, item_transfer::ItemTransferError};
        if let Some(move_) = &self.issued_move
            && move_.writes.get() != 0
        {
            let reads = move_.reads.get();
            move_.reads.set(reads + 1);
            if reads == 0 {
                return Err(ItemTransferError::Unavailable(
                    DurabilityError::RootPassDeadlineExceeded,
                ));
            }
        }
        if let Some(probe) = &self.busy_item_receipt {
            probe.notify_one();
            return Err(ItemTransferError::Unavailable(DurabilityError::HolderBusy(
                HolderBusy::for_test(),
            )));
        }
        Ok(None)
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
        self.observe_opaque_exit();
        if let Some(entered) = &self.busy_sale_owner {
            entered.notify_one();
            crate::gameplay_transport::park_command(crate::durability::HolderBusy::for_test());
        }
        crate::gameplay_transport::house_sale::HouseSaleReply::Unavailable
    }

    async fn hireling_management(
        &self,
        _: AdmittedSession,
        _: u64,
        request: oteryn_protocol_oteryn::hireling::management::Request,
    ) -> Option<Vec<u8>> {
        assert!(matches!(
            request,
            oteryn_protocol_oteryn::hireling::management::Request::Outfit { .. }
        ));
        self.observe_opaque_exit();
        None
    }

    async fn npc_trade_with_delivery(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        _: bool,
    ) -> NpcTradeStep {
        self.observe_opaque_exit();
        NpcTradeStep::Unknown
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
        assert_eq!(item, Some(ItemKey::Instance([7; 16])));
        self.observe_opaque_exit();
        None
    }

    async fn hireling(
        &self,
        _: AdmittedSession,
        _: u64,
        request: oteryn_protocol_oteryn::hireling::Request,
    ) -> Option<bool> {
        assert_eq!(request, oteryn_protocol_oteryn::hireling::Request::Dismiss);
        self.observe_opaque_exit();
        None
    }

    async fn npc_shop_with_scope(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        request: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
        _: bool,
    ) -> crate::gameplay_transport::npc_shop::NpcShopStep {
        assert_eq!(
            request.action,
            oteryn_protocol_oteryn::npc_shop::NpcShopAction::SellAll
        );
        self.observe_opaque_exit();
        crate::gameplay_transport::npc_shop::NpcShopStep::Unknown
    }

    async fn stash_row_action(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        request: oteryn_protocol_oteryn::stash::StashRowIntent,
        _: bool,
    ) -> Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError> {
        assert!(request.action.changes_loot_list());
        self.observe_storage_exit().await;
        Err(DurabilityError::CommitOutcomeUnknown)
    }

    async fn depot_search_on_wire(
        &self,
        _: ExactActorRef,
        _: AdmittedSession,
        _: u64,
        request: oteryn_protocol_oteryn::depot_search::Request,
        _: &[u8],
    ) -> Result<oteryn_protocol_oteryn::depot_search::Reply, DurabilityError> {
        assert!(matches!(
            request,
            oteryn_protocol_oteryn::depot_search::Request::Retrieve { .. }
        ));
        self.observe_storage_exit().await;
        Err(DurabilityError::CommitOutcomeUnknown)
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        use crate::gameplay_transport::item_view::{InventoryItems, ViewItem};
        Some(InventoryItems {
            main_backpack: Some(ViewItem {
                appearance_id: 0,
                key: ItemKey::Instance([7; 16]),
                item_definition_ref: MATRIX_USE_DEFINITION,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            }),
            entries: self.issued_move.as_ref().map_or_else(Vec::new, |_| {
                vec![ViewItem {
                    appearance_id: 0,
                    key: ItemKey::Instance([8; 16]),
                    item_definition_ref: std::num::NonZeroU32::MIN,
                    count: std::num::NonZeroU32::MIN,
                    sub_type: 0,
                }]
            }),
            ..InventoryItems::default()
        })
    }

    async fn stash_filtered(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        intent: oteryn_protocol_oteryn::stash::StashIntent,
        _: Option<oteryn_protocol_oteryn::stash::StashFilter>,
        _: Option<ItemKey>,
        _: bool,
    ) -> Result<oteryn_protocol_oteryn::stash::StashReply, crate::durability::DurabilityError> {
        assert!(matches!(
            intent.action,
            oteryn_protocol_oteryn::stash::StashAction::Withdraw { .. }
        ));
        self.observe_opaque_exit();
        Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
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
        if self.catalogue_holder_refused {
            crate::durability::note_refused_checkout_for_test();
        }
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
                liveness: &mut Liveness::new(IDLE_LIVENESS),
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

#[test]
fn issued_item_recovery_after_live_cutoff_in_channel() -> TestResult {
    issued_item_recovery_after_live_cutoff(false, false)
}

#[test]
fn issued_item_recovery_after_live_cutoff_in_house() -> TestResult {
    issued_item_recovery_after_live_cutoff(true, false)
}

#[test]
fn issued_item_recovery_busy_reparks_share_one_deadline() -> TestResult {
    issued_item_recovery_after_live_cutoff(false, true)?;
    issued_item_recovery_after_live_cutoff(true, true)
}

fn issued_item_recovery_after_live_cutoff(house: bool, busy: bool) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{
        COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
        decode_item_move_result_for, encode_item_move_intent,
    };
    use std::{num::NonZeroU64, time::Duration};

    oteryn_task_supervisor::spawn_thread_supervised("issued-item-park", 64 << 20, move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?
            .block_on(async {
                let selected = SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[4, 6, CAPABILITY_ITEM_USE_V1],
                )
                .ok_or("item move capabilities")?;
                let admitted = admitted_for_matrix(selected)?;
                let authority = Authority {
                    issued_move: Some(IssuedMove {
                        busy,
                        ..IssuedMove::default()
                    }),
                    ..Authority::default()
                };
                authority.commands.admit(admitted.game_session_id);
                let (server, mut client) = tokio::io::duplex(1 << 17);
                let payload = encode_item_move_intent(&ItemMoveIntent {
                    source: NonZeroU64::new(2).ok_or("inventory item handle")?,
                    destination: ItemMoveDestination::MainBackpack,
                })
                .map_err(|error| format!("{error:?}"))?;
                let frame = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                        payload: &payload,
                    },
                )?;
                let started = tokio::time::Instant::now();
                let drive = async {
                    write_frame(&mut client, &frame).await?;
                    let result = read_result(&mut client).await?;
                    tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(result)
                };
                let (end, reply) = tokio::time::timeout(Duration::from_secs(3), async {
                    tokio::join!(serve_case(server, &authority, admitted, house), drive)
                })
                .await?;
                end?;
                let move_ = authority.issued_move.as_ref().ok_or("move fixture")?;
                assert_eq!(move_.writes.get(), 1);
                let elapsed = started.elapsed();
                if busy {
                    assert_eq!(reply?, None, "an unresolved receipt stays pending");
                    assert!(move_.reads.get() > 2, "busy receipts must repark");
                    assert!(
                        elapsed < Duration::from_secs(2),
                        "reparks must not renew recovery"
                    );
                } else {
                    let (id, status, payload) =
                        reply?.ok_or("issued item lost its live recovery turn")?;
                    assert_eq!((id, status), (1, CommandStatus::Accepted));
                    assert_eq!(
                        decode_item_move_result_for(&payload, Default::default())
                            .map_err(|e| format!("{e:?}"))?,
                        ItemMoveOutcome::Moved,
                    );
                    assert_eq!(
                        move_.reads.get(),
                        2,
                        "receipt SQL must retry within recovery"
                    );
                }
                assert!(
                    elapsed > Duration::from_secs(1),
                    "test must cross the live cutoff"
                );
                Ok(())
            })
    })?
    .join()
    .map_err(|_| "issued item recovery test panicked")?
}

async fn matrix_case(
    selected: SelectedCapabilities,
    house: bool,
    id: u32,
    fault: Fault,
) -> TestResult {
    let use_source = match fault {
        Fault::UseReadFailed(source) => Some(source),
        _ => None,
    };
    let selected = if use_source.is_some() {
        SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_ITEM_USE_V1,
            ],
        )
        .ok_or("USE capabilities")?
    } else {
        selected
    };
    let admitted = admitted_for_matrix(selected)?;
    let authority = Authority::default();
    authority.commands.admit(admitted.game_session_id);
    let (server, mut client) = tokio::io::duplex(1 << 17);
    let receipt_query = weapon_proficiency_receipt::Request {
        actor_placement: [1; 16],
        original_session: admitted.game_session_id,
        original_command_id: std::num::NonZeroU64::MIN,
        submission: weapon_proficiency_receipt::Submission::Select,
    }
    .encode();
    let achievement_query = FilteredRequest {
        completion: Completion::All,
        page: 0,
        target: None,
    }
    .encode();
    let use_intent;
    let wire: &[u8] = match id {
        _ if let Some(source) = use_source => {
            let intent = UseIntent {
                target: match source {
                    UseSource::Covered => UseTarget::ItemByDefinition(MATRIX_USE_DEFINITION),
                    UseSource::Unresolved => UseTarget::WorldObject(WorldObjectTarget {
                        placement: ENTRY_DOOR.to_vec(),
                        expected_revision: 1,
                    }),
                    UseSource::TempleScroll => {
                        UseTarget::ItemByDefinition(TEMPLE_SCROLL_DEFINITION)
                    }
                },
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            };
            use_intent = encode_item_use_intent(&intent).map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                decode_use_intent_target(selected.as_slice(), &use_intent)
                    .map_err(|error| format!("{error:?}"))?,
                intent
            );
            &use_intent
        }
        COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT => &receipt_query,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER => &achievement_query,
        _ => &[0xA7, 0x18],
    };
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
        write_frame(&mut client, &encode(1, id, wire)?).await?;
        let first = read_result(&mut client).await?;
        match fault {
            Fault::UseReadFailed(UseSource::Unresolved | UseSource::TempleScroll) => {
                assert_eq!(
                    first, None,
                    "retryable USE sent a terminal result in House={house}, fault={fault:?}"
                );
                return Ok(());
            }
            Fault::IssuedUnknown => {
                assert!(
                    first.is_none(),
                    "issued-unknown {id} terminalized in House={house}"
                );
                return Ok(());
            }
            Fault::NotIssued | Fault::ReadFailed | Fault::UseReadFailed(UseSource::Covered) => {}
        }
        let (command_id, status, payload) = first.ok_or_else(|| {
            format!("missing typed refusal for command {id}, House={house}, fault={fault:?}")
        })?;
        assert_eq!(command_id, 1);
        let is_forge =
            id == oteryn_protocol_oteryn::forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN;
        let staged_refusal = if is_forge {
            routing::forge_world_open::refusal(admitted, wire)
        } else {
            integrity::refusal(&selected, id)
        };
        match staged_refusal {
            _ if matches!(
                id,
                COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT
                    | COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER
                    | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT
                    | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2
            ) =>
            {
                assert_eq!(
                    (status, payload.as_slice()),
                    (CommandStatus::Rejected, &[][..]),
                    "command {id}, House={house}, fault={fault:?}"
                )
            }
            _ if selected.command_selected(id)
                && matches!(
                    id,
                    COMMAND_TYPE_USE_INTENT
                        | oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
                ) =>
            {
                assert_eq!(status, CommandStatus::Rejected);
                assert_eq!(
                    payload,
                    encode_use_result(UseDisposition::Rejected)
                        .map_err(|error| format!("{error:?}"))?
                );
            }
            Dispatch::Reply(CommandStatus::Accepted, expected_payload)
                if is_forge || integrity::has_typed_guard_refusal(id) =>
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
    if let Some(source) = use_source {
        assert_eq!(
            authority.use_receipt_reads.get(),
            1,
            "House={house}, {source:?}"
        );
        let expected = match source {
            UseSource::Covered => Some((MATRIX_USE_DEFINITION, true)),
            UseSource::Unresolved => None,
            UseSource::TempleScroll => Some((TEMPLE_SCROLL_DEFINITION, false)),
        };
        assert_eq!(
            authority.use_classification.get(),
            expected,
            "fresh USE classification in House={house}, {source:?}"
        );
    }
    drove.map_err(|error| format!("command {id} in House={house}, fault={fault:?}: {error}"))?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end? else {
        return Err(format!("command {id} lost control in House={house}, fault={fault:?}").into());
    };
    match fault {
        Fault::NotIssued | Fault::ReadFailed | Fault::UseReadFailed(UseSource::Covered) => {
            assert_eq!(ended.continuity.next_command_id, 3);
            assert!(authority.commands.resumable(&ended));
        }
        Fault::UseReadFailed(UseSource::Unresolved | UseSource::TempleScroll) => {
            assert_eq!(
                ended.continuity.next_command_id, admitted.continuity.next_command_id,
                "retryable USE reserved its ordinal in House={house}, fault={fault:?}"
            );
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

fn select_for_command(id: u32) -> Option<SelectedCapabilities> {
    use crate::gameplay_transport::capabilities::OfferedCapability;
    use oteryn_protocol_oteryn::capability_tables::GATED;
    use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
    // Model the selection for this one command. Other negotiated services do
    // not participate in the fault injection or the join fixture.
    let offers: Vec<_> = std::iter::once(CAPABILITY_WORLD_SPATIAL_ENTITIES)
        .chain(
            GATED
                .iter()
                .filter(|(cap, commands, _)| {
                    *cap != CAPABILITY_WORLD_SPATIAL_ENTITIES && commands.contains(&id)
                })
                .map(|(cap, _, _)| *cap),
        )
        .map(|id| OfferedCapability { id, requires: &[] })
        .collect();
    let supported: Vec<_> = offers.iter().map(|offer| offer.id).collect();
    SelectedCapabilities::select(&offers, &supported)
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
            assert_ne!(envelope.server_sequence(), 0);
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
fn busy_receipt_keeps_liveness_in_channel() -> TestResult {
    busy_receipt_keeps_liveness(false)
}

#[test]
fn busy_receipt_keeps_liveness_in_house() -> TestResult {
    busy_receipt_keeps_liveness(true)
}

fn busy_receipt_keeps_liveness(house: bool) -> TestResult {
    use oteryn_protocol_oteryn::encode_liveness_ack;
    use std::time::Duration;

    oteryn_task_supervisor::spawn_thread_supervised("busy-receipt-liveness", 64 << 20, move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let admitted = admitted_for_matrix(SessionContinuity::FRESH.selected_capabilities)?;
            let authority = Authority::default();
            authority.commands.admit(admitted.game_session_id);
            let (server, mut client) = tokio::io::duplex(1 << 17);
            let drive = async {
                for id in 1..=3 {
                    assert_eq!(read_probe(&mut client).await?, id);
                }
                // Two misses are recorded. The USE bumps into a holder still
                // busy when the ACK arrives and when probe 4 is due.
                tokio::time::sleep(IDLE_LIVENESS.interval - Duration::from_millis(100)).await;
                authority.receipt_busy_until.set(Some(
                    tokio::time::Instant::now() + Duration::from_millis(150),
                ));
                let command = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: COMMAND_TYPE_USE_INTENT,
                        payload: b"retained wire bytes",
                    },
                )?;
                write_frame(&mut client, &command).await?;
                tokio::time::sleep(Duration::from_millis(50)).await;
                write_frame(&mut client, &encode_liveness_ack(1, 3, 0)?).await?;
                assert_eq!(read_probe(&mut client).await?, 4);
                let (id, status, payload) = read_result(&mut client)
                    .await?
                    .ok_or("missing use receipt")?;
                assert_eq!((id, status), (1, CommandStatus::Accepted));
                assert_eq!(
                    oteryn_protocol_oteryn::world_object::decode_use_result(&payload)
                        .map_err(|error| format!("{error:?}"))?,
                    UseDisposition::Committed,
                );
                tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            let (end, drove) = tokio::time::timeout(IDLE_LIVENESS.interval * 5, async {
                tokio::join!(serve_case(server, &authority, admitted, house), drive)
            })
            .await?;
            drove?;
            end?;
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "busy receipt liveness test panicked")?
}

/// The client answers a probe sent just before the House handoff only after it.
#[test]
fn house_accepts_the_ack_of_a_probe_sent_before_the_handoff() -> TestResult {
    use oteryn_protocol_oteryn::encode_liveness_ack;

    oteryn_task_supervisor::spawn_thread_supervised("handoff-liveness", 64 << 20, move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let admitted = admitted_for_matrix(SessionContinuity::FRESH.selected_capabilities)?;
            let authority = Authority::default();
            authority.commands.admit(admitted.game_session_id);
            let (mut server, mut client) = tokio::io::duplex(1 << 17);
            let mut integrity = integrity::Integrity::default();
            let mut messages = None;
            let mut channel = Liveness::new(IDLE_LIVENESS);
            channel.last_sent = 7;
            let mut liveness = channel.handed_off(1);
            let serving = Box::pin(house_transfer::serve(
                &mut server,
                admitted,
                &authority,
                &authority,
                &mut messages,
                house_transfer::Join {
                    policy: IDLE_LIVENESS,
                    integrity: &mut integrity,
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                    liveness: &mut liveness,
                },
            ));
            let drive = async {
                write_frame(&mut client, &encode_liveness_ack(1, 7, 0)?).await?;
                let next = read_probe(&mut client).await?;
                // Probe 9 was never sent, before or after the handoff.
                write_frame(&mut client, &encode_liveness_ack(1, 9, 0)?).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(next)
            };
            let (end, next) = tokio::time::timeout(IDLE_LIVENESS.interval * 3, async {
                tokio::join!(serving, drive)
            })
            .await?;
            assert_eq!(next?, 8, "the probes of one socket keep counting");
            assert_eq!(liveness.last_sent, 8);
            assert!(
                matches!(
                    end.as_ref().map_err(|end| &**end),
                    Err(ConnectionEnd::AdmittedThenClosed(
                        _,
                        FoundationProtocolError::InvalidWireIdentifier
                    ))
                ),
                "the ack of an unsent probe stays a protocol error"
            );
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "handoff liveness test panicked")?
}

async fn read_probe(
    client: &mut tokio::io::DuplexStream,
) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
    loop {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(client)
            .await
            .map_err(|error| format!("connection ended before liveness probe: {error}"))?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::LivenessProbe => {
                return Ok(oteryn_protocol_oteryn::decode_liveness_probe(
                    envelope.payload(),
                )?);
            }
            MessageType::CommandResult => {
                return Err("receipt resolved before liveness probe".into());
            }
            _ => {}
        }
    }
}

#[test]
fn parked_receipt_keeps_full_window_in_channel() -> TestResult {
    parked_admission(false, AdmissionCase::Deadline)
}

#[test]
fn parked_receipt_keeps_full_window_in_house() -> TestResult {
    parked_admission(true, AdmissionCase::Deadline)
}

#[test]
fn parked_use_keeps_activity_stamp_in_channel() -> TestResult {
    parked_admission(false, AdmissionCase::Activity)
}

#[test]
fn parked_use_keeps_activity_stamp_in_house() -> TestResult {
    parked_admission(true, AdmissionCase::Activity)
}

#[test]
fn parked_use_keeps_rate_decision_in_channel() -> TestResult {
    parked_admission(false, AdmissionCase::Rate)
}

#[test]
fn parked_use_keeps_rate_decision_in_house() -> TestResult {
    parked_admission(true, AdmissionCase::Rate)
}

// Both serve loops use BufferedStep::wait for the same paced STEP frame.
#[tokio::test(start_paused = true)]
async fn holder_parked_step_does_not_restart_its_window_when_paced() {
    let now = tokio::time::Instant::now();
    let deadline = now + crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
    let mut admission = FrameAdmission::new(now, deadline, false);
    admission.holder_turned = true;
    let step = BufferedStep {
        frame: Vec::new(),
        due: deadline,
        received_at: now,
        deadline,
        holder_waiter: None,
        write: WriteState::not_issued(),
        admission: Box::new(admission),
        paced: true,
        eof_recovery: true,
    };
    assert_eq!(step.wait(None).await, ParkWake::Expired);
    assert_eq!(tokio::time::Instant::now(), deadline - PARK_RESERVE);
}

#[test]
fn channel_guard_park_keeps_original_execution_deadline() -> TestResult {
    parked_admission(false, AdmissionCase::Guard)
}

#[test]
fn house_guard_park_keeps_original_execution_deadline() -> TestResult {
    parked_admission(true, AdmissionCase::Guard)
}

#[derive(Clone, Copy)]
enum AdmissionCase {
    Deadline,
    Guard,
    Activity,
    Rate,
}

fn parked_admission(house: bool, case: AdmissionCase) -> TestResult {
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use oteryn_protocol_oteryn::world_object::{
        WorldObjectTarget, decode_use_result, encode_use_intent,
    };
    use std::time::Duration;
    use tokio::time::Instant;

    oteryn_task_supervisor::spawn_thread_supervised("parked-admission", 64 << 20, move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let selected =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 15])
                    .ok_or("item use selection")?;
            assert!(selected.contains(CAPABILITY_ITEM_USE_V1));
            let admitted = admitted_for_matrix(selected)?;
            let authority = Authority {
                door: (!matches!(case, AdmissionCase::Deadline)).then(|| DoorFixture {
                    first_read_error: std::cell::Cell::new(None),
                    reads: std::cell::Cell::new(0),
                    closed: std::cell::Cell::new(false),
                }),
                guard_park: matches!(case, AdmissionCase::Guard).then(Default::default),
                ..Authority::default()
            };
            authority.commands.admit(admitted.game_session_id);
            let (server, mut client) = tokio::io::duplex(1 << 17);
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
                let (id, busy_for) = match case {
                    AdmissionCase::Deadline => (1, 775),
                    AdmissionCase::Guard => (1, 0),
                    AdmissionCase::Activity => (1, 100),
                    AdmissionCase::Rate => {
                        let seed = encode(1, u32::MAX, &[])?;
                        // Retained replays count against the same 100-command window.
                        for _ in 0..100 {
                            write_frame(&mut client, &seed).await?;
                            read_result(&mut client)
                                .await?
                                .ok_or("missing rate-window result")?;
                        }
                        (2, 200)
                    }
                };
                tokio::time::sleep(Duration::from_millis(if id == 2 { 900 } else { 100 })).await;
                let activity_at = Instant::now();
                if busy_for != 0 {
                    authority
                        .receipt_busy_until
                        .set(Some(activity_at + Duration::from_millis(busy_for)));
                }
                let payload = encode_use_intent(&WorldObjectTarget {
                    placement: ENTRY_DOOR.to_vec(),
                    expected_revision: 1,
                })
                .map_err(|error| format!("{error:?}"))?;
                write_frame(&mut client, &encode(id, COMMAND_TYPE_USE_INTENT, &payload)?).await?;
                let (result_id, _, payload) = read_result(&mut client)
                    .await?
                    .ok_or("missing use result")?;
                assert_eq!(result_id, id);
                let disposition =
                    decode_use_result(&payload).map_err(|error| format!("{error:?}"))?;
                match case {
                    AdmissionCase::Deadline => assert_eq!(
                        disposition,
                        UseDisposition::Committed,
                        "receipt still within its window"
                    ),
                    AdmissionCase::Guard => {
                        assert_eq!(
                            authority.guard_park.as_ref().ok_or("guard fixture")?.get(),
                            2,
                            "the second guard must start and time out"
                        );
                        assert!(!authority.door.as_ref().ok_or("door fixture")?.closed.get());
                    }
                    AdmissionCase::Activity => {
                        assert_eq!(
                            disposition,
                            if house {
                                UseDisposition::Rejected
                            } else {
                                UseDisposition::Committed
                            }
                        );
                        assert_eq!(
                            authority.observed_activity.get(),
                            Some(activity_at),
                            "use keeps its original activity stamp"
                        );
                    }
                    AdmissionCase::Rate => {
                        assert_eq!(
                            disposition,
                            UseDisposition::Rejected,
                            "receipt miss keeps the rate refusal"
                        );
                        assert!(
                            !authority
                                .door
                                .as_ref()
                                .is_some_and(|door| door.closed.get())
                        );
                    }
                }
                tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            let (end, drove) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(serve_case(server, &authority, admitted, house), drive)
            })
            .await?;
            drove?;
            end?;
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "parked admission test panicked")?
}

#[test]
fn key_use_owner_park_keeps_original_receipt_deadline() -> TestResult {
    key_use_owner_park(KeyPark::LateMiss, false)
}

#[test]
fn key_use_issued_recovery_gets_a_receipt_window() -> TestResult {
    key_use_owner_park(KeyPark::Issued, false)
}

#[test]
fn house_key_use_issued_recovery_gets_a_receipt_window() -> TestResult {
    key_use_owner_park(KeyPark::Issued, true)
}

#[test]
fn key_use_reparked_receipt_keeps_the_rest_of_the_original_window() -> TestResult {
    key_use_owner_park(KeyPark::BusyRead, false)
}

fn key_use_owner_park(case: KeyPark, house: bool) -> TestResult {
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
        encode_item_use_intent,
    };
    use std::{num::NonZeroU64, time::Duration};

    oteryn_task_supervisor::spawn_thread_supervised("key-owner-park", 64 << 20, move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let selected = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[4, 6, 11, 15, 18],
            )
            .ok_or("item use selection")?;
            let admitted = admitted_for_matrix(selected)?;
            let authority = Authority {
                door: Some(DoorFixture {
                    first_read_error: Default::default(),
                    reads: Default::default(),
                    closed: Default::default(),
                }),
                owner_park: Some(OwnerPark {
                    case,
                    admitted_at: Default::default(),
                    receipt_reads: Default::default(),
                    owner_calls: Default::default(),
                }),
                ..Authority::default()
            };
            authority.commands.admit(admitted.game_session_id);
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement: ENTRY_DOOR.to_vec(),
                    expected_revision: 1,
                })),
                use_with_position: None,
            })
            .map_err(|error| format!("{error:?}"))?;
            let frame = encode_client_command(
                1,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_USE_INTENT,
                    payload: &payload,
                },
            )?;
            let (server, mut client) = tokio::io::duplex(1 << 17);
            let receive = async {
                write_frame(&mut client, &frame).await?;
                let result = read_result(&mut client)
                    .await?
                    .ok_or("missing USE result")?;
                tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(result)
            };
            let (end, reply) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(serve_case(server, &authority, admitted, house), receive)
            })
            .await?;
            end?;
            let (ordinal, _, payload) = reply?;
            assert_eq!(ordinal, 1);
            let park = authority.owner_park.as_ref().ok_or("owner fixture")?;
            if matches!(case, KeyPark::BusyRead) {
                assert!(park.receipt_reads.get() > 2, "receipt must repark");
            } else {
                assert_eq!(park.receipt_reads.get(), 2, "receipt must retry on wake");
            }
            assert_eq!(
                decode_use_result(&payload).map_err(|error| format!("{error:?}"))?,
                match case {
                    KeyPark::LateMiss => UseDisposition::Rejected,
                    KeyPark::BusyRead | KeyPark::Issued => UseDisposition::Committed,
                },
            );
            let ran_after_wake = matches!(case, KeyPark::BusyRead);
            assert_eq!(park.owner_calls.get(), if ran_after_wake { 2 } else { 1 });
            assert_eq!(
                authority.door.as_ref().ok_or("door fixture")?.closed.get(),
                ran_after_wake,
            );
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "key owner park test panicked")?
}

#[test]
fn door_close_retries_busy_receipt_before_dispatch() -> TestResult {
    use oteryn_protocol_oteryn::{
        decode_state_delta,
        logout::CAPABILITY_LOGOUT_V1,
        world_object::{WorldObjectTarget, decode_use_result, encode_use_intent},
    };
    oteryn_task_supervisor::spawn_thread_supervised("door-close-receipt", 64 << 20, || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let selected = SelectedCapabilities::select(
                PRODUCTION_OFFERED_CAPABILITIES,
                &[CAPABILITY_LOGOUT_V1],
            )
            .ok_or("logout capability")?;
            let admitted = admitted_for_matrix(selected)?;
            let authority = Authority {
                door: Some(DoorFixture {
                    first_read_error: std::cell::Cell::new(Some(DurabilityError::RootNotReady)),
                    reads: std::cell::Cell::new(0),
                    closed: std::cell::Cell::new(false),
                }),
                ..Authority::default()
            };
            authority.commands.admit(admitted.game_session_id);
            let door = authority.door.as_ref().ok_or("door fixture")?;
            let payload = encode_use_intent(&WorldObjectTarget {
                placement: ENTRY_DOOR.to_vec(),
                expected_revision: 1,
            })
            .map_err(|error| format!("{error:?}"))?;
            let command = encode_client_command(
                1,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_USE_INTENT,
                    payload: &payload,
                },
            )?;
            let (server, mut client) = tokio::io::duplex(1 << 17);
            let drive = async {
                write_frame(&mut client, &command).await?;
                let (id, status, payload) =
                    read_result(&mut client).await?.ok_or("missing use reply")?;
                let disposition =
                    decode_use_result(&payload).map_err(|error| format!("{error:?}"))?;
                assert_eq!(
                    disposition,
                    UseDisposition::Committed,
                    "USE_INTENT must close the entry door"
                );
                assert_eq!((id, status), (1, CommandStatus::Accepted));
                let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                assert_eq!(envelope.message_type(), MessageType::StateDelta);
                let delta = decode_state_delta(envelope.payload())?;
                assert_eq!(
                    (delta.domain_id, delta.base_revision, delta.new_revision),
                    (STATE_DOMAIN_WORLD_OBJECT_OVERLAY, 1, 2)
                );
                let committed = encode_world_object_overlay_delta(&door.overlay())
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(delta.payload, committed);
                assert_eq!(door.reads.get(), 2);
                assert!(door.closed.get());
                tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            };
            let (end, drove) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                tokio::join!(serve_case(server, &authority, admitted, false), drive)
            })
            .await?;
            drove?;
            end?;
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "door close receipt test panicked")?
}

#[test]
fn parked_command_exit_matrix_uses_both_production_serve_loops() -> TestResult {
    oteryn_task_supervisor::spawn_thread_supervised(
        "parked-exit-matrix",
        64 << 20,
        || -> TestResult {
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
                assert_eq!(ids.len(), 247);
                assert!(selected.command_selected(
                    oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
                ));
                let selected_reads = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[
                        CAPABILITY_ITEM_VIEW_MOVE_V1,
                        CAPABILITY_WORLD_SPATIAL_ENTITIES,
                        CAPABILITY_WEAPON_PROFICIENCY_V1,
                        CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                        CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
                        CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
                        CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
                    ],
                )
                .ok_or("read capabilities")?;
                for id in ids {
                    let negotiated = select_for_command(id).ok_or("command capabilities")?;
                    assert!(negotiated.command_selected(id), "command {id}");
                    let selected = if matches!(
                        id,
                        COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT
                            | COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER
                    ) {
                        assert!(
                            selected_reads.command_selected(id),
                            "command {id} was not negotiated"
                        );
                        selected_reads
                    } else {
                        selected
                    };
                    for house in [false, true] {
                        if !selected.command_selected(id) {
                            tokio::time::timeout(
                                std::time::Duration::from_secs(3),
                                matrix_case(selected, house, id, Fault::NotIssued),
                            )
                            .await??;
                        }
                        let read_faults: &[_] = if id == COMMAND_TYPE_USE_INTENT {
                            &[
                                Fault::UseReadFailed(UseSource::Covered),
                                Fault::UseReadFailed(UseSource::Unresolved),
                                Fault::UseReadFailed(UseSource::TempleScroll),
                            ]
                        } else {
                            &[Fault::ReadFailed]
                        };
                        for fault in [Fault::NotIssued, Fault::IssuedUnknown]
                            .into_iter()
                            .chain(read_faults.iter().copied())
                        {
                            tokio::time::timeout(
                                std::time::Duration::from_secs(3),
                                matrix_case(negotiated, house, id, fault),
                            )
                            .await??;
                        }
                    }
                }
                Ok(())
            })
        },
    )?
    .join()
    .map_err(|_| "serve-loop matrix thread panicked")?
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpaqueExit {
    Pending,
    PendingThenReplay,
    Rejected,
    /// The holder refused the read, so the player is told that the server is busy.
    Busy,
    RejectedAfterApproach,
}

fn assert_opaque_house_failure(
    capability: u32,
    command_type: u32,
    payload: Vec<u8>,
    house: bool,
    expected: OpaqueExit,
) -> TestResult {
    oteryn_task_supervisor::spawn_thread_supervised(
        "opaque-house-exit",
        64 << 20,
        move || -> TestResult {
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
                if expected == OpaqueExit::PendingThenReplay {
                    // These routes normally run with the hireling service enabled.
                    for id in [3, 4, 62, 98, 165, 591] {
                        if !offers.iter().any(|offer| offer.id == id) {
                            offers.push(OfferedCapability { id, requires: &[] });
                        }
                    }
                    offers.sort_by_key(|offer| offer.id);
                }
                let selected = SelectedCapabilities::select(
                    &offers,
                    &offers.iter().map(|offer| offer.id).collect::<Vec<_>>(),
                )
                .ok_or("capability selection")?;
                assert!(selected.command_selected(command_type));
                let admitted = admitted_for_matrix(selected)?;
                let authority = Authority {
                    podium_approach_ready: expected == OpaqueExit::RejectedAfterApproach,
                    opaque_write_issued: expected == OpaqueExit::PendingThenReplay,
                    catalogue_holder_refused: expected == OpaqueExit::Busy,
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
                    if matches!(
                        expected,
                        OpaqueExit::Rejected | OpaqueExit::Busy | OpaqueExit::RejectedAfterApproach
                    ) {
                        let body = if expected == OpaqueExit::Busy {
                            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec()
                        } else {
                            Vec::new()
                        };
                        assert_eq!(reply, Some((1, CommandStatus::Rejected, body)));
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
                let end = end?;
                assert!(matches!(&end, ConnectionEnd::AdmittedThenDisconnected(_)));
                let reference = crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(1).map_err(|error| format!("{error:?}"))?,
                );
                match expected {
                    OpaqueExit::Pending => {}
                    OpaqueExit::PendingThenReplay => {
                        assert!(authority.commands.pending_reconciliation(reference));
                        assert!(!authority.commands.resumable(&admitted));
                        // The fixture supplies the previously unreadable receipt after EOF.
                        let recovered_payload = [7, 2, 9];
                        authority
                            .commands
                            .complete_reconciled(reference, false, &recovered_payload)
                            .ok_or("settle the original command from its receipt")?;
                        let ConnectionEnd::AdmittedThenDisconnected(mut resumed) = end else {
                            return Err("lost command stream".into());
                        };
                        authority
                            .commands
                            .recover_trade_continuity(&mut resumed)
                            .ok_or("resume settled continuity")?;
                        assert!(authority.commands.resumable(&resumed));
                        assert_eq!(resumed.continuity.next_command_id, 2);
                        resumed.continuity.connection_generation = 2;
                        let mut stream =
                            crate::gameplay_transport::session_ingress::SessionCommandStream::open(
                                Some(&authority.commands),
                                &resumed,
                            )
                            .ok_or("replacement stream")?;
                        let Ok(crate::gameplay_transport::session_ingress::CommandAction::Replay(
                            frame,
                            _,
                        )) = stream.begin(1, 2, resumed.continuity.server_sequence, false)
                        else {
                            return Err("replacement did not retain the receipt result".into());
                        };
                        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
                        let reply =
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                        assert_eq!(reply.command_id, 1);
                        assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                        assert_eq!(reply.payload, recovered_payload);
                    }
                    OpaqueExit::Rejected | OpaqueExit::Busy | OpaqueExit::RejectedAfterApproach => {
                        assert!(!authority.commands.pending_reconciliation(reference));
                        assert!(authority.commands.original_terminalized(reference));
                    }
                }
                Ok(())
            })
        },
    )?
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
fn house_podium_query_unavailable_approach_sequences_and_retains_refusal() -> TestResult {
    use oteryn_protocol_oteryn::house_podium::{CAPABILITY_HOUSE_PODIUM_V1, COMMAND_QUERY};
    assert_opaque_house_failure(
        CAPABILITY_HOUSE_PODIUM_V1,
        COMMAND_QUERY,
        vec![7; 16],
        true,
        OpaqueExit::Rejected,
    )
}

#[test]
fn house_podium_unreadable_query_or_projection_sequences_refusal_and_successor() -> TestResult {
    use oteryn_protocol_oteryn::house_podium::{
        CAPABILITY_HOUSE_PODIUM_V1, COMMAND_PROJECTION, COMMAND_QUERY,
    };
    for command in [COMMAND_QUERY, COMMAND_PROJECTION] {
        assert_opaque_house_failure(
            CAPABILITY_HOUSE_PODIUM_V1,
            command,
            vec![7; 16],
            true,
            OpaqueExit::RejectedAfterApproach,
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
fn house_wrap_catalogue_behind_a_busy_holder_is_told_as_busy() -> TestResult {
    use oteryn_protocol_oteryn::house_wrap as wire;
    assert_opaque_house_failure(
        wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
        wire::COMMAND_WRAP,
        wire::encode_catalogue_query(0).ok_or("wrap catalogue payload")?,
        true,
        OpaqueExit::Busy,
    )
}

/// What a parked command answers when its time is over and it wrote nothing. A command with its
/// own busy or unavailable contract keeps it, and so does one whose write may have been sent.
#[test]
fn a_parked_command_that_expired_unwritten_is_told_as_busy() -> TestResult {
    use oteryn_protocol_oteryn as wire;
    let busy = |id: u32, state: WriteState| -> Result<Option<bool>, String> {
        let selected = select_for_command(id).ok_or("selection")?;
        assert!(selected.command_selected(id), "command {id}");
        let admitted = admitted_for_matrix(selected)?;
        let command = ClientCommandView {
            command_id: 1,
            command_type: id,
            payload: &[],
        };
        let Ok(refused) = wake_exit::resolve(&admitted, command, state, true, None) else {
            return Ok(None);
        };
        Ok(Some(
            match command::busy_after_expiry(selected, command, state, refused) {
                Dispatch::Reply(CommandStatus::Rejected, payload) => {
                    payload == wire::COMMAND_BUSY_REFUSAL
                }
                _ => false,
            },
        ))
    };
    for id in [
        COMMAND_TYPE_USE_INTENT,
        wire::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
        wire::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
        wire::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
        wire::stash::COMMAND_TYPE_STASH_INTENT,
        wire::stash::COMMAND_TYPE_STASH_ROW_ACTION,
        wire::depot_search::COMMAND_TYPE_DEPOT_SEARCH,
        wire::party::COMMAND_TYPE_PARTY_QUERY,
        wire::party::COMMAND_TYPE_PARTY_INTENT,
        wire::vip::COMMAND_TYPE_VIP_QUERY,
        wire::quick_loot::COMMAND_TYPE_QUICK_LOOT,
        wire::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
    ] {
        assert_eq!(busy(id, WriteState::not_issued())?, Some(true), "{id}");
        let unread = WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
        assert_ne!(busy(id, unread)?, Some(true), "{id}");
    }
    for id in [
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        wire::logout::COMMAND_TYPE_LOGOUT_INTENT,
        wire::chat::COMMAND_TYPE_CHAT_INTENT,
    ] {
        assert_eq!(busy(id, WriteState::not_issued())?, Some(false), "{id}");
    }
    Ok(())
}

/// A party or VIP command whose input guard stayed busy ran nothing, so the player is told to ask
/// again. One whose write may have been sent is not.
#[test]
fn a_party_command_behind_a_busy_guard_is_told_as_busy() -> TestResult {
    use oteryn_protocol_oteryn as wire;
    for id in [
        wire::party::COMMAND_TYPE_PARTY_QUERY,
        wire::party::COMMAND_TYPE_PARTY_INTENT,
        wire::vip::COMMAND_TYPE_VIP_QUERY,
    ] {
        let selected = select_for_command(id).ok_or("selection")?;
        let admitted = admitted_for_matrix(selected)?;
        let command = ClientCommandView {
            command_id: 1,
            command_type: id,
            payload: &[],
        };
        let busy = |write| {
            matches!(
                command::resolve_input_unavailable(&admitted, command, write, false, None),
                Ok(Dispatch::Reply(CommandStatus::Rejected, payload))
                    if payload == wire::COMMAND_BUSY_REFUSAL
            )
        };
        assert!(busy(WriteState::not_issued()), "{id}");
        let unread = WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable);
        assert!(!busy(unread), "{id}");
    }
    Ok(())
}

/// Every way a logout ends before its owner saw it tells the player to try again: the rate
/// limit, late saves, a guard without an answer and a parked command whose time is over.
#[test]
fn an_unserved_logout_is_never_an_empty_refusal() -> TestResult {
    use oteryn_protocol_oteryn::logout::{COMMAND_TYPE_LOGOUT_INTENT, LogoutResult};
    let id = COMMAND_TYPE_LOGOUT_INTENT;
    let selected = select_for_command(id).ok_or("selection")?;
    let admitted = admitted_for_matrix(selected)?;
    let command = ClientCommandView {
        command_id: 1,
        command_type: id,
        payload: &[],
    };
    let expected = oteryn_protocol_oteryn::logout::encode_logout_result(LogoutResult::Busy)
        .map_err(|error| format!("{error:?}"))?;
    let unissued = WriteState::not_issued();
    let limited = || integrity::refusal(&selected, id);
    let resolved = |expired| {
        wake_exit::resolve(&admitted, command, unissued, expired, None)
            .map_err(|_| "a logout that was not issued has an answer")
    };
    for refused in [
        limited(),
        command::busy_after_expiry(selected, command, unissued, limited()),
        resolved(false)?,
        command::busy_after_expiry(selected, command, unissued, resolved(true)?),
    ] {
        let Dispatch::Reply(CommandStatus::Rejected, payload) = refused else {
            return Err("a logout refusal is a rejected reply".into());
        };
        assert_eq!(payload, expected);
    }
    Ok(())
}

/// The table of the routes that turned a refused holder into an answer of their own.
#[tokio::test]
async fn a_route_repeats_after_a_refused_holder_and_tells_a_deadline_as_busy() {
    use crate::gameplay_transport::with_command_write;
    let refused = DurabilityError::RootNotReady;
    let late = DurabilityError::RootPassDeadlineExceeded;
    let own = DurabilityError::InvalidStoredState;
    for read_only in [true, false] {
        let repeats = crate::durability::track_holder_use(async {
            crate::durability::note_refused_checkout_for_test();
            // The owner lost the reason of its failure on the way.
            command::busy_attempt(&own, read_only)
        });
        assert!(matches!(repeats.await, Some(Dispatch::Retry(_))));
        for error in [&refused, &late] {
            let told = crate::durability::track_holder_use(async {
                command::busy_attempt(error, read_only)
            });
            let told = told.await;
            // Without any pass on record a mutating attempt has not proven that it only read.
            if read_only {
                assert!(matches!(
                    told,
                    Some(Dispatch::Reply(CommandStatus::Rejected, payload))
                        if payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
                ));
            } else {
                assert!(told.is_none());
            }
        }
        let settled =
            crate::durability::track_holder_use(async { command::busy_attempt(&own, read_only) });
        assert!(settled.await.is_none());
        let written = with_command_write(
            WriteState::Committed(()),
            crate::durability::track_holder_use(async {
                crate::durability::note_refused_checkout_for_test();
                command::busy_attempt(&refused, read_only)
            }),
        );
        assert!(written.await.0.is_none());
    }
}

#[test]
fn house_sale_decline_lost_ack_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::house_sale as wire;
    let mut decline = wire::HouseSaleRequest::catalogue(String::new());
    decline.action = 6;
    decline.house = "oteryn:content.house.admiral_s_avenue_1".into();
    decline.expected_revision = 1;
    assert_opaque_house_failure(
        wire::CAPABILITY,
        wire::COMMAND,
        wire::encode_request(&decline).map_err(|error| format!("{error:?}"))?,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn house_sale_catalogue_before_issue_refuses_without_closing() -> TestResult {
    use oteryn_protocol_oteryn::house_sale as wire;
    assert_opaque_house_failure(
        wire::CAPABILITY,
        wire::COMMAND,
        wire::encode_request(&wire::HouseSaleRequest::catalogue(String::new()))
            .map_err(|error| format!("{error:?}"))?,
        true,
        OpaqueExit::Rejected,
    )
}

#[test]
fn house_hireling_outfit_opaque_exit_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::hireling::management as wire;
    let mut hireling = [7; 16];
    hireling[6] = 0x70;
    hireling[8] = 0x80;
    let payload = wire::Request::Outfit {
        hireling,
        look_type: 1108,
        colors: [1, 2, 3, 4],
    }
    .encode();
    assert_opaque_house_failure(
        wire::CAPABILITY_HIRELING_MANAGEMENT_V1,
        wire::COMMAND_TYPE_HIRELING_MANAGEMENT,
        payload,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn house_npc_trade_lost_ack_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::npc_service as wire;
    let payload = wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
        npc_actor: WireEntityRef {
            identity: [1; 16],
            generation: 1,
        },
        catalogue_revision: 1,
        offer_index: 0,
        side: wire::NpcTradeSide::Buy,
        quantity: 1,
        expected_unit_price: 1,
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_opaque_house_failure(
        wire::CAPABILITY_NPC_SERVICE_V1,
        wire::COMMAND_TYPE_NPC_TRADE_INTENT,
        payload,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn house_mail_rewrite_lost_ack_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::mail as wire;
    let payload = wire::encode_intent(&wire::MailIntent::WriteText {
        item_handle: 1,
        text: "Letter".into(),
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_opaque_house_failure(
        u32::from(wire::CAPABILITY_MAIL_V1),
        u32::from(wire::COMMAND_TYPE_MAIL),
        payload,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn n8_house_stash_writer_commit_ambiguity_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::stash as wire;
    let mut row = [7; 16];
    row[6] = 0x70;
    row[8] = 0x80;
    let payload = wire::encode_stash_intent(wire::StashIntent {
        action: wire::StashAction::Withdraw { row, amount: 1 },
        page: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_opaque_house_failure(
        wire::CAPABILITY_STASH_V1,
        wire::COMMAND_TYPE_STASH_INTENT,
        payload,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn house_hireling_dismiss_lost_ack_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::hireling as wire;
    assert_opaque_house_failure(
        wire::CAPABILITY_HIRELING_V1,
        wire::COMMAND_TYPE_HIRELING,
        wire::Request::Dismiss.encode(),
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn house_npc_sell_all_lost_ack_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::npc_shop as wire;
    let payload = wire::encode_npc_shop_intent(&wire::NpcShopIntent {
        npc_actor: WireEntityRef {
            identity: [1; 16],
            generation: 1,
        },
        catalogue_revision: 1,
        offer_index: 0,
        side: oteryn_protocol_oteryn::npc_service::NpcTradeSide::Sell,
        action: wire::NpcShopAction::SellAll,
        expected_unit_price: 1,
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_opaque_house_failure(
        wire::CAPABILITY_NPC_SHOP_V1,
        wire::COMMAND_TYPE_NPC_SHOP,
        payload,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn house_stash_loot_list_lost_ack_withholds_result_until_receipt() -> TestResult {
    use oteryn_protocol_oteryn::stash as wire;
    let payload = wire::encode_stash_row_intent(wire::StashRowIntent {
        row: [7; 16],
        action: wire::StashRowAction::LootAdd,
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_opaque_house_failure(
        wire::CAPABILITY_STASH_ACTIONS_V1,
        wire::COMMAND_TYPE_STASH_ROW_ACTION,
        payload,
        true,
        OpaqueExit::PendingThenReplay,
    )
}

#[test]
fn guard_park_eof_settles_the_original_in_both_serve_loops() -> TestResult {
    guard_park_eof(GuardPark::Input)
}

#[test]
fn guard_park_eof_survives_item_receipt_repark_in_both_serve_loops() -> TestResult {
    guard_park_eof(GuardPark::Receipt)
}

#[test]
fn owner_route_park_eof_settles_the_original_in_both_serve_loops() -> TestResult {
    guard_park_eof(GuardPark::SaleOwner)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuardPark {
    Input,
    Receipt,
    SaleOwner,
}

fn guard_park_eof(park: GuardPark) -> TestResult {
    oteryn_task_supervisor::spawn_thread_supervised("guard-eof", 64 << 20, move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            use crate::gameplay_transport::{
                capabilities::OfferedCapability,
                session_ingress::{CommandAction, SessionCommandStream},
            };
            use oteryn_protocol_oteryn::{
                hotkey_equip, house, house_podium, house_rotation, house_sale, house_transfer, house_wrap,
                item_rotate, item_view, npc_service, world_object,
            };
            for (house_loop, capability, command_type) in [
                (false, house_sale::CAPABILITY, house_sale::COMMAND),
                (true, house_sale::CAPABILITY, house_sale::COMMAND),
                (
                    false,
                    npc_service::CAPABILITY_NPC_SERVICE_V1,
                    npc_service::COMMAND_TYPE_NPC_TALK_INTENT,
                ),
                (
                    true,
                    house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
                    house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
                ),
                (
                    true,
                    house_wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
                    house_wrap::COMMAND_WRAP,
                ),
                (
                    true,
                    house_podium::CAPABILITY_HOUSE_PODIUM_V1,
                    house_podium::COMMAND_SET,
                ),
                (
                    false,
                    world_object::CAPABILITY_ITEM_USE_V1,
                    world_object::COMMAND_TYPE_USE_INTENT,
                ),
                (
                    true,
                    world_object::CAPABILITY_ITEM_USE_V1,
                    world_object::COMMAND_TYPE_USE_INTENT,
                ),
                (
                    false,
                    item_rotate::CAPABILITY_ITEM_ROTATE_V1,
                    item_rotate::COMMAND_TYPE_ITEM_ROTATE,
                ),
                (
                    true,
                    house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
                    house_rotation::COMMAND,
                ),
                (
                    false,
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                ),
                (
                    true,
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                ),
                (
                    false,
                    hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
                    hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                ),
                (
                    true,
                    hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
                    hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
                ),
            ] {
                let mut ids = vec![
                    house::CAPABILITY_HOUSE_V1,
                    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    capability,
                    6,
                ];
                if park == GuardPark::Receipt {
                    // House item replay needs an active item view to reach the receipt probe.
                    ids.push(oteryn_protocol_oteryn::item_inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1);
                }
                ids.sort_unstable();
                ids.dedup();
                let offers: Vec<_> = ids
                    .iter()
                    .map(|&id| OfferedCapability { id, requires: &[] })
                    .collect();
                let selected =
                    SelectedCapabilities::select(&offers, &ids).ok_or("select guard case")?;
                assert!(selected.command_selected(command_type));
                let admitted = admitted_for_matrix(selected)?;
                let busy_probe = matches!(
                    command_type,
                    item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
                        | hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP
                );
                let sale_owner = command_type == house_sale::COMMAND;
                let expected_park = if sale_owner {
                    GuardPark::SaleOwner
                } else if busy_probe {
                    GuardPark::Receipt
                } else {
                    GuardPark::Input
                };
                if park != expected_park {
                    continue;
                }
                let authority = Authority {
                    busy_guard: (park == GuardPark::Input).then(tokio::sync::Notify::new),
                    busy_sale_owner: sale_owner.then(tokio::sync::Notify::new),
                    busy_guard_once: std::cell::Cell::new(busy_probe),
                    busy_item_receipt: busy_probe.then(tokio::sync::Notify::new),
                    ..Authority::default()
                };
                authority.commands.admit(admitted.game_session_id);
                let (server, mut peer) = tokio::io::duplex(1 << 17);
                let frame = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type,
                        payload: &[],
                    },
                )?;
                write_frame(&mut peer, &frame).await?;
                let close_peer = async {
                    authority
                        .busy_guard
                        .as_ref()
                        .or(authority.busy_item_receipt.as_ref())
                        .or(authority.busy_sale_owner.as_ref())
                        .ok_or("missing parked command")?
                        .notified()
                        .await;
                    tokio::io::AsyncWriteExt::shutdown(&mut peer).await?;
                    assert_eq!(read_result(&mut peer).await?, None);
                    Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                };
                let (end, closed) =
                    tokio::time::timeout(std::time::Duration::from_secs(4), async {
                        tokio::join!(
                            serve_case(server, &authority, admitted, house_loop),
                            close_peer
                        )
                    })
                    .await?;
                closed?;
                let ConnectionEnd::AdmittedThenDisconnected(mut lost) = end? else {
                    return Err("guard EOF did not disconnect the admitted stream".into());
                };
                assert_eq!(authority.unavailable_calls.get(), u32::from(sale_owner));
                authority
                    .commands
                    .recover_trade_continuity(&mut lost)
                    .ok_or("settle guard reservation")?;
                assert!(
                    authority.commands.resumable(&lost),
                    "command={command_type}"
                );
                assert_eq!(lost.continuity.next_command_id, 2);
                lost.continuity.connection_generation = 2;
                let mut successor = SessionCommandStream::open(Some(&authority.commands), &lost)
                    .ok_or("open replacement stream")?;
                let Ok(CommandAction::Replay(frame, _)) =
                    successor.begin(1, 2, lost.continuity.server_sequence, false)
                else {
                    return Err("the abandoned command did not replay its refusal".into());
                };
                let envelope = decode_wire_envelope(&frame)?;
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, 1);
                assert_eq!(result.status, CommandStatus::DuplicateReplay);
                if matches!(
                    command_type,
                    item_rotate::COMMAND_TYPE_ITEM_ROTATE | world_object::COMMAND_TYPE_USE_INTENT
                ) {
                    assert_eq!(
                        result.payload,
                        world_object::encode_use_result(world_object::UseDisposition::Rejected)
                            .map_err(|error| format!("{error:?}"))?
                    );
                }
                if command_type == house_rotation::COMMAND {
                    assert_eq!(
                        result.payload,
                        house_rotation::Reply::Applied(world_object::UseDisposition::Rejected)
                            .encode()
                            .ok_or("rotation refusal")?
                    );
                }
                if busy_probe {
                    assert_eq!(
                        result.payload,
                        item_view::encode_item_move_result_for(
                            item_view::ItemMoveOutcome::Rejected,
                            item_view::ItemMoveSelection::default(),
                        )
                        .map_err(|error| format!("{error:?}"))?
                    );
                }
            }
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "guard EOF serve test panicked")?
}

#[test]
fn parked_stash_and_depot_receipts_recover_after_live_cutoff() -> TestResult {
    use oteryn_protocol_oteryn::{depot_search, stash};
    use std::{num::NonZeroU32, time::Duration};

    oteryn_task_supervisor::spawn_thread_supervised("storage-receipt-park", 64 << 20, || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()?
            .block_on(async {
                let cases = [
                    (
                        stash::COMMAND_TYPE_STASH_ROW_ACTION,
                        stash::encode_stash_row_intent(stash::StashRowIntent {
                            row: [7; 16],
                            action: stash::StashRowAction::LootAdd,
                        })
                        .map_err(|error| format!("{error:?}"))?,
                        stash::encode_stash_row_result(NonZeroU32::MIN),
                    ),
                    (
                        depot_search::COMMAND_TYPE_DEPOT_SEARCH,
                        depot_search::encode_request(depot_search::Request::Retrieve {
                            client_id: 3031,
                            all: false,
                        })
                        .map_err(|error| format!("{error:?}"))?,
                        depot_search::encode_reply(&depot_search::Reply {
                            outcome: depot_search::Outcome::Retrieved,
                            retrieved: 1,
                            results: Vec::new(),
                        })
                        .map_err(|error| format!("{error:?}"))?,
                    ),
                ];
                let selected = SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[
                        4,
                        6,
                        37,
                        62,
                        98,
                        depot_search::CAPABILITY_DEPOT_SEARCH_V1,
                        stash::CAPABILITY_STASH_ACTIONS_V1,
                    ],
                )
                .ok_or("storage capabilities")?;
                for (command_type, payload, receipt) in cases {
                    use crate::foundation::{
                        ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration,
                    };
                    let mut admitted = admitted_for_matrix(selected)?;
                    admitted.item_fence = Some(
                        crate::durability::item_transfer::CurrentCharacterItemFence {
                            character_id: crate::domain::CharacterId::from_bytes(
                                *admitted.game_session_id.as_bytes(),
                            )
                            .map_err(|error| format!("{error:?}"))?,
                            game_session_id: admitted.game_session_id,
                            connection_generation: ConnectionGeneration::new(1)
                                .map_err(|error| format!("{error:?}"))?,
                            character_lease_generation: 1,
                            runtime_scope: RuntimeScopeRefV1::channel(
                                admitted.world_id,
                                admitted.channel_id,
                            ),
                            scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                                .map_err(|error| format!("{error:?}"))?,
                        },
                    );
                    let authority = Authority {
                        busy_guard_once: std::cell::Cell::new(true),
                        storage_receipt: Some(receipt.clone()),
                        ..Authority::default()
                    };
                    authority.commands.admit(admitted.game_session_id);
                    let frame = encode_client_command(
                        1,
                        &ClientCommandValue {
                            command_id: 1,
                            command_type,
                            payload: &payload,
                        },
                    )?;
                    let started = tokio::time::Instant::now();
                    let (server, mut client) = tokio::io::duplex(1 << 17);
                    let receive = async {
                        write_frame(&mut client, &frame).await?;
                        let result = read_result(&mut client).await?;
                        tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(result)
                    };
                    let (end, reply) = tokio::time::timeout(Duration::from_secs(3), async {
                        tokio::join!(serve_case(server, &authority, admitted, false), receive)
                    })
                    .await?;
                    end?;
                    assert_eq!(authority.unavailable_calls.get(), 1);
                    assert_eq!(
                        reply?,
                        Some((1, CommandStatus::Accepted, receipt)),
                        "command {command_type}"
                    );
                    assert!(started.elapsed() > Duration::from_secs(1));
                }
                Ok(())
            })
    })?
    .join()
    .map_err(|_| "storage receipt recovery test panicked")?
}

#[test]
fn channel_mutation_with_lost_ack_after_guard_wake_withholds_result() -> TestResult {
    oteryn_task_supervisor::spawn_thread_supervised("vip-wake", 64 << 20, || -> TestResult {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            use crate::gameplay_transport::capabilities::OfferedCapability;
            use oteryn_protocol_oteryn::vip::{CAPABILITY_VIP_V1, COMMAND_TYPE_VIP_CONSENT};
            let selected = SelectedCapabilities::select(
                &[OfferedCapability {
                    id: CAPABILITY_VIP_V1,
                    requires: &[],
                }],
                &[CAPABILITY_VIP_V1],
            )
            .ok_or("select VIP")?;
            assert!(selected.command_selected(COMMAND_TYPE_VIP_CONSENT));
            let admitted = admitted_for_matrix(selected)?;
            let authority = Authority {
                busy_guard_once: std::cell::Cell::new(true),
                lost_vip_ack: true,
                ..Authority::default()
            };
            authority.commands.admit(admitted.game_session_id);
            let (server, mut peer) = tokio::io::duplex(1 << 17);
            let frame = encode_client_command(
                1,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_VIP_CONSENT,
                    payload: &[1],
                },
            )?;
            write_frame(&mut peer, &frame).await?;
            let receive = async {
                let result = read_result(&mut peer).await?;
                tokio::io::AsyncWriteExt::shutdown(&mut peer).await?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(result)
            };
            let (end, reply) = tokio::time::timeout(std::time::Duration::from_secs(4), async {
                tokio::join!(serve_case(server, &authority, admitted, false), receive)
            })
            .await?;
            assert_eq!(authority.unavailable_calls.get(), 1);
            assert_eq!(reply?, None);
            let ConnectionEnd::AdmittedThenDisconnected(lost) = end? else {
                return Err("opaque VIP result did not reconnect".into());
            };
            let reference = crate::foundation::CommandRef::new(
                lost.game_session_id,
                crate::foundation::CommandId::new(1).map_err(|error| format!("{error:?}"))?,
            );
            // Reservation advances the allocator even when execution has no terminal reply.
            assert_eq!(lost.continuity.next_command_id, 2);
            assert!(authority.commands.pending_reconciliation(reference));
            assert!(!authority.commands.resumable(&lost));
            Ok(())
        })
    })?
    .join()
    .map_err(|_| "opaque VIP serve test panicked")?
}
