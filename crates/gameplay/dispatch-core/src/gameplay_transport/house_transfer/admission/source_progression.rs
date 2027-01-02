//! Core part of `gameplay_transport::house_transfer::admission::source_progression`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod recovery;

use super::super::super::house_query::host::AdmissionRefusal;
use super::super::super::house_query::host::AdmissionRetryBudget;
use super::super::super::house_query::host::AdmittedSession;
use super::super::super::house_query::host::RECONCILE_ATTEMPTS;
use super::super::super::house_query::host::RECONCILE_BACKOFF;
use super::super::super::house_query::host::SessionProgressionBinding;
use super::super::super::house_query::host::character_progression_binding;
use super::super::super::house_query::host::item_fence_of;
use super::super::super::house_query::host::operator_event;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::foundation::GameSessionState;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    /// Called only after the parent proves the real committed destination ack.
    /// These maps contain projection data, never session, lease or write grants.
    /// Lock all owners before moving anything; an unknown lock leaves them intact.
    pub fn move_house_source_progression(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> Result<(), AdmissionRefusal> {
        if source == destination {
            return Err(AdmissionRefusal::Rejected);
        }
        let mut progression = self
            .states
            .progression_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut quests = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut wheel = self
            .states
            .wheel_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut atelier = self
            .states
            .atelier_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut proficiencies = self
            .states
            .proficiencies
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        // An already moved source is idempotent. Never overwrite another
        // destination's independently installed data with an old source copy.
        if (progression.contains_key(&source) && progression.contains_key(&destination))
            || (quests.contains_key(&source) && quests.contains_key(&destination))
            || (wheel.contains_key(&source) && wheel.contains_key(&destination))
            || (atelier.contains_key(&source) && atelier.contains_key(&destination))
            || (proficiencies.contains_key(&source) && proficiencies.contains_key(&destination))
            || proficiencies
                .get(&source)
                .is_some_and(|state| state.checkpoint.is_some())
        {
            return Err(AdmissionRefusal::Unavailable);
        }
        if let Some(data) = progression.remove(&source) {
            progression.insert(destination, data);
        }
        if let Some(data) = quests.remove(&source) {
            quests.insert(destination, data);
        }
        if let Some(data) = wheel.remove(&source) {
            wheel.insert(destination, data);
        }
        if let Some(data) = atelier.remove(&source) {
            atelier.insert(destination, data);
        }
        if let Some(data) = proficiencies.remove(&source) {
            proficiencies.insert(destination, data);
        }
        Ok(())
    }

    /// The recovery caller proves the immutable handoff source and has already
    /// installed the current destination observations. Retire only data left by
    /// a surviving process; the old command namespace has its own owner.
    pub fn cleanup_house_source_progression(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> Result<(), AdmissionRefusal> {
        if source == destination {
            return Err(AdmissionRefusal::Rejected);
        }
        let mut progression = self
            .states
            .progression_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut quests = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut wheel = self
            .states
            .wheel_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut atelier = self
            .states
            .atelier_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let mut proficiencies = self
            .states
            .proficiencies
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        if proficiencies
            .get(&source)
            .is_some_and(|state| state.checkpoint.is_some())
        {
            return Err(AdmissionRefusal::Unavailable);
        }
        progression.remove(&source);
        quests.remove(&source);
        wheel.remove(&source);
        atelier.remove(&source);
        proficiencies.remove(&source);
        Ok(())
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// The same progression owner as ordinary admission, before any other source
    /// participant advances the root. first_entry carries no authority here.
    pub async fn bind_house_source_progression(
        &self,
        source: &AdmittedSession,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), AdmissionRefusal> {
        budget.retry_unavailable(async || {
            current_source(self, source).await?;
            let Some(content) = self.active_generation.and_then(|active| active.progression()) else {
                return Ok(());
            };
            let binding = Box::pin(character_progression_binding::bind_character_progression(
                character_progression_binding::ProgressionDurable {
                    root: self.root, character: self.character, holder: self.holder,
                },
                |profile, ruleset, revision| content.policy_for(profile, ruleset, revision).ok(),
                || self.current_quest_fence(source.game_session_id),
                character_progression_binding::ProgressionRounds {
                    attempts: RECONCILE_ATTEMPTS, backoff: RECONCILE_BACKOFF,
                },
            )).await;
            match binding {
                character_progression_binding::ProgressionBinding::Bound(policy) => {
                    let binding = std::sync::Arc::new(SessionProgressionBinding::from_content(*policy));
                    self.states.progression_sessions.lock().map_err(|_| AdmissionRefusal::Unavailable)?
                        .insert(source.game_session_id, binding);
                    Ok(())
                }
                character_progression_binding::ProgressionBinding::Unbound(unbound) => {
                    operator_event(&format!("progression_unbound reason={}", unbound.reason()));
                    if unbound == character_progression_binding::ProgressionUnbound::InitializationUnavailable {
                        Err(AdmissionRefusal::Unavailable)
                    } else {
                        // Preserve ordinary admission's explicit unbound policy.
                        Ok(())
                    }
                }
            }
        }).await
    }
}

/// This is an independently current pre-handoff session, not a forged
/// AdmittedSession.first_entry status. Every native writer repeats its own fence.
pub async fn current_source(
    owner: &AdmissionOwners<'_, '_, '_>,
    source: &AdmittedSession,
) -> Result<(), AdmissionRefusal> {
    let fence = source.item_fence.ok_or(AdmissionRefusal::Unavailable)?;
    let controller = source.controller.ok_or(AdmissionRefusal::Unavailable)?;
    if source.world_id != owner.world_id
        || source.channel_id != owner.channel_id
        || fence.game_session_id != source.game_session_id
        || fence.runtime_scope != RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id)
    {
        return Err(AdmissionRefusal::Rejected);
    }
    let (current, _) = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session_at(source.game_session_id)
        .await
        .map_err(|_| AdmissionRefusal::Unavailable)?;
    if current.session_state() != GameSessionState::Active
        || current.current_transport() != Some(controller.transport)
        || item_fence_of(current) != Some(fence)
    {
        return Err(AdmissionRefusal::Rejected);
    }
    Ok(())
}
