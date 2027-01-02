use super::TestResult;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};

use crate::foundation::{CommandId, CommandRef};

use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;

use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestRefusal, QuestStateCatalogue,
    QuestTransition,
};

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use serde::Deserialize;

use std::collections::BTreeMap;

use std::sync::Arc;

pub(super) const SHATTERED: &str = "oteryn:quest-progress/quest/u7_8/the_shattered_isles/";

pub(super) const LIBRARY: &str = "oteryn:quest-progress/quest/u11_80/the_secret_library/";

pub(super) const ICE_ISLANDS: &str = "oteryn:quest-progress/quest/u8_0/the_ice_islands/";

pub(super) const DARK: &str = "oteryn:quest-progress/quest/u10_50/dark_trails/";

async fn actor_condition_fixture(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    kind: oteryn_gameplay_quests::quest::reward_callbacks::ActorConditionRequirement,
    active: bool,
) -> TestResult {
    use crate::foundation::{
        ApplicationFacts, ConditionDefinition, ConditionType, DamageSchedule, DamageSegment,
        DotElement, StatusKind,
    };
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_quests::quest::reward_callbacks::ActorConditionRequirement;
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    let actor = admitted.runtime_actor.ok_or("condition actor")?;
    let now = owner.owner_now().get();
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, actor, admitted.game_session_id)
        .ok_or("current condition owner")?;
    let condition_type = match kind {
        ActorConditionRequirement::Outfit(_) => return Err("use a costume through USE".into()),
        ActorConditionRequirement::LookType(_) => ConditionType::Outfit,
        ActorConditionRequirement::Fire => ConditionType::DamageOverTime(DotElement::Fire),
        ActorConditionRequirement::Poison => ConditionType::DamageOverTime(DotElement::Poison),
        ActorConditionRequirement::Drunk => ConditionType::Status(StatusKind::Drunk),
    };
    state.conditions.remove_type(condition_type);
    if !active {
        return Ok(());
    }
    let definition = match kind {
        ActorConditionRequirement::Outfit(_) => return Err("use a costume through USE".into()),
        ActorConditionRequirement::LookType(look_type) => ConditionDefinition::new(
            "qengine2.fixture.outfit",
            1,
            ConditionValues::Outfit {
                look_type,
                duration_ms: 300_000,
            },
        ),
        ActorConditionRequirement::Drunk => ConditionDefinition::new(
            "qengine2.fixture.drunk",
            1,
            ConditionValues::TimedStatus {
                kind: StatusKind::Drunk,
                duration_ms: 3_600_000,
            },
        ),
        ActorConditionRequirement::Fire | ActorConditionRequirement::Poison => {
            let (key, element) = if kind == ActorConditionRequirement::Fire {
                ("qengine2.fixture.fire", DotElement::Fire)
            } else {
                ("qengine2.fixture.poison", DotElement::Poison)
            };
            let segments = vec![DamageSegment {
                count: 1,
                interval_ms: 3_600_000,
                amount: 1,
            }];
            let delayed = true;
            ConditionDefinition::new_damage_schedule(
                key,
                1,
                element,
                DamageSchedule::Fixed { delayed, segments },
            )
        }
    }
    .ok_or("condition definition")?;
    let decision_root = GameplayDecisionRoot::from_bytes([173; 32]);
    let facts = ApplicationFacts {
        now,
        base_speed: 220,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &decision_root,
        occurrence: DecisionOccurrenceId::from_bytes([174; 16]),
    };
    let next = state
        .stage_owned_test_conditions(&[definition], &facts)
        .ok_or("native condition application")?;
    assert!(states.commit(&runtime, actor, admitted.game_session_id, next));
    let state = states
        .get(&runtime, actor, admitted.game_session_id)
        .ok_or("condition owner")?;
    assert!(
        state
            .owned_conditions()
            .visible_statuses(now)
            .any(|(k, _)| k == condition_type)
    );
    Ok(())
}

const FEATHERS: &str = "oteryn:quest-progress/quest/u11_02/the_first_dragon/feathers";

const ORC_POWDER: &str = "oteryn:quest-progress/quest/u7_6/explorer_society/the_orc_powder";

const ANNIHILATOR: &str = "oteryn:quest-progress/quest/u7_24/the_annihilator/reward";

const DEMON_HELMET: &str = "oteryn:quest-progress/quest/u6_4/demon_helmet/rewards/demon_helmet";

const DEMON_OAK: &str = "oteryn:quest-progress/quest/u8_2/the_demon_oak/done";

const VOTES: &str = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Requirement {
    track: String,
    minimum: i64,
    maximum: i64,
}

fn requirements(callback: &RewardCallback) -> TestResult<Vec<Requirement>> {
    let json = serde_json::to_value(callback)?;
    Ok(serde_json::from_value(
        json.get("requires")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([])),
    )?)
}

// These are the terminal stages of the other hand-in in each paired source route.
fn other_outfit_addon(key: &str) -> Option<(&'static str, i64)> {
    Some(match key.rsplit('/').next()? {
        "l2-elementalist-cap" => (
            "oteryn:quest-progress/quest/u9_1/elementalist_outfits/addon2", 1,
        ),
        "l2-elementalist-staff" => (
            "oteryn:quest-progress/quest/u9_1/elementalist_outfits/addon1", 1,
        ),
        "pirate-sabre" => (
            "oteryn:quest-progress/quest/u7_8/pirate_outfits/pirate_hat_addon", 2,
        ),
        "l4-pirate-hat" => (
            "oteryn:quest-progress/quest/u7_8/pirate_outfits/pirate_sabre_addon", 5,
        ),
        "l5-oriental-female-comb" => (
            "oteryn:quest-progress/quest/u7_8/oriental_outfits/second_oriental_addon", 5,
        ),
        "l5-oriental-female-blue-cloth" => (
            "oteryn:quest-progress/quest/u7_8/oriental_outfits/first_oriental_addon", 2,
        ),
        "knight-sword" => (
            "oteryn:quest-progress/quest/u7_8/knight_outfits/addon_helmet", 7,
        ),
        "l7-knight-helmet-reward" => (
            "oteryn:quest-progress/quest/u7_8/knight_outfits/addon_sword", 2,
        ),
        "l7-assassin-yarn" => (
            "oteryn:quest-progress/quest/u7_8/assassin_outfits/assassin_second_addon", 2,
        ),
        "l7-assassin-second" => (
            "oteryn:quest-progress/quest/u7_8/assassin_outfits/assassin_first_addon", 8,
        ),
        "l8-hunter-hat" => (
            "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter/addon_glove", 1,
        ),
        "l8-hunter-gloves" | "elane-gloves" => (
            "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_hat_addon", 5,
        ),
        "qb-warrior-shoulder" => (
            "oteryn:quest-progress/quest/u7_8/warrior_outfits/warrior_sword_addon", 2,
        ),
        "qb-warrior-sword" => (
            "oteryn:quest-progress/quest/u7_8/warrior_outfits/warrior_shoulder_addon", 7,
        ),
        _ => return None,
    })
}

type Counts = (i64, i64, i64, i64);

type StoryStep = (
    &'static str,
    Option<(u16, u16)>,
    Option<(u16, u16)>,
    Option<u8>,
);

async fn counts(h: &Harness) -> TestResult<Counts> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_quest_reward_sources),(SELECT count(*) FROM game_quest_callback_consumptions),(SELECT count(*) FROM game_reward_claim_mint_receipts),(SELECT count(*) FROM game_account_appearance_unlock_receipts)").fetch_one(&h.pool).await?)
}

pub(super) async fn quantity(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1").bind(item).fetch_one(&h.pool).await?)
}

async fn coin_worth(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity * CASE definition_production_key WHEN 'oteryn:item.tibia.i3031' THEN 1 WHEN 'oteryn:item.tibia.i3035' THEN 100 WHEN 'oteryn:item.tibia.i3043' THEN 10000 END),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key IN('oteryn:item.tibia.i3031','oteryn:item.tibia.i3035','oteryn:item.tibia.i3043')").fetch_one(&h.pool).await?)
}

pub(super) async fn commit_fixture(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
    ordinal: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let result = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(ordinal).map_err(debug)?,
                )),
            },
            owner.quest_catalogue.clone().ok_or("catalogue")?,
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(result, QuestTransitionOutcome::Committed(_)),
        "fixture transition: {result:?}"
    );
    Ok(())
}

// Supply real admitted stacks/instances into closed bags. Books, masks and
// epaulettes are non-stackable; never fabricate illegal multi-quantity instances.
pub(super) async fn supply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    item: &oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount,
    bags: &mut Vec<(sqlx::types::Uuid, u32)>,
    occurrence: &mut u64,
) -> TestResult {
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_transfer::ItemStackClass;
    use crate::gameplay_transport::item_ref_admission::generation_item_facts;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let definition = |key: &str| TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    };
    let facts = generation_item_facts(native, &definition(&item.item)).map_err(debug)?;
    let maximum = match facts.stack {
        ItemStackClass::NonStackable => 1,
        ItemStackClass::Stackable { proven_maximum } => proven_maximum.unwrap_or(100),
        ItemStackClass::Unknown => return Err("unadmitted recipe item".into()),
    };
    let capacity = generation_item_facts(native, &definition("oteryn:item.tibia.i2854"))
        .map_err(debug)?
        .container_capacity
        .ok_or("bag capacity")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let main: sqlx::types::Uuid = sqlx::query_scalar("SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    // Reuse physical free slots after prior source hand-ins consumed their stacks.
    for (bag, used) in bags.iter_mut() {
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT item_instance_id FROM game_item_nested_entries WHERE parent_item_instance_id=$1 UNION ALL SELECT item_instance_id FROM game_item_container_entries WHERE parent_item_instance_id=$1) entries")
            .bind(*bag).fetch_one(&h.pool).await?;
        *used = u32::try_from(count)?;
    }
    let mut remaining = u32::from(item.count) + if item.count > 1 { 1 } else { 0 };
    while remaining > 0 {
        let target = if let Some(index) = bags.iter().position(|(_, used)| *used < capacity) {
            index
        } else {
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|_| "fence")?
                .ok_or("fence")?;
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                fence.item_fence(),
                &Offering {
                    position: Position {
                        x: 33293,
                        y: 31677,
                        floor: -15,
                    },
                    item: "oteryn:item.tibia.i2854".into(),
                    count: 1,
                },
                *occurrence,
                true,
            )
            .await?;
            *occurrence += 1;
            let candidates: Vec<sqlx::types::Uuid> = sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=$1 AND i.definition_production_key='oteryn:item.tibia.i2854' ORDER BY i.item_instance_id LIMIT 20").bind(main).fetch_all(&h.pool).await?;
            let bag = candidates
                .into_iter()
                .find(|id| !bags.iter().any(|(known, _)| known == id))
                .ok_or("new recipe bag")?;
            bags.push((bag, 0));
            bags.len() - 1
        };
        let count = u16::try_from(remaining.min(maximum))?;
        if count == 0 {
            return Err("invalid native stack maximum".into());
        }
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: Position {
                    x: 33293,
                    y: 31677,
                    floor: -15,
                },
                item: item.item.clone(),
                count,
            },
            *occurrence,
            true,
        )
        .await?;
        *occurrence += 1;
        let instance: sqlx::types::Uuid = sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=$1 AND i.definition_production_key=$2 LIMIT 1").bind(main).bind(&item.item).fetch_one(&h.pool).await?;
        super::qengine_rewards_fixtures::into_bag(
            owner,
            admitted,
            *instance.as_bytes(),
            *bags[target].0.as_bytes(),
            20000 + *occurrence,
        )
        .await?;
        bags[target].1 += 1;
        remaining -= u32::from(count);
    }
    Ok(())
}

pub(super) async fn earn_level(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    carrying_level: u32,
) -> TestResult {
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    let binding = owner
        .progression_binding(admitted.game_session_id)
        .ok_or("progression")?;
    let target = binding
        .policy
        .thresholds
        .iter()
        .find(|t| t.level == carrying_level)
        .ok_or("carrying-level threshold")?
        .minimum_experience
        .get();
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let current = owner
        .root
        .read_character_progression(authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("progression state")?;
    if current.total_experience.get() == target {
        return Ok(());
    }
    let mut occurrence = super::fixture::id(105);
    occurrence[12..].copy_from_slice(&carrying_level.to_be_bytes());
    let outcome = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_experience(
            owner.root,
            authority,
            owner.holder,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(occurrence).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(
                    target
                        .checked_sub(current.total_experience.get())
                        .ok_or("XP delta")?,
                ),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
            None,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, ExperienceCommitOutcome::Committed(_)));
    Ok(())
}

/// Historical prerequisite arrangement for the three source fixtures below.
/// The tested quest action still uses its canonical owner and bound operation.
/// Qualify a seeded Character against the active production progression before
/// the normal session binder reads its durable revisions.
pub(super) async fn seed_production_progression_context(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    let character = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "seeded character fence")?
        .ok_or("seeded character")?
        .character_id;
    let interpretation = owner
        .root
        .read_character_root_interpretation(owner.character, character)
        .await
        .map_err(debug)?
        .ok_or("seeded character interpretation")?;
    let [profile, ruleset, content, _] = interpretation.revisions();
    let policy = owner
        .active_generation
        .and_then(|generation| generation.progression())
        .ok_or("production progression")?
        .policy_for(profile, ruleset, content)
        .map_err(debug)?;
    let stored = owner
        .root
        .read_character_progression(owner.character, character)
        .await
        .map_err(debug)?
        .ok_or("seeded progression")?;
    // The generic harness pairs level 50 with 1,000 XP. The native calculator
    // validates the stored level against its curve before accepting a receipt.
    let experience = policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == stored.level)
        .ok_or("seeded level threshold")?
        .minimum_experience
        .get();

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_character_progression_state
         SET simulation_revision=$2, evidence_revision=$3, declaration_revision=$4,
             policy_revision=$5, reward_revision=$6, total_experience=$10
         WHERE character_id=encode($1,'hex')::uuid AND profile_revision=$7
           AND ruleset_revision=$8 AND content_revision=$9
           AND character_revision=$11::text::numeric AND level=$12",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&policy.context.simulation)
    .bind(&policy.context.evidence)
    .bind(&policy.context.declaration)
    .bind(&policy.policy_revision)
    .bind(&policy.reward_revision)
    .bind(profile)
    .bind(ruleset)
    .bind(content)
    .bind(experience)
    .bind(stored.character_revision.get().to_string())
    .bind(i64::from(stored.level))
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

pub(super) async fn seed_quest_revision(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    occurrence: u8,
) -> TestResult<(
    crate::durability::character_progression::CurrentCharacterGameplayFence,
    u64,
)> {
    seed_quest_revision_with_experience(owner, session, occurrence, None).await
}

async fn seed_quest_revision_with_experience(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    occurrence: u8,
    experience: Option<i64>,
) -> TestResult<(
    crate::durability::character_progression::CurrentCharacterGameplayFence,
    u64,
)> {
    use crate::durability::DurabilityError::CommitOutcomeUnknown;
    use crate::durability::character_progression::{
        CharacterProgressionError, ExperienceAwardRequest, ExperienceCommitOutcome,
        ExperienceRewardOccurrence,
    };
    let binding = owner.progression_binding(session).ok_or("progression")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "prerequisite fence")?
        .ok_or("prerequisite fence")?;
    let request = ExperienceAwardRequest {
        occurrence: ExperienceRewardOccurrence::from_bytes(super::fixture::id(occurrence))
            .map_err(debug)?,
        amount: oteryn_simulation_determinism::ExactI64::new(experience.unwrap_or(1)),
        context: binding.context.clone(),
        policy_revision: binding.policy_revision.clone(),
        reward_revision: binding.reward_revision.clone(),
        policy: binding.policy.clone(),
    };
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let first = slot
        .commit_experience(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            request.clone(),
            None,
        )
        .await;
    let receipt = match first {
        Ok(ExperienceCommitOutcome::Committed(receipt)) => receipt,
        Ok(ExperienceCommitOutcome::AlreadyCommitted(_)) => {
            return Err("prerequisite history did not commit".into());
        }
        // A lost COMMIT answer is settled by the same occurrence at its original revision.
        Err(CharacterProgressionError::Unavailable(CommitOutcomeUnknown)) => {
            owner.root.await_ready().await?;
            match slot
                .commit_experience(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    request,
                    Some(fence.expected_character_revision),
                )
                .await
                .map_err(debug)?
            {
                ExperienceCommitOutcome::Committed(receipt)
                | ExperienceCommitOutcome::AlreadyCommitted(receipt) => receipt,
            }
        }
        Err(error) => return Err(debug(error)),
    };
    drop(slot);
    assert_eq!(
        receipt.original_character_revision,
        fence.expected_character_revision
    );
    assert_eq!(
        receipt.committed_character_revision.get(),
        fence.expected_character_revision.get() + 1
    );
    if experience.is_none() {
        assert_eq!(receipt.level_after, receipt.level_before);
    } else {
        owner.states.level_refresh.mark([fence.character_id]);
    }
    Ok((fence, receipt.committed_character_revision.get()))
}

pub(super) async fn seed_quest_prerequisites(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    values: &[(String, i64)],
    occurrence: u8,
) -> TestResult {
    seed_quest_prerequisites_and_completions(h, owner, admitted, values, &[], occurrence).await
}

pub(super) async fn seed_quest_prerequisites_and_completions(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    values: &[(String, i64)],
    completed_quests: &[String],
    occurrence: u8,
) -> TestResult {
    seed_quest_prerequisites_with_completions(h, owner, admitted, values, completed_quests, occurrence, None)
        .await
}

pub(super) async fn seed_quest_prerequisites_with_experience(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    values: &[(String, i64)],
    occurrence: u8,
    experience: i64,
) -> TestResult {
    seed_quest_prerequisites_with_completions(h, owner, admitted, values, &[], occurrence, Some(experience))
        .await
}

async fn seed_quest_prerequisites_with_completions(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    values: &[(String, i64)],
    completed_quests: &[String],
    occurrence: u8,
    experience: Option<i64>,
) -> TestResult {
    let catalogue = owner
        .quest_catalogue
        .as_ref()
        .ok_or("prerequisite catalogue")?;
    let mut tracks = BTreeMap::new();
    for (key, value) in values {
        let track = catalogue.track(key).ok_or("canonical prerequisite track")?;
        assert!((track.min..=track.max).contains(value));
        assert!(
            tracks
                .insert(key.clone(), (track.quest.clone(), *value))
                .is_none()
        );
    }
    assert!(!tracks.is_empty());
    let (fence, revision) =
        seed_quest_revision_with_experience(owner, admitted.game_session_id, occurrence, experience).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (key, (quest, value)) in &tracks {
        let changed = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND character_revision=$5::text::numeric ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision WHERE game_character_quest_tracks.quest_key=EXCLUDED.quest_key")
            .bind(fence.character_id.as_bytes().as_slice()).bind(key).bind(quest).bind(value)
            .bind(revision.to_string())
            .execute(&mut *tx).await?;
        assert_eq!(changed.rows_affected(), 1);
    }
    for quest in completed_quests {
        let hash = catalogue
            .definition_hash(quest)
            .ok_or_else(|| format!("missing canonical prerequisite quest {quest}"))?;
        let changed = sqlx::query(
            "INSERT INTO game_character_quest_states(
                character_id, quest_key, pinned_content_revision, definition_hash,
                started_character_revision, completed_character_revision, committed_character_revision
             ) SELECT character_id, $2, $3, $4, character_revision, character_revision, character_revision
               FROM game_character_roots
              WHERE character_id=encode($1,'hex')::uuid AND character_revision=$5::text::numeric",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(quest)
        .bind(catalogue.content_revision())
        .bind(hash.as_slice())
        .bind(revision.to_string())
        .execute(&mut *tx)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
    }
    tx.commit().await?;
    let stored = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    for (key, (_, value)) in tracks {
        assert_eq!(stored.tracks().get(&key), Some(&value));
    }
    for quest in completed_quests {
        let state = stored
            .states()
            .get(quest)
            .ok_or("stored prerequisite quest")?;
        assert!(state.completed);
        assert_eq!(state.pinned_content_revision, catalogue.content_revision());
        assert_eq!(Some(state.definition_hash), catalogue.definition_hash(quest));
    }
    Ok(())
}

async fn earn_rook_citizen_addon(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
    callbacks: &[RewardCallback],
    backpack: bool,
) -> TestResult {
    use super::qengine_rewards_fixtures::wire_reward;

    select_outfit_capabilities(owner, admitted)?;
    let steps: &[&str] = if backpack {
        &["backpack-start", "backpack-materials", "backpack"]
    } else {
        &["hat-start", "hat"]
    };
    let mut bags = Vec::new();
    let mut occurrence = 400;
    for step in steps {
        let key = format!("oteryn:quest-reward/l6-citizen-rook-{step}");
        let reward = callbacks
            .iter()
            .find(|row| row.key == key)
            .ok_or("Rook Citizen callback")?;
        for item in &reward.take {
            supply(owner, admitted, h, item, &mut bags, &mut occurrence).await?;
        }
        if *step == "backpack" {
            let track = &reward.state_ops.first().ok_or("Rook backpack wait")?.track;
            // Age only the timer written by Amber's successful material hand-in.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let affected = sqlx::query(
                "UPDATE game_character_quest_tracks SET value=value-7201 WHERE track_key=$1 AND value>7201",
            ).bind(track).execute(&mut *tx).await?.rows_affected();
            assert_eq!(affected, 1);
            tx.commit().await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        let (result, _, _) =
            wire_reward(owner, admitted, npc, reward, reward.outfit.is_some()).await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{key}");
    }
    Ok(())
}

async fn crystal_citizen(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    use super::classic_quests_fixtures::{install, talk};
    let (label, key) = match name {
        "qengine-rewards-qb-crystal-lubo-mission-zero" => ("lubo", "qb-citizen-backpack-materials"),
        "qengine-rewards-qb-crystal-amber-mission-zero" => {
            ("amber", "l6-citizen-rook-backpack-materials")
        }
        "qengine-rewards-qb-crystal-norma-mission-zero" => ("norma", "l6-citizen-rook-hat"),
        "qengine-rewards-qb-crystal-hanna-mission-zero"
        | "qengine-rewards-qb-crystal-hanna-completed" => ("hanna", "qb-citizen-hat"),
        "qengine-rewards-qb-crystal-lubo-completed" => ("lubo", "qb-citizen-backpack"),
        "qengine-rewards-qb-crystal-amber-completed" => ("amber", "l6-citizen-rook-backpack"),
        "qengine-rewards-qb-crystal-lubo-progress"
        | "qengine-rewards-qb-crystal-lubo-free-account" => ("lubo", "qb-citizen-backpack"),
        "qengine-rewards-qb-crystal-norma-restart" => ("norma", "l6-citizen-rook-hat"),
        _ => return Err("unknown Citizen parity case".into()),
    };
    let npc_key = format!("oteryn:npc.{label}");
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let owned_backpack = name.ends_with("lubo-progress");
    let npc = if owned_backpack {
        let [lubo, amber] =
            install(owner, admitted, [npc_key.as_str(), "oteryn:npc.amber"]).await?;
        earn_rook_citizen_addon(owner, admitted, h, amber, &callbacks, true).await?;
        lubo
    } else {
        let [npc] = install(owner, admitted, [npc_key.as_str()]).await?;
        npc
    };
    let key = format!("oteryn:quest-reward/{key}");
    let reward = callbacks
        .iter()
        .find(|row| row.key == key)
        .ok_or("Citizen reward")?;
    if name.ends_with("norma-restart") {
        use super::qengine_rewards_fixtures::wire_reward;
        select_outfit_capabilities(owner, admitted)?;
        let start = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/l6-citizen-rook-hat-start")
            .ok_or("Norma's recipe")?;
        let mut bags = Vec::new();
        let mut occurrence = 500;
        for owned in [false, true] {
            let (result, _, _) = wire_reward(owner, admitted, npc, start, false).await?;
            assert_eq!(result, NpcIntentDisposition::Ok, "Norma opens her recipe");
            for item in &reward.take {
                supply(owner, admitted, h, item, &mut bags, &mut occurrence).await?;
            }
            let before = counts(h).await?;
            let mut inventory_before = Vec::new();
            for item in &reward.take {
                inventory_before.push(quantity(h, &item.item).await?);
            }
            let (result, _, _) = wire_reward(owner, admitted, npc, reward, !owned).await?;
            if owned {
                assert_eq!(result, NpcIntentDisposition::Rejected);
                assert_eq!(counts(h).await?, before);
            } else {
                assert_eq!(result, NpcIntentDisposition::Ok);
                assert!(counts(h).await?.3 > before.3, "first hand-in earns the hat");
            }
            for (item, available) in reward.take.iter().zip(inventory_before) {
                assert_eq!(
                    quantity(h, &item.item).await?,
                    available - if owned { 0 } else { i64::from(item.count) },
                    "Norma charges only for the first hat"
                );
            }
        }
        return Ok(());
    }
    let mut progress = reward
        .storage
        .iter()
        .map(|row| (row.track.clone(), row.set))
        .collect::<Vec<_>>();

    if name.ends_with("mission-zero") {
        select_outfit_capabilities(owner, admitted)?;
        for (track, value) in &mut progress {
            *value = i64::from(!track.contains("/mission_"));
        }
        seed_quest_prerequisites(h, owner, admitted, &progress, 106).await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        let mut bags = Vec::new();
        let mut occurrence = 500;
        let mut inventory_before = Vec::new();
        for item in &reward.take {
            supply(owner, admitted, h, item, &mut bags, &mut occurrence).await?;
            inventory_before.push(quantity(h, &item.item).await?);
        }
        let (result, _, _) =
            super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, reward, false)
                .await?;
        assert_eq!(
            result,
            NpcIntentDisposition::Ok,
            "{label} accepts payment at mission zero"
        );
        for (item, available) in reward.take.iter().zip(inventory_before) {
            assert_eq!(
                quantity(h, &item.item).await?,
                available - i64::from(item.count)
            );
        }
        for state in &reward.storage {
            let value: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
            )
            .bind(&state.track)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(value, state.set);
        }
        if let Some(timer) = reward.state_ops.first() {
            let value: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
            )
            .bind(&timer.track)
            .fetch_one(&h.pool)
            .await?;
            assert!(value > 0, "{label} starts the backpack timer after payment");
        }
        return Ok(());
    }

    let lubo_payment = matches!(
        name,
        "qengine-rewards-qb-crystal-lubo-progress" | "qengine-rewards-qb-crystal-lubo-free-account"
    );
    if lubo_payment {
        for (_, value) in &mut progress {
            *value = 1;
        }
        let materials = callbacks
            .iter()
            .find(|row| row.key == "oteryn:quest-reward/qb-citizen-backpack-materials")
            .ok_or("leather payment")?;
        let leather = materials.take.first().ok_or("leather")?;
        let mut bags = Vec::new();
        let mut occurrence = 500;
        if owned_backpack {
            let start = callbacks
                .iter()
                .find(|row| row.key == "oteryn:quest-reward/qb-citizen-backpack-start")
                .ok_or("Lubo's recipe")?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, start, false)
                    .await?;
            assert_eq!(result, NpcIntentDisposition::Ok);
        }
        supply(owner, admitted, h, leather, &mut bags, &mut occurrence).await?;
        if owned_backpack {
            let before = counts(h).await?;
            let available = quantity(h, &leather.item).await?;
            let (result, _, _) = super::qengine_rewards_fixtures::wire_reward(
                owner, admitted, npc, materials, false,
            )
            .await?;
            assert_eq!(result, NpcIntentDisposition::Rejected);
            assert_eq!(counts(h).await?, before);
            assert_eq!(quantity(h, &leather.item).await?, available);
            return Ok(());
        }
    }
    seed_quest_prerequisites(h, owner, admitted, &progress, 106).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    talk(owner, admitted, npc, 110, "hi").await?;
    let before = counts(h).await?;
    let leather = "oteryn:item.tibia.i5878";
    let leather_before = quantity(h, leather).await?;
    let lines = talk(owner, admitted, npc, 111, "addon").await?;
    if name.ends_with("completed") {
        let expected = if label == "hanna" {
            "Pretty hat, isn't it?"
        } else {
            "I can only make one backpack per person"
        };
        assert!(
            lines.iter().any(|line| line.contains(expected)),
            "{lines:?}"
        );
        assert_eq!(counts(h).await?, before);
        assert_eq!(quantity(h, leather).await?, leather_before);
    } else {
        let result =
            super::qengine_rewards_fixtures::talk(owner, admitted, npc, 112, "yes").await?;
        if lubo_payment {
            assert_eq!(result, NpcIntentDisposition::Ok);
            assert_eq!(quantity(h, leather).await?, leather_before - 100);
            assert_eq!(counts(h).await?.3, before.3);
        }
    }
    Ok(())
}

pub(super) fn select_outfit_capabilities(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 6, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    Ok(())
}

async fn citizen_hat_regression(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    select_outfit_capabilities(owner, admitted)?;
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let starting = name.starts_with("qengine-rewards-qb-start-");
    let key = if starting {
        "oteryn:quest-reward/qb-citizen-hat-start"
    } else {
        "oteryn:quest-reward/qb-citizen-hat"
    };
    let hat = callbacks
        .iter()
        .find(|callback| callback.key == key)
        .ok_or("mainland hat callback")?;
    let already_owned = name.ends_with("owned-hat");
    let hanna = if already_owned {
        let [hanna, norma] = super::classic_quests_fixtures::install(
            owner,
            admitted,
            ["oteryn:npc.hanna", "oteryn:npc.norma"],
        )
        .await?;
        earn_rook_citizen_addon(owner, admitted, h, norma, &callbacks, false).await?;
        if !starting {
            let start = callbacks
                .iter()
                .find(|row| row.key == "oteryn:quest-reward/qb-citizen-hat-start")
                .ok_or("Hanna's recipe")?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, hanna, start, false)
                    .await?;
            assert_eq!(result, NpcIntentDisposition::Ok);
        }
        hanna
    } else {
        let [hanna] =
            super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.hanna"]).await?;
        hanna
    };
    let ready = hat
        .storage
        .iter()
        .map(|state| {
            let value = if !starting && state.track.ends_with("/mission_hat") {
                1
            } else {
                state.minimum
            };
            (state.track.clone(), value)
        })
        .collect::<Vec<_>>();
    if !already_owned {
        seed_quest_prerequisites(h, owner, admitted, &ready, 106).await?;
    }

    if name.ends_with("main-predecessor") {
        // Restore a historical pin alongside the progress populated by the fixture.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,committed_character_revision) SELECT character_id,$1,'content-1',decode('f03faa35abd9af89c281d3b4f7db2dd569ae32eadd9187727e7882e4c90e3ccf','hex'),character_revision,character_revision FROM game_character_roots")
            .bind(&hat.quest).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    assert_eq!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current(),
        !name.ends_with("free-account")
    );
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let mut bags = Vec::new();
    let mut occurrence = 500;
    let mut inventory_before = Vec::new();
    for item in &hat.take {
        supply(owner, admitted, h, item, &mut bags, &mut occurrence).await?;
        let available = quantity(h, &item.item).await?;
        assert!(available >= i64::from(item.count));
        inventory_before.push(available);
    }
    let (result, _, _) = super::qengine_rewards_fixtures::wire_reward(
        owner,
        admitted,
        hanna,
        hat,
        name.ends_with("main-predecessor"),
    )
    .await?;
    assert_eq!(
        result,
        if already_owned && !starting {
            NpcIntentDisposition::Rejected
        } else {
            NpcIntentDisposition::Ok
        },
        "{name}"
    );
    let hat_key = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-reward/qb-citizen-hat")
        .and_then(|callback| callback.outfit.as_ref())
        .ok_or("mainland hat reward")?
        .grant_key(2);
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1",
    )
    .bind(hat_key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, i64::from(already_owned || !starting));
    for state in &hat.storage {
        let value: i64 =
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(&state.track)
                .fetch_one(&h.pool)
                .await?;
        let prior = ready
            .iter()
            .find(|(track, _)| *track == state.track)
            .ok_or("prior track")?
            .1;
        assert_eq!(
            value,
            if already_owned && !starting {
                prior
            } else {
                state.set
            }
        );
    }
    for (item, available) in hat.take.iter().zip(inventory_before) {
        assert_eq!(
            quantity(h, &item.item).await?,
            if already_owned {
                available
            } else {
                available - i64::from(item.count)
            },
        );
    }
    Ok(())
}

fn outfit_loot_creature(family: &str, item: &str) -> Option<&'static str> {
    match (family, item) {
        ("barbarian" | "warrior", "oteryn:item.tibia.i5884") => Some("souleater"),
        ("barbarian", "oteryn:item.tibia.i5885") => Some("undead_gladiator"),
        ("barbarian", "oteryn:item.tibia.i5893") => Some("behemoth"),
        ("warrior", "oteryn:item.tibia.i5899") => Some("tortoise"),
        ("warrior", "oteryn:item.tibia.i5925") => Some("bonebeast"),
        _ => None,
    }
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    name: &str,
) -> TestResult {
    if name == "qengine-rewards-qb-creature-loot" {
        for (index, (creature, item)) in [
            ("merlkin", 3348),
            ("dworc_voodoomaster", 3403),
            ("faun", 5014),
            ("souleater", 5884),
            ("undead_gladiator", 5885),
            ("behemoth", 5893),
            ("tortoise", 5899),
            ("bonebeast", 5925),
            ("rotworm", 3374),
        ]
        .into_iter()
        .enumerate()
        {
            let key = format!("oteryn:item.tibia.i{item}");
            super::l6_tomb_native_fixtures::hunt_loot(
                owner,
                admitted,
                h,
                creature,
                &key,
                1,
                20_000 + 4 * u64::try_from(index)?,
            )
            .await?;
            assert!(
                quantity(h, &key).await? > 0,
                "{creature} materialized {item}"
            );
        }
        return Ok(());
    }
    if name.ends_with("-main-outfit-pin") {
        return Box::pin(super::outfit_participant_pins_fixtures::exercise(
            owner, admitted, h, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-qb-crystal-") {
        return Box::pin(crystal_citizen(owner, admitted, h, name)).await;
    }
    if matches!(
        name,
        "qengine-rewards-qb-main-predecessor"
            | "qengine-rewards-qb-owned-hat"
            | "qengine-rewards-qb-free-account"
            | "qengine-rewards-qb-start-owned-hat"
            | "qengine-rewards-qb-start-free-account"
    ) {
        return Box::pin(citizen_hat_regression(owner, admitted, h, name)).await;
    }
    let (family, steps, look): (&str, &[StoryStep], u16) = match name {
        "qengine-rewards-l2-wizard-skull-story" => (
            "wizard",
            &[
                ("start", None, None, None),
                ("shield", Some((3436, 1)), None, None),
                ("mail", Some((3386, 1)), None, None),
                ("legs", Some((3382, 1)), None, None),
                ("skull", Some((3006, 1)), None, Some(2)),
                ("flowers-start", None, None, None),
                ("flowers", Some((5922, 50)), None, Some(1)),
            ],
            149,
        ),
        "qengine-rewards-l2-battle-mage-story" => (
            "battle-mage",
            &[
                ("report-isle", None, None, None),
                ("report-fishmen", None, None, None),
                ("report-asuri", None, None, None),
                ("report-order", None, None, None),
                ("report-desert", None, None, None),
                ("report-museum", None, None, None),
                ("base", None, None, Some(0)),
                ("book", Some((28792, 5)), None, Some(1)),
                ("epaulettes-complete", Some((28793, 20)), None, Some(2)),
            ],
            1070,
        ),
        "qengine-rewards-l2-festive-story" => (
            "festive",
            &[
                ("base", None, None, Some(0)),
                ("mask-start", None, Some((25088, 3)), None),
                ("mask", Some((25088, 3)), None, Some(1)),
                ("feather-start", None, Some((25089, 50)), None),
                ("feather", Some((25089, 50)), None, Some(2)),
            ],
            929,
        ),
        "qengine-rewards-l2-elementalist-story" => (
            "elementalist",
            &[
                ("start", None, None, None),
                ("base", Some((12601, 20)), None, Some(0)),
                ("cap", Some((12599, 1)), None, Some(1)),
                ("staff", Some((12803, 1)), None, Some(2)),
            ],
            433,
        ),
        "qengine-rewards-l3-demon-story" => (
            "demon",
            &[
                ("base", None, None, Some(0)),
                ("shield", None, None, Some(1)),
                ("helmet-complete", None, None, Some(2)),
            ],
            542,
        ),
        "qengine-rewards-l3-demon-helmet-first-story" => (
            "demon",
            &[
                ("base", None, None, Some(0)),
                ("helmet", None, None, Some(2)),
                ("shield-complete", None, None, Some(1)),
            ],
            542,
        ),
        "qengine-rewards-l3-glooth-engineer-story" => (
            "glooth-engineer",
            &[
                ("base", None, None, Some(0)),
                ("second", None, None, Some(2)),
                ("first-high", None, None, Some(1)),
            ],
            618,
        ),
        "qengine-rewards-l3-dark-trails-story" => (
            "glooth-engineer",
            &[
                ("base", None, None, Some(0)),
                ("first-low", None, None, Some(1)),
                ("second-after-first", None, None, Some(2)),
            ],
            618,
        ),
        "qengine-rewards-l10-golden-story" => (
            "golden",
            &[
                ("base", None, None, Some(0)),
                ("boots", None, None, Some(1)),
                ("helmet", None, None, Some(2)),
            ],
            1211,
        ),
        "qengine-rewards-l4-nobleman-story" => (
            "nobleman",
            &[
                ("first-start", None, None, None),
                ("first", None, None, Some(1)),
                ("second-start", None, None, None),
                ("second", None, None, Some(2)),
            ],
            140,
        ),
        "qengine-rewards-l4-royal-costume-story" => (
            "royal-costume",
            &[
                ("base", Some((22516, 15000)), Some((22721, 12500)), Some(0)),
                ("shield", Some((22516, 7500)), Some((22721, 6250)), Some(1)),
                ("crown", Some((22516, 7500)), Some((22721, 6250)), Some(2)),
            ],
            1456,
        ),
        "qengine-rewards-l4-pirate-story" => (
            "pirate",
            &[
                ("base", None, None, Some(0)),
                ("sabre-start", None, None, None),
                ("eye-patches", Some((6098, 100)), None, None),
                ("peg-legs", Some((6126, 100)), None, None),
                ("hooks", Some((6097, 100)), None, None),
                ("sabre", None, None, Some(1)),
                ("hat-start", None, None, None),
                ("hat", None, None, Some(2)),
            ],
            155,
        ),
        "qengine-rewards-l5-oriental-story" => (
            "oriental",
            &[
                ("female-first-start", None, None, None),
                ("female-comb", Some((5945, 1)), None, Some(1)),
                ("female-second-start", None, None, None),
                ("female-ape-fur", Some((5883, 100)), None, None),
                ("female-fish-fins", Some((5895, 100)), None, None),
                ("female-wings", Some((5891, 2)), None, None),
                ("female-blue-cloth", Some((5912, 100)), None, Some(2)),
            ],
            150,
        ),
        "qengine-rewards-l5-norseman-story" => (
            "norseman",
            &[
                ("base", Some((7289, 1)), None, Some(0)),
                ("first-shards", Some((7290, 5)), None, None),
                ("first-reward", None, None, Some(1)),
                ("second-shards", Some((7290, 10)), None, None),
                ("second-reward", None, None, Some(2)),
            ],
            252,
        ),
        "qengine-rewards-l6-druid-rook-story" => (
            "druid-rook",
            &[
                ("start", None, None, None),
                ("body", Some((5896, 50)), Some((5897, 50)), Some(1)),
            ],
            148,
        ),
        "qengine-rewards-l8-hunter-female-story" => (
            "hunter",
            &[
                ("start", None, None, None),
                ("crossbow", Some((5947, 1)), None, None),
                ("leather", Some((5876, 100)), Some((5948, 100)), None),
                ("wings", Some((5891, 5)), None, None),
                ("hat", None, None, Some(2)),
                ("gloves", Some((5875, 1)), None, Some(1)),
            ],
            137,
        ),
        "qengine-rewards-l8-hunter-male-story" => (
            "hunter",
            &[
                ("start", None, None, None),
                ("crossbow", Some((5947, 1)), None, None),
                ("leather", Some((5876, 100)), Some((5948, 100)), None),
                ("wings", Some((5891, 5)), None, None),
                ("hat", None, None, Some(1)),
                ("elane-gloves", Some((5875, 1)), None, Some(2)),
            ],
            129,
        ),
        "qengine-rewards-l8-mage-male-story" => (
            "mage",
            &[
                ("male-start", None, None, None),
                ("male-wand-start", None, None, None),
                ("male-wands", None, None, None),
                ("male-sulphur", Some((5904, 10)), None, None),
                ("male-soul", Some((5809, 1)), None, None),
                ("male-ankhs", Some((3077, 20)), None, None),
                ("male-ritual", None, None, Some(1)),
                ("male-hat", Some((5903, 1)), None, Some(2)),
            ],
            130,
        ),
        "qengine-rewards-l8-mage-female-story" => (
            "mage",
            &[
                ("female-belt-start", None, None, None),
                ("female-belt", Some((5958, 1)), None, Some(1)),
                ("female-hat-start", None, None, None),
                ("female-wings", Some((5894, 70)), None, None),
                ("female-cloth", Some((5911, 20)), None, None),
                ("female-fur", Some((5883, 40)), None, None),
                ("female-orchids", Some((5922, 35)), None, None),
                ("female-yarn", Some((5886, 10)), None, None),
                ("female-lizard", Some((5881, 60)), None, None),
                ("female-scales", Some((5882, 40)), None, None),
                ("female-sulphur", Some((5904, 15)), None, None),
                ("female-vampire", Some((5905, 30)), None, None),
                ("female-hat", None, None, Some(2)),
            ],
            138,
        ),
        "qengine-rewards-l8-dream-warden-story" | "qengine-rewards-l8-dream-warden-reset-story" => (
            "dream-warden",
            &[
                ("base", None, None, Some(0)),
                ("mask", Some((20276, 1)), None, Some(1)),
                ("claw", Some((20275, 1)), None, Some(2)),
            ],
            578,
        ),
        "qengine-rewards-l7-knight-story" => (
            "knight",
            &[
                ("sword-start", None, None, None),
                ("sword", Some((5892, 1)), Some((5880, 100)), Some(1)),
                ("helmet-start", None, None, None),
                ("fangs", Some((5893, 100)), None, None),
                ("helmet", Some((5924, 1)), None, None),
                ("sweat", Some((5885, 1)), None, None),
                ("steel", Some((5887, 1)), None, None),
                ("helmet-work", None, None, None),
                ("helmet-reward", None, None, Some(2)),
            ],
            139,
        ),
        "qengine-rewards-l7-druid-story" => (
            "druid",
            &[
                ("body-start", None, None, None),
                ("body", Some((5896, 50)), Some((5897, 50)), Some(1)),
                ("hat-start", None, None, None),
                ("griffinclaw", Some((5937, 1)), None, None),
                ("water-start", None, None, None),
                ("water", Some((5939, 1)), None, None),
                ("dust-start", None, None, None),
                ("dust", Some((5906, 100)), None, None),
                ("chain-start", None, None, None),
                ("chain", Some((5940, 1)), None, None),
                ("language", None, None, None),
                ("hat-female", None, None, Some(2)),
            ],
            148, // Female Druid, matching the hat-female reward.
        ),
        "qengine-rewards-l7-assassin-story" => (
            "assassin",
            &[
                ("base-start", None, None, None),
                ("eyes", Some((5898, 30)), None, None),
                ("scales", Some((5882, 10)), None, None),
                ("lizard", Some((5881, 30)), None, None),
                ("fins", Some((5895, 20)), None, None),
                ("vampire", Some((5905, 20)), None, None),
                ("demon", Some((5906, 10)), None, None),
                ("sweat", Some((5885, 1)), None, None),
                ("base", None, None, Some(0)),
                ("first-start", None, None, None),
                ("blue", Some((5912, 50)), None, None),
                ("green", Some((5910, 50)), None, None),
                ("red", Some((5911, 50)), None, None),
                ("brown", Some((5913, 50)), None, None),
                ("yellow", Some((5914, 50)), None, None),
                ("white", Some((5909, 50)), None, None),
                ("yarn", Some((5886, 10)), None, Some(1)),
                ("second-start", None, None, None),
                ("second", Some((5804, 1)), Some((5930, 1)), Some(2)),
            ],
            156,
        ),
        "qengine-rewards-l6-beggar-female-story" => (
            "beggar",
            &[
                ("start", None, None, None),
                ("cloth", Some((5913, 20)), None, None),
                ("leather", Some((5878, 50)), None, None),
                ("wings", Some((5894, 10)), None, None),
                ("blossoms", Some((5921, 30)), None, None),
                ("base", None, None, Some(0)),
                ("first-start", None, None, None),
                ("first-materials", Some((5883, 100)), None, None),
                ("dress", None, None, Some(1)),
                ("staff-start", None, None, None),
                ("staff", Some((6107, 1)), None, Some(2)),
            ],
            157,
        ),
        "qengine-rewards-l6-beggar-male-story" => (
            "beggar",
            &[
                ("start", None, None, None),
                ("cloth", Some((5913, 20)), None, None),
                ("leather", Some((5878, 50)), None, None),
                ("wings", Some((5894, 10)), None, None),
                ("blossoms", Some((5921, 30)), None, None),
                ("base", None, None, Some(0)),
                ("first-start", None, None, None),
                ("first-materials", Some((5883, 100)), None, None),
                ("beard-start", None, None, None),
                ("beard", None, None, Some(1)),
                ("staff-start", None, None, None),
                ("staff", Some((6107, 1)), None, Some(2)),
            ],
            153,
        ),
        "qengine-rewards-l6-citizen-rook-story" => (
            "citizen-rook",
            &[
                ("backpack-start", None, None, None),
                ("backpack-materials", Some((5878, 100)), None, None),
                ("backpack", None, None, Some(1)),
                ("hat-start", None, None, None),
                ("hat", None, None, Some(2)),
            ],
            136,
        ),
        // TibiaWiki `Barbarian_Outfits_Quest/Spoiler`: Bron's wig and Ajax's axe near Northport.
        "qengine-rewards-qb-barbarian-story" => (
            "barbarian",
            &[
                ("bron-start", None, None, None),
                ("ajax-please", None, None, None),
                ("ajax-wait", None, None, None),
                ("bron-person", None, None, None),
                ("ajax-gelagos", None, None, None),
                ("bron-spirit", Some((5884, 1)), None, None),
                ("bron-task", None, None, None),
                ("bron-cloth", Some((5911, 50)), None, None),
                ("bron-yarn", Some((5886, 10)), None, None),
                ("bron-sweat", Some((5885, 1)), None, None),
                ("bron-wig", None, None, Some(2)),
                ("ajax-axe-start", None, None, None),
                ("ajax-ore", Some((5880, 100)), None, None),
                ("ajax-crude-iron", Some((5892, 1)), None, None),
                ("ajax-fangs", Some((5893, 50)), None, None),
                ("ajax-leather", Some((5876, 50)), None, None),
                ("ajax-axe", None, None, Some(1)),
            ],
            147,
        ),
        // TibiaWiki `Citizen_Outfits_Quest/Spoiler`: Lubo and Hanna on the mainland.
        "qengine-rewards-qb-citizen-story" => (
            "citizen",
            &[
                ("backpack-start", None, None, None),
                ("backpack-materials", Some((5878, 100)), None, None),
                ("backpack", None, None, Some(1)),
                ("hat-start", None, None, None),
                ("hat", Some((3374, 1)), None, Some(2)),
            ],
            136,
        ),
        // TibiaWiki `Warrior_Outfits_Quest/Spoiler`: Trisha, Cornelia and Morgan.
        "qengine-rewards-qb-warrior-story" => (
            "warrior",
            &[
                ("shoulder-start", None, None, None),
                ("shoulder-bones", Some((5925, 100)), None, None),
                ("shoulder-shells", Some((5899, 100)), None, None),
                ("shoulder-spirit", Some((5884, 1)), None, None),
                ("shoulder-claw", Some((5919, 1)), None, None),
                ("shoulder-work", None, None, None),
                ("shoulder", None, None, Some(1)),
                ("sword-start", None, None, None),
                ("sword", Some((5887, 1)), Some((5880, 100)), Some(2)),
            ],
            142,
        ),
        _ => return Err("unknown outfit story".into()),
    };
    let outfit_family = if family == "druid-rook" {
        "druid".to_owned()
    } else if family == "citizen-rook" {
        "citizen".to_owned()
    } else {
        family.replace('-', "_")
    };
    // Independent story expectations determine earned bits, not the production callbacks.
    let expected_addons = steps
        .iter()
        .filter_map(|(_, _, _, addon)| *addon)
        .fold(0, |mask, addon| mask | addon);
    let all = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let mut callbacks = Vec::<RewardCallback>::new();
    let mut outfit_requirements = BTreeMap::new();
    for (suffix, take, present, addon) in steps {
        let batch = if name.starts_with("qengine-rewards-l10-") {
            "l10"
        } else if name.starts_with("qengine-rewards-l8-") {
            "l8"
        } else if name.starts_with("qengine-rewards-l7-") {
            "l7"
        } else if name.starts_with("qengine-rewards-l6-") {
            "l6"
        } else if name.starts_with("qengine-rewards-l5-") {
            "l5"
        } else if name.starts_with("qengine-rewards-l4-") {
            "l4"
        } else if name.starts_with("qengine-rewards-l3-") {
            "l3"
        } else if name.starts_with("qengine-rewards-qb-") {
            "qb"
        } else {
            "l2"
        };
        let mut key = if family == "hunter" && *suffix == "gloves" && name.contains("-female-") {
            "oteryn:quest-reward/chosen/hunter-outfits/elane-gloves".into()
        } else if family == "dream-warden" && *suffix == "base" {
            "oteryn:quest-reward/q115-dream-warden-base".into()
        } else if family == "knight" && *suffix == "sword" {
            "oteryn:quest-reward/knight-sword".into()
        } else if family == "pirate" && *suffix == "sabre" {
            "oteryn:quest-reward/pirate-sabre".into()
        } else {
            format!("oteryn:quest-reward/{batch}-{family}-{suffix}")
        };
        if let Some((track, terminal)) = other_outfit_addon(&key) {
            let completed_other = callbacks.iter().any(|callback| {
                callback.storage.iter().any(|state| state.track == track && state.set == terminal)
            });
            if completed_other {
                key.push_str("-full-outfit");
            }
            outfit_requirements.insert(key.clone(), Requirement {
                track: track.into(),
                minimum: if completed_other { terminal } else { -1 },
                maximum: if completed_other { terminal } else { terminal - 1 },
            });
        }
        let callback = all
            .iter()
            .find(|c| c.key == key)
            .cloned()
            .ok_or_else(|| format!("missing story reward {key}"))?;
        let amount =
            |item: &(u16, u16)| oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount {
                fluid_subtype: None,

                item: format!("oteryn:item.tibia.i{}", item.0),
                count: item.1,
            };
        let mut expected_take = take.iter().map(amount).collect::<Vec<_>>();
        if family == "mage" && *suffix == "male-wands" {
            expected_take = [3065, 3066, 3067, 3069, 3070, 3071, 3072, 3073, 3074, 3075]
                .iter()
                .map(|id| amount(&(*id, 1)))
                .collect();
        }
        if family == "hunter" && *suffix == "hat" {
            expected_take = [(5887, 1), (5888, 1), (5889, 1)]
                .iter()
                .map(amount)
                .collect();
        }
        if matches!(family, "citizen-rook" | "citizen") && *suffix == "hat" {
            expected_take = [(3374, 1), (5902, 50), (5890, 100)]
                .iter()
                .map(amount)
                .collect();
        }
        if family == "barbarian" && *suffix == "bron-cloth" {
            expected_take = [(5910, 50), (5911, 50)].iter().map(amount).collect();
        }
        if family == "pirate" && *suffix == "hat" {
            expected_take = [(6101, 1), (6102, 1), (6100, 1), (6099, 1)]
                .iter()
                .map(amount)
                .collect();
        }
        if matches!(
            family,
            "royal-costume" | "druid-rook" | "druid" | "knight" | "assassin" | "hunter" | "warrior"
        ) {
            expected_take.extend(present.iter().map(amount));
        }
        assert_eq!(callback.take, expected_take);
        assert_eq!(
            callback.present,
            if matches!(
                family,
                "royal-costume"
                    | "druid-rook"
                    | "druid"
                    | "knight"
                    | "assassin"
                    | "hunter"
                    | "warrior"
            ) {
                vec![]
            } else {
                present.iter().map(amount).collect::<Vec<_>>()
            }
        );
        let expected_targets: Vec<(&str, u8, &str)> = match (family, *suffix) {
            ("hunter", "hat") => vec![("hunter", 1, "male"), ("hunter", 2, "female")],
            ("hunter", "gloves" | "elane-gloves") => {
                vec![("hunter", 2, "male"), ("hunter", 1, "female")]
            }
            ("mage", "male-ritual") => vec![("mage", 1, "male"), ("summoner", 1, "female")],
            ("mage", "male-hat") => vec![("mage", 2, "male"), ("summoner", 2, "female")],
            ("mage", "female-belt") => vec![("mage", 1, "female"), ("summoner", 1, "male")],
            ("mage", "female-hat") => vec![("mage", 2, "female"), ("summoner", 2, "female")],
            _ => vec![],
        };
        if expected_targets.is_empty() {
            assert_eq!(callback.outfit.as_ref().map(|o| o.addons), *addon);
            assert!(callback.outfits.is_empty());
        } else {
            let actual = serde_json::to_value(&callback.outfits)?;
            let expected=expected_targets.iter().map(|(family,bit,sex)|serde_json::json!({"outfit":format!("oteryn:outfit.{family}"),"addons":bit,"sex":sex})).collect::<Vec<_>>();
            assert_eq!(
                actual,
                serde_json::json!(expected),
                "exact source looktype targets"
            );
            assert!(callback.outfit.is_none());
        }
        let expected_give = match (family, *suffix) {
            ("druid", "hat-start") => Some(4867),
            ("druid", "water-start") => Some(5938),
            _ => None,
        };
        assert_eq!(
            callback
                .give
                .as_ref()
                .map(|g| (g.item.clone(), g.count, g.contents.len())),
            expected_give.map(|id| (format!("oteryn:item.tibia.i{id}"), 1, 0)),
            "exact source quest gift"
        );

        if batch == "qb" {
            assert_eq!(
                callback.requires_premium,
                family != "citizen",
                "Premium gate for {}",
                callback.key
            );
        }
        if family == "beggar" && *suffix == "first-materials" {
            assert_eq!(
                serde_json::to_value(&callback)?["fee"],
                serde_json::json!({"gold":20000,"include_bank":true})
            );
            assert!(callback.requires_premium);
        }
        if family == "beggar" && *suffix == "first-start" {
            assert_eq!(callback.requires_outfits, vec!["oteryn:outfit.beggar"]);
        }
        if family == "golden" {
            assert_eq!(
                serde_json::to_value(&callback)?["fee"],
                serde_json::json!({"gold": if *suffix == "base" {500000000} else {250000000}, "include_bank":true})
            );
            assert!(!callback.requires_premium);
        }
        if family == "nobleman" && addon.is_some() {
            let value = serde_json::to_value(&callback)?;
            assert_eq!(
                value.get("fee"),
                Some(&serde_json::json!({"gold":150000,"include_bank":false})),
                "exact source carried-money charge"
            );
        }
        if family == "battle-mage" && *suffix == "base" {
            assert_eq!(
                callback.achievement.as_deref(),
                Some("oteryn:achievement/battle_mage")
            );
        }
        let mut expected = if family == "battle-mage" && matches!(*suffix, "book" | "epaulettes-complete") {
            let completes = *suffix == "epaulettes-complete";
            vec![
                Requirement {
                    track: format!("{LIBRARY}library_permission"),
                    minimum: 7,
                    maximum: 7,
                },
                Requirement {
                    track: format!(
                        "oteryn:quest-progress/quest/u11_80/battle_mage_outfits/addon{}",
                        if completes { 1 } else { 2 }
                    ),
                    minimum: if completes { 1 } else { -1 },
                    maximum: i64::from(completes),
                },
            ]
        } else if family == "knight"
            && matches!(
                *suffix,
                "helmet-start" | "fangs" | "helmet" | "sweat" | "steel"
            )
        {
            vec![Requirement {
                track: "oteryn:quest-progress/quest/u7_6/the_ape_city/questline".into(),
                minimum: 16,
                maximum: 18,
            }]
        } else if family == "assassin" && *suffix == "first-start" {
            vec![Requirement {
                track: format!("{SHATTERED}shipwrecked"),
                minimum: 2,
                maximum: 2,
            }]
        } else if family == "assassin" && *suffix == "second-start" {
            vec![Requirement {
                track: "oteryn:quest-progress/quest/u7_8/assassin_outfits/assassin_first_addon"
                    .into(),
                minimum: 8,
                maximum: 8,
            }]
        } else if family == "festive" && *suffix != "base" {
            vec![Requirement {
                track: FEATHERS.into(),
                minimum: 2,
                maximum: 2,
            }]
        } else if family == "demon" && *suffix != "base" {
            let complete = suffix.ends_with("-complete");
            let (other, done) = if suffix.starts_with("shield") {
                (DEMON_OAK, 4)
            } else {
                (DEMON_HELMET, 2)
            };
            vec![
                Requirement {
                    track: ANNIHILATOR.into(),
                    minimum: 2,
                    maximum: 2,
                },
                Requirement {
                    track: other.into(),
                    minimum: if complete { done } else { -1 },
                    maximum: if complete { done } else { done - 1 },
                },
            ]
        } else if family == "dream-warden" && *suffix == "base" {
            ["waters-of-life", "private-investigator", "mend-broken-dreams", "ancient-dreams"]
                .iter().map(|name| Requirement {
                    track: format!("oteryn:quest-progress/roshamuul/dream-warden/{name}"),
                    minimum: 1,
                    maximum: 1,
                }).collect()
        } else if family == "pirate" && *suffix == "base" {
            vec![
                Requirement {
                    track: format!("{SHATTERED}access_to_laguna_island"),
                    minimum: 1,
                    maximum: 1,
                },
                Requirement {
                    track: format!("{SHATTERED}rays_mission4"),
                    minimum: 5,
                    maximum: 5,
                },
            ]
        } else if family == "norseman" && *suffix == "base" {
            (1..=4)
                .map(|n| Requirement {
                    track: format!("{ICE_ISLANDS}obelisk0{n}"),
                    minimum: 5,
                    maximum: 5,
                })
                .collect()
        } else if family == "oriental" && suffix.ends_with("first-start") {
            vec![Requirement {
                track: ORC_POWDER.into(),
                minimum: 35,
                maximum: i64::from(i32::MAX),
            }]
        } else if family == "glooth-engineer" {
            if *suffix == "base" {
                vec![Requirement {
                    track: format!("{DARK}mission18"),
                    minimum: 1,
                    maximum: 1,
                }]
            } else {
                let mut expected = vec![
                    Requirement {
                        track: format!("{DARK}outfit"),
                        minimum: 1,
                        maximum: 1,
                    },
                    Requirement {
                        track: VOTES.into(),
                        minimum: if *suffix == "first-low" { 3 } else { 6 },
                        maximum: if *suffix == "first-low" {
                            5
                        } else {
                            i64::from(i32::MAX)
                        },
                    },
                ];
                if suffix.starts_with("second") {
                    let value = if *suffix == "second-after-first" { 1 } else { -1 };
                    expected.push(Requirement {
                        track: "oteryn:quest-progress/quest/u10_50/glooth_engineer_outfits/addon1".into(),
                        minimum: value,
                        maximum: if *suffix == "second-after-first" { 1 } else { 0 },
                    });
                }
                if *suffix == "first-high" {
                    expected.push(Requirement {
                        track: "oteryn:quest-progress/quest/u10_50/glooth_engineer_outfits/addon2"
                            .into(),
                        minimum: 1,
                        maximum: 1,
                    });
                }
                expected
            }
        } else {
            vec![]
        };
        if let Some(requirement) = outfit_requirements.get(&callback.key) {
            expected.push(requirement.clone());
        }
        assert_eq!(
            requirements(&callback)?,
            expected,
            "exact source prerequisites"
        );
        callbacks.push(callback);
    }
    if family == "oriental" {
        for callback in &callbacks {
            assert_eq!(
                serde_json::to_value(callback)?
                    .get("creation_sex")
                    .and_then(|v| v.as_str()),
                Some("female")
            );
        }
    }
    // Build one fixed catalogue for the whole story. Only external prerequisite
    // quests are arranged; the outfit's own stages run through actual NPC commands.
    let canonical = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    let mut tracks = BTreeMap::new();
    let mut transitions = Vec::new();
    let mut readonly = None;
    for callback in &callbacks {
        let required = requirements(callback)?;
        if readonly.is_none() {
            readonly = required.iter()
                .find(|state| Some(*state) != outfit_requirements.get(&callback.key))
                .cloned();
        }
        let keys = std::iter::once(callback.key.clone()).chain(
            callback.participants.iter().enumerate().map(|(i, _)| {
                oteryn_gameplay_quests::quest::reward_callbacks::participant_key(&callback.key, i)
            }),
        );
        for key in keys {
            let transition = canonical
                .transition(&key)
                .cloned()
                .ok_or("canonical transition")?;
            for effect in &transition.effects {
                tracks.insert(
                    effect.track.clone(),
                    canonical
                        .track(&effect.track)
                        .cloned()
                        .ok_or("effect owner track")?,
                );
            }
            transitions.push(transition);
        }
        for requirement in required {
            tracks.insert(
                requirement.track.clone(),
                canonical
                    .track(&requirement.track)
                    .cloned()
                    .ok_or("prerequisite track")?,
            );
        }
    }
    let mut clock_fixtures = BTreeMap::new();
    for callback in &callbacks {
        for operation in &callback.state_ops {
            if let oteryn_gameplay_quests::quest::reward_callbacks::StateCondition::ElapsedAtLeast { seconds } = operation.from {
                let now:i64=sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint").fetch_one(&h.pool).await?;
                let key=format!("oteryn:quest-transition/qengine2-story/clock-advance-{}",clock_fixtures.len());
                transitions.push(QuestTransition {
                    world_change: None, key:key.clone(),quest:callback.quest.clone(),
                    effects:vec![QuestEffect {track:operation.track.clone(),from:QuestComparison::Any,
                        effect:QuestEffectKind::Set(now-i64::from(seconds)-1)}],completes:false,experience:None});
                clock_fixtures.insert(callback.key.clone(),(operation.track.clone(),seconds,key));
            }
        }
    }
    if family == "oriental" {
        let opposite = all
            .iter()
            .find(|c| c.key == "oteryn:quest-reward/l5-oriental-male-first-start")
            .ok_or("male source counterpart")?;
        transitions.push(
            canonical
                .transition(&opposite.key)
                .cloned()
                .ok_or("male transition")?,
        );
        for (i, _) in opposite.participants.iter().enumerate() {
            transitions.push(
                canonical
                    .transition(
                        &oteryn_gameplay_quests::quest::reward_callbacks::participant_key(
                            &opposite.key,
                            i,
                        ),
                    )
                    .cloned()
                    .ok_or("male participant")?,
            );
        }
    }
    let initial: Vec<(String, i64)> = if family == "battle-mage" {
        [
            ("small_islands/questline", 3),
            ("liquid_death/questline", 7),
            ("asuras/questline", 6),
            ("falcon_bastion/questline", 2),
            ("darashia/questline", 8),
            ("mo_ta/questline", 7),
        ]
        .into_iter()
        .map(|(key, value)| (format!("{LIBRARY}{key}"), value))
        .collect()
    } else if family == "dream-warden" {
        requirements(callbacks.first().ok_or("base outfit")?)?
            .into_iter().map(|r| (r.track, r.minimum)).collect()
    } else if family == "festive" {
        vec![(FEATHERS.into(), 1)]
    } else if family == "norseman" {
        std::iter::once((format!("{ICE_ISLANDS}questline"), 39))
            .chain((1..=4).map(|n| (format!("{ICE_ISLANDS}obelisk0{n}"), 5)))
            .collect()
    } else if family == "knight" {
        vec![(
            "oteryn:quest-progress/quest/u7_6/the_ape_city/questline".into(),
            16,
        )]
    } else if family == "assassin" {
        vec![(format!("{SHATTERED}shipwrecked"), 2)]
    } else if family == "oriental" {
        vec![(ORC_POWDER.into(), 35)]
    } else if family == "pirate" {
        vec![
            (format!("{SHATTERED}access_to_laguna_island"), 1),
            (format!("{SHATTERED}rays_mission4"), 5),
        ]
    } else if family == "demon" {
        vec![
            (ANNIHILATOR.into(), 1),
            (DEMON_HELMET.into(), 1),
            (DEMON_OAK.into(), 3),
        ]
    } else if family == "glooth-engineer" {
        vec![
            (format!("{DARK}mission18"), 1),
            (
                VOTES.into(),
                if name.contains("dark-trails") { 3 } else { 6 },
            ),
        ]
    } else {
        vec![]
    };
    // Ice Islands, Ape City, The Secret Library, The Demon Oak, Shattered Isles and
    // Roshamuul own these prerequisite tracks. Arrange their prior progress as saved
    // state before exercising the outfit hand-ins.
    let import_prerequisites = matches!(
        family,
        "assassin" | "battle-mage" | "demon" | "dream-warden" | "norseman" | "knight"
    );
    let mut setup = BTreeMap::<String, Vec<QuestEffect>>::new();
    for (key, value) in initial.iter().filter(|_| !import_prerequisites) {
        let track = tracks.get(key).ok_or("setup track")?;
        setup
            .entry(track.quest.clone())
            .or_default()
            .push(QuestEffect {
                track: key.clone(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(*value),
            });
    }
    let mut setup_keys = Vec::new();
    for (index, (quest, effects)) in setup.into_iter().enumerate() {
        let key = format!("oteryn:quest-transition/qengine2-story/setup-{index}");
        setup_keys.push(key.clone());
        transitions.push(QuestTransition {
            world_change: None,
            key,
            quest,
            effects,
            completes: false,
            experience: None,
        });
    }
    if let Some(required) = &readonly
        && !import_prerequisites
    {
        let track = tracks.get(&required.track).ok_or("read track")?;
        assert!(required.minimum > track.min);
        for (key, value) in [
            ("lower", required.minimum - 1),
            ("restore", required.minimum),
        ] {
            transitions.push(QuestTransition {
                world_change: None,
                key: format!("oteryn:quest-transition/qengine2-story/{key}"),
                quest: track.quest.clone(),
                effects: vec![QuestEffect {
                    track: required.track.clone(),
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::Set(value),
                }],
                completes: false,
                experience: None,
            });
        }
    }
    if name == "qengine-rewards-l3-dark-trails-story" {
        transitions.push(QuestTransition {
            world_change: None,
            key: "oteryn:quest-transition/qengine2-story/vote-six".into(),
            quest: tracks.get(VOTES).ok_or("votes owner")?.quest.clone(),
            effects: vec![QuestEffect {
                track: VOTES.into(),
                from: QuestComparison::Eq(3),
                effect: QuestEffectKind::Set(6),
            }],
            completes: false,
            experience: None,
        });
    }
    owner.quest_catalogue = Some(Arc::new(
        QuestStateCatalogue::new(
            canonical.content_revision(),
            tracks.values().cloned().collect(),
            transitions,
        )
        .map_err(debug)?,
    ));
    if family == "royal-costume" {
        assert!(
            setup_keys.is_empty(),
            "the complete Royal Costume story starts without seeded quest progress"
        );
        let version: String = sqlx::query_scalar("SELECT version()")
            .fetch_one(&h.pool)
            .await?;
        eprintln!("QENGINE2_N3_ROYAL_COSTUME_POSTGRES {version}");
        let started: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_states WHERE quest_key='oteryn:quest.royal_costume_outfits_quest'").fetch_one(&h.pool).await?;
        assert_eq!(
            started, 0,
            "no pre-completed or pre-started Royal Costume quest"
        );
    }
    for (index, key) in setup_keys.iter().enumerate() {
        commit_fixture(owner, admitted, key, 9000 + u64::try_from(index)?).await?;
    }
    if import_prerequisites {
        assert!(setup_keys.is_empty());
        seed_quest_prerequisites(h, owner, admitted, &initial, 106).await?;
    }
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    select_outfit_capabilities(owner, admitted)?;
    // Earn ordinary carrying capacity through the real progression owner for
    // the largest source recipes, preserving every native weight check.
    if matches!(
        family,
        "barbarian"
            | "battle-mage"
            | "festive"
            | "royal-costume"
            | "pirate"
            | "oriental"
            | "knight"
            | "hunter"
            | "mage"
            | "shaman"
            | "warrior"
    ) {
        // The fixture carries full source batches and a surplus unit to verify exact
        // consumption. Trisha's 100 hardened bones alone weigh 600 oz. Muriel serves level 40.
        let carrying_level = if family == "royal-costume" { 200 } else { 50 };
        earn_level(owner, admitted, authority, carrying_level).await?;
    }
    if family == "oriental" {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?;
        let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
            .with_wheel(owner.premium_coordinator);
        let before = counts(h).await?;
        let outcome = {
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            slot.commit_quest_reward(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: "oteryn:quest-reward/l5-oriental-male-first-start".into(),
                    cause: QuestCause::Command(CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(9300).map_err(debug)?,
                    )),
                },
                owner.quest_catalogue.clone().ok_or("catalogue")?,
                crate::durability::reward_claim_mint::QuestRewardAdmission {
                    selected_fish: None,
                    native,
                    weights: &weights,
                    fee_payment: None,
                    actor_conditions: None,
                    carried_use: None,
                    creature_use: None,
                    peer_use: None,
                },
                &owner.premium_coordinator,
            )
            .await
            .map_err(debug)?
        };
        assert!(
            matches!(
                outcome,
                QuestTransitionOutcome::Refused(QuestRefusal::StageMismatch)
            ),
            "immutable creation sex must guard the native commit: {outcome:?}"
        );
        assert_eq!(counts(h).await?, before);
        let participants: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_participants")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(
            participants, 0,
            "wrong-sex source cannot write the foreign owner"
        );
        let bypass = {
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            slot.commit_quest_transition(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key:
                        oteryn_gameplay_quests::quest::reward_callbacks::participant_key(
                            "oteryn:quest-reward/l5-oriental-female-first-start",
                            0,
                        ),
                    cause: QuestCause::Command(CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(9301).map_err(debug)?,
                    )),
                },
                owner.quest_catalogue.clone().ok_or("catalogue")?,
            )
            .await
        };
        assert!(matches!(bypass,Err(crate::durability::character_progression::CharacterProgressionError::InvalidInput)),"participant cannot bypass the source reward owner: {bypass:?}");
        assert_eq!(counts(h).await?, before);
    }
    let mut npcs = BTreeMap::new();
    if family == "hunter" {
        let keys = ["oteryn:npc.elane", "oteryn:npc.legola"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "mage" {
        let keys = if name.contains("-male-") {
            [
                "oteryn:npc.angelina",
                "oteryn:npc.lynda",
                "oteryn:npc.zoltan",
            ]
        } else {
            ["oteryn:npc.sandra", "oteryn:npc.myra", "oteryn:npc.zoltan"]
        };
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "barbarian" {
        let keys = ["oteryn:npc.ajax", "oteryn:npc.bron"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "citizen" {
        let keys = ["oteryn:npc.lubo", "oteryn:npc.hanna"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "citizen-rook" {
        let keys = ["oteryn:npc.amber", "oteryn:npc.norma"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "oriental" {
        let keys = ["oteryn:npc.ishina", "oteryn:npc.miraia"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "pirate" {
        let keys = [
            "oteryn:npc.raymond_striker",
            "oteryn:npc.duncan",
            "oteryn:npc.morgan",
            "oteryn:npc.ariella",
        ];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "knight" {
        let keys = ["oteryn:npc.morgan", "oteryn:npc.gregor", "oteryn:npc.sam"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "druid" {
        let keys = [
            "oteryn:npc.ustan",
            "oteryn:npc.ceiron",
            "oteryn:npc.a_majestic_warwolf",
        ];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "assassin" {
        let keys = ["oteryn:npc.vescu", "oteryn:npc.erayo", "oteryn:npc.atrad"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "warrior" {
        let keys = [
            "oteryn:npc.trisha",
            "oteryn:npc.cornelia",
            "oteryn:npc.morgan",
        ];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "wizard" {
        let keys = ["oteryn:npc.lugri", "oteryn:npc.the_queen_of_the_banshees"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "beggar" {
        let keys = ["oteryn:npc.hugo", "oteryn:npc.simon_the_beggar"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else if family == "festive" {
        let keys = ["oteryn:npc.the_first_dragon", "oteryn:npc.muriel"];
        let actors = super::classic_quests_fixtures::install(owner, admitted, keys).await?;
        for (key, actor) in keys.into_iter().zip(actors) {
            npcs.insert(key.to_owned(), actor);
        }
    } else {
        let key = callbacks.first().ok_or("first stage")?.npc.clone();
        let [actor] =
            super::classic_quests_fixtures::install(owner, admitted, [key.as_str()]).await?;
        npcs.insert(key, actor);
    }
    if family == "dream-warden" {
        let npc = *npcs.get("oteryn:npc.eruaran").ok_or("Eruaran")?;
        let base = callbacks.first().ok_or("base outfit")?;
        let before = counts(h).await?;
        for epoch in [0, 1, 2] {
            if epoch != 0 {
                set_dream_warden_reset(h, owner, epoch).await?;
            }
            if epoch < 2 {
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, base, false).await?;
                assert_eq!(counts(h).await?, before, "base refused without an earlier defeat");
            }
        }
    }
    let mut checked_stale = false;
    // A Premium base is already wearable. Its addon claims must not mint it again.
    let mut earned_base = family == "druid";
    let mut qualified_keys = std::collections::BTreeSet::new();
    let mut qualified_masks = BTreeMap::<String, u8>::new();
    let mut bags = Vec::new();
    let mut occurrence = 500;
    for (step_index, callback) in callbacks.iter().enumerate() {
        let npc = *npcs.get(&callback.npc).ok_or("story NPC actor")?;
        for kind in &callback.requires_actor_conditions {
            actor_condition_fixture(owner, admitted, *kind, true).await?;
        }

        if name == "qengine-rewards-l3-dark-trails-story" && callback.key.ends_with("-second-after-first") {
            commit_fixture(
                owner,
                admitted,
                "oteryn:quest-transition/qengine2-story/vote-six",
                9300,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        if family == "norseman" && callback.key.ends_with("-base") {
            let before = counts(h).await?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?;
            assert_eq!(
                result,
                NpcIntentDisposition::Rejected,
                "missing frost charm refuses the entire cross-owner exchange"
            );
            assert_eq!(counts(h).await?, before);
            let proofs: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_participants")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(
                proofs, 0,
                "foreign quest effects roll back when the later item participant refuses"
            );
            let changed:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE track_key IN('oteryn:quest-progress/quest/u8_0/the_ice_islands/norseman_outfit','oteryn:quest-progress/outfit_quest/default_start')").fetch_one(&h.pool).await?;
            assert_eq!(changed, 0, "refusal cannot retain foreign source stages");
        }
        if let Some((timer, seconds, fixture_key)) = clock_fixtures.get(&callback.key) {
            let (stamp,now):(i64,i64)=sqlx::query_as("SELECT value,floor(extract(epoch FROM now()))::bigint FROM game_character_quest_tracks WHERE track_key=$1").bind(timer).fetch_one(&h.pool).await?;
            assert!(
                stamp > 0 && stamp <= now && now - stamp < i64::from(*seconds),
                "source start timestamp is fresh"
            );
            let before = counts(h).await?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?;
            assert_eq!(
                result,
                NpcIntentDisposition::Rejected,
                "source wait cannot grant early"
            );
            assert_eq!(counts(h).await?, before);
            let before_stages:Vec<(String,i64)>=sqlx::query_as("SELECT track_key,value FROM game_character_quest_tracks WHERE track_key<>$1 ORDER BY track_key").bind(timer).fetch_all(&h.pool).await?;
            // Only elapsed wall time is arranged; all outfit stages run literally.
            commit_fixture(owner, admitted, fixture_key, 9800 + step_index as u64).await?;
            let after_stages:Vec<(String,i64)>=sqlx::query_as("SELECT track_key,value FROM game_character_quest_tracks WHERE track_key<>$1 ORDER BY track_key").bind(timer).fetch_all(&h.pool).await?;
            assert_eq!(
                after_stages, before_stages,
                "clock arrangement never seeds an outfit stage"
            );
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        let glove_offer = family == "hunter"
            && callback
                .key
                .trim_end_matches("-full-outfit")
                .ends_with("-gloves");
        if glove_offer {
            use super::classic_quests_fixtures::talk;
            let current = owner.premium_coordinator.take();
            talk(owner, admitted, npc, 31_000, "hi").await?;
            let lines = talk(owner, admitted, npc, 31_001, "sniper gloves").await?;
            assert!(
                !lines.is_empty(),
                "the source informational reply must be delivered"
            );
            assert_eq!(
                owner
                    .states
                    .npc_conversations
                    .fixture_quest_topic(admitted.game_session_id)?,
                0,
                "a free character without gloves must receive information before an offer"
            );
            super::qengine_rewards_fixtures::talk(owner, admitted, npc, 31_002, "bye").await?;
            owner.premium_coordinator = current;
        }
        let needed: Vec<_> = callback.take.iter().chain(&callback.present).collect();
        let mut missing = false;
        for item in &needed {
            missing |= quantity(h, &item.item).await? < i64::from(item.count);
        }
        if missing {
            let before = counts(h).await?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?;
            if glove_offer {
                assert_eq!(result, NpcIntentDisposition::Ok);
                assert_eq!(
                    owner.states.npc_conversations.fixture_quest_topic(admitted.game_session_id)?,
                    0,
                    "the informational reply must not open an exchange without gloves"
                );
            } else {
                assert_eq!(
                    result,
                    NpcIntentDisposition::Rejected,
                    "missing exact carried recipe"
                );
            }
            assert_eq!(counts(h).await?, before);
        }
        for (index, item) in needed.iter().enumerate() {
            if family == "mage" && callback.key.ends_with("-male-wands") && index == 9 {
                let before = counts(h).await?;
                let mut held = Vec::new();
                for ingredient in &needed[..9] {
                    held.push((
                        ingredient.item.clone(),
                        quantity(h, &ingredient.item).await?,
                    ));
                }
                let (result, _, _) = super::qengine_rewards_fixtures::wire_reward(
                    owner, admitted, npc, callback, false,
                )
                .await?;
                assert_eq!(
                    result,
                    NpcIntentDisposition::Rejected,
                    "nine of ten source wand types cannot satisfy the atomic recipe"
                );
                assert_eq!(counts(h).await?, before);
                for (key, count) in held {
                    assert_eq!(quantity(h, &key).await?, count, "all nine types retained");
                }
            }
            let current = quantity(h, &item.item).await?;
            if family == "battle-mage" {
                let mut single = (*item).clone();
                single.count = 1;
                for _ in current..i64::from(item.count) - 1 {
                    supply(owner, admitted, h, &single, &mut bags, &mut occurrence).await?;
                }
            } else if current < i64::from(item.count) {
                if let Some(creature) = outfit_loot_creature(family, &item.item) {
                    super::l6_tomb_native_fixtures::hunt_loot(
                        owner,
                        admitted,
                        h,
                        creature,
                        &item.item,
                        item.count,
                        20_000 + occurrence,
                    )
                    .await?;
                    occurrence += 1 + u64::from(item.count);
                } else {
                    supply(owner, admitted, h, item, &mut bags, &mut occurrence)
                        .await
                        .map_err(|e| format!("source ingredient {}: {e}", item.item))?;
                }
            }
            if (matches!(
                family,
                "royal-costume"
                    | "druid-rook"
                    | "druid"
                    | "knight"
                    | "assassin"
                    | "hunter"
                    | "mage"
                    | "warrior"
            ) || (matches!(family, "pirate" | "citizen-rook" | "citizen")
                && callback.key.ends_with("-hat")))
                && needed.len() > 1
                && index == 0
            {
                let before = counts(h).await?;
                let silver = quantity(h, &item.item).await?;
                let (result, _, _) = super::qengine_rewards_fixtures::wire_reward(
                    owner, admitted, npc, callback, false,
                )
                .await?;
                assert_eq!(
                    result,
                    NpcIntentDisposition::Rejected,
                    "missing later ingredient must refuse the entire exchange"
                );
                assert_eq!(counts(h).await?, before);
                assert_eq!(
                    quantity(h, &item.item).await?,
                    silver,
                    "first ingredient cannot be consumed before the complete recipe is proven"
                );
            }
        }
        if callback.exact_take {
            let input = callback.take.first().ok_or("exact input")?;
            supply(owner, admitted, h, input, &mut bags, &mut occurrence).await?;
            let before = counts(h).await?;
            let total = quantity(h, &input.item).await?;
            assert_eq!(total, 2, "two legally admitted source hats");
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?;
            assert_eq!(
                result,
                NpcIntentDisposition::Rejected,
                "source total must equal exactly one"
            );
            assert_eq!(counts(h).await?, before);
            assert_eq!(
                quantity(h, &input.item).await?,
                total,
                "excess quantity cannot be charged"
            );
            let item:sqlx::types::Uuid=sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 LIMIT 1").bind(&input.item).fetch_one(&h.pool).await?;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|_| "fence")?
                .ok_or("fence")?;
            let permit = owner.optional_spell_lane_permit().await.ok_or("permit")?;
            let native = owner
                .active_generation
                .and_then(|g| g.native_gameplay())
                .ok_or("native")?;
            let (digest, frame) = {
                let runtime = owner.runtime.lock().await;
                (
                    runtime.content_pin().server_artifact_digest(),
                    runtime.content_pin().frame_binding_digest(),
                )
            };
            let revision = format!(
                "sha256:{}",
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
            let result=owner.root.commit_item_loop_move(&permit,owner.character,owner.holder,&fence.item_fence(),
                CommandRef::new(admitted.game_session_id,CommandId::new(29500).map_err(debug)?),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                crate::durability::item_loop_move::LoopMoveRequest{item:*item.as_bytes(),count:None,pickup_cell:None,
                destination:crate::durability::item_loop_move::LoopDestination::Ground(crate::durability::item_loop_move::LoopGround {
                    spatial_position:crate::durability::map_item_mint_audit::map_item_spatial_position(33293,31677,-15),
                    map_revision:crate::map::overlay::map_revision(owner.bundle_map().ok_or("map")?.overlay.base()),
                    content_revision:revision,placement_context:frame.to_vec()})}).await.map_err(debug)?;
            assert!(result.is_ok(), "native drop extra source hat: {result:?}");
        }
        if family == "battle-mage" && let [item] = callback.take.as_slice() {
            let before = counts(h).await?;
            assert_eq!(quantity(h, &item.item).await?, i64::from(item.count) - 1);
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false).await?;
            assert_eq!(result, NpcIntentDisposition::Rejected, "missing one material must reject the trade");
            assert_eq!(counts(h).await?, before);
            let mut last_material = item.clone();
            last_material.count = 1;
            supply(owner, admitted, h, &last_material, &mut bags, &mut occurrence).await?;
        }
        let required = requirements(callback)?;
        let other_addon = outfit_requirements.get(&callback.key);
        if callback.key == "oteryn:quest-reward/l2-battle-mage-report-isle" {
            use super::quest_collect_owed_fixtures::{gameplay_fence, mint_bundle, reward_request};

            // Dedoras checks the actual Small Islands chest receipt, not just the mission stage.
            let claim = "oteryn:reward-claim.quest.u11_80.the_secret_library.small_islands.parchment";
            assert_eq!(callback.required_claims, [claim]);
            let before = counts(h).await?;
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?;
            assert_eq!(result, NpcIntentDisposition::Rejected);
            assert_eq!(counts(h).await?, before);

            let fence = gameplay_fence(owner, admitted.game_session_id).await?.item_fence();
            let mut request = reward_request(owner, fence, 9301, "oteryn:item.tibia.i28650")?;
            request.claim.production_key = claim.into();
            request.claim.revision_ref = "reward-claim-r1".into();
            request.source_placement = "oteryn:world-prop/secret-library/sealed-scroll-chest".into();
            mint_bundle(owner, fence, request).await?;
            owner.refresh_quest_session(admitted.game_session_id, false).await;
        }
        if !checked_stale && required.iter().any(|state| Some(state) != other_addon) {
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            if import_prerequisites {
                let required = readonly.as_ref().ok_or("readonly prerequisite")?;
                seed_quest_prerequisites(
                    h,
                    owner,
                    admitted,
                    &[(required.track.clone(), required.minimum - 1)],
                    107,
                )
                .await?;
            } else {
                commit_fixture(
                    owner,
                    admitted,
                    "oteryn:quest-transition/qengine2-story/lower",
                    9100,
                )
                .await?;
            }
            let before = counts(h).await?;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|_| "fence")?
                .ok_or("fence")?;
            let native = owner
                .active_generation
                .and_then(|g| g.native_gameplay())
                .ok_or("native")?;
            let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
                .with_wheel(owner.premium_coordinator);
            let outcome = {
                let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
                slot.commit_quest_reward(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    QuestTransitionRequest {
                        transition_key: callback.key.clone(),
                        cause: QuestCause::Command(CommandRef::new(
                            admitted.game_session_id,
                            CommandId::new(9200).map_err(debug)?,
                        )),
                    },
                    owner.quest_catalogue.clone().ok_or("catalogue")?,
                    crate::durability::reward_claim_mint::QuestRewardAdmission {
                        selected_fish: None,
                        native,
                        weights: &weights,
                        fee_payment: None,
                        actor_conditions: None,
                        carried_use: None,
                        creature_use: None,
                        peer_use: None,
                    },
                    &owner.premium_coordinator,
                )
                .await
                .map_err(debug)?
            };
            assert!(
                matches!(
                    outcome,
                    QuestTransitionOutcome::Refused(QuestRefusal::StageMismatch)
                ),
                "fresh parent state must beat stale conversation eligibility: {outcome:?}"
            );
            assert_eq!(
                counts(h).await?,
                before,
                "no consumption or value on failed parent prerequisite"
            );
            if import_prerequisites {
                let required = readonly.as_ref().ok_or("readonly prerequisite")?;
                seed_quest_prerequisites(
                    h,
                    owner,
                    admitted,
                    &[(required.track.clone(), required.minimum)],
                    108,
                )
                .await?;
            } else {
                commit_fixture(
                    owner,
                    admitted,
                    "oteryn:quest-transition/qengine2-story/restore",
                    9101,
                )
                .await?;
            }
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            checked_stale = true;
        }
        let mut held = BTreeMap::new();
        for item in &needed {
            held.insert(item.item.clone(), quantity(h, &item.item).await?);
        }
        if glove_offer {
            use super::classic_quests_fixtures::talk;
            let before = counts(h).await?;
            for (base, topic) in [(31_010, 9), (31_020, callback.topic)] {
                let current = if topic == 9 {
                    owner.premium_coordinator.take()
                } else {
                    None
                };
                talk(owner, admitted, npc, base, "hi").await?;
                talk(owner, admitted, npc, base + 1, "sniper gloves").await?;
                assert_eq!(
                    owner
                        .states
                        .npc_conversations
                        .fixture_quest_topic(admitted.game_session_id)?,
                    topic
                );
                talk(owner, admitted, npc, base + 2, "no").await?;
                assert_eq!(
                    owner
                        .states
                        .npc_conversations
                        .fixture_quest_topic(admitted.game_session_id)?,
                    0
                );
                super::qengine_rewards_fixtures::talk(owner, admitted, npc, base + 3, "yes")
                    .await?;
                assert_eq!(
                    counts(h).await?,
                    before,
                    "yes after declining cannot commit an exchange"
                );
                for (item, count) in &held {
                    assert_eq!(
                        quantity(h, item).await?,
                        *count,
                        "declining leaves the gloves"
                    );
                }
                super::qengine_rewards_fixtures::talk(owner, admitted, npc, base + 4, "bye")
                    .await?;
                if topic == 9 {
                    owner.premium_coordinator = current;
                }
            }
        }
        if let Some(fee) = &callback.fee
            && (family != "golden" || step_index == 0)
        {
            let before = counts(h).await?;
            if family == "golden" {
                sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
                    .execute(&h.pool).await?;
            }
            let (result, _, _) =
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?;
            assert_eq!(
                result,
                NpcIntentDisposition::Rejected,
                "unpaid source reward"
            );
            assert_eq!(
                counts(h).await?,
                before,
                "unpaid hand-in has no flags/value/consumption"
            );
            if family == "golden" {
                super::item_forge_fusion_fixtures::fixture::seed_bank(h).await?;
            } else {
                supply(
                    owner,
                    admitted,
                    h,
                    &oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount {
                        fluid_subtype: None,
                        item: "oteryn:item.tibia.i3043".into(),
                        count: u16::try_from(fee.gold / 10000).map_err(debug)?,
                    },
                    &mut bags,
                    &mut occurrence,
                ).await?;
            }
        }
        let money_before = if callback.fee.is_some() && family != "golden" {
            Some(coin_worth(h).await?)
        } else {
            None
        };
        if !callback.requires_actor_conditions.is_empty() {
            for kind in &callback.requires_actor_conditions {
                actor_condition_fixture(owner, admitted, *kind, false).await?;
            }
            let before = counts(h).await?;
            let money = coin_worth(h).await?;
            let result = if callback.key == "oteryn:quest-reward/l7-assassin-base-start" {
                // A sober Vescu greeting expires before the paced fifth wire frame.
                // Exercise the refusal inside that window, as in the full Assassin journey.
                use super::qengine_rewards_fixtures::talk;
                let first = admitted.continuity.next_command_id;
                for (id, word) in (first..).zip(["hi", "sober", "potion", "yes"]) {
                    assert_eq!(talk(owner, admitted, npc, id, word).await?, NpcIntentDisposition::Ok);
                }
                let refused = talk(owner, admitted, npc, first + 4, "yes").await?;
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                assert!(owner.states.chat.engaged(admitted.game_session_id).is_none());
                refused
            } else {
                super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, false)
                    .await?.0
            };
            assert_eq!(
                result,
                NpcIntentDisposition::Rejected,
                "absent current source condition refuses"
            );
            assert_eq!(counts(h).await?, before);
            assert_eq!(coin_worth(h).await?, money);
            for (item, count) in &held {
                assert_eq!(
                    quantity(h, item).await?,
                    *count,
                    "condition refusal cannot consume"
                );
            }
            for kind in &callback.requires_actor_conditions {
                actor_condition_fixture(owner, admitted, *kind, true).await?;
            }
        }
        if callback.requires_premium {
            let current = owner.premium_coordinator.take();
            let before = counts(h).await?;
            let coins = coin_worth(h).await?;
            if callback.key == "oteryn:quest-reward/l7-knight-helmet-start" {
                // Gregor answers the task request directly when Premium is missing.
                use super::classic_quests_fixtures::talk;
                talk(owner, admitted, npc, 8100, "hi").await?;
                assert_eq!(
                    talk(owner, admitted, npc, 8101, "task").await?,
                    ["Sorry, but our tasks are only for premium warriors."]
                );
                talk(owner, admitted, npc, 8102, "bye").await?;
            } else {
                let (result, _, _) = super::qengine_rewards_fixtures::wire_reward(
                    owner, admitted, npc, callback, false,
                )
                .await?;
                assert_eq!(
                    result,
                    NpcIntentDisposition::Rejected,
                    "absent premium owner fails closed"
                );
            }
            owner.premium_coordinator = current;
            assert_eq!(
                counts(h).await?,
                before,
                "premium refusal has no durable effects"
            );
            assert_eq!(coin_worth(h).await?, coins, "premium refusal cannot charge");
            for (item, count) in &held {
                assert_eq!(
                    quantity(h, item).await?,
                    *count,
                    "premium refusal cannot consume"
                );
            }
        }
        let gift_before = if let Some(gift) = &callback.give {
            Some(quantity(h, &gift.item).await?)
        } else {
            None
        };
        let before = counts(h).await?;
        let (result, catalogues, command) = if callback.key == "oteryn:quest-reward/l7-knight-helmet-start" {
            // Gregor selects the task offer from the in-memory Premium projection.
            owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
            super::qengine_rewards_fixtures::wire_conversation(
                owner, admitted, npc, callback, true, vec!["hi", "outfit", "task", "yes", "yes"],
            )
            .await?
        } else {
            super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, callback, true)
                .await?
        };
        assert_eq!(result, NpcIntentDisposition::Ok, "hand-in {}", callback.key);
        let after = counts(h).await?;
        assert_eq!(
            after.0,
            before.0 + 1,
            "source transition {} must commit",
            callback.key
        );
        assert_eq!(after.2, before.2 + i64::from(callback.give.is_some()));
        if family == "royal-costume" {
            let terminal = step_index == 2;
            let completed: bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key='oteryn:quest.royal_costume_outfits_quest'").fetch_one(&h.pool).await?;
            assert_eq!(
                completed, terminal,
                "only the final crown hand-in completes Royal Costume"
            );
            let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE quest_key='oteryn:quest.royal_costume_outfits_quest' AND completes").fetch_one(&h.pool).await?;
            assert_eq!(
                receipts,
                i64::from(terminal),
                "one durable completion receipt, after all three exchanges"
            );
        }

        if let (Some(gift), Some(before)) = (&callback.give, gift_before) {
            assert_eq!(
                quantity(h, &gift.item).await?,
                before + i64::from(gift.count),
                "exact source gift delivered once"
            );
        }
        let grants_base = !earned_base && !callback.addon_only;
        let mut new_facts = callback
            .outfit
            .as_ref()
            .map_or(0, |o| if o.addons != 0 && grants_base { 2 } else { 1 });
        for target in &callback.outfits {
            for bit in [0, 1, 2] {
                if (bit == 0 || target.addons & bit != 0)
                    && qualified_keys.insert(target.grant_key(bit))
                {
                    new_facts += 1;
                }
            }
        }
        assert_eq!(after.3, before.3 + new_facts);
        earned_base |= callback.outfit.is_some();
        if let Some(before) = money_before {
            assert_eq!(
                coin_worth(h).await?,
                before - i64::try_from(callback.fee.as_ref().ok_or("fee")?.gold).map_err(debug)?,
                "exact source fee, retain all change"
            );
        }
        if family == "glooth-engineer" {
            let awards: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/glooth_engineer'",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(awards, i64::from(step_index == 2));
            let completions: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key='oteryn:quest.glooth_engineer_outfits_quest' AND completes",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(completions, awards);
        }
        if family == "battle-mage" {
            let exalted: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements
                 WHERE achievement_key='oteryn:achievement/exalted_battle_mage'",
            )
            .fetch_one(&h.pool)
            .await?;
            let earned = callbacks[..=step_index]
                .iter()
                .any(|row| row.key == "oteryn:quest-reward/l2-battle-mage-epaulettes-complete");
            assert_eq!(exalted, i64::from(earned), "award requires both addons");
        }
        if let Some(key) = &callback.achievement {
            let earned: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(key)
            .fetch_one(&h.pool)
            .await?;
            let complete =
                !callback.achievement_requires_full_outfit || step_index + 1 == callbacks.len();
            assert_eq!(
                earned,
                i64::from(complete),
                "source achievement rides the same committed reward"
            );
        }
        let full_outfit_award = match family {
            "festive" => Some("oteryn:achievement/reason_to_celebrate"),
            "dream-warden" => Some("oteryn:achievement/dream_warden"),
            _ => None,
        };
        if let Some(key) = full_outfit_award {
            let earned: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(key)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(earned, i64::from(step_index + 1 == callbacks.len()));
        }
        if family == "demon" {
            let earned: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind("oteryn:achievement/true_dedication")
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                earned,
                i64::from(step_index == 2),
                "True Dedication requires the complete Demon outfit"
            );
        }
        for item in &callback.take {
            assert_eq!(
                quantity(h, &item.item).await?,
                held[&item.item] - i64::from(item.count)
            );
        }
        for item in &callback.present {
            assert_eq!(quantity(h, &item.item).await?, held[&item.item]);
        }
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        for state in &callback.storage {
            let row: (String,i64) = sqlx::query_as("SELECT quest_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(fence.character_id.as_bytes().as_slice()).bind(&state.track).fetch_one(&h.pool).await?;
            assert_eq!(row, (tracks[&state.track].quest.clone(), state.set));
        }
        if family == "battle-mage" && callback.key.contains("-report-") {
            let permission: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
            ).bind(format!("{LIBRARY}library_permission")).fetch_one(&h.pool).await?;
            assert_eq!(permission, i64::try_from(step_index)? + 1);
        }
        for state in &required {
            if (family == "battle-mage" || Some(state) == other_addon) && state.minimum == -1 {
                let stored: Option<i64> = sqlx::query_scalar(
                    "SELECT value FROM game_character_quest_tracks
                     WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(&state.track)
                .fetch_optional(&h.pool)
                .await?;
                assert_eq!(stored, None, "the first addon cannot write the other addon");
                continue;
            }
            let row: Option<(String,i64)> = sqlx::query_as("SELECT quest_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(fence.character_id.as_bytes().as_slice()).bind(&state.track).fetch_optional(&h.pool).await?;
            if family == "glooth-engineer"
                && steps[step_index].0 == "second"
                && state.track.ends_with("/glooth_engineer_outfits/addon1")
            {
                assert!(row.is_none(), "the high-vote second addon leaves the first untouched");
                assert_eq!(tracks[&state.track].initial, 0);
                continue;
            }
            // The Demon fixture starts the unclaimed source quest at its earned reward stage.
            let value = if family == "demon" {
                state.maximum
            } else {
                state.minimum
            };
            assert_eq!(
                row,
                Some((tracks[&state.track].quest.clone(), value)),
                "read-only parent ownership and progress retained"
            );
        }
        if let Some(outfit) = &callback.outfit {
            assert!(catalogues.iter().any(|c| {
                c.outfits.iter().any(|o| {
                    o.key == outfit.outfit && o.permitted_addons & outfit.addons == outfit.addons
                })
            }));
        }
        if !callback.outfits.is_empty() {
            let sex = if name.contains("-male-") {
                "male"
            } else {
                "female"
            };
            for target in &callback.outfits {
                if serde_json::to_value(target.sex)? == serde_json::json!(sex) {
                    *qualified_masks.entry(target.outfit.clone()).or_default() |= target.addons;
                }
            }
            for (key, mask) in &qualified_masks {
                assert!(
                    catalogues.iter().any(|c| c
                        .outfits
                        .iter()
                        .any(|o| o.key == *key && o.permitted_addons == *mask)),
                    "sex-specific normal catalogue {key}: {mask}"
                );
            }
        }
        let retained_money = if callback.fee.is_some() {
            Some(coin_worth(h).await?)
        } else {
            None
        };
        let replay = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            7,
            oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: callback.keywords[0].clone(),
            })
            .map_err(debug)?,
        )
        .await?;
        assert_eq!(
            oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(&replay)
                .map_err(debug)?,
            NpcIntentDisposition::Ok
        );
        assert_eq!(counts(h).await?, after, "literal replay has no new value");
        if let Some(money) = retained_money {
            assert_eq!(
                coin_worth(h).await?,
                money,
                "literal replay cannot pay twice"
            );
        }
    }
    assert_eq!(
        checked_stale,
        readonly.is_some(),
        "every independently verified source prerequisite has a stale-snapshot refusal proof"
    );
    if family == "golden" {
        let paid: (i64, i64) = sqlx::query_as("SELECT count(*),coalesce(sum(fee_gold_units),0)::bigint FROM game_item_fee_burns WHERE cause_kind=18").fetch_one(&h.pool).await?;
        assert_eq!(paid, (3, 1_000_000_000));
        assert_eq!(super::item_forge_fusion_fixtures::fixture::bank(h).await?, 0);
    }
    if family == "nobleman" {
        let paid:(i64,i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(fee_gold_units),0)::bigint,coalesce(sum(bank_debit_gold_units),0)::bigint FROM game_item_fee_burns WHERE cause_kind=18").fetch_one(&h.pool).await?;
        assert_eq!(
            paid,
            (2, 300000, 0),
            "exactly two source prices, no bank debit"
        );
    }
    if family == "beggar" {
        let paid:(i64,i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(fee_gold_units),0)::bigint,coalesce(sum(bank_debit_gold_units),0)::bigint FROM game_item_fee_burns WHERE cause_kind=18").fetch_one(&h.pool).await?;
        assert_eq!(
            paid,
            (1, 20000, 0),
            "one exact source fee,carried payment retains bank"
        );
    }
    let observed = owner
        .appearance_observation(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            vec![],
        )
        .await
        .ok_or("appearance")?;
    let key = format!("oteryn:outfit.{outfit_family}");
    let option = observed
        .catalogue
        .outfits
        .iter()
        .find(|o| o.key == key)
        .ok_or("whole outfit absent")?;
    assert_eq!(
        (option.look_type, option.permitted_addons),
        (u32::from(look), expected_addons)
    );
    let mut change = oteryn_protocol_oteryn::appearance::Change {
        context: observed.catalogue.context,
        expected_root_revision: observed.catalogue.root_revision,
        prior: observed.catalogue.selected,
        selection: oteryn_protocol_oteryn::appearance::Selection {
            outfit_key: key,
            colours: [0; 4],
            addons: expected_addons,
            mount_key: None,
        },
        content_revision: owner
            .appearance_context()
            .ok_or("cosmetics")?
            .1
            .content_revision()
            .into(),
    };
    if expected_addons != 3 {
        change.selection.addons = 3;
        let command = admitted.continuity.next_command_id;
        let refused = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            25,
            change.encode().map_err(debug)?,
        )
        .await?;
        assert!(
            matches!(
                oteryn_protocol_oteryn::appearance::ChangeResult::decode(&refused)
                    .map_err(debug)?,
                oteryn_protocol_oteryn::appearance::ChangeResult::Rejected
            ),
            "unearned source addon must remain unavailable"
        );
        change.selection.addons = expected_addons;
    }
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        25,
        change.encode().map_err(debug)?,
    )
    .await?;
    assert!(matches!(
        oteryn_protocol_oteryn::appearance::ChangeResult::decode(&reply).map_err(debug)?,
        oteryn_protocol_oteryn::appearance::ChangeResult::Committed(_)
    ));
    if name.starts_with("qengine-rewards-l8-") {
        let mut tx = h.pool.begin().await?;
        let inserted=sqlx::query("INSERT INTO game_character_quest_receipts SELECT (jsonb_populate_record(NULL::game_character_quest_receipts,to_jsonb(r)||jsonb_build_object('cause_ordinal',999999,'transition_key','oteryn:quest-reward/qengine2-unauthored-value-only','track_keys','[]'::jsonb,'values_before','[]'::jsonb,'values_after','[]'::jsonb,'completes',false,'original_character_revision',999998,'committed_character_revision',999999,'created_xact_id',pg_current_xact_id()::text))).* FROM game_character_quest_receipts r LIMIT 1").execute(&mut *tx).await?;
        assert_eq!(inserted.rows_affected(), 1);
        let error = sqlx::query("SET CONSTRAINTS game_quest_reward_value_only_complete IMMEDIATE")
            .execute(&mut *tx)
            .await;
        assert!(
            matches!(error,Err(sqlx::Error::Database(ref e)) if e.code().as_deref()==Some("23514") && e.message().contains("value-only quest lacks exact same-transaction source")),
            "effectless receipt without native source must fail: {error:?}"
        );
        tx.rollback().await?;
        let mut tx = h.pool.begin().await?;
        let error=sqlx::query("SELECT game_quest_reward_grant_keys('{\"outfit\":null,\"outfits\":[{\"outfit\":\"oteryn:outfit.hunter\",\"addons\":1,\"sex\":\"invalid\"}]}'::jsonb)").execute(&mut *tx).await;
        assert!(
            matches!(error,Err(sqlx::Error::Database(ref e)) if e.code().as_deref()==Some("23514")),
            "unknown grant sex must fail closed: {error:?}"
        );
        tx.rollback().await?;
    }
    let root: (i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key LIKE $1),(SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key LIKE $1)").bind(format!("oteryn:outfit.{outfit_family}/quest-grant/%")).fetch_one(&h.pool).await?;
    let facts = if family == "druid" {
        // Every druid already owns the base outfit; the hand-ins grant the addons alone.
        assert_eq!(expected_addons, 3);
        2
    } else if family == "hunter" {
        6
    } else if family == "mage" {
        3
    } else {
        1 + i64::from(expected_addons.count_ones())
    };
    for key in &qualified_keys {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1",
        )
        .bind(key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, 1, "exact sex-qualified source fact {key}");
    }
    assert_eq!(
        root,
        (facts, facts),
        "exactly the source-earned base and addon facts"
    );
    if family == "citizen-rook" {
        let value:i64=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/outfit_quest/ref' AND quest_key='oteryn:quest.outfit_and_addon_quests'").fetch_one(&h.pool).await?;
        assert_eq!(
            value, 0,
            "shared active marker closes under its declared original owner"
        );
        let proofs:(i64,bool)=sqlx::query_as("SELECT count(*),bool_and(p.committed_character_revision=r.committed_character_revision) FROM game_quest_reward_participants p JOIN game_character_quest_receipts r USING(character_id,cause_id,cause_ordinal,transition_key)").fetch_one(&h.pool).await?;
        assert_eq!(
            proofs,
            (2, true),
            "counter increment and close each share the primary revision"
        );
    }
    if family == "norseman" {
        let (stage,stage_owner): (i64,String) = sqlx::query_as("SELECT value,quest_key FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/quest/u8_0/the_ice_islands/norseman_outfit'").fetch_one(&h.pool).await?;
        assert_eq!(stage, 3);
        assert_eq!(stage_owner, "oteryn:quest.outfit_and_addon_quests");
        let (questline,quest_owner):(i64,String) = sqlx::query_as("SELECT value,quest_key FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/quest/u8_0/the_ice_islands/questline'").fetch_one(&h.pool).await?;
        assert_eq!(questline, 44);
        assert_eq!(quest_owner, "oteryn:quest.the_ice_islands_quest");
        let proofs:(i64,bool)=sqlx::query_as("SELECT count(*),bool_and(p.committed_character_revision=r.committed_character_revision) FROM game_quest_reward_participants p JOIN game_character_quest_receipts r USING(character_id,cause_id,cause_ordinal,transition_key)").fetch_one(&h.pool).await?;
        assert_eq!(
            proofs,
            (3, true),
            "all three cross-owner outfit rewards commit at their primary revisions,without replay repeats"
        );
    }

    if family == "oriental" {
        let (value, owner, same_revision): (i64,String,bool) = sqlx::query_as("SELECT t.value,t.quest_key,t.committed_character_revision=r.committed_character_revision FROM game_character_quest_tracks t JOIN game_quest_reward_participants p ON p.character_id=t.character_id AND p.quest_key=t.quest_key AND t.track_key=ANY(p.track_keys) JOIN game_character_quest_receipts r ON r.character_id=p.character_id AND r.cause_id=p.cause_id AND r.cause_ordinal=p.cause_ordinal AND r.transition_key=p.transition_key WHERE t.track_key='oteryn:quest-progress/quest/u7_8/oriental_outfits/oriental_door'").fetch_one(&h.pool).await?;
        assert_eq!(value, 1);
        assert_eq!(owner, "oteryn:quest.oriental_outfits_quest");
        assert!(
            same_revision,
            "door and source introduction share one atomic revision"
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_participants")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(count, 1, "literal replay cannot repeat foreign effects");
        let mut forged = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_quest_reward_participants(character_id,cause_id,cause_ordinal,transition_key,participant_index,quest_key,plan,pinned_content_revision,definition_hash,track_keys,values_before,values_after,committed_character_revision) SELECT character_id,cause_id,cause_ordinal,transition_key,2,'oteryn:quest.forged_participant',jsonb_set(plan,'{quest}','\"oteryn:quest.forged_participant\"'::jsonb),pinned_content_revision,definition_hash,track_keys,values_before,values_after,committed_character_revision FROM game_quest_reward_participants WHERE participant_index=0").execute(&mut *forged).await?;
        let error = forged
            .commit()
            .await
            .expect_err("a later transaction cannot attach a participant to an old source");
        let database = error
            .as_database_error()
            .ok_or("database constraint refusal")?;
        assert_eq!(database.code().as_deref(), Some("23514"));
        assert!(database.message().contains("exact same-transaction source"));
        let retained: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_quest_reward_participants")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(
            retained, 1,
            "forged late participant transaction rolled back"
        );
    }
    Ok(())
}

async fn set_dream_warden_reset(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    epoch: i64,
) -> TestResult {
    let world = owner.world_id;
    let key = "raid:roshamuul.gaz_haragoth_opening";
    let firing = super::fixture::id(97);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                 VALUES(encode($1,'hex')::uuid,$2::bigint,$3,'q115-test-map',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind(epoch).bind([7_u8; 32].as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::bigint)
                 ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch).execute(&mut *tx).await?;
    if epoch == 1 {
        sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,60000,0,NULL,false)")
            .bind(world.as_bytes().as_slice()).bind(key).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,0,0,$4,2)")
            .bind(world.as_bytes().as_slice()).bind(key).bind(firing.as_slice()).bind([7_u8; 32].as_slice())
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_raid_first_defeats VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid)")
            .bind(world.as_bytes().as_slice()).bind(key).bind(firing.as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
