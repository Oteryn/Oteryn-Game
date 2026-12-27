//! Core part of `gameplay_transport::composed_admission::death`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::BundleCollisionIndexExt;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// The identity of the lethal delta. The runtime minted it with the lethal hit, and the
    /// settlement that follows commits its receipt under the same occurrence. A session without
    /// a progression binding cannot commit a death, so its delta has none.
    pub async fn lethal_vitals_occurrence(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        death: actor_spell::PlayerDeath,
    ) -> Option<[u8; 16]> {
        let mut occurrence = *death.occurrence.as_bytes();
        if self.runtime.lock().await.is_tibiadrome(actor) {
            // Changing only the version preserves uniqueness within the Drome,
            // and the receipt type accepts only UUIDv7.
            occurrence[6] = 0x80 | (occurrence[6] & 0x0f);
            return Some(occurrence);
        }
        self.progression_binding(session).map(|_| occurrence)
    }

    /// DEATH-2b: place the admitted actor for its pending respawn, in one Channel owner turn: at
    /// the recorded cell if it is an admissible free cell, else by the CHAR-POSITION-0 §3.3
    /// fallback (`ChannelRuntimeV1::place_admitted_respawn`). `false` only when the actor cannot
    /// be placed at all, and then nothing moves.
    pub async fn place_admitted_respawn(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
        recorded: &[u8],
    ) -> bool {
        let mut runtime = self.runtime.lock().await;
        let pinned_digest = runtime.content_pin().server_artifact_digest();
        let door = self.door.lock().await;
        runtime
            .place_admitted_respawn(actor, session, respawn_cell(recorded), |cell| {
                respawn_cell_admissible(
                    self.movement_cells().index(),
                    self.movement_cells().scope(),
                    self.world_id,
                    pinned_digest,
                    door.blocking_cells(),
                    cell,
                )
            })
            .is_ok()
    }
}
