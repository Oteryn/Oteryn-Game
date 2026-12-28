#[path = "cyclopedia_character/gallery.rs"]
mod gallery;
// PAR-P12 Cyclopedia character tabs on the admitted session owner (capability 199).
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia_character::GENERAL_STATS_CHECKOUT_PROBE;
use oteryn_protocol_oteryn::cyclopedia_character as wire;

macro_rules! authority_methods {
    () => {
        fn cyclopedia_character_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_id: u64,
            _command_type: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Result<Vec<u8>, ()>> {
            async { Err(()) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn cyclopedia_character_command(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            payload: &[u8],
        ) -> Result<Vec<u8>, ()> {
            self.cyclopedia_character_wire(admitted, command_id, command_type, payload)
                .await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn cyclopedia_movement_speed(
        &self,
        admitted: AdmittedSession,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Option<wire::MovementSpeed> {
        let actor = admitted.runtime_actor?;
        let session = admitted.game_session_id;
        let equipment = self.observe_movement_equipment(actor, session).await?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session)?;
        let delta = equipment.observed_delta(&runtime, &states, actor, fence)?;
        let current = super::actor_spell::actor_movement::spell_state_speed(
            &runtime, state, actor, session, self.owner_now().get(), Some(delta), true,
        )?;
        Some(wire::MovementSpeed {
            current,
            base: u16::try_from(state.owned_base_speed()).ok()?,
        })
    }

    pub(super) async fn cyclopedia_character_wire(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> Result<Vec<u8>, ()> {
        self.progression()
            .cyclopedia_character_wire(admitted, command_id, command_type, payload)
            .await
    }
}
