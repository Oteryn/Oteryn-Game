//! Fresh House admission initializes Character data under its genuine Channel source.
//! No physical Channel position or House write authority is manufactured here.
use super::super::super::house_query::host::{
    AdmissionRefusal, AdmissionRetryBudget, AdmittedSession, ComposedFreshAdmission,
    RECONCILE_ATTEMPTS, RECONCILE_BACKOFF, SessionProgressionBinding,
    character_progression_binding, item_fence_of, operator_event,
};
use super::super::super::house_query::host::{CastFactsLoad, load_character_cast_facts};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, RuntimeScopeRefV1};

#[path = "source_progression/recovery.rs"]
mod recovery;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The same progression owner as ordinary admission, before any other source
    /// participant advances the root. first_entry carries no authority here.
    pub(super) async fn bind_house_source_progression(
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

    /// Run after the other genuine source participants. Quest XP/Wheel may
    /// change the root, so spell repair loads fresh facts after those owners.
    pub(super) async fn finish_house_source_quests(
        &self,
        source: &AdmittedSession,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), AdmissionRefusal> {
        budget
            .retry_unavailable(async || current_source(self, source).await)
            .await?;
        self.admit_quest_session(source).await;
        let character = source
            .item_fence
            .ok_or(AdmissionRefusal::Unavailable)?
            .character_id;
        let loaded = budget
            .retry_unavailable(async || {
                current_source(self, source).await?;
                match load_character_cast_facts(self.root, self.character, character).await {
                    CastFactsLoad::Ready {
                        facts,
                        character_revision,
                    } => Ok(Some((facts, character_revision))),
                    CastFactsLoad::NoVocation { .. } => Ok(None),
                    CastFactsLoad::Unavailable => Err(AdmissionRefusal::Unavailable),
                }
            })
            .await?;
        let Some((facts, revision)) = loaded else {
            return Ok(());
        };
        budget
            .retry_unavailable(async || {
                current_source(self, source).await?;
                if self
                    .reconcile_automatic_spells(
                        character,
                        source.game_session_id,
                        revision,
                        facts.level,
                        facts.vocation,
                    )
                    .await
                {
                    Ok(())
                } else {
                    Err(AdmissionRefusal::Unavailable)
                }
            })
            .await
    }
}

/// This is an independently current pre-handoff session, not a forged
/// AdmittedSession.first_entry status. Every native writer repeats its own fence.
async fn current_source(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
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
