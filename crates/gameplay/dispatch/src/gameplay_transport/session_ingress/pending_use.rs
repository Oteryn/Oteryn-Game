//! One outstanding reservation can name its durable receipt owner.
use super::{CommandId, ExactActorRef, SessionCommands};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::promotion_scroll::PromotionScrollReceiptKey;
use crate::foundation::{CommandRef, GameSessionId};

#[derive(Clone)]
pub(in crate::gameplay_transport) enum UseReceipt {
    BankTalk,
    NpcCoinExchange(CurrentCharacterItemFence),
    Coin,
    Consumable(std::sync::Arc<super::super::item_use::RetainedConsumable>),
    ConsumeTransform(Vec<u8>),
    Catalyst(crate::durability::character_proficiency::ProficiencyOccurrence),
    Craft,
    CrystalPackage,
    CrystalOutcome(oteryn_protocol_oteryn::world_object::UseDisposition),
    Dispenser(Vec<u8>),
    Drome,
    Forge(CurrentCharacterItemFence),
    FieldRemoval {
        tool: [u8; 16],
        binding: [u8; 32],
    },
    Harvest,
    House,
    HouseDestroy(std::sync::Arc<crate::durability::house_furniture_destroy::HouseDestroyCommand>),
    HouseCommand(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::use_receipt_recovery::HouseCommandReceipt>,
    ),
    HousePodiumSet(CurrentCharacterItemFence),
    HouseTransfer {
        fence: CurrentCharacterItemFence,
        transition: u64,
        transfer: [u8; 16],
    },
    Imbuement {
        binding: [u8; 32],
    },
    ImbuementItem {
        binding: [u8; 32],
    },
    ItemMutation(std::sync::Arc<ItemMutationReceipt>),
    MiningPick {
        binding: [u8; 32],
    },
    MagicConverter {
        transaction: [u8; 16],
        converter: [u8; 16],
    },
    Mail(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::mail::Receipt>,
    ),
    MountTaming(std::sync::Arc<super::super::mount_taming::Receipt>),
    NpcTrade(
        oteryn_protocol_oteryn::npc_service::NpcTradeIntent,
        super::super::npc_trade_command::Mode,
    ),
    PackedNpcTrade,
    PartyHunt {
        fence: CurrentCharacterItemFence,
        binding: [u8; 32],
    },
    Planting(Vec<u8>),
    Prey(CurrentCharacterItemFence),
    PromotionScroll(PromotionScrollReceiptKey),
    HouseGuildCommand(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::use_receipt_recovery::HouseGuildCommandReceipt>,
    ),
    QuickLoot {
        command_type: u32,
    },
    QuestDoor(
        CurrentCharacterItemFence,
        std::sync::Arc<super::super::quest_door_uses::Receipt>,
    ),
    Fishing(std::sync::Arc<super::super::item_craft::FishingTry>),
    RewardBag([u8; 16]),
    RewardMint,
    Skinning(Vec<u8>),
    StoreClaim(
        CurrentCharacterItemFence,
        super::super::store::claim::Recovery,
    ),
    StorePurchase(
        CurrentCharacterItemFence,
        super::super::store::purchase_recovery::Recovery,
    ),
    TaskBoard,
    Terrain,
    TimedItem {
        transaction: [u8; 16],
        binding: [u8; 32],
        reply: TimedReply,
    },
}

impl UseReceipt {
    fn owns_targeted_item_use(&self) -> bool {
        matches!(
            self,
            Self::HouseDestroy(_) | Self::Imbuement { .. } | Self::ImbuementItem { .. }
        )
    }
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) enum RotationReply {
    WorldUse,
    Generic,
    House,
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) enum TimedReply {
    NativeUse,
    Standalone,
}

pub(in crate::gameplay_transport) enum ItemMutationReceipt {
    Move,
    RopePull,
    /// The original House move parked before its writer ran.
    UnissuedMove,
    MapPickup {
        mint: crate::durability::map_item_mint::MapItemMintRequest,
        reply: MapPickupReply,
    },
    HouseMove(crate::durability::consume_transform::HouseReceiptContext),
    HouseWrap {
        house: crate::durability::house_scope_handoff::HouseId,
        fence: CurrentCharacterItemFence,
        request: oteryn_protocol_oteryn::house_wrap::Request,
    },
    MailboxPost {
        item: [u8; 16],
        mailbox: u64,
    },
    ChannelRotation {
        map: bool,
        intent: Vec<u8>,
        reply: RotationReply,
    },
    HouseItemRotation {
        house: crate::durability::house_scope_handoff::HouseId,
        request: crate::durability::consume_transform::ConsumeTransformRequest,
        reply: RotationReply,
    },
    HouseBaseDecoration {
        house: crate::durability::house_scope_handoff::HouseId,
        bundle: [u8; 32],
        intent: Vec<u8>,
        reply: RotationReply,
    },
    InboxWithdrawal([u8; 16]),
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) enum MapPickupReply {
    ItemMove,
    ItemUse,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ItemMoveIdentity {
    command_type: u32,
    fence: Option<CurrentCharacterItemFence>,
}

pub(in crate::gameplay_transport) struct PendingUseReceipt {
    pub command: CommandRef,
    pub wire: Vec<u8>,
    pub receipt: Option<UseReceipt>,
    pub awaiting_receipt: bool,
    item_move: Option<ItemMoveIdentity>,
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) struct TerrainQuestController {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
}

impl SessionCommands {
    pub(in crate::gameplay_transport) fn active_use_receipt_bound(
        &self,
        command: CommandRef,
    ) -> Option<bool> {
        let commands = self.0.lock().ok()?;
        let entry = commands.get(&command.game_session_id())?;
        let state = entry.lock().ok()?;
        Some(
            state.active
                && state.ingress.outstanding() == 1
                && state
                    .pending_delivery
                    .is_some_and(|pending| pending.command == command.command_id().get())
                && state.pending_use.as_ref().is_some_and(|pending| {
                    pending.command == command
                        && matches!(pending.receipt, Some(UseReceipt::Imbuement { .. }))
                }),
        )
    }

    pub(in crate::gameplay_transport) fn condition_potion_use_pending(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands.get(&session).is_some_and(|entry| {
                entry.lock().is_ok_and(|state| {
                    state.pending_delivery.is_some_and(|pending| pending.proven_native.is_none())
                        && state.pending_use.as_ref().is_some_and(|pending| {
                        matches!(&pending.receipt, Some(UseReceipt::Consumable(retained))
                            if matches!(retained.receipt, super::super::item_use::ConsumableReceipt::ConditionPotion))
                    })
                })
            })
        })
    }

    pub(in crate::gameplay_transport) fn promotion_scroll_use_pending(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands.get(&session).is_some_and(|entry| {
                entry.lock().is_ok_and(|state| {
                    state.active
                        && state
                            .pending_delivery
                            .is_some_and(|pending| pending.proven_native.is_none())
                        && state.pending_use.as_ref().is_some_and(|pending| {
                            matches!(pending.receipt, Some(UseReceipt::PromotionScroll(_)))
                        })
                })
            })
        })
    }

    pub(in crate::gameplay_transport) fn recovered_terrain_quest(
        &self,
        session: GameSessionId,
    ) -> Option<CommandId> {
        let commands = self.0.lock().ok()?;
        commands
            .get(&session)?
            .lock()
            .ok()?
            .recovered_terrain_quests
            .first()
            .copied()
    }

    pub(in crate::gameplay_transport) fn set_terrain_quest_controller(
        &self,
        controller: TerrainQuestController,
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&controller.fence.game_session_id)
            && let Ok(mut state) = entry.lock()
            && !state.recovered_terrain_quests.is_empty()
            && state.terrain_quest_controller.is_none_or(|old| {
                old.fence.connection_generation <= controller.fence.connection_generation
            })
        {
            state.terrain_quest_controller = Some(controller);
        }
    }

    pub(in crate::gameplay_transport) fn terrain_quest_controller(
        &self,
        session: GameSessionId,
    ) -> Option<TerrainQuestController> {
        let commands = self.0.lock().ok()?;
        commands
            .get(&session)?
            .lock()
            .ok()?
            .terrain_quest_controller
    }

    pub(in crate::gameplay_transport) fn clear_recovered_terrain_quest(&self, command: CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
        {
            state.recovered_terrain_quests.remove(&command.command_id());
            if state.recovered_terrain_quests.is_empty() {
                state.terrain_quest_controller = None;
            }
        }
    }

    pub(in crate::gameplay_transport) fn remember_use_wire(
        &self,
        command: CommandRef,
        wire: &[u8],
    ) -> Option<()> {
        self.bind_use(command, wire, None, None)
    }

    pub(in crate::gameplay_transport) fn bind_use_receipt(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: UseReceipt,
    ) -> Option<()> {
        self.bind_use(command, wire, Some(receipt), None)
    }

    /// Bind the original wire and a recovery owner together before an item writer can run.
    pub(in crate::gameplay_transport) fn bind_item_move(
        &self,
        admitted: &super::AdmittedSession,
        view: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Option<()> {
        self.bind_use(
            CommandRef::new(
                admitted.game_session_id,
                CommandId::new(view.command_id).ok()?,
            ),
            view.payload,
            None,
            Some(ItemMoveIdentity {
                command_type: view.command_type,
                fence: admitted.item_fence,
            }),
        )
    }

    fn bind_use(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: Option<UseReceipt>,
        item_move: Option<ItemMoveIdentity>,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_delivery?;
        if !state.active || pending.command != command.command_id().get() {
            return None;
        }
        // Autowalk dispatches the same reserved command again after reaching the target.
        if let Some(original) = state.pending_use.as_mut() {
            if original.command != command
                || original.wire != wire
                || original.item_move != item_move
            {
                return None;
            }
            // The transport remembers the wire before dispatch. The selected mechanic
            // subsequently installs (and may refine) the durable recovery owner.
            if receipt.is_some()
                && !original
                    .receipt
                    .as_ref()
                    .is_some_and(UseReceipt::owns_targeted_item_use)
            {
                original.receipt = receipt;
            }
            return Some(());
        }
        state.pending_use = Some(PendingUseReceipt {
            command,
            wire: wire.to_vec(),
            receipt: receipt.or_else(|| {
                item_move.map(|_| {
                    UseReceipt::ItemMutation(std::sync::Arc::new(ItemMutationReceipt::Move))
                })
            }),
            awaiting_receipt: false,
            item_move,
        });
        Some(())
    }

    pub(in crate::gameplay_transport) fn store_purchase_owner(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
    ) -> Option<super::super::store::purchase_recovery::Recovery> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_use.as_ref()?;
        let Some(UseReceipt::StorePurchase(original, recovery)) = &pending.receipt else {
            return None;
        };
        (*original == fence && recovery.matches(command, fence, command_type, wire))
            .then(|| recovery.clone())
    }

    /// A parked Store command keeps the first receipt owner and its issuance facts.
    pub(in crate::gameplay_transport) fn bind_store_purchase(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        wire: &[u8],
        create: impl FnOnce() -> super::super::store::purchase_recovery::Recovery,
    ) -> Option<super::super::store::purchase_recovery::Recovery> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        if !state.active || state.pending_delivery?.command != command.command_id().get() {
            return None;
        }
        let pending = state.pending_use.get_or_insert_with(|| PendingUseReceipt {
            command,
            wire: wire.to_vec(),
            receipt: None,
            awaiting_receipt: false,
            item_move: None,
        });
        if pending.command != command || pending.wire != wire || pending.item_move.is_some() {
            return None;
        }
        match &pending.receipt {
            Some(UseReceipt::StorePurchase(original, owner))
                if *original == fence && owner.matches(command, fence, command_type, wire) =>
            {
                Some(owner.clone())
            }
            None => {
                let owner = create();
                if !owner.matches(command, fence, command_type, wire) {
                    return None;
                }
                pending.receipt = Some(UseReceipt::StorePurchase(fence, owner.clone()));
                Some(owner)
            }
            _ => None,
        }
    }

    /// A refused writer checkout leaves the exact shrine attempt unissued.
    pub(in crate::gameplay_transport) fn clear_unissued_imbuement(
        &self,
        command: CommandRef,
        binding: [u8; 32],
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
            && !pending.awaiting_receipt
            && matches!(pending.receipt.as_ref(), Some(UseReceipt::Imbuement { binding: retained }) if *retained == binding)
        {
            pending.receipt = None;
        }
    }

    pub(in crate::gameplay_transport) fn set_use_receipt(
        &self,
        command: CommandRef,
        receipt: Option<UseReceipt>,
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
            && !pending
                .receipt
                .as_ref()
                .is_some_and(UseReceipt::owns_targeted_item_use)
        {
            pending.receipt = receipt;
        }
    }

    pub(in crate::gameplay_transport) fn wait_for_use_receipt(&self, command: CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
        {
            pending.awaiting_receipt = true;
        }
    }

    pub(in crate::gameplay_transport) fn awaiting_use_receipt(&self, command: CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        state.pending_use.as_ref().is_some_and(|pending| {
                            if pending.command != command {
                                return false;
                            }
                            #[cfg(test)]
                            eprintln!(
                                "[DBG-STGPG] awaiting_use_receipt receipt={:?} awaiting={} delivery={:?}",
                                pending.receipt.as_ref().map(std::mem::discriminant),
                                pending.awaiting_receipt,
                                state.pending_delivery.map(|d| d.proven_native.is_some()),
                            );
                            match &pending.receipt {
                                Some(
                                    UseReceipt::Consumable(_)
                                    | UseReceipt::ConsumeTransform(_)
                                    | UseReceipt::RewardMint
                                    | UseReceipt::ImbuementItem { .. },
                                ) => state
                                    .pending_delivery
                                    .is_some_and(|delivery| delivery.proven_native.is_none()),
                                _ => pending.awaiting_receipt,
                            }
                        })
                    })
                })
        })
    }

    pub(in crate::gameplay_transport) fn crystal_use_pending(
        &self,
        session: GameSessionId,
    ) -> bool {
        let Ok(commands) = self.0.lock() else {
            return true;
        };
        commands.get(&session).is_some_and(|entry| {
            entry.lock().map_or(true, |state| {
                state.pending_use.as_ref().is_some_and(|pending| {
                    matches!(pending.receipt, Some(UseReceipt::CrystalPackage))
                })
            })
        })
    }

    pub(in crate::gameplay_transport) fn targeted_item_use_pending(
        &self,
        session: GameSessionId,
    ) -> bool {
        let Ok(commands) = self.0.lock() else {
            return true;
        };
        commands.get(&session).is_some_and(|entry| {
            entry.lock().map_or(true, |state| {
                state.pending_use.as_ref().is_some_and(|pending| {
                    pending
                        .receipt
                        .as_ref()
                        .is_some_and(UseReceipt::owns_targeted_item_use)
                })
            })
        })
    }

    pub(in crate::gameplay_transport) fn pending_use_receipt(
        &self,
        session: GameSessionId,
        original_fence: Option<CurrentCharacterItemFence>,
    ) -> Option<Option<(CommandRef, Vec<u8>, UseReceipt)>> {
        let commands = self.0.lock().ok()?;
        let Some(entry) = commands.get(&session) else {
            return Some(None);
        };
        let state = entry.lock().ok()?;
        let Some(pending) = &state.pending_use else {
            return Some(None);
        };
        let Some(receipt) = pending.receipt.clone() else {
            return Some(None);
        };
        let id = CommandId::new(state.pending_delivery?.command).ok()?;
        if state.active
            || state.ingress.outstanding() != 1
            || pending.command != CommandRef::new(session, id)
            || pending.item_move.is_some_and(|item_move| {
                original_fence.is_none() || item_move.fence != original_fence
            })
        {
            return None;
        }
        Some(Some((pending.command, pending.wire.clone(), receipt)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, WorldId};
    use crate::gameplay_transport::connection::{FirstEntryOutcome, SessionContinuity};
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};

    fn id(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    fn session() -> Result<super::super::AdmittedSession, Box<dyn std::error::Error>> {
        Ok(super::super::AdmittedSession {
            game_session_id: GameSessionId::decode(&id(1))?,
            world_id: WorldId::decode(&id(2))?,
            channel_id: ChannelId::decode(&id(3))?,
            runtime_actor: None,
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        })
    }

    fn pending() -> Result<
        (
            SessionCommands,
            super::super::AdmittedSession,
            SessionCommandStream,
        ),
        Box<dyn std::error::Error>,
    > {
        let owner = SessionCommands::default();
        let admitted = session()?;
        let mut stream = SessionCommandStream::open(Some(&owner), &admitted).ok_or("open")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        Ok((owner, admitted, stream))
    }

    fn retained_receipt(
        owner: &SessionCommands,
        admitted: super::super::AdmittedSession,
    ) -> Option<(CommandRef, Vec<u8>, UseReceipt)> {
        owner
            .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
            .flatten()
    }

    #[test]
    fn remember_then_bind_assigns_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((retained, payload, UseReceipt::TaskBoard))
                if retained == command && payload == wire
        ));
        Ok(())
    }

    #[test]
    fn matching_wire_replaces_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::CrystalPackage),
            Some(())
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((_, _, UseReceipt::CrystalPackage))
        ));
        Ok(())
    }

    #[test]
    fn declining_probe_does_not_drop_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        assert_eq!(owner.bind_use(command, &wire, None, None), Some(()));
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((_, _, UseReceipt::TaskBoard))
        ));
        Ok(())
    }

    #[test]
    fn mismatched_wire_is_refused_without_changing_owner() -> Result<(), Box<dyn std::error::Error>>
    {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::TaskBoard),
            Some(())
        );
        assert_eq!(
            owner.bind_use_receipt(command, &[3, 8], UseReceipt::CrystalPackage),
            None
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((_, payload, UseReceipt::TaskBoard)) if payload == wire
        ));
        Ok(())
    }

    #[test]
    fn direct_timed_bind_retains_wire_and_owner() -> Result<(), Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [3, 7];
        let transaction = [4; 16];
        let binding = [5; 32];
        assert_eq!(
            owner.bind_use_receipt(
                command,
                &wire,
                UseReceipt::TimedItem {
                    transaction,
                    binding,
                    reply: TimedReply::Standalone,
                },
            ),
            Some(())
        );
        drop(stream);
        assert!(matches!(
            retained_receipt(&owner, admitted),
            Some((retained, payload, UseReceipt::TimedItem {
                transaction: retained_transaction,
                binding: retained_binding,
                reply: TimedReply::Standalone,
            })) if retained == command && payload == wire
                && retained_transaction == transaction && retained_binding == binding
        ));
        Ok(())
    }

    #[test]
    fn canonical_use_owners_wait_only_until_a_definitive_result()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_protocol_oteryn::world_object::UseDisposition as D;
        for receipt in [
            UseReceipt::ConsumeTransform(vec![1, 2, 3]),
            UseReceipt::ImbuementItem { binding: [4; 32] },
        ] {
            for disposition in [
                D::Committed,
                D::StaleState,
                D::Occupied,
                D::Rejected,
                D::NotPossible,
            ] {
                let (owner, admitted, _stream) = pending()?;
                let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
                assert_eq!(
                    owner.bind_use_receipt(command, &[1, 2, 3], receipt.clone()),
                    Some(())
                );
                assert!(owner.awaiting_use_receipt(command));
                owner.wait_for_use_receipt(command);
                assert_eq!(owner.complete_item_use(command, disposition), Some(()));
                assert!(!owner.awaiting_use_receipt(command));
            }
        }
        Ok(())
    }

    fn t1_drive_targeted_use_then_craft_fallback(
        receipt: UseReceipt,
    ) -> Result<UseReceipt, Box<dyn std::error::Error>> {
        let (owner, admitted, stream) = pending()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
        let wire = [0x55, 0x53, 0x45];

        // This is the same ingress sequence driven by USE routing: retain the real wire,
        // let the selected writer claim it, then let mining delegate to craft after the
        // writer's post-COMMIT acknowledgement disappears.
        assert_eq!(owner.remember_use_wire(command, &wire), Some(()));
        assert_eq!(owner.bind_use_receipt(command, &wire, receipt), Some(()));
        assert_eq!(
            owner.bind_use_receipt(command, &wire, UseReceipt::Craft),
            Some(())
        );
        drop(stream);

        owner
            .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
            .flatten()
            .map(|(_, retained, receipt)| {
                assert_eq!(retained, wire);
                receipt
            })
            .ok_or_else(|| "targeted USE owner was terminalized by craft fallback".into())
    }

    #[test]
    fn t1_filled_scroll_apply_use_keeps_imbuement_item_owner_through_craft_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::ImbuementItem {
                binding: [0x41; 32]
            })?,
            UseReceipt::ImbuementItem { binding } if binding == [0x41; 32]
        ));
        Ok(())
    }

    #[test]
    fn t1_etcher_use_keeps_imbuement_item_owner_through_craft_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::ImbuementItem {
                binding: [0x45; 32]
            })?,
            UseReceipt::ImbuementItem { binding } if binding == [0x45; 32]
        ));
        Ok(())
    }

    #[test]
    fn t1_named_house_destroy_use_keeps_house_owner_through_craft_fallback()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::durability::house_furniture_destroy::HouseDestroyCommand;
        use crate::durability::house_scope_handoff::HouseId;
        use crate::durability::item_mint::TypedDefinitionRef;

        let admitted = session()?;
        let definition = |item| TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{item}"),
            revision_ref: "definition-r1".into(),
        };
        let input = HouseDestroyCommand {
            house: HouseId::new(admitted.world_id, "oteryn:content.house.t1_named")
                .ok_or("named house")?,
            command: 1,
            game_session_id: admitted.game_session_id,
            source: [2; 16],
            source_definition: definition(2295),
            target: [3; 16],
            target_definition: definition(2295),
            expected_revision: 1,
            expected_acl_revision: 1,
            roll: 1,
            attack: 40,
            expected_success: true,
            remains: definition(4996),
            decay_target: definition(4995),
            duration_ms: 300_000,
        };
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::HouseDestroy(
                std::sync::Arc::new(input)
            ))?,
            UseReceipt::HouseDestroy(retained)
                if retained.source_definition.production_key == "oteryn:item.tibia.i2295"
        ));
        Ok(())
    }

    #[test]
    fn t1_craft_fallback_cannot_overwrite_targeted_use_owner()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            t1_drive_targeted_use_then_craft_fallback(UseReceipt::Imbuement {
                binding: [0x43; 32]
            })?,
            UseReceipt::Imbuement { binding } if binding == [0x43; 32]
        ));
        Ok(())
    }
}
