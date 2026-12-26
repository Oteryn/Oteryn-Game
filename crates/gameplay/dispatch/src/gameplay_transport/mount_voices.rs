//! Crystal main@201189f871d23597b82caf88fd611454a2ddefb8:
//! data/scripts/creaturescripts/player/mount_sounds.lua:1-1185 (voices),1188-1211 (8s, 51%, mounted players).
//! Mount voices are speech, not sound-effect ids. Use the existing bounded local chat route.
//! Same-floor viewport delivery: src/game/game.cpp:6957-6969.
use super::host::{AdmittedSession, ComposedFreshAdmission};
use sha2::{Digest, Sha256};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn emit_mount_voice(&self, admitted: AdmittedSession) {
        let Some(actor) = admitted.runtime_actor else {
            return;
        };
        if admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1)
            && !self
                .runtime
                .lock()
                .await
                .actor_motion(actor)
                .is_some_and(|motion| motion.2 != 0)
        {
            return;
        }
        let now = self.owner_now().get();
        if !self
            .states
            .chat
            .mount_voice_due(admitted.game_session_id, now)
        {
            return;
        }
        // oteryn-choice: optional appearance enrichment has a short deadline so a
        // blocked database read cannot hold the connection's movement/combat cadence.
        let Ok(Some(look)) = tokio::time::timeout(
            std::time::Duration::from_millis(100),
            self.current_mount(actor, admitted.game_session_id),
        )
        .await
        else {
            return;
        };
        // oteryn-choice: a session/bucket draw replaces Lua's process-global random stream.
        let digest = Sha256::new()
            .chain_update(admitted.game_session_id.as_bytes())
            .chain_update((now / 8_000_000).to_le_bytes())
            .finalize();
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&digest[..8]);
        let runtime = self.runtime.lock().await;
        self.states.chat.mount_voice(
            &runtime,
            actor,
            admitted.game_session_id,
            look,
            now,
            u64::from_le_bytes(bytes),
        );
    }
}
