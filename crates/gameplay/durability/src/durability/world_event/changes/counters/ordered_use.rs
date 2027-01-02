//! World-wide ordered Use with Channel-bound command receipts.
mod entry;

use super::*;
use crate::durability::character_progression::assert_item_only_fence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::grizzly::GrizzlyPremiumGate;
use crate::durability::quest_world_callback::character_requirements::premium_is_current;
use crate::durability::world_event::changes::variants::WORLD_CHANGES;
use crate::foundation::{ChannelId, CommandRef};
use oteryn_gameplay_world_change::counter::ordered_use::{Death, Outcome, Rules, State, mummy};
use sqlx::types::Json;

#[derive(Clone, Copy)]
struct Event {
    key: &'static str,
    rules: Rules,
    entry_credits: u8,
    achievement: Option<(&'static str, u32)>,
}

fn mummy_event() -> Event {
    Event {
        key: mummy::KEY,
        rules: mummy::RULES,
        entry_credits: mummy::ENTRY_CREDITS,
        achievement: Some((WORLD_CHANGES.fearless, WORLD_CHANGES.jars)),
    }
}

#[derive(Clone, Copy)]
struct Scope {
    world: WorldId,
    channel: ChannelId,
    epoch: u64,
    event: Event,
}

impl Scope {
    fn channel(scope: RuntimeScopeRefV1, epoch: u64, event: Event) -> Option<Self> {
        let RuntimeScopeRefV1::Channel { .. } = scope else {
            return None;
        };
        Some(Self {
            world: scope.world_id(),
            channel: scope.channel_id()?,
            epoch,
            event,
        })
    }

    async fn lock(self, tx: &mut Transaction<'_, Postgres>) -> Result<State, DurabilityError> {
        sqlx::query(
            "INSERT INTO game_world_change_ordered_use(world_id,change_key,reset_epoch,state)
            VALUES(encode($1,'hex')::uuid,$2,$3::text::numeric,$4)
            ON CONFLICT DO NOTHING",
        )
        .bind(self.world.as_bytes().as_slice())
        .bind(self.event.key)
        .bind(self.epoch.to_string())
        .bind(Json(State::default()))
        .execute(&mut **tx)
        .await?;
        let Json(state): Json<State> = sqlx::query_scalar("SELECT state FROM game_world_change_ordered_use
            WHERE world_id=encode($1,'hex')::uuid AND change_key=$2 AND reset_epoch=$3::text::numeric
            FOR UPDATE")
            .bind(self.world.as_bytes().as_slice()).bind(self.event.key)
            .bind(self.epoch.to_string()).fetch_one(&mut **tx).await?;
        state
            .validate(self.event.rules)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        Ok(state)
    }

    async fn write(
        self,
        tx: &mut Transaction<'_, Postgres>,
        state: State,
    ) -> Result<(), DurabilityError> {
        sqlx::query("UPDATE game_world_change_ordered_use SET state=$4
            WHERE world_id=encode($1,'hex')::uuid AND change_key=$2 AND reset_epoch=$3::text::numeric")
            .bind(self.world.as_bytes().as_slice()).bind(self.event.key)
            .bind(self.epoch.to_string()).bind(Json(state)).execute(&mut **tx).await?;
        Ok(())
    }

    async fn lock_command(
        tx: &mut Transaction<'_, Postgres>,
        command: CommandRef,
    ) -> Result<(), DurabilityError> {
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended(
            'oteryn:ordered-world-use:' || encode($1,'hex') || ':' || $2,0))",
        )
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string())
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    /// None means no receipt. An existing receipt with a different operand
    /// or reset epoch refuses reuse of the identifier.
    async fn receipt(
        self,
        tx: &mut Transaction<'_, Postgres>,
        command: CommandRef,
        step: u8,
    ) -> Result<Option<Option<Outcome>>, DurabilityError> {
        let session = command.game_session_id();
        let id = command.command_id().get().to_string();
        let receipt: Option<(bool, Json<Outcome>)> = sqlx::query_as(
            "SELECT world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
                AND change_key=$3 AND reset_epoch=$6::text::numeric AND step=$7,
                outcome FROM game_world_change_use_receipts
             WHERE game_session_id=encode($4,'hex')::uuid AND command_id=$5::text::numeric",
        )
        .bind(self.world.as_bytes().as_slice())
        .bind(self.channel.as_bytes().as_slice())
        .bind(self.event.key)
        .bind(session.as_bytes().as_slice())
        .bind(&id)
        .bind(self.epoch.to_string())
        .bind(i16::from(step))
        .fetch_optional(&mut **tx)
        .await?;
        Ok(receipt.map(|(same, Json(outcome))| same.then_some(outcome)))
    }

    async fn attempt<G: GrizzlyPremiumGate>(
        self,
        tx: &mut Transaction<'_, Postgres>,
        character: crate::domain::CharacterId,
        command: CommandRef,
        step: u8,
        premium: &G,
    ) -> Result<Option<UseResult>, DurabilityError> {
        if let Some(receipt) = self.receipt(tx, command, step).await? {
            return Ok(receipt.map(|outcome| UseResult {
                outcome,
                replay: true,
            }));
        }
        if mummy::bindings()
            .ok_or(DurabilityError::InvalidStoredState)?
            .premium
            && !premium_is_current(tx, character, premium).await?
        {
            return self
                .record(tx, command, step, Outcome::PremiumRequired)
                .await;
        }
        let mut state = self.lock(tx).await?;
        let session = command.game_session_id();
        let retry_at: Option<i64> = sqlx::query_scalar(
            "SELECT max(retry_at_ms) FROM game_world_change_use_cooldowns WHERE world_id=encode($1,'hex')::uuid
            AND change_key=$2 AND character_id=encode($3,'hex')::uuid")
            .bind(self.world.as_bytes().as_slice()).bind(self.event.key)
            .bind(character.as_bytes().as_slice())
            .fetch_one(&mut **tx).await?;
        let (now, draw): (i64, i64) = sqlx::query_as(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint,
            floor(random() * $1)::bigint",
        )
        .bind(self.event.rules.chance_denominator as f64)
        .fetch_one(&mut **tx)
        .await?;
        let (outcome, cooldown) = state
            .attempt_any(
                self.event.rules,
                step,
                nonnegative(now)?,
                nonnegative(retry_at.unwrap_or(0))?,
                || draw.unsigned_abs(),
            )
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if matches!(outcome, Outcome::Advanced | Outcome::Opened) {
            self.write(tx, state).await?;
            self.grant_entry(tx, character).await?;
            if let Some((achievement, goal)) = self.event.achievement {
                let mut occurrence = [0; 24];
                occurrence[..16].copy_from_slice(session.as_bytes());
                occurrence[16..].copy_from_slice(&command.command_id().get().to_be_bytes());
                crate::durability::account_achievement::add_progress(
                    tx,
                    character,
                    achievement,
                    goal,
                    self.event.key,
                    &occurrence,
                )
                .await?;
            }
        }
        if let Some(cooldown) = cooldown {
            let cooldown =
                i64::try_from(cooldown).map_err(|_| DurabilityError::InvalidStoredState)?;
            sqlx::query("INSERT INTO game_world_change_use_cooldowns(world_id,change_key,character_id,step,retry_at_ms)
                VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,$4,$5)
                ON CONFLICT(world_id,change_key,character_id,step) DO UPDATE SET retry_at_ms=EXCLUDED.retry_at_ms")
                .bind(self.world.as_bytes().as_slice()).bind(self.event.key)
                .bind(character.as_bytes().as_slice()).bind(i16::from(step)).bind(cooldown)
                .execute(&mut **tx).await?;
        }
        self.record(tx, command, step, outcome).await
    }

    async fn record(
        self,
        tx: &mut Transaction<'_, Postgres>,
        command: CommandRef,
        step: u8,
        outcome: Outcome,
    ) -> Result<Option<UseResult>, DurabilityError> {
        let session = command.game_session_id();
        let id = command.command_id().get().to_string();
        sqlx::query(
            "INSERT INTO game_world_change_use_receipts
            (world_id,channel_id,change_key,reset_epoch,game_session_id,command_id,step,outcome)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4::text::numeric,
                encode($5,'hex')::uuid,$6::text::numeric,$7,$8)",
        )
        .bind(self.world.as_bytes().as_slice())
        .bind(self.channel.as_bytes().as_slice())
        .bind(self.event.key)
        .bind(self.epoch.to_string())
        .bind(session.as_bytes().as_slice())
        .bind(id)
        .bind(i16::from(step))
        .bind(Json(outcome))
        .execute(&mut **tx)
        .await?;
        Ok(Some(UseResult {
            outcome,
            replay: false,
        }))
    }
}

fn nonnegative(value: i64) -> Result<u64, DurabilityError> {
    u64::try_from(value).map_err(|_| DurabilityError::InvalidStoredState)
}

#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub state: State,
    pub now_ms: u64,
}

pub(super) async fn projection(
    tx: &mut Transaction<'_, Postgres>,
    scope: RuntimeScopeRefV1,
    epoch: u64,
) -> Result<State, DurabilityError> {
    let scope =
        Scope::channel(scope, epoch, mummy_event()).ok_or(DurabilityError::InvalidStoredState)?;
    snapshot(tx, scope.world, epoch, scope.event).await
}

pub(in crate::durability::world_event::changes) async fn defeated_at_save(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<bool, DurabilityError> {
    Ok(snapshot(tx, world, epoch, mummy_event())
        .await?
        .boss_defeated)
}

async fn snapshot(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    event: Event,
) -> Result<State, DurabilityError> {
    let value: Option<Json<State>> = sqlx::query_scalar(
        "SELECT state FROM game_world_change_ordered_use WHERE world_id=encode($1,'hex')::uuid
        AND change_key=$2 AND reset_epoch=$3::text::numeric FOR SHARE",
    )
    .bind(world.as_bytes().as_slice())
    .bind(event.key)
    .bind(epoch.to_string())
    .fetch_optional(&mut **tx)
    .await?;
    let state = value.map(|Json(state)| state).unwrap_or_default();
    state
        .validate(event.rules)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(state)
}

#[derive(Clone, Copy, Debug)]
pub struct MummyDeath {
    pub epoch: u64,
    pub at_ms: u64,
    pub member: Death,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UseResult {
    pub outcome: Outcome,
    pub replay: bool,
}

impl DurabilityRoot {
    pub async fn ordered_use_status(
        &self,
        scope: RuntimeScopeRefV1,
        epoch: u64,
    ) -> Result<Option<State>, DurabilityError> {
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    if super::super::load(&mut tx, scope.world_id(), epoch)
                        .await?
                        .is_none_or(|day| !day.world_counters)
                    {
                        return Ok(None);
                    }
                    let state = projection(&mut tx, scope, epoch).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Some(state))
                })
            })
            .await
    }

    #[allow(clippy::too_many_arguments)] // The Premium owner must join the fenced command.
    pub async fn use_mummy_jar<G: GrizzlyPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        epoch: u64,
        command: CommandRef,
        step: u8,
        premium: &G,
    ) -> Result<Option<UseResult>, DurabilityError> {
        let Some(scope) = Scope::channel(fence.runtime_scope, epoch, mummy_event()) else {
            return Ok(None);
        };
        if command.game_session_id() != fence.game_session_id || step >= mummy::RULES.steps {
            return Ok(None);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut gate = premium;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut gate, move |holder, deadline, premium| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    Scope::lock_command(&mut tx, command).await?;
                    if assert_item_only_fence(&mut tx, &fence, &node)
                        .await?
                        .is_err()
                        || super::super::load(&mut tx, scope.world, epoch)
                            .await?
                            .is_none_or(|day| !day.world_counters)
                    {
                        return Ok(None);
                    }
                    let result = scope
                        .attempt(&mut tx, fence.character_id, command, step, *premium)
                        .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    /// History only. Resolving a lost acknowledgement never requires the
    /// disconnected character to reacquire control and never repeats a draw.
    pub async fn reconcile_mummy_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        runtime_scope: RuntimeScopeRefV1,
        epoch: u64,
        command: CommandRef,
        step: u8,
    ) -> Result<Option<Outcome>, DurabilityError> {
        let Some(scope) = Scope::channel(runtime_scope, epoch, mummy_event()) else {
            return Ok(None);
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    Scope::lock_command(&mut tx, command).await?;
                    let receipt = scope.receipt(&mut tx, command, step).await?.flatten();
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(receipt)
                })
            })
            .await
    }

    pub async fn record_mummy_death(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        runtime_scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        death: MummyDeath,
    ) -> Result<(), DurabilityError> {
        let Some(scope) = Scope::channel(runtime_scope, death.epoch, mummy_event()) else {
            return Ok(());
        };
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    if authorize(
                        &mut tx,
                        &recovery,
                        &node,
                        runtime_scope,
                        generation,
                        death.epoch,
                    )
                    .await?
                    .is_none()
                    {
                        return Ok(());
                    }
                    let mut state = scope.lock(&mut tx).await?;
                    // Each member can die at most once per committed event epoch, so a
                    // retried death is a no-op even after settlement or Channel restart.
                    if state.record_death(scope.event.rules, death.member, death.at_ms) {
                        scope.write(&mut tx, state).await?;
                    }
                    commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }
}
