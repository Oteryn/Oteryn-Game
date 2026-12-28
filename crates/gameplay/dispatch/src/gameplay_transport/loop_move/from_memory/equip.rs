//! Equip, unequip and swap of an own item answered from memory (channel memory save design 8.3).
//!
//! The move is planned from what the Character carries and wears in memory, with the rules of the
//! equipment owner. The gear, the list and the effects change under one hold of the Channel, so a
//! step, a swing or a cast sees the gear before the move or after it. The ordinary transaction is
//! written behind the game.
//!
//! A plain item moves here, and an item that runs out by time while it is worn. The clock of such
//! an item starts with the move that puts it on. The move that takes it off saves the last time in
//! its own transaction, and what is left is remembered here until the stored row has it. An item
//! with an imbuement, charges or entries of its own has a clock or a container that the owner
//! settles in the same transaction, and so has an item that burns wherever it is. A talisman or
//! ammunition in the extra slot waits for earlier kills. A move that the owner would refuse is
//! left to it, so it answers in its own words.
//!
//! A hotkey names an item and no place. The copies answer it when its first choice is worn or lies
//! in the main backpack itself, by the same functions as the owner. An item in a carried bag or
//! in the loot pouch, a hand that has to be freed, and a container of the player that takes what
//! the hotkey takes off stay in the stored rows.
use super::*;
use crate::durability::character_equipment::HotkeyPress;
use crate::gameplay_transport::item_move::EquipmentMove;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn equip_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: EquipmentMove,
    ) -> Option<LoopMoveResult> {
        self.movement()
            .equip_carried_from_memory(actor, command, request)
            .await
    }

    pub(in crate::gameplay_transport) async fn press_hotkey_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        press: &HotkeyPress,
    ) -> Option<LoopMoveResult> {
        self.movement()
            .press_hotkey_from_memory(actor, command, press)
            .await
    }
}
