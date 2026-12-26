//! Core part of `gameplay_transport::monk_save`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::domain::CharacterId;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::GameSessionState;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_simulation_determinism::SemanticTimeMicros;

impl AdmissionOwners<'_, '_, '_> {
    /// The durable monk values a new runtime actor of `character_id` loads (§8.2). `None` when
    /// they cannot be read or are corrupt: the actor then fails closed.
    pub async fn load_monk_state(&self, character_id: CharacterId) -> Option<(u8, u64)> {
        let state = self
            .root
            .read_character_monk_state(self.character, character_id)
            .await
            .ok()?;
        Some((state.harmony(), state.serene_forced_remaining_micros()))
    }
}

pub fn owner_time(
    origin: std::time::Instant,
    #[cfg(any(test, feature = "test-support"))] test_owner_time: &std::sync::atomic::AtomicU64,
) -> SemanticTimeMicros {
    #[cfg(any(test, feature = "test-support"))]
    {
        let fixed = test_owner_time.load(std::sync::atomic::Ordering::Relaxed);
        if fixed != 0 {
            return SemanticTimeMicros::from_micros(fixed - 1);
        }
    }
    let elapsed = origin.elapsed();
    #[cfg(feature = "qualification-clock")]
    let elapsed = elapsed.saturating_add(std::time::Duration::from_millis(
        crate::world_clock::qualification_offset_ms(),
    ));
    SemanticTimeMicros::from_micros(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX))
}

impl AdmissionOwners<'_, '_, '_> {
    /// The owner time of the Channel runtime (spell cast §2): process-local and monotonic.
    pub fn owner_now(&self) -> SemanticTimeMicros {
        owner_time(
            self.clock_origin,
            #[cfg(any(test, feature = "test-support"))]
            &self.states.test_owner_time,
        )
    }

    /// Whether `actor` of `session` holds monk state now (a cheap in-memory read).
    pub async fn is_monk(&self, session: GameSessionId, actor: ExactActorRef) -> bool {
        let runtime = self.runtime.lock().await;
        self.states
            .spell_states
            .lock()
            .await
            .monk_save_values(&runtime, actor, session, self.owner_now())
            .is_some()
    }

    /// The gameplay fence of the session that owns the actor, from current durable reads. Its
    /// expected revision is replaced by the revision slot's cursor at commit.
    /// `Ok(None)` when that session is terminal; `Err` when a read failed.
    pub async fn current_monk_fence(
        &self,
        session_id: GameSessionId,
    ) -> Result<Option<CurrentCharacterGameplayFence>, ()> {
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let (session, _) = store.current_session_at(session_id).await.map_err(|_| ())?;
        if session.session_state() == GameSessionState::Terminal {
            return Ok(None);
        }
        let character_id =
            CharacterId::from_bytes(*session.commit().character_id().as_bytes()).map_err(|_| ())?;
        let record = self
            .root
            .read_current_character(self.character, character_id)
            .await
            .map_err(|_| ())?;
        Ok(Some(CurrentCharacterGameplayFence {
            character_id,
            game_session_id: session_id,
            connection_generation: session.current_connection_generation(),
            character_lease_generation: session.current_character_lease().generation(),
            runtime_scope: session.current_runtime_scope(),
            scope_ownership_generation: session.current_scope_generation(),
            expected_character_revision: record.revision,
        }))
    }
}
