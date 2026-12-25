//! Minimum PREY-0/D118 durable hunting state consumed by creature XP.
//! Slot absence is PREY-0 §6.5's uninitialized slot, never a synthetic active bonus.
use super::{DurabilityError, character_progression::CurrentCharacterGameplayFence};
use oteryn_gameplay_progression::daily_reward::xp_boost::{
    XpBoostGrant, XpBoostLines, active_xp_boost_lines,
};
use sqlx::{PgConnection, Postgres, Row, Transaction};

#[derive(Debug, Clone, Copy)]
pub struct HuntingXpModifiers {
    pub prey_slot: Option<i16>,
    pub prey_epoch: Option<i64>,
    pub prey_grade: Option<i16>,
    pub prey_percent: i16,
    pub xp_boost_percent: i16,
    pub stamina_minutes: i32,
    /// Level before this kill, for the Global low-level bonus.
    pub level: u32,
}

/// Caller owns the fenced Character root lock before reading its typed hunting children.
pub(super) async fn read_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterGameplayFence,
    creature: &str,
    premium: bool,
    live_stamina: Option<u16>,
) -> Result<HuntingXpModifiers, DurabilityError> {
    let stamina: Option<i32> = sqlx::query_scalar(
        "SELECT stamina_minutes FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let stamina = stamina
        .unwrap_or(2520)
        .min(live_stamina.map_or(i32::MAX, i32::from));
    let character = fence.character_id.as_bytes();
    let world = fence.runtime_scope.world_id();
    super::store_hunting_xp::advance(tx, character, world.as_bytes(), stamina).await?;
    // The fenced root lock already serializes level writers; the XP commit locks this row later.
    // A Character without progression state has no XP commit to bonus; level 50 adds nothing.
    let level: Option<i64> = sqlx::query_scalar(
        "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    // OFFLINE-0 §3 defines this absent-build-row seed. Reading it never creates a build
    // row or invents a hunting tick; build/stamina writers own that lifecycle.
    let mut result = HuntingXpModifiers {
        prey_slot: None,
        prey_epoch: None,
        prey_grade: None,
        prey_percent: 0,
        xp_boost_percent: xp_boost_with_stamina(tx, character, world.as_bytes(), stamina).await?,
        stamina_minutes: stamina,
        level: level
            .map(u32::try_from)
            .transpose()
            .map_err(|_| DurabilityError::InvalidStoredState)?
            .unwrap_or(50),
    };
    let rows = sqlx::query(
        "SELECT p.slot,p.slot_epoch,p.grade,p.bonus_type,p.bonus_percent,p.state,\
         p.creature_key,p.creature_list,p.option,p.free_reroll_at,p.hunting_s_left FROM game_character_prey_slots p \
         JOIN game_character_roots r USING(character_id) \
         WHERE p.character_id=encode($1,'hex')::uuid AND p.creature_key=$2 \
         AND p.state='ACTIVE' AND p.bonus_type='XP' AND p.hunting_s_left>0 \
         AND (p.slot=1 OR (p.slot=2 AND $3) OR EXISTS(SELECT 1 FROM game_account_prey_unlocks u \
         WHERE u.account_id=r.account_id AND u.world_id=r.world_id AND u.unlock_kind='PREY_SLOT_PERMANENT' AND u.target=p.slot)) \
         ORDER BY p.slot LIMIT 3",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(creature)
    .bind(premium)
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() > 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    if let Some(row) = rows.first() {
        let (slot, epoch, bonus) = super::prey::decode_xp_slot(row)?;
        result.prey_slot = Some(slot);
        result.prey_epoch = Some(epoch);
        result.prey_grade = Some(i16::from(bonus.grade));
        result.prey_percent = i16::from(bonus.percent);
    }
    Ok(result)
}

async fn xp_boost_with_stamina(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8],
    world: &[u8],
    stamina: i32,
) -> Result<i16, DurabilityError> {
    let lines = load_boost_lines(
        tx,
        character,
        world,
        stamina >= super::store_hunting_xp::MIN_STAMINA_MINUTES,
    )
    .await?;
    Ok(lines.percent())
}

/// Winter Update 2026 (thread 565): the Daily Reward and Store XP boosts are separate
/// lines whose percentages add; only the newest Daily Reward grant counts. Both lines run
/// on the daily effect clock. Reads at most two daily grants and eight Store grants.
pub(super) async fn xp_boost_lines(
    connection: &mut PgConnection,
    character: &[u8],
    world: &[u8],
) -> Result<XpBoostLines, DurabilityError> {
    load_boost_lines(connection, character, world, true).await
}

async fn load_boost_lines(
    connection: &mut PgConnection,
    character: &[u8],
    world: &[u8],
    include_hunting: bool,
) -> Result<XpBoostLines, DurabilityError> {
    let (daily, store) = read_boost_grants(connection, character, world, include_hunting).await?;
    Ok(active_xp_boost_lines(&daily, &store, 0))
}

/// The Daily Reward grants, newest first, and the Store grants, both on the clock of this read.
pub(super) async fn read_boost_grants(
    connection: &mut PgConnection,
    character: &[u8],
    world: &[u8],
    include_hunting: bool,
) -> Result<(Vec<XpBoostGrant>, Vec<XpBoostGrant>), DurabilityError> {
    let rows = sqlx::query(
        "WITH instant AS MATERIALIZED (SELECT public.game_daily_effect_now() AS at) \
         SELECT source,rank,percent,started_ms,expires_ms FROM ( \
           (SELECT 4 AS source,row_number() OVER (ORDER BY c.reset_epoch DESC,l.line DESC) AS rank,l.xp_boost_percent AS percent, \
              ceil(extract(epoch FROM (l.effect_started_at-instant.at))*1000)::bigint AS started_ms, \
              ceil(extract(epoch FROM (l.effect_expires_at-instant.at))*1000)::bigint AS expires_ms \
            FROM public.game_character_daily_reward_claims c \
            JOIN public.game_character_daily_reward_lines l ON l.claim_id=c.transaction_id,instant \
            WHERE c.character_id=encode($1,'hex')::uuid AND c.world_id=encode($2,'hex')::uuid \
              AND l.kind='XP_BOOST' AND l.status='DELIVERED' \
            ORDER BY c.reset_epoch DESC,l.line DESC LIMIT 2) \
           UNION ALL \
           (SELECT 3,row_number() OVER (ORDER BY s.expires_at DESC),s.percent, \
              ceil(extract(epoch FROM (s.starts_at-instant.at))*1000)::bigint, \
              ceil(extract(epoch FROM (s.expires_at-instant.at))*1000)::bigint \
            FROM public.game_character_store_xp_boosts s,instant \
            WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid \
              AND s.starts_at<=instant.at AND s.expires_at>instant.at \
            ORDER BY s.expires_at DESC LIMIT 8) \
           UNION ALL \
           SELECT 3,1::bigint,50::smallint,0::bigint,b.remaining_minutes::bigint*60000 \
           FROM public.game_store_hunting_xp_boosts b \
           WHERE $3 AND b.character_id=encode($1,'hex')::uuid AND b.world_id=encode($2,'hex')::uuid \
               AND b.remaining_minutes>0) lines \
         ORDER BY source,rank",
    )
    .bind(character)
    .bind(world)
    .bind(include_hunting)
    .fetch_all(connection)
    .await?;
    let (mut daily, mut store) = (Vec::with_capacity(2), Vec::with_capacity(8));
    for row in rows {
        let grant = XpBoostGrant {
            started_ms: row.try_get("started_ms")?,
            expires_ms: row.try_get("expires_ms")?,
            percent: row.try_get("percent")?,
        };
        match row.try_get::<i32, _>("source")? {
            4 => daily.push(grant),
            3 => store.push(grant),
            _ => return Err(DurabilityError::InvalidStoredState),
        }
    }
    Ok((daily, store))
}
