//! Civic tally and settlement in the existing World change owner.
use super::*;
use crate::durability::character_authority::assert_recovery_fence;
use crate::durability::character_progression::{
    CurrentCharacterGameplayFence, assert_gameplay_fence,
};
use crate::durability::db::pass_locks::PassKeys;
use crate::durability::db::{begin_semantic_transaction, lock_admission_relations};
use crate::durability::quest_state::QuestCause;
use oteryn_gameplay_world_change::owner::civic::{
    Ballot, Election, rathleton, rathleton_dungeon_fallback,
};

async fn lock_and_read_clock(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    election: &Election,
) -> Result<(i64, i64), DurabilityError> {
    // Acquire before sampling the clock so a boundary read waits for all prior
    // ballots and a delayed writer cannot add to a period already observed closed.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('civic:' || encode($1,'hex') || ':' || $2, 0))")
        .bind(world.as_bytes().as_slice()).bind(&election.key)
        .execute(&mut **tx).await?;
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&mut **tx)
        .await?;
    Ok((
        now,
        election
            .period(now)
            .ok_or(DurabilityError::InvalidStoredState)?,
    ))
}

pub(crate) async fn credit(
    tx: &mut Transaction<'_, Postgres>,
    fence: CurrentCharacterGameplayFence,
    cause: QuestCause,
    election: &Election,
    ballot: &Ballot,
) -> Result<bool, DurabilityError> {
    let QuestCause::Command(command) = cause else {
        return Ok(false);
    };
    // The Character root is already locked. Exact replay has already returned
    // its receipt, so a reused command here is a conflicting choice or amount.
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_receipts
          WHERE character_id=encode($1,'hex')::uuid AND cause_id=encode($2,'hex')::uuid
            AND cause_ordinal=$3::text::numeric AND cause_kind='command'
            AND transition_key LIKE 'oteryn:quest-reward/rathleton/ballot/%')",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .fetch_one(&mut **tx)
    .await?;
    if used {
        return Ok(false);
    }
    let world = fence.runtime_scope.world_id();
    let (_, period) = lock_and_read_clock(tx, world, election).await?;
    sqlx::query(
        "INSERT INTO game_world_civic_ballot_totals (world_id,election_key,period,topic,choice,votes)
         VALUES (encode($1,'hex')::uuid,$2,$3,$4,$5,$6)
         ON CONFLICT (world_id,election_key,period,topic,choice)
         DO UPDATE SET votes=game_world_civic_ballot_totals.votes+EXCLUDED.votes",
    ).bind(world.as_bytes().as_slice()).bind(&election.key).bind(period)
        .bind(&ballot.topic).bind(&ballot.choice).bind(ballot.amount)
        .execute(&mut **tx).await?;
    Ok(true)
}

pub(super) async fn results(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    election: &'static Election,
) -> Result<Vec<(&'static str, &'static str)>, DurabilityError> {
    let (now, period) = lock_and_read_clock(tx, world, election).await?;
    let bound = election
        .topics
        .iter()
        .map(|topic| topic.choices.len())
        .sum::<usize>();
    let totals: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT topic,choice,votes FROM game_world_civic_ballot_totals
          WHERE world_id=encode($1,'hex')::uuid AND election_key=$2 AND period=$3
          ORDER BY topic,choice LIMIT $4",
    )
    .bind(world.as_bytes().as_slice())
    .bind(&election.key)
    .bind(period - 1)
    .bind(i64::try_from(bound + 1).map_err(|_| DurabilityError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    if totals.len() > bound {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(election
        .topics
        .iter()
        .filter_map(|topic| {
            let fallback = (topic.key == "dungeon").then(|| rathleton_dungeon_fallback(now));
            election
                .winner(&topic.key, &totals, fallback)
                .map(|choice| (topic.key.as_str(), choice))
        })
        .collect())
}

impl DurabilityRoot {
    /// Presentation and route selection observe one current result per topic.
    /// Route admission reads it again with the native map context and its CAS.
    pub async fn observe_civic_results(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Vec<(&'static str, &'static str)>, DurabilityError> {
        let election = rathleton().ok_or(DurabilityError::InvalidStoredState)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if assert_gameplay_fence(&mut tx, &fence, &node)
                        .await?
                        .is_err()
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let results =
                        results(&mut tx, fence.runtime_scope.world_id(), election).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(results)
                })
            })
            .await
    }
}
