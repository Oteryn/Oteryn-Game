//! Fenced successful-hit credit backed by a native-minted retained damage witness.
use super::*;
use oteryn_gameplay_entities::runtime_actor_carrier::{CommittedNativeHit, RaidSpawnIdentity};
#[path = "raid_hit_source.rs"]
mod raid_hit_source;
use oteryn_gameplay_quests::quest::authored_bindings::hits;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuestHitOccurrence([u8; 16]);
impl QuestHitOccurrence {
    pub(super) fn from_bytes(bytes: [u8; 16]) -> StoredResult<Self> {
        if bytes[6] >> 4 != 7 || bytes[8] & 0xc0 != 0x80 {
            return Err(DurabilityError::InvalidStoredState);
        }
        Ok(Self(bytes))
    }
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

#[derive(Clone, Debug)]
pub struct NativeQuestHit {
    transition: String,
    creature: String,
    item: String,
    spell: Option<String>,
    raid: Option<RaidSpawnIdentity>,
    observed_revision: u64,
    definition_hash: [u8; 32],
    witness: CommittedNativeHit,
}
#[derive(Debug)]
pub(super) struct CapturedQuestHitSource {
    pub(super) transition: String,
    pub(super) creature: String,
    pub(super) item: String,
    pub(super) spell: Option<String>,
    pub(super) observed_revision: u64,
    pub(super) definition_hash: [u8; 32],
}

/// Alternate metadata used to exercise durable refusal with a real committed witness.
#[cfg(feature = "test-support")]
pub struct NativeQuestHitFixture {
    pub transition: String,
    pub creature: String,
    pub item: String,
    pub spell: Option<String>,
    pub observed_revision: u64,
    pub definition_hash: [u8; 32],
}

impl NativeQuestHit {
    #[cfg(feature = "test-support")]
    pub fn from_fixture(source: NativeQuestHitFixture, witness: CommittedNativeHit) -> Self {
        Self::from_committed(
            CapturedQuestHitSource {
                transition: source.transition,
                creature: source.creature,
                item: source.item,
                spell: source.spell,
                observed_revision: source.observed_revision,
                definition_hash: source.definition_hash,
            },
            None,
            witness,
        )
    }

    pub(super) fn from_committed(
        source: CapturedQuestHitSource,
        raid: Option<RaidSpawnIdentity>,
        witness: CommittedNativeHit,
    ) -> Self {
        Self {
            transition: source.transition,
            creature: source.creature,
            item: source.item,
            spell: source.spell,
            raid,
            observed_revision: source.observed_revision,
            definition_hash: source.definition_hash,
            witness,
        }
    }
    pub fn occurrence(&self) -> QuestHitOccurrence {
        let (character, lease, session, sequence, sub) = self.witness.origin();
        let digest = Sha256::new()
            .chain_update(b"native-quest-hit-occurrence-v1")
            .chain_update(self.witness.attacker().placement_identity())
            .chain_update(self.witness.target().placement_identity())
            .chain_update(character.as_bytes())
            .chain_update(lease.to_be_bytes())
            .chain_update(session.as_bytes())
            .chain_update(sequence.to_be_bytes())
            .chain_update(sub.to_be_bytes())
            .chain_update(self.witness.ordinal().to_be_bytes())
            .finalize();
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&digest[..16]);
        bytes[6] = (bytes[6] & 0x0f) | 0x70;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        QuestHitOccurrence(bytes)
    }
    pub(super) fn valid(
        &self,
        request: &QuestTransitionRequest,
        catalogue: &QuestStateCatalogue,
    ) -> bool {
        self.transition == request.transition_key
            && self.observed_revision > 0
            && request.cause == QuestCause::NativeHit(self.occurrence())
            && hits::objective_for(catalogue, &self.transition).is_some_and(|(quest, objective)| {
                catalogue.definition_hash(quest) == Some(self.definition_hash)
                    && match objective.source.raid_key() {
                        Some(_) => {
                            objective.creature == self.creature
                                && self.raid.is_some()
                                && self.witness.raid_subject() == self.raid
                        }
                        None => {
                            self.raid.is_none()
                                && objective.matches(
                                    &self.creature,
                                    &self.item,
                                    self.spell.as_deref(),
                                )
                        }
                    }
            })
    }
    pub(super) fn bind(&self, binding: &mut [u8; 33]) {
        let mut digest = Sha256::new()
            .chain_update(*binding)
            .chain_update(b"native-quest-hit-binding-v1")
            .chain_update(self.occurrence().as_bytes())
            .chain_update(self.observed_revision.to_be_bytes())
            .chain_update(self.definition_hash)
            .chain_update(self.witness.health_loss().get().to_be_bytes());
        for source in [&self.creature, &self.item] {
            digest.update((source.len() as u64).to_be_bytes());
            digest.update(source.as_bytes());
        }
        digest.update([u8::from(self.spell.is_some())]);
        if let Some(spell) = &self.spell {
            digest.update(spell.as_bytes());
        }
        if let Some(raid) = self.raid {
            digest.update(b"raid-spawn-v1");
            digest.update(raid.firing_id);
            digest.update(raid.wave.to_be_bytes());
            digest.update(raid.entry.to_be_bytes());
            digest.update(raid.index.to_be_bytes());
        }
        binding[1..].copy_from_slice(&digest.finalize());
    }
    pub(super) async fn admit(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        fence: CurrentCharacterGameplayFence,
        catalogue: &QuestStateCatalogue,
    ) -> StoredResult<bool> {
        let (character, lease, session, _, _) = self.witness.origin();
        if self.observed_revision > fence.expected_character_revision.get()
            || character.as_bytes() != fence.character_id.as_bytes()
            || lease != fence.character_lease_generation
            || session != fence.game_session_id
            || self.witness.attacker().runtime_scope() != fence.runtime_scope
            || self.witness.attacker().scope_generation() != fence.scope_ownership_generation
        {
            return Ok(false);
        }
        let (_, objective) = hits::objective_for(catalogue, &self.transition)
            .ok_or(DurabilityError::InvalidStoredState)?;
        if let Some(key) = objective.source.raid_key() {
            let Some(subject) = self.raid else {
                return Ok(false);
            };
            if !raid_hit_source::admits(tx, fence, subject, key, &self.creature).await? {
                return Ok(false);
            }
        }
        let initial = catalogue
            .track(&objective.gate)
            .ok_or(DurabilityError::InvalidStoredState)?
            .initial;
        Ok(sqlx::query_scalar("SELECT coalesce((SELECT value=$4 AND committed_character_revision <= $3::text::numeric FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),$5)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(&objective.gate).bind(self.observed_revision.to_string())
            .bind(objective.gate_value).bind(initial==objective.gate_value).fetch_one(&mut **tx).await?)
    }
}
impl DurabilityRoot {
    pub async fn commit_character_native_quest_hit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        hit: NativeQuestHit,
        catalogue: Arc<QuestStateCatalogue>,
    ) -> Result<QuestTransitionOutcome> {
        self.commit_character_native_quest_hit_with_admission(
            authority,
            node,
            fence,
            hit,
            catalogue,
            &super::grizzly::NoGrizzlyPremium,
        )
        .await
    }
    /// The live Premium authority decides quests whose admission requires Premium.
    pub async fn commit_character_native_quest_hit_with_admission<
        G: super::grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        hit: NativeQuestHit,
        catalogue: Arc<QuestStateCatalogue>,
        gate: &G,
    ) -> Result<QuestTransitionOutcome> {
        let request = QuestTransitionRequest {
            transition_key: hit.transition.clone(),
            cause: QuestCause::NativeHit(hit.occurrence()),
        };
        self.commit_quest_inner::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            gate,
            None,
            None,
            None,
            Some(super::native_events::NativeQuestEvent::Hit(hit)),
            None,
            None,
            None,
            None,
        )
        .await
    }
}
