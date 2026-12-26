//! Core part of `gameplay_transport::endgame_entry`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use super::connection::AdmittedSession;
use crate::durability::character_progression::CharacterProgressionError;
use oteryn_gameplay_encounters::bosses::endgame_entry;
use oteryn_gameplay_encounters::bosses::endgame_entry::Encounter;
use oteryn_gameplay_encounters::bosses::endgame_entry::EntryFacts;
use oteryn_gameplay_encounters::bosses::endgame_entry::EntryRefusal;
use oteryn_gameplay_encounters::bosses::endgame_entry::QuestFamily;
use oteryn_protocol_oteryn::boss_encounter as wire;

pub fn encounter_for_boss_key(key: &str) -> Option<Encounter> {
    let creature = key
        .strip_prefix("oteryn:boss.")
        .map(|suffix| format!("oteryn:creature.{suffix}"));
    if let Some(encounter) = Encounter::from_boss_key(creature.as_deref().unwrap_or(key)) {
        return Some(encounter);
    }
    let candidates = crate::content::bosses::activity_template::captured_boss_levers().ok()?;
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.boss_key().as_deref() == Some(key))?;
    Encounter::from_boss_key(candidate.creature_key.as_deref()?)
}

impl AdmissionOwners<'_, '_, '_> {
    /// [`Self::endgame_boss_entry`], repeated within the command budget while its reads
    /// find the durability holder busy.
    pub async fn endgame_boss_entry_retried(
        &self,
        admitted: AdmittedSession,
        payload: &[u8],
    ) -> Result<Result<(), EntryRefusal>, CharacterProgressionError> {
        let retry = super::AdmissionRetryBudget::for_command(self.root);
        loop {
            match self.endgame_boss_entry(admitted, payload).await {
                Err(CharacterProgressionError::Unavailable(cause))
                    if super::transient_preparation(&cause)
                        && retry
                            .retries_unavailable(super::AdmissionRefusal::Unavailable)
                            .await => {}
                result => return result,
            }
        }
    }

    pub async fn endgame_boss_entry(
        &self,
        admitted: AdmittedSession,
        payload: &[u8],
    ) -> Result<Result<(), EntryRefusal>, CharacterProgressionError> {
        let request = match wire::decode_boss_key(payload) {
            Ok(request) => request,
            Err(_) => return Ok(Err(EntryRefusal::InvalidInput)),
        };
        let Some(encounter) = encounter_for_boss_key(&request.boss_key) else {
            return Ok(Err(EntryRefusal::ContentUnavailable));
        };
        let fence = match super::character_gameplay_fence::current_once(
            self,
            admitted.game_session_id,
            false,
        )
        .await
        {
            Ok(Some(fence)) => fence,
            Ok(None) => return Err(CharacterProgressionError::AuthorityRejected),
            // A read that did not run says nothing about authority.
            Err(error) => return Err(error.into()),
        };
        if fence.connection_generation.get() != admitted.continuity.connection_generation
            || admitted.item_fence.is_none_or(|expected| {
                expected.character_id != fence.character_id
                    || expected.character_lease_generation != fence.character_lease_generation
                    || expected.runtime_scope != fence.runtime_scope
                    || expected.scope_ownership_generation != fence.scope_ownership_generation
            })
        {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        let Some(progression) = self
            .root
            .read_character_progression(self.character, fence.character_id)
            .await?
        else {
            return Err(CharacterProgressionError::MissingProgressionState);
        };
        if progression.character_revision != fence.expected_character_revision {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        let (access, chain_ready) = match encounter.family() {
            QuestFamily::PrimalOrdeal => (true, true),
            QuestFamily::SoulWar => {
                let state = self
                    .root
                    .read_soul_war_state(self.character, self.holder, fence)
                    .await?;
                (state.access(), state.chain_ready())
            }
            QuestFamily::RottenBlood => {
                let state = self
                    .root
                    .read_rotten_blood_state(self.character, self.holder, fence)
                    .await?;
                let boss =
                    oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::from_creature_key(
                        encounter.boss_key(),
                    );
                if let Err(refusal) = state.validate_entry(progression.level, boss) {
                    use oteryn_gameplay_quests::quest::rotten_blood::RottenBloodRefusal;
                    return Ok(Err(match refusal {
                        RottenBloodRefusal::LevelTooLow => EntryRefusal::Level,
                        RottenBloodRefusal::AccessMissing => EntryRefusal::QuestAccess,
                        RottenBloodRefusal::ChainIncomplete => EntryRefusal::BossChain,
                        _ => EntryRefusal::InvalidInput,
                    }));
                }
                (state.access(), state.chain_ready())
            }
        };
        let facts = EntryFacts {
            character: *fence.character_id.as_bytes(),
            character_revision: fence.expected_character_revision.get(),
            level: progression.level,
            access,
            chain_ready,
        };
        // This validates quest prerequisites only. The caller must still resolve a
        // qualified content template and perform the shared native scope handoff.
        Ok(endgame_entry::enter(encounter, &[facts], |_| async { Ok(()) }).await)
    }
}
