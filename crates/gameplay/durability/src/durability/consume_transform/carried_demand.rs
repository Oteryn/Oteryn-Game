//! Item-instance demand state joins the normal MINT and consume/transform transactions.
use super::*;
use crate::durability::character_progression::{
    CurrentCharacterGameplayFence, assert_gameplay_fence,
};
use crate::durability::reward_claim_mint::{
    QuestRewardAdmission, lock_cause,
    quest::{self, QuestMintClaim},
};
use oteryn_gameplay_quests::quest::carried_demand::{Event, SeasonalItem, State};
use oteryn_gameplay_quests::quest::reward_callbacks::ItemReward;
use sqlx::{Postgres, Transaction};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    closed: &'a str,
    sleeping: &'a str,
    attention: &'a str,
    wrong_target: &'a str,
    satisfied: &'a str,
    ready: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source = include_str!("../../../../../../content/quests/demons-lullaby-speech.json");
    assert!(source.trim_start().starts_with('{'));
    serde_json::from_str(source).expect("invalid demons-lullaby-speech text")
});

#[test]
fn embedded_demons_lullaby_speech_loads() {
    std::sync::LazyLock::force(&LINES);
}

pub use oteryn_gameplay_quests::quest::carried_demand::DEMONS_LULLABY;
pub(super) const RECIPE: &str = "oteryn:carried-quest-demand.v1";

#[derive(Clone, Copy)]
pub enum DemandAction {
    Inspect,
    Offer { infant: [u8; 16] },
    Return,
}

pub(super) async fn season(
    tx: &mut Transaction<'_, Postgres>,
    profile: &SeasonalItem,
    world: &[u8; 16],
) -> Result<Option<(i32, i64)>, DurabilityError> {
    // A stale or future reset cannot open an occurrence. The active world save
    // determines the occurrence, and DB time closes it even if reset is delayed.
    Ok(sqlx::query_as(
        "SELECT extract(year FROM t.local_save)::integer, floor(extract(epoch FROM t.now)*1000)::bigint
         FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id, reset_epoch)
         CROSS JOIN LATERAL (SELECT game_server_save_event_day(e.activated_at, e.legacy_six_am) AS local_save,
            statement_timestamp() AS now) t
         WHERE a.world_id=encode($1,'hex')::uuid AND e.activated_at<=t.now
         AND extract(month FROM t.local_save)::integer=$2 AND extract(day FROM t.local_save)::integer>=$3
         AND extract(day FROM t.local_save)::integer<$4
         AND t.now < ((make_date(extract(year FROM t.local_save)::integer,$2,1)+($4-1)) + time '10:00') AT TIME ZONE 'Europe/Berlin'",
    ).bind(world.as_slice()).bind(profile.month).bind(profile.starts).bind(profile.closes)
        .fetch_optional(&mut **tx).await?)
}

pub(super) async fn return_source(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    profile: &SeasonalItem,
) -> Result<Option<[u8; 16]>, DurabilityError> {
    let world = fence.runtime_scope.world_id();
    let Some((season, _)) = season(tx, profile, world.as_bytes()).await? else {
        return Ok(None);
    };
    let id: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_carried_quest_demands
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           AND quest_key=$3 AND season=$4 AND satisfied=$5 AND returned_at IS NULL",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(world.as_bytes().as_slice())
    .bind(profile.quest)
    .bind(season)
    .bind(i16::from(profile.rules.goal))
    .fetch_optional(&mut **tx)
    .await?;
    id.map(|id| {
        id.try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)
    })
    .transpose()
}

impl DurabilityRoot {
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing quest mint fences and admitted item data"
    )]
    pub async fn issue_carried_demand(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        profile: &'static SeasonalItem,
        admission: QuestRewardAdmission<'_>,
    ) -> Result<bool, DurabilityError> {
        if command.game_session_id() != fence.game_session_id
            || admission.weights.generation_digest() != admission.native.source_digest()
        {
            return Ok(false);
        }
        let recovery = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut admission = admission;
        self.issue_semantic_pass_in_turn().await?.run_with_context(&mut admission, move |holder, deadline, admission| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            super::super::character_authority::assert_recovery_fence(&mut tx, &recovery).await?;
            super::super::db::lock_admission_relations(&mut tx).await?;
            lock_cause(&mut tx, command).await?;
            if assert_gameplay_fence(&mut tx, &fence, &node).await?.is_err() {
                return Ok(false);
            }
            let character = fence.character_id.as_bytes().as_slice();
            let session = command.game_session_id();
            let ordinal = command.command_id().get().to_string();
            let replay: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_carried_quest_demands WHERE issued_session=encode($1,'hex')::uuid AND issued_command=$2::text::numeric AND character_id=encode($3,'hex')::uuid AND quest_key=$4)")
                .bind(session.as_bytes().as_slice()).bind(&ordinal).bind(character).bind(profile.quest)
                .fetch_one(&mut **tx).await?;
            if replay {
                tx.commit(deadline).await?;
                return Ok(true);
            }
            let world = fence.runtime_scope.world_id();
            let Some((year, now)) = season(&mut tx, profile, world.as_bytes()).await? else {
                return Ok(false);
            };
            let issued: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_carried_quest_demands WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND season=$3)")
                .bind(character).bind(profile.quest).bind(year).fetch_one(&mut **tx).await?;
            if issued {
                return Ok(false);
            }
            let reward = ItemReward {
                premium: false, item: format!("oteryn:item.tibia.i{}", profile.item), count: 1,
                contents: Vec::new(), key_number: None, backpack_outputs: Vec::new(), text: None,
                additional: Vec::new(),
            };
            let tuple = tx.tuple();
            let Some(transaction) = quest::mint(&mut tx, tuple, &node, fence, command, profile.quest,
                QuestMintClaim::Cycle { track: "season", value: i64::from(year) }, &reward, *admission, None).await? else {
                return Ok(false);
            };
            let inserted = sqlx::query("INSERT INTO game_carried_quest_demands(item_instance_id,quest_key,character_id,world_id,season,issued_session,issued_command,ready_at_ms,remaining)
                SELECT item_instance_id,$2,character_id,encode($6,'hex')::uuid,$3,game_session_id,command_id,$4,$5 FROM game_reward_claim_mint_receipts WHERE transaction_id=encode($1,'hex')::uuid")
                .bind(transaction.as_slice()).bind(profile.quest).bind(year).bind(now).bind(i16::from(profile.demand(0).quantity)).bind(world.as_bytes().as_slice())
                .execute(&mut **tx).await?.rows_affected();
            if inserted != 1 {
                return Err(DurabilityError::InvalidStoredState);
            }
            tx.commit(deadline).await?;
            Ok(true)
        })).await
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the existing carried transform authority arguments"
    )]
    pub async fn use_carried_demand<C: ItemLoopContent>(
        &self,
        permit: &super::super::spell_owner_commit::SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ConsumeTransformRequest,
        native: &NativeGameplayState,
        content: &C,
        profile: &'static SeasonalItem,
        action: DemandAction,
    ) -> Result<Option<ConsumeTransformResult>, DurabilityError> {
        self.consume_transform_inner(
            permit,
            recovery,
            node,
            fence,
            request,
            native,
            content,
            false,
            None,
            ActionContext::CarriedDemand(profile, action),
            None,
        )
        .await
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "exact source and carried target are proven in the existing transform transaction"
)]
pub(super) async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    request: &ConsumeTransformRequest,
    definition: &TypedDefinitionRef,
    native: &NativeGameplayState,
    profile: &SeasonalItem,
    action: DemandAction,
) -> Result<Option<ActionPlan>, DurabilityError> {
    let world = fence.runtime_scope.world_id();
    let active = season(tx, profile, world.as_bytes()).await?;
    let infant = match action {
        DemandAction::Offer { infant } => infant,
        DemandAction::Inspect | DemandAction::Return => request.source,
    };
    let row = sqlx::query(
        "SELECT d.satisfied,d.remaining,d.ready_at_ms,d.attentive_until_ms,d.season,
            statement_timestamp() >= (((make_date(d.season,$4,1)+($5-1)) + time '10:00') AT TIME ZONE 'Europe/Berlin') AS expired
         FROM game_carried_quest_demands d JOIN game_item_instances i USING(item_instance_id)
         JOIN game_quest_callback_carried(d.character_id,d.world_id) c ON c.item=i.item_instance_id
         WHERE d.item_instance_id=encode($1,'hex')::uuid AND d.character_id=encode($2,'hex')::uuid
           AND d.world_id=encode($3,'hex')::uuid AND d.quest_key=$7 AND d.returned_at IS NULL
           AND i.lifecycle=1 AND i.quantity=1 AND i.definition_production_key=$6
           AND c.kind IN ('container','nested') FOR UPDATE OF d,i",
    ).bind(infant.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice())
        .bind(profile.month).bind(profile.closes).bind(format!("oteryn:item.tibia.i{}",profile.item)).bind(profile.quest)
        .fetch_optional(&mut **tx).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let mut state = State {
        satisfied: u8::try_from(row.try_get::<i16, _>("satisfied")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        remaining: u8::try_from(row.try_get::<i16, _>("remaining")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        ready_at_ms: row.try_get("ready_at_ms")?,
        attentive_until_ms: row.try_get("attentive_until_ms")?,
    };
    let mut plan = ActionPlan {
        recipe: RECIPE.into(),
        outputs: Vec::new(),
        consume_source: false,
        source_count: 0,
        extra_inputs: Vec::new(),
        effects: json!({"quest":profile.quest,"returning":false}),
    };
    if matches!(action, DemandAction::Inspect) && row.try_get::<bool, _>("expired")? {
        plan.consume_source = true;
        plan.source_count = 1;
        plan.effects["speech"] = LINES.closed.into();
        return Ok(Some(plan));
    }
    let Some((year, now)) = active else {
        return Ok(None);
    };
    if year != row.try_get::<i32, _>("season")? {
        return Ok(None);
    }
    if matches!(action, DemandAction::Return) {
        if state.satisfied != profile.rules.goal {
            return Ok(None);
        }
        let profile_len = u64::try_from(profile.rewards.len())
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let draw = reward_bag_bounded_draw(
            infant,
            u64::try_from(year).map_err(|_| DurabilityError::InvalidStoredState)?,
            infant,
            1,
            profile_len,
        )
        .ok_or(DurabilityError::InvalidStoredState)?;
        let reward = profile
            .rewards
            .get(draw as usize)
            .and_then(|id| native.item_policy_for_source_id(*id))
            .ok_or(DurabilityError::InvalidStoredState)?;
        let reward =
            super::super::spell_items_abi::QualifiedItemDefinition::from_native_policy(reward)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
        plan.outputs.push((reward.definition, 1));
        plan.consume_source = true;
        plan.source_count = 1;
        plan.effects["returning"] = true.into();
        sqlx::query("UPDATE game_carried_quest_demands SET returned_at=statement_timestamp() WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(infant.as_slice()).execute(&mut **tx).await?;
        return Ok(Some(plan));
    }
    let demand = profile.demand(state.satisfied);
    let matches = match action {
        DemandAction::Offer { .. } => {
            Some(definition.production_key == format!("oteryn:item.tibia.i{}", demand.item))
        }
        _ => None,
    };
    let before = state;
    let event = profile
        .rules
        .step(&mut state, now, matches)
        .ok_or(DurabilityError::InvalidStoredState)?;
    if matches == Some(true) && state != before && demand.consumes {
        plan.consume_source = true;
        plan.source_count = 1;
    }
    if state.remaining == 0 {
        state.remaining = profile.demand(state.satisfied).quantity;
    }
    if state != before {
        sqlx::query("UPDATE game_carried_quest_demands SET satisfied=$2,remaining=$3,ready_at_ms=$4,attentive_until_ms=$5 WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(infant.as_slice()).bind(i16::from(state.satisfied)).bind(i16::from(state.remaining))
            .bind(state.ready_at_ms).bind(state.attentive_until_ms).execute(&mut **tx).await?;
    }
    plan.effects["speech"] = match event {
        Event::Sleeping => LINES.sleeping,
        Event::Demand => demand.prompt,
        Event::RequiresAttention => LINES.attention,
        Event::WrongTarget => LINES.wrong_target,
        Event::Satisfied => LINES.satisfied,
        Event::ReadyToReturn => LINES.ready,
    }
    .into();
    Ok(Some(plan))
}

pub(super) async fn grant_return(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterItemFence,
    event: &[u8; 16],
) -> Result<(), DurabilityError> {
    let returns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (SELECT 1 FROM game_carried_quest_demands
           WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND returned_at IS NOT NULL LIMIT $3) years",
    ).bind(fence.character_id.as_bytes().as_slice()).bind(DEMONS_LULLABY.quest)
        .bind(DEMONS_LULLABY.last_achievement_returns).fetch_one(&mut **tx).await?;
    let achievements = &DEMONS_LULLABY.achievements;
    let granted = if returns >= DEMONS_LULLABY.last_achievement_returns {
        achievements.len()
    } else {
        achievements.len() - 1
    };
    super::super::account_achievement::grant_missing(
        tx,
        fence.character_id,
        &achievements[..granted],
        "oteryn:carried-quest-return",
        event,
    )
    .await
}

pub(in crate::durability) async fn experience_bonus(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    death_at_ms: u64,
) -> Result<bool, DurabilityError> {
    let profile = &DEMONS_LULLABY;
    let death = i64::try_from(death_at_ms).map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(sqlx::query_scalar(
        "WITH death AS (SELECT to_timestamp($2::bigint::double precision / 1000) AS at),
         occurrence AS (SELECT at, extract(year FROM at AT TIME ZONE 'Europe/Berlin')::integer AS season FROM death)
         SELECT EXISTS(SELECT 1 FROM occurrence o
           WHERE o.at >= make_timestamptz(o.season,$4,$5,10,0,0,'Europe/Berlin')
             AND o.at < make_timestamptz(o.season,$4,$6,10,0,0,'Europe/Berlin')
             AND (SELECT count(*) FROM (SELECT 1 FROM game_carried_quest_demands d
               WHERE d.world_id=encode($1,'hex')::uuid AND d.quest_key=$3 AND d.season=o.season
                 AND d.returned_at < make_timestamptz(o.season,$4,$5,10,0,0,'Europe/Berlin')
               LIMIT $7) returns) = $7)",
    ).bind(world.as_bytes().as_slice()).bind(death).bind(profile.quest).bind(profile.month)
        .bind(profile.closes).bind(profile.bonus_ends).bind(profile.world_goal).fetch_one(&mut **tx).await?)
}
