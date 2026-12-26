//! Freeze personal objective eligibility on the lethal turn; drain on the existing kill queue.
use super::{
    ComposedFreshAdmission,
    kill_reward::{KillSettlementQueue, PendingKillSettlement},
};
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::{ChannelRuntimeV1, GameSessionId};
use oteryn_gameplay_quests::quest::{death_objectives, kill_objectives as rules};

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_kill_objectives::Snapshot;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kill_objectives::is_boss_objective;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_kill_objectives::{
    boss_objective_recipients, capture, has_grave_boss_credit, publish,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn refresh_native_objective_snapshot(&self, session: GameSessionId) {
        let (runtime, attack) = self.quest_turn_with(&self.states.attack).await;
        self.refresh_native_objective_snapshot_in_runtime(&runtime, session, attack.kills());
    }

    /// Publish capture eligibility while the callback already holds the runtime owner.
    pub(super) fn refresh_native_objective_snapshot_in_runtime(
        &self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        queue: &KillSettlementQueue,
    ) {
        let snapshot = self.states.quest_sessions.lock().ok().and_then(|sessions| {
            let copy = sessions.get(&session)?.copy.as_ref()?;
            let revision = copy.character_revision()?.get();
            let tracks = copy.read_tracks(self.quest_catalogue.as_deref()?)?;
            let phases = rules::OBJECTIVES
                .iter()
                .map(|rule| {
                    (
                        rule.phase_track.to_owned(),
                        tracks.get(rule.phase_track).copied().unwrap_or(0),
                    )
                })
                .collect();
            let actor = runtime
                .positioned_player_census()
                .ok()?
                .into_iter()
                .find(|(_, _, observed)| *observed == session)?
                .0;
            let lease = runtime.bound_attacker_lease(actor, session).ok()?;
            Some(Snapshot {
                actor,
                session,
                character: *lease.character_id().as_bytes(),
                lease: lease.generation(),
                revision,
                phases,
                grave_objectives: death_objectives::load()
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter(|rule| {
                        death_objectives::is_grave_boss(&rule.key) && rule.active(&tracks)
                    })
                    .map(|rule| rule.key.as_str())
                    .collect(),
            })
        });
        let Ok(mut cache) = queue.3.lock() else {
            return;
        };
        if snapshot.as_ref().is_some_and(|new| {
            cache.sessions.iter().any(|old| {
                old.session == new.session
                    && old.character == new.character
                    && old.lease == new.lease
                    && old.revision > new.revision
            })
        }) {
            return;
        }
        cache.sessions.retain(|old| {
            old.session != session && runtime.player_control_facts(old.actor, old.session).is_ok()
        });
        if let Some(snapshot) = snapshot {
            cache.sessions.push(snapshot);
        }
    }

    pub(super) async fn refresh_native_objective_recipients(&self, entry: &PendingKillSettlement) {
        if let Some(session) = super::grizzly_kills::native_goals::session(entry) {
            self.refresh_quest_session(session, false).await;
        }
        if let Some(captured) = &entry.objectives {
            for objective in captured.iter() {
                self.refresh_quest_session(objective.snapshot.session, false)
                    .await;
            }
        }
    }
}

/// The XP owner holds all captured Character slots and the native Channel turn.
/// Ordinary objectives require the original principal. Boss objectives prove physical damage.
pub(super) async fn apply_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    entry: &PendingKillSettlement,
    participants: &[(
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        bool,
    )],
    quest_fences: &[crate::durability::character_progression::CurrentCharacterGameplayFence],
    catalogue: Option<&oteryn_gameplay_quests::quest::QuestStateCatalogue>,
) -> Result<Vec<crate::durability::quest_state::CommittedQuestTransition>, CharacterProgressionError>
{
    if oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some()
        || has_grave_boss_credit(entry)
    {
        let captured = entry
            .objectives
            .as_ref()
            .ok_or(CharacterProgressionError::AuthorityRejected)?;
        let catalogue = catalogue.ok_or(CharacterProgressionError::InvalidInput)?;
        let mut committed = Vec::new();
        for objective in captured
            .iter()
            .filter(|item| is_boss_objective(entry, item))
        {
            let snapshot = &objective.snapshot;
            let Some(fence) = quest_fences.iter().find(|fence| {
                fence.character_id.as_bytes() == &snapshot.character
                    && fence.game_session_id == snapshot.session
                    && fence.character_lease_generation == snapshot.lease
            }) else {
                continue;
            };
            if let Some(receipt) =
                crate::durability::quest_state::kill_objectives::apply_batch_in_transaction(
                    tx,
                    node,
                    *fence,
                    &[(objective.transition, &objective.source)],
                    catalogue,
                )
                .await?
            {
                committed.push(receipt);
            }
        }
        return Ok(committed);
    }
    let principal = entry.facts.principal;
    let mut requests = super::grizzly_kills::native_goals::requests(entry)?;
    if let Some(captured) = &entry.objectives {
        for objective in captured.iter() {
            let snapshot = &objective.snapshot;
            if snapshot.actor != principal.actor
                || snapshot.session != principal.session
                || snapshot.character != *principal.character.as_bytes()
                || snapshot.lease != principal.lease_generation
            {
                return Err(CharacterProgressionError::AuthorityRejected);
            }
            requests.push((objective.transition, &objective.source));
        }
    }
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let fence = participants
        .iter()
        .find_map(|(fence, damaged)| {
            (*damaged
                && fence.character_id.as_bytes() == principal.character.as_bytes()
                && fence.game_session_id == principal.session
                && fence.character_lease_generation == principal.lease_generation)
                .then_some(*fence)
        })
        .ok_or(CharacterProgressionError::AuthorityRejected)?;
    let catalogue = catalogue.ok_or(CharacterProgressionError::InvalidInput)?;
    let receipt = crate::durability::quest_state::kill_objectives::apply_batch_in_transaction(
        tx, node, fence, &requests, catalogue,
    )
    .await?;
    Ok(receipt.into_iter().collect())
}
