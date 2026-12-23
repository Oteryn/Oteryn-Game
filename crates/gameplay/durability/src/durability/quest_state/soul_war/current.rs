//! Bounded DATA snapshot for actual source combat callbacks, inside their existing scope read.
use super::{DurabilityError, DurabilityRoot, SoulWarState};
use crate::durability::admission_journal::party_target_binding::{
    CurrentVisibleActorObservation, observe_current_visible_actor_for_source_read,
};
use crate::durability::spell_item_transaction::{SourceReadScope, SpellItemScopeAuthority};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_quests::quest::soul_war::TAINT_DURATION_SECONDS;
use sqlx::{Postgres, Row, Transaction};
use std::time::Instant;

/// A current read result, not admission, damage or Quest-transition authority.
#[derive(Debug, Clone, Copy)]
pub struct CurrentSoulWarTaintFacts {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub count: u8,
    pub teleport_access: bool,
    pub defeated_bosses: u8,
    pub observed_at_seconds: i64,
    pub first_taint_at: Option<i64>,
    sampled_at: Instant,
    taints_expire_in_micros: Option<i128>,
}

impl CurrentSoulWarTaintFacts {
    /// Advance PostgreSQL's sample by elapsed monotonic time. The node's wall clock
    /// has no authority over the durable expiry.
    pub fn count_at_use(self) -> u8 {
        live_count(
            self.count,
            self.taints_expire_in_micros,
            self.sampled_at.elapsed().as_micros(),
        )
    }
}

fn live_count(count: u8, remaining: Option<i128>, elapsed: u128) -> u8 {
    if remaining.is_some_and(|limit| limit <= 0 || elapsed >= limit as u128) {
        0
    } else {
        count
    }
}

#[test]
fn detached_taints_expire_at_database_deadline() {
    assert_eq!(live_count(3, Some(401), 400), 3);
    assert_eq!(live_count(3, Some(401), 401), 0);
    assert_eq!(live_count(3, Some(-1), 0), 0);
    assert_eq!(live_count(0, None, 401), 0);
}

/// Read the exact current source census through bounded 64-actor work pages.
/// The enclosing scope transaction and one database clock sample span every
/// page; paging never clips a physically owned player from the result.
pub async fn read_current_soul_war_taints_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    scope: &SpellItemScopeAuthority,
    runtime: &ChannelRuntimeV1,
    actors: &[(ExactActorRef, GameSessionId)],
) -> Result<Vec<CurrentSoulWarTaintFacts>, DurabilityError> {
    if scope.runtime_scope() != runtime.binding().runtime_scope()
        || scope.generation() != runtime.binding().scope_generation().get()
        || runtime.owner_fence().is_err()
    {
        return Err(DurabilityError::Unavailable);
    }
    let current = runtime
        .positioned_melee_player_census()
        .map_err(|_| DurabilityError::Unavailable)?;
    let owned_count = current.len();
    let current = current
        .into_iter()
        .map(|(actor, _, session)| (actor.placement_identity(), (actor, session)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut identities = std::collections::BTreeSet::new();
    if current.len() != owned_count
        || actors.len() > current.len()
        || actors.iter().any(|(actor, session)| {
            !identities.insert(actor.placement_identity())
                || current.get(&actor.placement_identity()) != Some(&(*actor, *session))
        })
    {
        return Err(DurabilityError::Unavailable);
    }
    let observations = actors
        .iter()
        .map(|&(actor, session)| {
            observe_current_visible_actor_for_source_read(runtime, actor, session)
                .ok_or(DurabilityError::Unavailable)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let facts = read_current_soul_war_taints_for_observations(
        tx,
        root,
        &scope.source_read_scope(),
        &observations,
    )
    .await?;
    if runtime.owner_fence().is_err() || observations.iter().any(|o| !o.matches(runtime)) {
        return Err(DurabilityError::Unavailable);
    }
    Ok(facts)
}

/// Read detached source DATA under the current durable scope. Consumers must
/// revalidate the observations against the physical owner before using the facts.
pub(in crate::durability) async fn read_current_soul_war_taints_for_observations(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    scope: &SourceReadScope<'_>,
    observations: &[CurrentVisibleActorObservation],
) -> Result<Vec<CurrentSoulWarTaintFacts>, DurabilityError> {
    scope
        .check_transaction(tx)
        .await
        .map_err(|_| DurabilityError::Unavailable)?;
    if observations.is_empty() {
        return Ok(Vec::new());
    }
    // Include time in transit so a delayed reply cannot extend a taint.
    let sampled_at = Instant::now();
    let observed_at_micros: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    let clock = (observed_at_micros, sampled_at);
    let mut facts = Vec::with_capacity(observations.len());
    let mut characters = std::collections::BTreeSet::new();
    for page in observations.chunks(64) {
        let rows = read_work_page(tx, root, scope, page, clock).await?;
        if rows.iter().any(|row| !characters.insert(row.character)) {
            return Err(DurabilityError::Unavailable);
        }
        facts.extend(rows);
    }
    scope
        .check_transaction(tx)
        .await
        .map_err(|_| DurabilityError::Unavailable)?;
    Ok(facts)
}

async fn read_work_page(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    scope: &SourceReadScope<'_>,
    observations: &[CurrentVisibleActorObservation],
    (observed_at_micros, sampled_at): (i64, Instant),
) -> Result<Vec<CurrentSoulWarTaintFacts>, DurabilityError> {
    let observed_at_seconds = observed_at_micros.div_euclid(1_000_000);
    let refuse = || DurabilityError::Unavailable;
    let mut characters = Vec::with_capacity(observations.len());
    for observed in observations {
        let character = observed
            .read_current_character_in_scope(tx, root, scope)
            .await?
            .ok_or_else(refuse)?;
        if characters.contains(&character) {
            return Err(refuse());
        }
        characters.push(character);
    }
    let keys = characters
        .iter()
        .map(|id| {
            id.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    // Every bounded statement uses the enclosing owner pass's one database clock sample.
    let rows = sqlx::query(
        "WITH requested AS (SELECT character,ordinal FROM unnest($1::text[]) WITH ORDINALITY AS p(character,ordinal)), \
         observed AS MATERIALIZED (SELECT $2::bigint AS seconds) \
         SELECT requested.ordinal,observed.seconds,coalesce(s.teleport_access,false) AS teleport_access, \
         coalesce(s.defeated_bosses,0)::smallint AS defeated_bosses,s.first_taint_at, \
         coalesce(s.megalomania_completed,false) AS megalomania_completed,coalesce(s.final_reward_claimed,false) AS final_reward_claimed \
         FROM requested CROSS JOIN observed LEFT JOIN game_character_soul_war s ON s.character_id=requested.character::uuid ORDER BY requested.ordinal"
    ).bind(keys).bind(observed_at_seconds).fetch_all(&mut **tx).await?;
    if rows.len() != observations.len() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut facts = Vec::with_capacity(rows.len());
    for (index, row) in rows.into_iter().enumerate() {
        if row.try_get::<i64, _>("ordinal")? != i64::try_from(index + 1).map_err(|_| refuse())? {
            return Err(DurabilityError::InvalidStoredState);
        }
        let state = SoulWarState {
            teleport_access: row.try_get("teleport_access")?,
            defeated_bosses: u8::try_from(row.try_get::<i16, _>("defeated_bosses")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            first_taint_at: row.try_get("first_taint_at")?,
            megalomania_completed: row.try_get("megalomania_completed")?,
            final_reward_claimed: row.try_get("final_reward_claimed")?,
        };
        state
            .validate()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let observed = row.try_get("seconds")?;
        let (actor, session) = observations[index].actor_session();
        facts.push(CurrentSoulWarTaintFacts {
            actor,
            session,
            character: characters[index],
            count: state.taint_count(observed),
            teleport_access: state.teleport_access,
            defeated_bosses: state.defeated_bosses,
            observed_at_seconds: observed,
            first_taint_at: state.first_taint_at,
            sampled_at,
            taints_expire_in_micros: state.first_taint_at.map(|first_taint| {
                (i128::from(first_taint) + i128::from(TAINT_DURATION_SECONDS)) * 1_000_000
                    - i128::from(observed_at_micros)
            }),
        });
    }
    scope.check_transaction(tx).await.map_err(|_| refuse())?;
    Ok(facts)
}
