//! Current shared-counter observation; caller clocks/counts never enter authority.
use super::*;
use crate::durability::db::pass_locks::PassKeys;
use crate::durability::{
    DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_equipment::{assert_current_equipment_in_transaction, observe_equipment_replay},
    runtime_scope_assignment::NodeIncarnationProof,
};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;

#[derive(Clone, Debug)]
pub struct Request {
    pub gate: String,
    pub context: QuestWorldContext,
    pub retry_step: Option<crate::foundation::CommandRef>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub count: u16,
    pub personal_completion: bool,
    pub committed_step: bool,
    pub statement_started: std::time::Instant,
    pub observed_at_unix_ms: i64,
    pub next_change_unix_ms: Option<i64>,
}
impl DurabilityRoot {
    #[allow(clippy::too_many_arguments)]
    pub async fn read_shared_switch_count(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        native: &NativeGameplayState,
        request: Request,
    ) -> Result<Option<Observation>, DurabilityError> {
        permit.check_scope(fence.runtime_scope)?;
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut context = (permit, native);
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (permit, native) = *context;
                    let mut tx =
                        crate::durability::db::begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    let Some(gate) =
                        oteryn_gameplay_quests::quest::shared_switches::gate(&request.gate)
                    else {
                        return Ok(None);
                    };
                    if !matches!(
                        fence.runtime_scope,
                        crate::foundation::RuntimeScopeRefV1::Channel { .. }
                    ) {
                        return Ok(None);
                    }
                    let committed_step = if let Some(step) = request.retry_step {
                        if step.game_session_id() != fence.game_session_id
                            || gate.progress.is_none()
                        {
                            return Ok(None);
                        }
                        let session = step.game_session_id();
                        let query = || {
                            sqlx::query_scalar::<_, bool>(
                                "SELECT EXISTS(SELECT 1 FROM game_character_quest_receipts
                             WHERE character_id=encode($1,'hex')::uuid AND cause_kind='step'
                             AND cause_id=encode($2,'hex')::uuid AND cause_ordinal=$3::text::numeric
                             AND transition_key=$4)",
                            )
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(session.as_bytes().as_slice())
                            .bind(step.command_id().get().to_string())
                            .bind(&request.gate)
                        };
                        if query().fetch_one(&mut **tx).await? {
                            observe_equipment_replay(
                                &mut tx,
                                &node,
                                &fence.item_fence(),
                                step,
                                native.source_digest(),
                            )
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?;
                            true
                        } else {
                            assert_current_equipment_in_transaction(
                                &mut tx,
                                &record,
                                &node,
                                &fence.item_fence(),
                                None,
                                native.source_digest(),
                            )
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?;
                            query().fetch_one(&mut **tx).await?
                        }
                    } else {
                        assert_current_equipment_in_transaction(
                            &mut tx,
                            &record,
                            &node,
                            &fence.item_fence(),
                            None,
                            native.source_digest(),
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                        false
                    };
                    if !super::context_is_current(&mut tx, permit, fence, &request.context).await? {
                        return Ok(None);
                    }
                    let mut result = observe(&mut tx, fence, gate, &request.context).await?;
                    result.committed_step = committed_step;
                    if !super::context_is_current(&mut tx, permit, fence, &request.context).await? {
                        return Ok(None);
                    }

                    tx.commit_read(deadline).await?;
                    Ok(Some(result))
                })
            })
            .await
    }
}

pub(in crate::durability) async fn observe(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    gate: &oteryn_gameplay_quests::quest::shared_switches::Gate,
    context: &QuestWorldContext,
) -> Result<Observation, DurabilityError> {
    let recipe = oteryn_gameplay_quests::quest::shared_switches::recipe(gate.counter_recipe)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let world_id = fence.runtime_scope.world_id();
    let statement_started = std::time::Instant::now();
    let (now, count, next, personal_completion): (i64, i64, Option<i64>, bool) = sqlx::query_as(
        "WITH clock AS (SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS now)
         SELECT clock.now, game_shared_switch_count(encode($1,'hex')::uuid,$2,$3::text::numeric,$4,clock.now),
                (SELECT min(r.expires_at_unix_ms) FROM game_shared_switch_leases r
                 JOIN game_shared_switch_recipes p USING(recipe)
                 WHERE r.world_id=encode($1,'hex')::uuid AND r.context->>'map_revision'=$2
                   AND (r.context->>'reset_epoch')::numeric=$3::text::numeric
                   AND p.group_key=$4 AND r.expires_at_unix_ms>clock.now),
                EXISTS(SELECT 1 FROM game_character_quest_tracks t
                       WHERE t.character_id=encode($5,'hex')::uuid AND t.track_key=$6
                         AND t.quest_key=$7 AND t.value=1)
         FROM clock",
    )
    .bind(world_id.as_bytes().as_slice())
    .bind(&context.map_revision)
    .bind(context.reset_epoch.to_string())
    .bind(recipe.group)
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(gate.personal_completion)
    .bind(gate.quest)
    .fetch_one(&mut **tx)
    .await?;
    if !(0..=500).contains(&count) {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(Observation {
        personal_completion,
        committed_step: false,
        statement_started,
        count: count
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        observed_at_unix_ms: now,
        next_change_unix_ms: next,
    })
}
