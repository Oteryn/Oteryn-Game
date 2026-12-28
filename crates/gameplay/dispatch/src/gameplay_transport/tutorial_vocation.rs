//! Newhaven's first vocation choice, using the existing Character build receipt owner.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::foundation::ExactActorRef;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::tutorial_vocation::newhaven_kit_definitions;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::tutorial_vocation::{
    MISSING_KIT_REVISION, VOCATION_READBACK_PAUSE,
};
use oteryn_protocol_oteryn::tutorial_vocation as wire;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn newhaven_kit_has_room(
        &self,
        actor: ExactActorRef,
        fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
        choice: Option<u8>,
    ) -> Option<()> {
        use crate::durability::item_loop_move::ItemLoopContent;
        use oteryn_gameplay_items::starter_grant::{NewhavenStarterDestination, newhaven_starter_items};
        let backpack = self.root.read_character_backpack(self.character, fence.character_id).await.ok()??;
        if let Some(choice) = choice {
            let native = self.active_generation?.native_gameplay()?;
            let weights = super::item_ref_admission::NativeItemWeights(native);
            let capacity = weights.loop_facts(&backpack.backpack.definition)?.container_capacity?.min(20);
            let equipment = self.worn_equipment(actor, fence.game_session_id).await?;
            let kit = newhaven_starter_items(wire::VOCATIONS[usize::from(choice - 1)])?;
            let needed = kit.iter().filter(|item| match item.destination {
                NewhavenStarterDestination::Quiver => false,
                NewhavenStarterDestination::Equipment(slot) => equipment.items.iter().any(|item| item.slot == slot),
                _ => true,
            }).count();
            if backpack.entries.len() + needed > capacity as usize {
                return None;
            }
        }
        Some(())
    }

    pub(super) async fn tutorial_vocation_wire(
        &self,
        admitted: AdmittedSession,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.progression()
            .tutorial_vocation_wire(admitted, payload)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn tutorial_vocation_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn tutorial_vocation_command(
            &self,
            admitted: connection::AdmittedSession,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.tutorial_vocation_wire(admitted, payload).await
        }
    };
}
pub(super) use composed_methods;
