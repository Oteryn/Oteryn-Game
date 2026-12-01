//! The active USE can name one receipt owner for its outstanding reservation.
use super::{CommandId, ExactActorRef, SessionCommands};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::promotion_scroll::PromotionScrollReceiptKey;
use crate::foundation::{CommandRef, GameSessionId};

#[derive(Clone)]
pub(in crate::gameplay_transport) enum UseReceipt {
    Drome,
    CrystalPackage,
    CrystalOutcome(oteryn_protocol_oteryn::world_object::UseDisposition),
    Craft,
    Harvest,
    House,
    Terrain,
    Coin,
    QuestCorpse(std::sync::Arc<str>),
    CorpseReward([u8; 33]),
    SourceBoss(std::sync::Arc<SourceBossUseReceipt>),
    Vintage(std::sync::Arc<crate::durability::world_event::vintage::Handover>),
    PromotionScroll(PromotionScrollReceiptKey),
}

pub(in crate::gameplay_transport) struct SourceBossUseReceipt {
    pub admission: crate::durability::boss_encounter::SourceBossReservation,
    pub published: std::sync::atomic::AtomicBool,
}

pub(in crate::gameplay_transport) struct PendingUseReceipt {
    pub command: CommandRef,
    pub wire: Vec<u8>,
    pub receipt: Option<UseReceipt>,
    unsettled: bool,
}

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport) struct TerrainQuestController {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
}

impl SessionCommands {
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
                            matches!(
                                pending.receipt.as_ref(),
                                Some(UseReceipt::PromotionScroll(_))
                            )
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
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_delivery?;
        if !state.active || pending.command != command.command_id().get() {
            return None;
        }
        // Autowalk dispatches the same reserved USE again after reaching the target.
        if let Some(original) = &state.pending_use {
            return (original.command == command && original.wire == wire).then_some(());
        }
        state.pending_use = Some(PendingUseReceipt {
            command,
            wire: wire.to_vec(),
            receipt: None,
            unsettled: false,
        });
        Some(())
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
        {
            pending.receipt = receipt;
        }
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

    pub(in crate::gameplay_transport) fn mark_use_unsettled(&self, command: CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_use.as_mut()
            && pending.command == command
            && pending.receipt.is_some()
        {
            pending.unsettled = true;
        }
    }

    pub(in crate::gameplay_transport) fn use_unsettled(&self, command: CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        state
                            .pending_use
                            .as_ref()
                            .is_some_and(|pending| pending.command == command && pending.unsettled)
                    })
                })
        })
    }

    pub(in crate::gameplay_transport) fn pending_use_receipt(
        &self,
        session: GameSessionId,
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
        {
            return None;
        }
        Some(Some((pending.command, pending.wire.clone(), receipt)))
    }
}
