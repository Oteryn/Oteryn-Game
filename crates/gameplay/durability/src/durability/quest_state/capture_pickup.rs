//! The pickup MINT and, when eligible, personal quest progress commit together.
use super::*;
use crate::durability::{
    character_equipment::{EquipmentError, assert_current_equipment_in_transaction},
    item_transfer::CurrentCharacterItemFence,
    quest_world_callback::QuestWorldContext,
    reward_claim_mint::{self, QuestRewardAdmission},
    spell_owner_commit::SpellLanePermit,
};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_quests::quest::{
    capture_pickup::{CapturePickupRule, CaptureProgress, OVERHUNTING, rule},
    reward_callbacks::ItemReward,
};

const CLAIM_PREFIX: &str = "oteryn:capture-pickup/";

/// Sealed only after removing the exact live creature from its current owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapturedCreature {
    actor: ExactActorRef,
    entry_key: u64,
    appearance: u16,
    content_digest: [u8; 32],
}

impl CapturedCreature {
    pub fn remove(
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        entry_key: u64,
        appearance: u16,
    ) -> Option<Self> {
        let rule = rule(appearance)?;
        runtime.owner_fence().ok()?;
        if entry_key >> 62 != 2
            || !runtime.matches_live_creature_identity(actor, rule.creature.as_bytes())
        {
            return None;
        }
        runtime.remove_encounter_actor(actor).ok()?;
        Some(Self {
            actor,
            entry_key,
            appearance,
            content_digest: runtime.content_pin().server_artifact_digest(),
        })
    }

    pub fn actor(self) -> ExactActorRef {
        self.actor
    }
}

/// The map handle is resolved by the current movement owner before pickup.
#[derive(Debug, Clone, Copy)]
pub struct CapturePickupSource {
    creature: CapturedCreature,
    reset_epoch: u64,
}

impl CapturePickupSource {
    pub fn new(creature: CapturedCreature, reset_epoch: u64) -> Self {
        Self {
            creature,
            reset_epoch,
        }
    }

    pub fn claim_key(self) -> String {
        let mut key = format!("{CLAIM_PREFIX}{:016x}/", self.creature.entry_key);
        use std::fmt::Write;
        for byte in self.creature.actor.placement_identity() {
            let _ = write!(key, "{byte:02x}");
        }
        let _ = write!(key, "/{}", self.reset_epoch);
        key
    }

    pub fn entry_key(claim: &str) -> Option<u64> {
        let (entry, _) = claim.strip_prefix(CLAIM_PREFIX)?.split_once('/')?;
        u64::from_str_radix(entry, 16).ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapturePickupOutcome {
    Committed,
    Taken,
    NoRoom,
    Rejected,
}

impl DurabilityRoot {
    #[allow(
        clippy::too_many_arguments,
        reason = "one capture binds scope, claimant, item admission and occurrence"
    )]
    pub async fn commit_capture_pickup(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        source: CapturePickupSource,
        admission: QuestRewardAdmission<'_>,
        quest_revision: &str,
    ) -> StoredResult<CapturePickupOutcome> {
        use CapturePickupOutcome::*;
        let Some(rule) = rule(source.creature.appearance) else {
            return Ok(Rejected);
        };
        if source.creature.entry_key >> 62 != 2
            || source.creature.actor.runtime_scope() != fence.runtime_scope
            || source.creature.actor.scope_generation() != fence.scope_ownership_generation
            || source.creature.content_digest != admission.native.source_digest()
            || admission.weights.generation_digest() != admission.native.source_digest()
        {
            return Ok(Rejected);
        }
        permit.check_scope(fence.runtime_scope)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (admission, quest_revision);
        self.try_issue_semantic_pass()?.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
            let (admission, quest_revision) = *context;
            let mut tx = super::super::db::begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            super::super::item_loop_move::lock_loop_command(&mut tx, command).await?;
            lock_admission_relations(&mut tx).await?;
            reward_claim_mint::lock_cause(&mut tx, command).await?;
            let claim = source.claim_key();
            let previous: Option<(String, sqlx::types::Uuid)> = sqlx::query_as(
                "SELECT claim_production_key,character_id FROM game_reward_claim_mint_receipts \
                 WHERE game_session_id=$1 AND command_id=$2::text::numeric",
            )
            .bind(sqlx::types::Uuid::from_bytes(*command.game_session_id().as_bytes()))
            .bind(command.command_id().get().to_string())
            .fetch_optional(&mut **tx).await?;
            if let Some((previous, character)) = previous {
                return Ok(if previous == claim && character.as_bytes() == fence.character_id.as_bytes() { Committed } else { Rejected });
            }
            let Some(gameplay) = current_fence(&mut tx, &recovery, &node, fence, command, admission.native.source_digest()).await? else {
                return Ok(Rejected);
            };
            let Some(day) = current_day(&mut tx, fence, source.reset_epoch).await? else { return Ok(Rejected) };
            let taken: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_reward_claim_mint_receipts \
                  WHERE claim_production_key LIKE 'oteryn:capture-pickup/%' AND claim_production_key=$1)",
            ).bind(&claim).fetch_one(&mut **tx).await?;
            if taken { return Ok(Taken); }
            let reward = ItemReward {
                item: rule.item.into(), count: 1, premium: false, contents: vec![],
                key_number: None, backpack_outputs: vec![], text: None, additional: vec![],
            };
            let transition = rule.transition_key(CaptureProgress::Pickup);
            let tuple = tx.tuple();
            use oteryn_gameplay_quests::quest::QuestRefusal;
            if let Err(reason) = reward_claim_mint::quest::mint_with_source(
                &mut tx, tuple, &node, gameplay, command, &transition, &claim, &reward, admission, None,
            ).await? {
                return Ok(match reason {
                    QuestRefusal::RewardInventoryFull | QuestRefusal::RewardTooHeavy => NoRoom,
                    _ => Rejected,
                });
            }
            record_progress(&mut tx, gameplay, command, rule, quest_revision, day, Some(&claim)).await?;
            tx.commit(deadline).await?;
            Ok(Committed)
        })).await
    }

    /// The live Benevola dialogue starts or reports the personal save-day run.
    #[allow(
        clippy::too_many_arguments,
        reason = "observe the NPC and current gameplay fence in the same quest transaction"
    )]
    pub async fn commit_capture_dialogue(
        &self,
        permit: &SpellLanePermit,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        source: QuestWorldContext,
        content_digest: [u8; 32],
        quest_revision: &str,
    ) -> StoredResult<Option<CaptureProgress>> {
        permit.check_scope(fence.runtime_scope)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (permit, quest_revision);
        self.try_issue_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (permit, quest_revision) = *context;
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let Some(gameplay) =
                        current_fence(&mut tx, &recovery, &node, fence, command, content_digest)
                            .await?
                    else {
                        return Ok(None);
                    };
                    if !crate::durability::quest_world_callback::context_is_current(
                        &mut tx, permit, gameplay, &source,
                    )
                    .await?
                    {
                        return Ok(None);
                    }
                    let Some(day) = current_day(&mut tx, fence, source.reset_epoch).await? else {
                        return Ok(None);
                    };
                    // The Character root serializes both dialogue branches and pickup.
                    for step in [CaptureProgress::Start, CaptureProgress::Report] {
                        let request = QuestTransitionRequest {
                            transition_key: OVERHUNTING.transition_key(step),
                            cause: QuestCause::Command(command),
                        };
                        if load_receipt(&mut tx, fence.character_id, &request)
                            .await?
                            .is_some()
                        {
                            return Ok(Some(step));
                        }
                    }
                    let step = record_progress(
                        &mut tx,
                        gameplay,
                        command,
                        OVERHUNTING,
                        quest_revision,
                        day,
                        None,
                    )
                    .await?;
                    if step.is_some() {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(step)
                })
            })
            .await
    }
}

async fn current_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    digest: [u8; 32],
) -> StoredResult<Option<CurrentCharacterGameplayFence>> {
    let authority = match assert_current_equipment_in_transaction(
        tx,
        recovery,
        node,
        &fence,
        Some(command),
        digest,
    )
    .await
    {
        Ok(authority) => authority,
        Err(EquipmentError::Rejected(_)) => return Ok(None),
        Err(EquipmentError::Database(error)) => return Err(error.into()),
        Err(EquipmentError::Durability(error)) => return Err(error),
    };
    Ok(Some(CurrentCharacterGameplayFence {
        character_id: fence.character_id,
        game_session_id: fence.game_session_id,
        connection_generation: fence.connection_generation,
        character_lease_generation: fence.character_lease_generation,
        runtime_scope: fence.runtime_scope,
        scope_ownership_generation: fence.scope_ownership_generation,
        expected_character_revision: CharacterRevision::new(authority.character_revision())
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    }))
}

async fn current_day(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterItemFence,
    epoch: u64,
) -> StoredResult<Option<i64>> {
    let current: bool =
        sqlx::query_scalar("SELECT game_world_reset_map_epoch_current($1,$2::text::numeric)")
            .bind(sqlx::types::Uuid::from_bytes(
                *fence.runtime_scope.world_id().as_bytes(),
            ))
            .bind(epoch.to_string())
            .fetch_one(&mut **tx)
            .await?;
    // Zero in the personal track means this Character has never accepted.
    Ok(i64::try_from(epoch)
        .ok()
        .and_then(|epoch| epoch.checked_add(1))
        .filter(|_| current))
}

async fn record_progress(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    rule: CapturePickupRule,
    quest_revision: &str,
    day: i64,
    claim: Option<&str>,
) -> StoredResult<Option<CaptureProgress>> {
    let character = sqlx::types::Uuid::from_bytes(*fence.character_id.as_bytes());
    let state: Option<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT pinned_content_revision, definition_hash FROM game_character_quest_states WHERE character_id=$1 AND quest_key=$2",
    ).bind(character).bind(rule.quest).fetch_optional(&mut **tx).await?;
    if state.is_none() && claim.is_some() {
        return Ok(None);
    }
    let keys = [rule.day, rule.count, rule.reported];
    let stored = sqlx::query_as::<_, (String, i64)>(
        "SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=$1 AND track_key=ANY($2)",
    ).bind(character).bind(keys.as_slice()).fetch_all(&mut **tx).await?
        .into_iter().collect::<BTreeMap<_, _>>();
    let value = |key: &str| stored.get(key).copied().unwrap_or(0);
    let step = if claim.is_some() {
        rule.earns_pickup(day, value(rule.day), value(rule.count))
            .then_some(CaptureProgress::Pickup)
    } else {
        rule.dialogue(
            day,
            value(rule.day),
            value(rule.count),
            value(rule.reported),
        )
    };
    let Some(step) = step else { return Ok(None) };
    let catalogue = rule
        .catalogue(quest_revision)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let hash = catalogue
        .definition_hash(rule.quest)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let pin = match &state {
        Some((pin, stored_hash)) if *stored_hash == hash => pin,
        Some(_) => return Err(DurabilityError::InvalidStoredState),
        None => {
            if !capacity::new_state_fits(tx, fence.character_id).await?
                || !capacity::tracks_fit(tx, fence.character_id, &keys, stored.len()).await?
            {
                return Ok(None);
            }
            quest_revision
        }
    };
    let request = QuestTransitionRequest {
        transition_key: rule.transition_key(step),
        cause: QuestCause::Command(command),
    };
    let transition = catalogue
        .transition(&request.transition_key)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let changes = catalogue
        .evaluate(transition, &stored, day)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let mut binding = request_binding(fence.character_id, &request);
    if let Some(claim) = claim {
        let hash = Sha256::new()
            .chain_update(binding)
            .chain_update(claim.as_bytes())
            .finalize();
        binding[1..].copy_from_slice(&hash);
    }
    persist::persist(
        tx,
        persist::QuestWrite {
            character: fence.character_id,
            root_revision: fence.expected_character_revision.get(),
            request: &request,
            transition,
            pin,
            hash: &hash,
            changes: &changes,
            binding: &binding,
            state_exists: state.is_some(),
        },
    )
    .await?;
    Ok(Some(step))
}
