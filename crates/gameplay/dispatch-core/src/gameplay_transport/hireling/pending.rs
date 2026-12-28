//! Core part of `gameplay_transport::hireling::pending`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::npc_command::host::ChannelSpellStates;
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionId;

#[derive(Debug, Clone)]
pub struct PendingLampUse {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: CurrentCharacterItemFence,
    pub command_id: u64,
    pub input: HirelingLampInput,
    pub work: Work,
}

#[derive(Debug, Clone)]
pub enum Work {
    Place(Box<HirelingLampPlacement>),
    AwaitingReceipt,
    ProjectCommitted,
}

impl PendingLampUse {
    pub fn prepared(
        actor: ExactActorRef,
        command: UseCommand,
        plan: HirelingLampPlacement,
    ) -> Option<Self> {
        let fence = command.item_fence?;
        (fence.game_session_id == command.game_session_id
            && plan.item_use.command_id == command.command_id)
            .then_some(Self {
                actor,
                session: command.game_session_id,
                fence,
                command_id: command.command_id,
                input: plan.input,
                work: Work::Place(Box::new(plan)),
            })
    }

    pub fn committed(
        actor: ExactActorRef,
        command: UseCommand,
        input: HirelingLampInput,
    ) -> Option<Self> {
        let fence = command.item_fence?;
        (fence.game_session_id == command.game_session_id).then_some(Self {
            actor,
            session: command.game_session_id,
            fence,
            command_id: command.command_id,
            input,
            work: Work::ProjectCommitted,
        })
    }

    /// The caller has the same lane as native House STEP and takes runtime before states.
    pub fn park(self, states: &mut ChannelSpellStates) -> bool {
        if states.has_pending_spell_commit(self.actor, self.session)
            || !states
                .actors
                .iter()
                .any(|(actor, session, _)| *actor == self.actor && *session == self.session)
            || states.pending_hireling_lamps.try_reserve(1).is_err()
        {
            return false;
        }
        states.pending_hireling_lamps.push(self);
        true
    }

    pub fn command(&self) -> UseCommand {
        UseCommand {
            game_session_id: self.session,
            command_id: self.command_id,
            item_fence: Some(self.fence),
        }
    }
}
