//! Core part of `gameplay_transport::item_use::drome_cube`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod gate;
pub mod ports;

use crate::durability::item_use::ItemUseFlaskPlan;
use crate::durability::item_use::ItemUseKind;
use crate::durability::item_use::ItemUseRequest;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::connection::UseCommand;
pub use gate::PendingCubeUse;
use oteryn_gameplay_items::drome_cube::reward;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use sha2::Digest;
use sha2::Sha256;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn recover_drome_use(
        &self,
        actor: ExactActorRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        reference: CommandRef,
        wire: &[u8],
        canonical_cube_wire: &[u8],
    ) -> Option<UseDisposition> {
        let command = UseCommand {
            game_session_id: reference.game_session_id(),
            command_id: reference.command_id().get(),
            item_fence: Some(fence),
        };
        let binding = Sha256::digest(canonical_cube_wire).into();
        if self
            .root
            .read_kooldown_aid_receipt(self.character, fence, reference, wire.to_vec())
            .await
            .ok()?
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if let Some(gate) = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
            {
                gate.recover_kooldown_aid(command.command_id, wire);
            }
            return Some(UseDisposition::Committed);
        }
        let receipt = self
            .root
            .read_drome_cube_receipt(self.character, fence, reference, binding)
            .await
            .ok()?;
        let disposition = if receipt.is_some() {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        if self.finish_cube(actor, command, disposition).await
            && let Some(receipt) = receipt
        {
            self.cube_notice(command.game_session_id, receipt.reward_index);
        }
        Some(disposition)
    }

    pub async fn finish_cube(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        disposition: UseDisposition,
    ) -> bool {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        states
            .item_uses
            .gate(&runtime, actor, command.game_session_id)
            .is_some_and(|gate| gate.finish_cube(command.command_id, disposition))
    }

    pub fn cube_notice(&self, session: GameSessionId, index: u8) {
        use crate::content::ReferenceItemField::Known;
        let Some(kind) = reward(index) else { return };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return;
        };
        let Some(revision) = native
            .item_index()
            .and_then(|index| index.revision(kind.production_key()))
        else {
            return;
        };
        if let Some(policy) = native.item_policy(kind.production_key(), revision)
            && let Known(presentation) = &policy.record().semantics.presentation
            && let Known(name) = &presentation.name
        {
            let text = format!("You have received a {name}!");
            if text.len() <= 255 {
                self.states.tutorial_sessions.notice(
                    session,
                    oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(text),
                );
            }
        }
    }
}
