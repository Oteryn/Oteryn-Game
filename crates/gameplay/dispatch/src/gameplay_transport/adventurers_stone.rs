//! Carried Adventurer's Stone admission and its paired Guild return.
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::MovementPositionSnapshot;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::adventurers_stone::StoneMove;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::adventurers_stone::report_stone_move;

// Pinned donor doNotTeleport, lines 48-58, with only temple admission enabled.

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn refuse_stone(&self, session: GameSessionId) -> UseDisposition {
        self.quests().refuse_stone(session)
    }

    pub(super) async fn use_adventurers_stone(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> Result<UseDisposition, UseDisposition> {
        self.quests()
            .use_adventurers_stone(actor, command, fence, item)
            .await
    }

    pub(super) async fn commit_stone_move(
        &self,
        map: &crate::map::boot::BundleMap,
        movement: StoneMove,
    ) -> Option<MovementPositionSnapshot> {
        self.quests().commit_stone_move(map, movement).await
    }

    pub(super) async fn resume_guild_stone_move(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.quests().resume_guild_stone_move(actor, session).await
    }
}
