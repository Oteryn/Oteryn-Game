//! The Task Board of `oteryn-gameplay-dispatch-progression` as the other features use it, and what
//! stays here: the bounty talisman of a cast and the entry of the Soulpit.
use std::sync::Arc;

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::task_board::TaskBoardCatalogue;
use host::{AdmittedSession, ComposedFreshAdmission};
use oteryn_protocol_oteryn::task_board as wire;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::task_board::CachedCatalogue;
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::task_board::TaskBoardReply;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::task_board::{
    TASK_BOARD_BEFORE_BIND, TASK_BOARD_LOST_ACK, TASK_BOARD_REVISION_READ_COMMIT_LOSS,
};
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::task_board::{
    decode_action, offered, projection,
};

#[path = "bounty_talisman.rs"]
pub(super) mod bounty_talisman;
#[path = "task_board/host.rs"]
pub(super) mod host;
#[path = "task_board/soulseals.rs"]
pub(crate) mod soulseals;

pub(super) mod quest_entries {
    use super::host::{ComposedFreshAdmission, UseCommand};
    use crate::foundation::ExactActorRef;
    use oteryn_gameplay_dispatch_progression::gameplay_transport::task_board::quest_entries;
    pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_progression::gameplay_transport::task_board::quest_entries::recovery_can_complete;

    pub(in crate::gameplay_transport) async fn after_acceptance(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> bool {
        quest_entries::after_acceptance(&owner.progression(), actor, command).await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn task_board_catalogue(&self) -> Option<TaskBoardCatalogue> {
        self.progression().task_board_catalogue()
    }

    pub(super) fn shared_task_board_catalogue(&self) -> Option<Arc<TaskBoardCatalogue>> {
        self.progression().shared_task_board_catalogue()
    }

    pub(super) async fn task_board_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TaskBoardReply {
        if kind == wire::soulpit::COMMAND_TYPE {
            self.soulseal_wire(admitted, id, payload).await
        } else {
            self.normal_task_board_wire(admitted, id, kind, payload)
                .await
        }
    }

    pub(super) async fn normal_task_board_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TaskBoardReply {
        self.progression()
            .normal_task_board_wire(admitted, id, kind, payload)
            .await
    }

    #[cfg(test)]
    pub(super) async fn credit_task_board_kill(
        &self,
        fence: CurrentCharacterGameplayFence,
        race: &str,
        occurrence: [u8; 16],
    ) -> bool {
        self.progression()
            .credit_task_board_kill(fence, race, occurrence)
            .await
    }

    pub(super) async fn credit_task_board_kill_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        race: &str,
        occurrence: [u8; 16],
    ) -> Result<(), crate::durability::character_progression::CharacterProgressionError> {
        self.progression()
            .credit_task_board_kill_durable(fence, race, occurrence)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn task_board_available(&self) -> bool { false }
        fn task_board_command(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _id:u64, _kind:u32, _payload:&[u8]) -> impl std::future::Future<Output=$crate::gameplay_transport::task_board::TaskBoardReply> {
            async { $crate::gameplay_transport::task_board::TaskBoardReply::Rejected }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn task_board_available(&self) -> bool {
            self.shared_task_board_catalogue().is_some()
        }
        async fn task_board_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> task_board::TaskBoardReply {
            self.task_board_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;
