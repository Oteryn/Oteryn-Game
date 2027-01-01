//! Fenced entry and kill progress for reset-selected home-spawn encounters.
use super::*;
use crate::foundation::{
    ChannelRuntimeV1, CreatureDeathOccurrenceKey, ExactActorRef, GameSessionId,
};
use oteryn_gameplay_world_change::owner::encounters::{Encounter, definitions};

/// The lethal owner captures source membership before the spawn cell is rearmed.
#[derive(Debug, Clone, Copy)]
pub struct EncounterDeath {
    encounter: &'static Encounter,
    epoch: u64,
    death: CreatureDeathOccurrenceKey,
    character: crate::domain::CharacterId,
    session: GameSessionId,
    lease: u64,
}

impl EncounterDeath {
    pub fn capture(
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        creature: &str,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Self> {
        let (key, epoch, home) = runtime.world_spawn_cohort(target)?;
        let cell = (
            home.x.try_into().ok()?,
            home.y.try_into().ok()?,
            home.floor.try_into().ok()?,
        );
        let encounter = definitions()
            .iter()
            .find(|recipe| recipe.key == key && recipe.owns_spawn(creature, cell))?;
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        let character =
            crate::domain::CharacterId::from_bytes(*lease.character_id().as_bytes()).ok()?;
        let generation = lease.generation();
        let owner = runtime.borrow_combat_death();
        let (death, _) = owner.projected_death(target).ok()?;
        let winner = owner.top_damage_contributor(target).ok()?.present()?;
        if winner.actor != actor
            || winner.session != session
            || winner.lease_generation != generation
            || winner.character.as_bytes() != character.as_bytes()
        {
            return None;
        }
        Some(Self {
            encounter,
            epoch,
            death,
            character,
            session,
            lease: generation,
        })
    }

    fn binds(self, fence: CurrentCharacterItemFence) -> bool {
        self.character == fence.character_id
            && self.session == fence.game_session_id
            && self.lease == fence.character_lease_generation
            && self.death.runtime_scope() == fence.runtime_scope
            && self.death.scope_ownership_generation() == fence.scope_ownership_generation
    }
}

impl DurabilityRoot {
    pub async fn admit_world_encounter_entry(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        epoch: u64,
        encounter: &'static Encounter,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if assert_item_only_fence(&mut tx, &fence, &node).await?.is_err()
                || !load(&mut tx, fence.runtime_scope.world_id(), epoch).await?
                    .is_some_and(|day| encounter.is_open(day.encounters))
            {
                return Ok(false);
            }
            let count: Option<i64> = sqlx::query_scalar("SELECT progress FROM game_character_achievement_progress WHERE character_id=encode($1,'hex')::uuid AND achievement_key=$2")
                .bind(fence.character_id.as_bytes().as_slice()).bind(&encounter.achievement)
                .fetch_optional(&mut *tx).await?;
            let count = u32::try_from(count.unwrap_or(0)).map_err(|_| DurabilityError::InvalidStoredState)?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(encounter.admits_entry(count))
        })).await
    }

    pub async fn credit_world_encounter_death(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        source: EncounterDeath,
    ) -> Result<bool, DurabilityError> {
        if !source.binds(fence) {
            return Ok(false);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let world = source.death.world_id();
            if assert_item_only_fence(&mut tx, &fence, &node).await?.is_err()
                || !load(&mut tx, world, source.epoch).await?
                    .is_some_and(|day| source.encounter.is_open(day.encounters))
            {
                return Ok(false);
            }
            let occurrence = source.death.native_bytes();
            let digest = Sha256::new()
                .chain_update(source.encounter.key.as_bytes())
                .chain_update(source.epoch.to_be_bytes())
                .chain_update(source.character.as_bytes())
                .chain_update(source.session.as_bytes())
                .chain_update(source.lease.to_be_bytes())
                .finalize();
            // Source kind 5 is reserved in the existing World credit table for encounter deaths.
            let inserted = sqlx::query("INSERT INTO game_world_change_credit_receipts(world_id,source_kind,occurrence,reset_epoch,binding_digest) VALUES(encode($1,'hex')::uuid,5,$2,$3::text::numeric,$4) ON CONFLICT DO NOTHING")
                .bind(world.as_bytes().as_slice()).bind(&occurrence).bind(source.epoch.to_string())
                .bind(digest.as_slice()).execute(&mut *tx).await?.rows_affected() == 1;
            if inserted {
                super::super::super::account_achievement::add_progress(
                    &mut tx, source.character, &source.encounter.achievement, source.encounter.kill_goal,
                    "oteryn:world-change-encounter-death", &occurrence,
                ).await?;
            } else {
                let binding: Vec<u8> = sqlx::query_scalar("SELECT binding_digest FROM game_world_change_credit_receipts WHERE world_id=encode($1,'hex')::uuid AND source_kind=5 AND occurrence=$2")
                    .bind(world.as_bytes().as_slice()).bind(&occurrence).fetch_one(&mut *tx).await?;
                if binding.as_slice() != digest.as_slice() {
                    return Ok(false);
                }
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(true)
        })).await
    }
}
