//! Native quest callbacks observe the existing World owner; no quest state is invented.
use super::*;
use crate::durability::character_progression::{
    CurrentCharacterGameplayFence, assert_gameplay_fence,
};
use crate::durability::quest_world_callback::{QuestWorldContext, context_facts_are_current};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::spell_owner_commit::SpellLanePermit;
use oteryn_gameplay_quests::quest::world_callbacks::world_change_requirement;

mod portal_access;

/// Joins an already-fenced quest transaction, before consumption or rewards.
/// A retained World snapshot never grants permission; load resolves the current save.
pub async fn require(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    callback: &str,
) -> Result<bool, DurabilityError> {
    if let Some(election) = oteryn_gameplay_world_change::owner::civic::rathleton()
        && let Some(route) = election.route(callback)
    {
        return Ok(super::civic::results(tx, world, election).await?.iter()
            .any(|(topic, choice)| *topic == route.topic && *choice == route.choice));
    }
    let Some((key, stage)) = world_change_requirement(callback) else {
        return Ok(true);
    };
    if oteryn_gameplay_world_change::seasonal::KEYS.contains(&key) {
        return super::super::seasonal::active(tx, world, key, Some(epoch)).await;
    }
    let Some(day) = super::load(tx, world, epoch).await? else {
        return Ok(false);
    };
    if !super::super::change_active(tx, world, key).await? {
        return Ok(false);
    }
    Ok(match stage {
        None => true,
        Some(stage) => oteryn_gameplay_world_change::counter::CounterKind::from_key(key)
            .is_some_and(|kind| {
                let current = day.counter_stages[kind.index()];
                day.world_counters
                    && if kind.cooperative_goals().is_some() {
                        current >= stage
                    } else {
                        current == stage
                    }
            }),
    })
}

impl DurabilityRoot {
    /// Stateless entry callbacks use the same current Character/node/map/reset proof
    /// as a value-bearing quest callback. Closed Ground puzzles also retain their
    /// exact Item/custody read-set in this pass without writing personal progress.
    /// Hive gates additionally observe the
    /// QuestState-owned scent timestamp; this creates no quest receipt. The caller retains its permit and rechecks the local
    /// actor/object CAS before applying the prepared movement.
    #[allow(
        clippy::too_many_arguments,
        reason = "the independent current fence and native map context remain explicit"
    )]
    pub async fn observe_world_callback_gate(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
        context: QuestWorldContext,
        callback: String,
    ) -> Result<bool, DurabilityError> {
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Ok(false);
        };
        permit.check_channel(world_id, channel_id)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let ground = oteryn_gameplay_quests::quest::world_callbacks::stateless_ground_requirements(
            &callback,
        );
        let mut lane = permit;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut lane, move |holder, deadline, lane| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if assert_gameplay_fence(&mut tx, &fence, &node)
                        .await?
                        .is_err()
                        || !context_facts_are_current(&mut tx, fence, &context).await?
                        || !require(&mut tx, world_id, context.reset_epoch, &callback).await?
                        || !portal_access::permitted(&mut tx, fence.character_id, &callback).await?
                        || !hive_gate_permitted(
                            &mut tx,
                            world_id,
                            context.reset_epoch,
                            fence.character_id,
                            &callback,
                        )
                        .await?
                    {
                        return Ok(false);
                    }
                    if let Some(requirements) = &ground
                        && !crate::durability::quest_world_callback::ground_stack::matches_requirements(
                            &mut tx, lane, fence, &context, requirements,
                        ).await? {
                        return Ok(false);
                    }
                    crate::durability::db::commit_semantic_read(tx, deadline).await?;
                    Ok(true)
                })
            })
            .await
    }
}

/// The existing QuestState timestamp is a Character permit, never a World-stage counter.
pub async fn hive_gate_permitted(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    character: crate::domain::CharacterId,
    callback: &str,
) -> Result<bool, DurabilityError> {
    use oteryn_gameplay_quests::quest::hive_access;
    if hive_access::exit_gate(callback).is_some() {
        // The enclosing observer still proves Character/node/map/content/reset.
        // Loading the current World here also refuses a missing/retired epoch.
        return Ok(super::load(tx, world, epoch).await?.is_some());
    }
    let war_experience = hive_access::costume_claim_requirement(callback);
    let Some(minimum_stage) = hive_access::gate(callback)
        .map(|gate| gate.minimum_stage)
        .or_else(|| hive_access::checkpoint_stage(callback))
        .or_else(|| war_experience.map(|_| hive_access::COSTUME_ROOM_STAGE))
    else {
        return Ok(true);
    };
    let Some(day) = super::load(tx, world, epoch).await? else {
        return Ok(false);
    };
    if day.reset_epoch == 0 {
        return Ok(false);
    }
    if day.counter_stages[oteryn_gameplay_world_change::counter::CounterKind::HiveBorn.index()]
        < minimum_stage
    {
        return Ok(false);
    }
    let purchased:Option<i64>=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND quest_key=$3")
        .bind(character.as_bytes().as_slice()).bind(hive_access::PURCHASED).bind(oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST)
        .fetch_optional(&mut **tx).await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&mut **tx)
            .await?;
    if !purchased.is_some_and(|purchased| hive_access::permit_valid(purchased, now)) {
        return Ok(false);
    }
    let Some(required) = war_experience else {
        return Ok(true);
    };
    has_war_experience(tx, character, required).await
}

async fn has_war_experience(
    tx: &mut Transaction<'_, Postgres>,
    character: crate::domain::CharacterId,
    required: i64,
) -> Result<bool, DurabilityError> {
    let (turn_ins, points): (Vec<_>, Vec<_>) =
        oteryn_gameplay_quests::quest::hive_access::war_experience_sources().unzip();
    // The Character/quest/transition receipt index bounds each lookup. A full
    // threshold of receipts from any one mission already suffices, since every
    // receipt awards at least one point. Replays do not insert a second receipt.
    let total: i64 = sqlx::query_scalar(
        "SELECT COALESCE(sum(earned.total * source.points),0)::bigint
           FROM unnest($3::text[], $4::bigint[]) AS source(transition_key,points)
           CROSS JOIN LATERAL (
               SELECT count(*) AS total FROM (
                   SELECT 1 FROM game_character_quest_receipts r
                   WHERE r.character_id=encode($1,'hex')::uuid
                     AND r.quest_key=$2 AND r.transition_key=source.transition_key
                     AND r.cause_kind='command'
                   LIMIT $5
               ) receipts
           ) earned",
    )
    .bind(character.as_bytes().as_slice())
    .bind(oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST)
    .bind(turn_ins)
    .bind(points)
    .bind(required)
    .fetch_one(&mut **tx)
    .await?;
    Ok(total >= required)
}
