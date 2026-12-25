//! Annual Autumn Vintage bindings for the shared production owner.
use super::production::{Action as ProductionAction, Phase, Production, Rules, Supply};
use super::*;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::quest_world_callback::{self, QuestWorldContext};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::CommandRef;
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use oteryn_gameplay_quests::quest::autumn_vintage::{PREFIX, QUEST};
use oteryn_gameplay_quests::quest::npc_rules::{NpcRuleEffect, NpcRulePlan};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub const EVENT: &str = "autumn_vintage";
pub const EMILIE: &str = "oteryn:npc.emilie";
pub const GRUFFY: &str = "oteryn:npc.gruffy";
pub const EMILIE_CELL: [u16; 3] = [32358, 32183, 7];
pub const GRUFFY_CELL: [u16; 3] = [32568, 31582, 8];
// Retained mould 7818 and the adjacent pressed winterberry tiles (12258).
pub fn mould(x: u16, y: u16, z: u16) -> bool {
    z == 8
        && y == 31563
        && matches!(
            x,
            32573 | 32575 | 32577 | 32579 | 32585 | 32587 | 32589 | 32591 | 32593
        )
}

pub fn vat(x: u16, y: u16, z: u16) -> bool {
    z == 8 && (32572..=32575).contains(&x) && (31565..=31569).contains(&y)
}

pub const BERRIES: &str = "oteryn:item.tibia.i12252";
const BONUS_SECONDS: i64 = 7 * 86_400;
const DAILY_LIMIT: i64 = 10;
const ADMISSION_BERRIES: i64 = 3;
// BR rev 443757 supplies the 100/40 thresholds and interruption kinds.
// Six treads follow the six retained pressed-berry states (Canary items.xml 12253–12258).
// The exact timer is unspecified. Use the 30-minute production window from
// Crystal 201189f, data-global/scripts/lib/a_piece_of_cake_config.lua:110.
const RULES: Rules = Rules {
    load: 100,
    treads: 6,
    interruptions: &[(2, Supply::Sugar), (4, Supply::Water)],
    deadline_seconds: 30 * 60,
    shipments: 40,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Join,
    Deposit,
    Tread,
    Sugar,
    Water,
    Ship,
    Claim,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Deposit => "deposit",
            Self::Tread => "tread",
            Self::Sugar => "sugar",
            Self::Water => "water",
            Self::Ship => "ship",
            Self::Claim => "claim",
        }
    }

    pub fn consumes_item(self) -> bool {
        self.debit().is_some()
    }

    fn debit(self) -> Option<&'static str> {
        match self {
            Self::Deposit => Some(BERRIES),
            _ => None,
        }
    }

    fn production(self) -> Option<ProductionAction> {
        Some(match self {
            Self::Deposit => ProductionAction::Deposit,
            Self::Tread => ProductionAction::Tread,
            Self::Sugar => ProductionAction::Supply(Supply::Sugar),
            Self::Water => ProductionAction::Supply(Supply::Water),
            Self::Ship => ProductionAction::Ship,
            Self::Join | Self::Claim => return None,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub enum Source {
    Npc {
        identity: [u8; 16],
        generation: u64,
    },
    Mould {
        cell: [u16; 3],
        placement: u64,
        selected_item: Option<[u8; 16]>,
    },
    Vat {
        cell: [u16; 3],
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct Handover {
    #[serde(skip)]
    pub command: CommandRef,
    pub action: Action,
    pub source: Source,
    pub world: QuestWorldContext,
}

impl Handover {
    pub(crate) fn bind(&self, binding: &mut [u8; 33]) -> Result<(), DurabilityError> {
        let source = serde_json::to_vec(self).map_err(|_| DurabilityError::InvalidStoredState)?;
        let hash = Sha256::new()
            .chain_update(*binding)
            .chain_update(source)
            .finalize();
        binding[1..].copy_from_slice(&hash);
        Ok(())
    }

    pub(crate) fn cause(&self) -> QuestCause {
        match self.source {
            Source::Vat { .. } => QuestCause::Step(self.command),
            _ => QuestCause::Command(self.command),
        }
    }

    fn valid_source(&self) -> bool {
        match self.source {
            Source::Npc {
                identity,
                generation,
            } => {
                identity != [0; 16]
                    && generation > 0
                    && !matches!(self.action, Action::Tread | Action::Deposit)
            }
            Source::Mould {
                cell: [x, y, z],
                placement,
                ..
            } => placement > 0 && mould(x, y, z) && self.action == Action::Deposit,
            Source::Vat { cell: [x, y, z] } => vat(x, y, z) && self.action == Action::Tread,
        }
    }

    pub(crate) fn transition(&self) -> String {
        format!("{PREFIX}{}", self.action.name())
    }
}

struct Window {
    cycle: i32,
    grace: bool,
    now: i64,
}

fn cycle(day: i32) -> Option<(i32, bool)> {
    match day {
        1..=7 => Some((1, false)),
        8 => Some((1, true)),
        17..=23 => Some((2, false)),
        24 => Some((2, true)),
        _ => None,
    }
}

async fn window(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<Option<Window>, DurabilityError> {
    let row: Option<(i32, i32, i32, i64)> = sqlx::query_as(
        "SELECT extract(year FROM game_server_save_event_day(e.activated_at, e.legacy_six_am))::int,
                extract(month FROM game_server_save_event_day(e.activated_at, e.legacy_six_am))::int,
                extract(day FROM game_server_save_event_day(e.activated_at, e.legacy_six_am))::int,
                floor(extract(epoch FROM statement_timestamp()))::bigint
         FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id, reset_epoch)
         WHERE a.world_id=encode($1,'hex')::uuid AND a.reset_epoch=$2::text::numeric",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.and_then(|(year, month, day, now)| {
        let (part, grace) = cycle(day)?;
        (month == 10).then_some(Window {
            cycle: year * 10 + part,
            grace,
            now,
        })
    }))
}

async fn carried(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    key: &str,
    amount: i64,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0) >= $4 FROM (
         SELECT i.quantity FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 AND i.definition_family='Item' AND i.definition_production_key=$3
         ORDER BY i.item_instance_id LIMIT 500) carried",
    ).bind(fence.character_id.as_bytes().as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice())
     .bind(key).bind(amount).fetch_one(&mut **tx).await?)
}

pub(crate) async fn apply(
    tx: &mut Transaction<'_, Postgres>,
    permit: &SpellLanePermit,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    input: &Handover,
) -> Result<bool, DurabilityError> {
    let action = input.action;
    let epoch = input.world.reset_epoch;
    if request.cause != input.cause()
        || request.transition_key != input.transition()
        || !input.valid_source()
        || !quest_world_callback::context_is_current(tx, permit, fence, &input.world).await?
    {
        return Ok(false);
    }
    let world = fence.runtime_scope.world_id();
    let id = world.as_bytes().as_slice();
    let character = fence.character_id.as_bytes().as_slice();
    let Some(window) = window(tx, world, epoch).await? else {
        return Ok(false);
    };
    let cycle = window.cycle;
    sqlx::query(
        "INSERT INTO game_world_production VALUES(encode($1,'hex')::uuid,$2,$3,$4)
                 ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(EVENT)
    .bind(cycle)
    .bind(sqlx::types::Json(Production::default()))
    .execute(&mut **tx)
    .await?;
    let sqlx::types::Json(state): sqlx::types::Json<Production> = sqlx::query_scalar(
        "SELECT state FROM game_world_production WHERE world_id=encode($1,'hex')::uuid
         AND event_key=$2 AND cycle=$3 FOR UPDATE",
    )
    .bind(id)
    .bind(EVENT)
    .bind(cycle)
    .fetch_one(&mut **tx)
    .await?;
    // A Channel waiting on another Channel's batch cannot use a timestamp
    // sampled before it obtained the World row lock.
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
            .fetch_one(&mut **tx)
            .await?;
    let state = state.current(now);
    if window.grace
        && (action == Action::Deposit
            || action == Action::Join
            || state.batch.phase == Phase::Filling)
        && action != Action::Claim
    {
        return Ok(false);
    }
    let joined: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_world_production_actions WHERE world_id=encode($1,'hex')::uuid
          AND event_key=$2 AND cycle=$3 AND character_id=encode($4,'hex')::uuid AND action='join')")
        .bind(id).bind(EVENT).bind(cycle).bind(character).fetch_one(&mut **tx).await?;
    if action == Action::Join {
        if joined || !carried(tx, fence, BERRIES, ADMISSION_BERRIES).await? {
            return Ok(false);
        }
    } else if !joined {
        return Ok(false);
    }

    if action == Action::Deposit {
        let deposited: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM (SELECT 1 FROM game_world_production_actions
             WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND cycle=$3
             AND character_id=encode($4,'hex')::uuid AND action='deposit' AND reset_epoch=$5::text::numeric
             LIMIT $6) deliveries")
            .bind(id).bind(EVENT).bind(cycle).bind(character).bind(epoch.to_string()).bind(DAILY_LIMIT)
            .fetch_one(&mut **tx).await?;
        if deposited >= DAILY_LIMIT {
            return Ok(false);
        }
    }
    if action == Action::Claim {
        let eligible: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_world_production_actions a
             JOIN game_world_production_actions s USING(world_id,event_key,cycle,batch)
             WHERE a.world_id=encode($1,'hex')::uuid AND a.event_key=$2 AND a.cycle=$3
               AND a.character_id=encode($4,'hex')::uuid AND a.action IN('deposit','tread','sugar','water','ship')
               AND s.action='ship')
             AND NOT EXISTS(SELECT 1 FROM game_world_production_actions WHERE world_id=encode($1,'hex')::uuid
                AND event_key=$2 AND cycle=$3 AND character_id=encode($4,'hex')::uuid AND action='claim')")
            .bind(id).bind(EVENT).bind(cycle).bind(character).fetch_one(&mut **tx).await?;
        if !eligible {
            return Ok(false);
        }
    }
    let next = if let Some(operation) = action.production() {
        let Some(next) = state.apply(RULES, operation, now) else {
            return Ok(false);
        };
        next
    } else {
        state
    };

    if let Some(key) = action.debit() {
        let plan = NpcRulePlan {
            quest: QUEST.into(),
            completes: false,
            program_digest: Sha256::digest(b"oteryn:world-event:autumn-vintage:v1").into(),
            selected_rule_keys: vec![request.transition_key.clone()],
            reply: Vec::new(),
            next_topic: 0,
            observed_tracks: Default::default(),
            track_changes: Vec::new(),
            inventory_before: Default::default(),
            inventory_after: Default::default(),
            inventory_failure_reply: Vec::new(),
            effects: vec![NpcRuleEffect::TakeItem {
                item: key.into(),
                count: 1,
                subtype: None,
                optional: false,
            }],
        };
        let Source::Mould { selected_item, .. } = input.source else {
            return Ok(false);
        };
        if !quest_world_callback::consume_npc_inputs(
            tx,
            permit,
            fence,
            request,
            &plan,
            selected_item,
        )
        .await?
        {
            return Ok(false);
        }
    }
    sqlx::query("INSERT INTO game_world_production_actions
        (world_id,event_key,cycle,character_id,game_session_id,command_id,transition_key,reset_epoch,batch,action)
        VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,
          encode($5,'hex')::uuid,$6::text::numeric,$7,$8::text::numeric,$9,$10)")
        .bind(id).bind(EVENT).bind(cycle).bind(character)
        .bind(input.command.game_session_id().as_bytes().as_slice()).bind(input.command.command_id().get().to_string())
        .bind(&request.transition_key).bind(epoch.to_string())
        .bind(i32::try_from(state.batch_number).map_err(|_| DurabilityError::InvalidStoredState)?)
        .bind(action.name()).execute(&mut **tx).await?;
    sqlx::query("UPDATE game_world_production SET state=$4 WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND cycle=$3")
        .bind(id).bind(EVENT).bind(cycle).bind(sqlx::types::Json(next)).execute(&mut **tx).await?;
    Ok(true)
}

impl DurabilityRoot {
    /// Loot uses only the immutable base calendar. A grace day finishes
    /// existing loads without opening another round of berry collection.
    pub async fn vintage_berry_season(
        &self,
        world: WorldId,
        epoch: u64,
    ) -> Result<bool, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let base = window(&mut tx, world, epoch)
                        .await?
                        .is_some_and(|window| !window.grace);
                    commit_semantic_read(tx, deadline).await?;
                    Ok(base)
                })
            })
            .await
    }

    /// Movement has already checked the live controller; the read is scoped to
    /// the immutable admission for that actor's current World and window.
    pub async fn vintage_cellar_admitted(
        &self,
        fence: CurrentCharacterGameplayFence,
        epoch: u64,
    ) -> Result<bool, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let world = fence.runtime_scope.world_id();
                    let result = if let Some(window) = window(&mut tx, world, epoch).await? {
                        sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM game_world_production_actions
                    WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND cycle=$3
                      AND character_id=encode($4,'hex')::uuid AND action='join')",
                        )
                        .bind(world.as_bytes().as_slice())
                        .bind(EVENT)
                        .bind(window.cycle)
                        .bind(fence.character_id.as_bytes().as_slice())
                        .fetch_one(&mut *tx)
                        .await?
                    } else {
                        false
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    pub async fn vintage_status(
        &self,
        world: WorldId,
        epoch: u64,
    ) -> Result<Option<Production>, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let result =
                        if let Some(window) = window(&mut tx, world, epoch).await? {
                            let state: Option<sqlx::types::Json<Production>> = sqlx::query_scalar(
                    "SELECT state FROM game_world_production WHERE world_id=encode($1,'hex')::uuid
                     AND event_key=$2 AND cycle=$3")
                    .bind(world.as_bytes().as_slice()).bind(EVENT).bind(window.cycle)
                    .fetch_optional(&mut *tx).await?;
                            Some(state.map_or_else(Production::default, |state| {
                                state.0.current(window.now)
                            }))
                        } else {
                            None
                        };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    pub async fn vintage_potion_bonus(&self, world: WorldId) -> Result<bool, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let active = potion_bonus(&mut tx, world).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(active)
                })
            })
            .await
    }

    pub(crate) async fn commit_vintage_handover(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        permit: &SpellLanePermit,
        input: Handover,
        catalogue: Arc<QuestStateCatalogue>,
    ) -> Result<QuestTransitionOutcome, CharacterProgressionError> {
        let request = QuestTransitionRequest {
            transition_key: input.transition(),
            cause: input.cause(),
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
            &crate::durability::quest_state::grizzly::NoGrizzlyPremium,
            None,
            None,
            None,
            None,
            Some((permit, super::Handover::Vintage(input))),
            None,
            None,
            None,
        )
        .await
    }
}

pub(super) async fn potion_bonus(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM (
           SELECT (state->>'success_at')::bigint AS success_at
           FROM game_world_production WHERE world_id=encode($1,'hex')::uuid AND event_key=$2
           ORDER BY cycle DESC LIMIT 2
         ) vintage WHERE success_at <= extract(epoch FROM statement_timestamp())
           AND extract(epoch FROM statement_timestamp()) < success_at + $3)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(EVENT)
    .bind(BONUS_SECONDS)
    .fetch_one(&mut **tx)
    .await?)
}

// BR revision 443757 lists these species. One bunch at 10% follows the
// Winter Wolf fur rate in Crystal 201189f, data-global/monster/mammals/winter_wolf.lua:76-79.
pub const BERRY_DROP_PPM: u32 = 100_000;
pub fn berry_drop_creature(key: &str) -> bool {
    matches!(
        key.strip_prefix("oteryn:creature.").unwrap_or(key),
        "azure_frog"
            | "badger"
            | "bat"
            | "bonelord"
            | "crystal_spider"
            | "deepling_guard"
            | "deepling_scout"
            | "deepling_spellsinger"
            | "deepling_worker"
            | "dire_penguin"
            | "dragon"
            | "dragon_lord"
            | "elder_bonelord"
            | "frost_dragon_hatchling"
            | "frost_dragon"
            | "frost_giant"
            | "frost_giantess"
            | "frost_troll"
            | "ice_witch"
            | "island_troll"
            | "killer_caiman"
            | "lancer_beetle"
            | "lizard_chosen"
            | "lizard_high_guard"
            | "lizard_legionnaire"
            | "mutated_bat"
            | "orchid_frog"
            | "penguin"
            | "polar_bear"
            | "quara_constrictor"
            | "quara_mantassin_scout"
            | "quara_mantassin"
            | "sandcrawler"
            | "squirrel"
            | "terror_bird"
            | "thornback_tortoise"
            | "tortoise"
            | "winter_wolf"
            | "yeti"
    )
}

pub(super) async fn extends_season(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<bool, DurabilityError> {
    let Some(window) = window(tx, world, epoch).await? else {
        return Ok(false);
    };
    if !window.grace {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_world_production
         WHERE world_id=encode($1,'hex')::uuid AND event_key=$2 AND cycle=$3
           AND (state #>> '{batch,phase}' = 'Ready' OR (state->>'shipped')::int > 0))",
    )
    .bind(world.as_bytes().as_slice())
    .bind(EVENT)
    .bind(window.cycle)
    .fetch_one(&mut **tx)
    .await?)
}

pub fn restore(amount: u64, bonus: bool) -> u64 {
    if bonus {
        u64::try_from(u128::from(amount) * 133 / 100).unwrap_or(u64::MAX)
    } else {
        amount
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autumn_vintage_world_success_requires_forty_shipped_loads() -> Result<(), &'static str> {
        let mut state = Production::default();
        for load in 1..=RULES.shipments {
            let now = i64::from(load) * 10;
            for _ in 0..RULES.load {
                state = state
                    .apply(RULES, ProductionAction::Deposit, now)
                    .ok_or("deposit")?;
            }
            for _ in 0..RULES.treads {
                state = state
                    .apply(RULES, ProductionAction::Tread, now + 1)
                    .ok_or("tread")?;
                if let Phase::Interrupted(supply) = state.batch.phase {
                    state = state
                        .apply(RULES, ProductionAction::Supply(supply), now + 2)
                        .ok_or("supply")?;
                }
            }
            assert_eq!(state.success_at, None);
            state = state
                .apply(RULES, ProductionAction::Ship, now + 3)
                .ok_or("ship")?;
            assert_eq!(state.shipped, load);
        }
        assert_eq!(state.success_at, Some(i64::from(RULES.shipments) * 10 + 3));
        assert!(state.apply(RULES, ProductionAction::Deposit, 14).is_none());
        Ok(())
    }

    #[test]
    fn autumn_vintage_uses_save_boundaries_and_floors_potion_bonus() {
        assert_eq!(cycle(7), Some((1, false)));
        assert_eq!(cycle(8), Some((1, true)));
        assert_eq!(cycle(9), None);
        assert_eq!(cycle(24), Some((2, true)));
        assert_eq!(cycle(25), None);
        assert_eq!(restore(1, true), 1);
        assert_eq!(restore(100, true), 133);
        assert_eq!(restore(100, false), 100);
    }
}
