//! Current same-transaction PvP observations and write-ahead harm, shared by swings and spells.
use super::admission_journal::party_target_binding::CurrentPartyPresence;
use super::character_progression::CharacterProgressionError;
use super::spell_field_policy::{
    read_world_combat_type_in_transaction, read_world_field_policy_in_transaction,
};
use super::spell_item_transaction::{SpellItemAuthority, SpellItemError, check_transaction};
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, RuntimeScopeRefV1,
};
use oteryn_gameplay_combat_rules::pvp::{PvpRelation, WorldPvpType};
use sqlx::{Postgres, Row, Transaction};

#[path = "pvp_live_ledger.rs"]
mod ledger;

/// Only the admission-window read uses the injected clock in PostgreSQL tests.
#[cfg(feature = "test-support")]
pub mod login_protection_clock {
    use std::cell::Cell;

    thread_local! {
        static NOW: Cell<Option<i64>> = const { Cell::new(None) };
    }

    pub struct Guard(Option<i64>);

    impl Drop for Guard {
        fn drop(&mut self) {
            NOW.set(self.0);
        }
    }

    pub fn at(unix_seconds: i64) -> Guard {
        Guard(NOW.replace(Some(unix_seconds)))
    }

    pub(super) fn sample() -> Option<i64> {
        NOW.get()
    }
}

type Result<T> = std::result::Result<T, SpellItemError>;
fn refused() -> SpellItemError {
    SpellItemError::Rejected("current PvP facts unavailable")
}

/// Current World contract and skull for an expert fight-mode intent, under its session fence.
/// Every join reads it, so it answers in an Instance as well.
pub async fn read_expert_pvp_context_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
) -> Result<(WorldPvpType, bool)> {
    check_transaction(tx, authority).await?;
    let world = read_world_combat_type_in_transaction(
        tx,
        root,
        authority.runtime_scope(),
        authority.scope_generation(),
    )
    .await?
    .ok_or_else(refused)?;
    Ok((world, read_black_skull(tx, authority).await?))
}

/// Read the caster's current skull for Animate Dead under the cast's item fence.
pub async fn read_animate_dead_black_skull_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
) -> Result<bool> {
    match authority.runtime_scope() {
        RuntimeScopeRefV1::Channel { .. } => {
            let (_, black) = read_expert_pvp_context_in_transaction(tx, root, authority).await?;
            Ok(black)
        }
        RuntimeScopeRefV1::Instance { .. } => {
            // Animate Dead needs the Character's skull independently of field policy.
            read_current_black_skull_in_transaction(tx, authority).await
        }
    }
}

/// Current Character skull under the same session and owner fence as the cast.
pub async fn read_current_black_skull_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<bool> {
    check_transaction(tx, authority).await?;
    read_black_skull(tx, authority).await
}

async fn read_black_skull(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<bool> {
    Ok(observe_black_skull(tx, &authority.character_id_bytes()).await?)
}

/// The same answer for a copy in memory, which proves its own fence.
pub(super) async fn observe_black_skull(
    tx: &mut Transaction<'_, Postgres>,
    character: &[u8; 16],
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_pvp_state
         WHERE character_id=encode($1,'hex')::uuid AND skull=2 AND skull_until>clock_timestamp())",
    )
    .bind(character.as_slice())
    .fetch_one(&mut **tx)
    .await
}

/// Data sampled under current session, lease, scope, World policy and physical owner guards.
/// This is not a reusable authority token; each harm must re-read it in its own transaction.
#[derive(Debug, Clone)]
pub struct LivePvpFacts {
    pub world: WorldPvpType,
    pub protection_level: u32,
    pub relation: PvpRelation,
    pub actor_black: bool,
    pub target_black: bool,
    pub marked: bool,
    pub post_login_immune: bool,
    same_party: bool,
    attacker: [u8; 16],
    target: [u8; 16],
    world_id: [u8; 16],
    actor_placement: [u8; 16],
    target_placement: [u8; 16],
    target_session: GameSessionId,
    target_connection: crate::foundation::ConnectionGeneration,
}

impl LivePvpFacts {
    pub fn starts_aggression(&self) -> bool {
        !self.same_party && !self.relation.friendly_fire && !self.relation.target_aggressor_of_actor
    }

    /// The harmed Character. PvP writers take their targets in this order.
    pub fn target(&self) -> [u8; 16] {
        self.target
    }

    pub fn matches_equipment_fence(
        &self,
        fence: &super::item_transfer::CurrentCharacterItemFence,
    ) -> bool {
        fence.character_id.as_bytes() == &self.target
            && fence.game_session_id == self.target_session
            && fence.connection_generation == self.target_connection
    }
}

/// Both identities come from independently current admitted sessions, never from command bytes.
#[allow(clippy::too_many_arguments)]
pub struct LivePvpActors {
    attacker: CurrentPartyPresence,
    target: CurrentPartyPresence,
    attacker_actor: ExactActorRef,
    target_actor: ExactActorRef,
    source_lease: crate::foundation::CharacterLease,
    target_lease: crate::foundation::CharacterLease,
    target_session: GameSessionId,
    placements: Vec<Vec<u8>>,
}

impl LivePvpActors {
    /// The Characters of the attacker and of the target.
    pub fn characters(&self) -> [[u8; 16]; 2] {
        [&self.source_lease, &self.target_lease].map(|lease| *lease.character_id().as_bytes())
    }

    pub fn capture(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        target: ExactActorRef,
        target_session: GameSessionId,
    ) -> Option<Self> {
        Some(Self {
            attacker: CurrentPartyPresence::qualify(runtime, actor, session)?,
            target: CurrentPartyPresence::qualify(runtime, target, target_session)?,
            attacker_actor: actor,
            target_actor: target,
            source_lease: runtime.bound_attacker_lease(actor, session).ok()?,
            target_lease: runtime.bound_attacker_lease(target, target_session).ok()?,
            target_session,
            placements: runtime
                .visible_players_and_npcs()
                .players
                .iter()
                .map(|player| player.actor.placement_identity().to_vec())
                .collect(),
        })
    }

    pub fn matches_current(&self, runtime: &ChannelRuntimeV1, session: GameSessionId) -> bool {
        let visible = runtime.visible_players_and_npcs();
        self.attacker.matches_current(runtime)
            && self.target.matches_current(runtime)
            && runtime.bound_attacker_lease(self.attacker_actor, session) == Ok(self.source_lease)
            && runtime.bound_attacker_lease(self.target_actor, self.target_session)
                == Ok(self.target_lease)
            && visible
                .players
                .iter()
                .map(|player| player.actor.placement_identity())
                .zip(self.placements.iter())
                .all(|(current, previous)| current.as_slice() == previous)
            && visible.players.len() == self.placements.len()
    }
}

/// Fence membership changes for the two players, including joining a guild
/// when a character has no membership yet. Unrelated guild writers remain free.
pub async fn lock_swing_guilds(
    tx: &mut Transaction<'_, Postgres>,
    attacker: [u8; 16],
    target: [u8; 16],
) -> std::result::Result<(), super::DurabilityError> {
    sqlx::query(
        "SELECT 1 FROM game_character_roots
             WHERE character_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
             ORDER BY character_id FOR KEY SHARE NOWAIT",
    )
    .bind(attacker.as_slice())
    .bind(target.as_slice())
    .execute(&mut **tx)
    .await?;
    // Guild writers lock the parent before changing membership. The attacker's guild
    // also protects the allies used for group retaliation. Read facts after both locks.
    sqlx::query(
        "SELECT 1 FROM game_guilds WHERE guild_id IN (
                 SELECT guild_id FROM game_guild_members
                 WHERE character_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
             ) ORDER BY guild_id FOR SHARE NOWAIT",
    )
    .bind(attacker.as_slice())
    .bind(target.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub async fn read_live_pvp_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    target: ExactActorRef,
    target_session: GameSessionId,
) -> Result<LivePvpFacts> {
    let actors = LivePvpActors::capture(
        runtime,
        actor,
        authority.game_session_id(),
        target,
        target_session,
    )
    .ok_or_else(refused)?;
    read_prepared_live_pvp(tx, root, authority, &actors).await
}

pub async fn read_prepared_live_pvp(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    actors: &LivePvpActors,
) -> Result<LivePvpFacts> {
    check_transaction(tx, authority).await?;
    let attacker = actors
        .attacker
        .read_current_character_in_scope(
            tx,
            root,
            authority.runtime_scope(),
            authority.scope_generation(),
        )
        .await?
        .ok_or_else(refused)?;
    let target_id = actors
        .target
        .read_current_character_in_scope(
            tx,
            root,
            authority.runtime_scope(),
            authority.scope_generation(),
        )
        .await?
        .ok_or_else(refused)?;
    let current = super::fresh_admission::FreshAdmissionStore::from_root(root.clone())
        .current_session_in_transaction(tx, actors.target_session)
        .await?;
    if attacker != authority.character_id_bytes()
        || attacker == target_id
        || actors.source_lease.character_id().as_bytes() != &attacker
        || actors.source_lease.generation() != authority.character_lease_generation()
        || actors.target_lease.character_id().as_bytes() != &target_id
        || actors.target_lease.generation() != current.current_character_lease().generation()
    {
        return Err(refused());
    }
    let actor = actors.attacker_actor;
    let target = actors.target_actor;

    let policy = read_world_field_policy_in_transaction(
        tx,
        root,
        authority.runtime_scope(),
        authority.scope_generation(),
    )
    .await?
    .ok_or_else(refused)?;
    let policy = policy.bind(tx);
    // The published World mode is shared with fields. No row/default/ready bit grants harm.
    let world = policy.mode().combat_type();
    let world_id = *policy.world().as_bytes();
    let protection_level = policy.protection_level();
    // PARTY-1's World serialization also qualifies explicit absence of membership.
    super::world_party::read_world_party_in_transaction(tx, authority).await?;
    let same_party: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid)")
        .bind(attacker.as_slice()).bind(target_id.as_slice()).fetch_one(&mut **tx).await?;
    let group: bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid) OR EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b USING(guild_id) WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid)")
        .bind(attacker.as_slice()).bind(target_id.as_slice()).fetch_one(&mut **tx).await?;
    let retaliation:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pvp_aggression WHERE attacker=encode($2,'hex')::uuid AND target=encode($1,'hex')::uuid AND until_at>clock_timestamp() AND scope_generation=$3::text::numeric AND attacker_placement=$4 AND target_placement=$5)")
        .bind(attacker.as_slice()).bind(target_id.as_slice()).bind(authority.scope_generation().to_string()).bind(target.placement_identity().as_slice()).bind(actor.placement_identity().as_slice()).fetch_one(&mut **tx).await?;
    // A protected ally must still occupy its current placement in this Channel. Membership
    // comes from the same durable party/guild rows as rule 5, never a client-supplied id.
    let group_aggressor: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_pvp_aggression ag \
         WHERE ag.attacker=encode($2,'hex')::uuid AND ag.until_at>clock_timestamp() \
         AND ag.scope_generation=$3::text::numeric AND ag.attacker_placement=$4 \
         AND ag.target_placement=ANY($5::bytea[]) AND (\
         EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) \
         WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=ag.target) OR \
         EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b USING(guild_id) \
         WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=ag.target)))",
    )
    .bind(attacker.as_slice())
    .bind(target_id.as_slice())
    .bind(authority.scope_generation().to_string())
    .bind(target.placement_identity().as_slice())
    .bind(&actors.placements)
    .fetch_one(&mut **tx)
    .await?;
    let friendly_fire = group
        && sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_pvp_aggression a \
             JOIN game_character_pvp_aggression b USING (target, target_placement, scope_generation) \
             WHERE a.attacker=encode($1,'hex')::uuid AND b.attacker=encode($2,'hex')::uuid \
             AND a.scope_generation=$3::text::numeric \
             AND a.attacker_placement=$4 AND b.attacker_placement=$5 \
             AND a.target_placement=ANY($6::bytea[]) \
             AND a.until_at>statement_timestamp() AND b.until_at>statement_timestamp())",
        )
        .bind(attacker.as_slice())
        .bind(target_id.as_slice())
        .bind(authority.scope_generation().to_string())
        .bind(actor.placement_identity().as_slice())
        .bind(target.placement_identity().as_slice())
        .bind(&actors.placements)
        .fetch_one(&mut **tx)
        .await?;
    #[cfg(feature = "test-support")]
    let login_clock = login_protection_clock::sample();
    #[cfg(not(feature = "test-support"))]
    let login_clock = None::<i64>;
    let row=sqlx::query("SELECT COALESCE((SELECT skull=2 AND skull_until>clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid),false) AS actor_black, COALESCE((SELECT skull=2 AND skull_until>clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($2,'hex')::uuid),false) AS target_black, COALESCE((SELECT (skull>0 AND skull_until>clock_timestamp()) OR white_skull_until>clock_timestamp() FROM game_character_pvp_state WHERE character_id=encode($2,'hex')::uuid),false) OR EXISTS(SELECT 1 FROM game_character_revenge_marks WHERE victim_character_id=encode($1,'hex')::uuid AND killer_character_id=encode($2,'hex')::uuid AND avenged_at IS NULL AND expires_at>clock_timestamp()) AS marked, (SELECT authorization_decided_at>COALESCE($4, floor(extract(epoch FROM clock_timestamp()))::bigint)-10 FROM game_durability_fresh_admission_receipts r JOIN game_durability_reconnect_sessions s ON COALESCE(s.fresh_replay_key,s.initial_fresh_replay_key)=r.replay_key WHERE s.game_session_id=encode($3,'hex')::uuid) AS immune")
        .bind(attacker.as_slice()).bind(target_id.as_slice()).bind(authority.game_session_id().as_bytes().as_slice()).bind(login_clock).fetch_one(&mut **tx).await?;
    let war_between = war_between_in_transaction(tx, &attacker, &target_id).await?;
    Ok(LivePvpFacts {
        world,
        protection_level,
        relation: PvpRelation {
            war_between,
            same_party_or_guild: Some(group),
            friendly_fire,
            target_aggressor_of_actor: retaliation,
            target_aggressor_of_actor_group: group_aggressor,
        },
        actor_black: world != WorldPvpType::RetroHardcore
            && row.try_get::<bool, _>("actor_black")?,
        target_black: world != WorldPvpType::RetroHardcore
            && row.try_get::<bool, _>("target_black")?,
        marked: retaliation
            || (world == WorldPvpType::RetroOpen && same_party)
            || row.try_get::<bool, _>("marked")?,
        post_login_immune: row.try_get::<Option<bool>, _>("immune")?.unwrap_or(true),
        same_party,
        attacker,
        target: target_id,
        world_id,
        actor_placement: actor.placement_identity(),
        target_placement: target.placement_identity(),
        target_session: actors.target_session,
        target_connection: current.current_connection_generation(),
    })
}

async fn war_between_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    attacker: &[u8; 16],
    target: &[u8; 16],
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar(concat!("SELECT EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b ON b.character_id=encode($2,'hex')::uuid JOIN game_guild_wars w ON ", super::guild_war::active_war_predicate!(), " AND ((w.declaring_guild=a.guild_id AND w.opposing_guild=b.guild_id) OR (w.opposing_guild=a.guild_id AND w.declaring_guild=b.guild_id)) JOIN game_character_roots r ON r.character_id=a.character_id AND r.world_id=w.world_id WHERE a.character_id=encode($1,'hex')::uuid)"))
        .bind(attacker.as_slice()).bind(target.as_slice()).fetch_one(&mut **tx).await
}

/// Check for initialized, empty equipment. Swings against geared targets read a fenced snapshot.
pub async fn unarmoured_pvp_target_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    facts: &LivePvpFacts,
) -> Result<bool> {
    let present:Option<String>=sqlx::query_scalar("SELECT revision::text FROM game_character_equipment_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(facts.target.as_slice()).fetch_optional(&mut **tx).await?;
    let empty:bool=sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid)")
        .bind(facts.target.as_slice()).fetch_one(&mut **tx).await?;
    Ok(present.is_some() && empty)
}

/// Write the immutable outcome, compact damage ledger and conservative locks in one transaction.
/// The caller already staged its exact physical successor; replay never refreshes aggression.
pub async fn record_live_pvp_harm_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    facts: &LivePvpFacts,
    ordinal: u16,
    binding: [u8; 32],
    damage: u32,
) -> Result<()> {
    record_harm_in_transaction(
        tx,
        authority,
        None,
        facts,
        ordinal,
        binding,
        (damage, false),
        &[],
    )
    .await
}

/// The PvP state rows of one cast, all locked in one Character order before its first hit.
pub struct LockedPvpRows(std::collections::BTreeSet<[u8; 16]>);

/// Locks the PvP state rows of the caster and of every target of one cast. A cast that locked
/// them hit by hit would hold a high Character while it waits for a lower one.
pub async fn lock_spell_harm_rows_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    hits: &[&LivePvpFacts],
) -> Result<LockedPvpRows> {
    check_transaction(tx, authority).await?;
    let mut rows = LockedPvpRows(std::collections::BTreeSet::new());
    let Some(first) = hits.first() else {
        return Ok(rows);
    };
    if hits
        .iter()
        .any(|hit| hit.attacker != authority.character_id_bytes() || hit.world_id != first.world_id)
    {
        return Err(refused());
    }
    rows.0
        .extend(hits.iter().flat_map(|hit| [hit.attacker, hit.target]));
    lock_pvp_rows(tx, &first.world_id, &rows.0).await?;
    Ok(rows)
}

/// One hit of a cast whose rows [`lock_spell_harm_rows_in_transaction`] already locked in this
/// transaction. Otherwise the same write as [`record_live_pvp_harm_in_transaction`].
pub async fn record_spell_harm_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    rows: &LockedPvpRows,
    facts: &LivePvpFacts,
    ordinal: u16,
    binding: [u8; 32],
    contribution: (u32, bool),
) -> Result<()> {
    record_harm_in_transaction(
        tx,
        authority,
        Some(rows),
        facts,
        ordinal,
        binding,
        contribution,
        &[],
    )
    .await
}

/// A field occurrence is issued by the real condition/entry store, separately
/// from its historical creation command. Ordinary command replay stays separate.
pub async fn record_field_pvp_harm_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    facts: &LivePvpFacts,
    occurrence: [u8; 32],
    binding: [u8; 32],
    damage: u32,
) -> Result<()> {
    record_harm_in_transaction(
        tx,
        authority,
        None,
        facts,
        0,
        binding,
        (damage, false),
        &occurrence,
    )
    .await
}

/// Creates and locks PvP state rows in ascending Character order. The Party XP lock comes
/// before each row, because it also covers a row that does not exist yet. Only a missing row is
/// inserted: the triggers of an INSERT lock the Character root even when the row exists.
async fn lock_pvp_rows(
    tx: &mut Transaction<'_, Postgres>,
    world_id: &[u8; 16],
    ids: &std::collections::BTreeSet<[u8; 16]>,
) -> Result<()> {
    const LOCK: &str = "SELECT world_id=encode($2,'hex')::uuid FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE";
    for id in ids {
        super::party_pz_fact::lock_in_transaction(tx, id).await?;
        let stored: Option<bool> = sqlx::query_scalar(LOCK)
            .bind(id.as_slice())
            .bind(world_id.as_slice())
            .fetch_optional(&mut **tx)
            .await?;
        let valid = if let Some(valid) = stored {
            valid
        } else {
            sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
                .bind(id.as_slice()).bind(world_id.as_slice()).execute(&mut **tx).await?;
            sqlx::query_scalar(LOCK)
                .bind(id.as_slice())
                .bind(world_id.as_slice())
                .fetch_one(&mut **tx)
                .await?
        };
        if !valid {
            return Err(refused());
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn record_harm_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    rows: Option<&LockedPvpRows>,
    facts: &LivePvpFacts,
    ordinal: u16,
    binding: [u8; 32],
    (damage, assist): (u32, bool),
    field_occurrence: &[u8],
) -> Result<()> {
    check_transaction(tx, authority).await?;
    if facts.attacker != authority.character_id_bytes() {
        return Err(refused());
    }
    let command = authority.command();
    if let Some(old) = read_receipt(tx, command, ordinal, facts.target, field_occurrence).await? {
        if old != binding.to_vec() {
            return Err(refused());
        }
        return Ok(());
    }
    let ids = std::collections::BTreeSet::from([facts.attacker, facts.target]);
    match rows {
        Some(rows) if ids.is_subset(&rows.0) => {}
        Some(_) => return Err(refused()),
        None => lock_pvp_rows(tx, &facts.world_id, &ids).await?,
    }
    // Zero draws still hold logout/PZ locks, but only applied harm and assists contribute.
    if damage > 0 || assist {
        ledger::record(tx, facts, damage, assist).await?;
    }
    let ally = facts.same_party || facts.relation.friendly_fire;
    let unjustified = facts.world.uses_frag_penalties()
        && !facts.relation.war_between
        && !ally
        && !(facts.world == WorldPvpType::RetroOpen
            && facts.relation.same_party_or_guild == Some(true))
        && !facts.marked
        && !facts.relation.target_aggressor_of_actor;
    for id in &ids {
        sqlx::query("UPDATE game_character_pvp_state SET logout_block_until=GREATEST(logout_block_until,clock_timestamp()+interval '60 seconds'), pz_block_until=CASE WHEN $5 OR (character_id=encode($2,'hex')::uuid AND NOT $4) THEN GREATEST(pz_block_until,clock_timestamp()+interval '60 seconds') ELSE pz_block_until END, white_skull_until=CASE WHEN character_id=encode($2,'hex')::uuid AND $3 THEN GREATEST(white_skull_until,clock_timestamp()+interval '60 seconds') ELSE white_skull_until END, adventurer_forfeited=adventurer_forfeited OR (character_id=encode($2,'hex')::uuid AND NOT $4 AND NOT $6), revision=revision+1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id.as_slice()).bind(facts.attacker.as_slice()).bind(unjustified).bind(!facts.starts_aggression())
            .bind(facts.relation.war_between || facts.world == WorldPvpType::RetroOpen).bind(facts.world.is_retro()).execute(&mut **tx).await?;
    }
    // Defensive hits must not grant the initiator a reverse retaliation right.
    if facts.starts_aggression() {
        sqlx::query("DELETE FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND target IN(SELECT target FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND (until_at<=clock_timestamp() OR attacker_placement<>$2 OR scope_generation<>$3::text::numeric) ORDER BY until_at LIMIT 64 FOR UPDATE)")
        .bind(facts.attacker.as_slice()).bind(facts.actor_placement.as_slice()).bind(authority.scope_generation().to_string()).execute(&mut **tx).await?;
        let full:bool=sqlx::query_scalar("SELECT (SELECT count(*) FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid)>=64 AND NOT EXISTS(SELECT 1 FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND target=encode($2,'hex')::uuid)")
        .bind(facts.attacker.as_slice()).bind(facts.target.as_slice()).fetch_one(&mut **tx).await?;
        if full {
            return Err(refused());
        }
        sqlx::query("INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '60 seconds',$3::text::numeric,$4,$5) ON CONFLICT(attacker,target) DO UPDATE SET situation_id=DEFAULT,until_at=GREATEST(game_character_pvp_aggression.until_at,EXCLUDED.until_at),scope_generation=EXCLUDED.scope_generation,attacker_placement=EXCLUDED.attacker_placement,target_placement=EXCLUDED.target_placement")
        .bind(facts.attacker.as_slice()).bind(facts.target.as_slice()).bind(authority.scope_generation().to_string()).bind(facts.actor_placement.as_slice()).bind(facts.target_placement.as_slice()).execute(&mut **tx).await?;
    }
    sqlx::query("INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified,field_occurrence,assist) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6,$7,$8,$9,$10)")
        .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(i32::from(ordinal)).bind(facts.target.as_slice()).bind(facts.attacker.as_slice()).bind(binding.as_slice()).bind(i32::try_from(damage).map_err(|_|refused())?).bind(unjustified).bind(field_occurrence).bind(assist).execute(&mut **tx).await?;
    Ok(())
}

async fn read_receipt(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    ordinal: u16,
    target: [u8; 16],
    field_occurrence: &[u8],
) -> Result<Option<Vec<u8>>> {
    Ok(sqlx::query_scalar("SELECT binding FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND ordinal=$3 AND victim=encode($4,'hex')::uuid AND field_occurrence=$5")
        .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(i32::from(ordinal)).bind(target.as_slice()).bind(field_occurrence).fetch_optional(&mut **tx).await?)
}

/// The commit window retains the staged physical attempt across cancellation/unknown COMMIT.
pub async fn commit_live_pvp_transaction<T: Send + 'static>(
    tx: Transaction<'_, Postgres>,
    deadline: tokio::time::Instant,
    window: &mut super::spell_owner_commit::SpellCommitWindow<'_, T>,
) -> std::result::Result<(), DurabilityError> {
    window.mark_already_committed();
    super::db::commit_semantic_transaction(tx, deadline).await
}

/// Reconciliation waits for the original transaction's session/command locks before this read.
pub async fn live_pvp_receipt_matches_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    ordinal: u16,
    target: [u8; 16],
    binding: [u8; 32],
) -> Result<bool> {
    check_transaction(tx, authority).await?;
    match read_receipt(tx, authority.command(), ordinal, target, &[]).await? {
        Some(old) if old == binding => Ok(true),
        Some(_) => Err(refused()),
        None => Ok(false),
    }
}

/// The cycle records the outcome under the victim's live lane and session.
pub async fn record_field_cycle_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    write: &super::spell_item_transaction::StandingTileWrite<'_>,
    occurrence: [u8; 32],
    binding: [u8; 32],
) -> Result<()> {
    let read = write.read();
    read.check_transaction(tx).await?;
    sqlx::query("INSERT INTO game_player_field_cycles(occurrence,binding,victim,game_session_id) VALUES($1,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(occurrence.as_slice()).bind(binding.as_slice()).bind(read.fence().character_id.as_bytes().as_slice()).bind(read.fence().game_session_id.as_bytes().as_slice()).execute(&mut **tx).await?;
    Ok(())
}

/// Read positive evidence for every retained successor, including self damage
/// and condition-only turns, while holding the original scope serialization.
pub async fn field_cycle_matches_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    read: &super::spell_item_transaction::StandingTileRead,
    occurrence: [u8; 32],
    binding: [u8; 32],
) -> Result<bool> {
    read.check_transaction(tx).await?;
    let old:Option<Vec<u8>>=sqlx::query_scalar("SELECT binding FROM game_player_field_cycles WHERE occurrence=$1 AND victim=encode($2,'hex')::uuid AND game_session_id=encode($3,'hex')::uuid")
        .bind(occurrence.as_slice()).bind(read.fence().character_id.as_bytes().as_slice()).bind(read.fence().game_session_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    match old {
        Some(old) if old.as_slice() == binding => Ok(true),
        Some(_) => Err(refused()),
        None => Ok(false),
    }
}

/// Independently check the joined harm receipts of a committed cycle.
pub async fn field_pvp_receipt_matches_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    read: &super::spell_item_transaction::StandingTileRead,
    occurrence: [u8; 32],
    binding: [u8; 32],
) -> Result<bool> {
    read.check_transaction(tx).await?;
    let old:Option<Vec<u8>>=sqlx::query_scalar("SELECT binding FROM game_character_pvp_harm WHERE field_occurrence=$1 AND victim=encode($2,'hex')::uuid LIMIT 1")
        .bind(occurrence.as_slice()).bind(read.fence().character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    match old {
        Some(old) if old.as_slice() == binding => Ok(true),
        Some(_) => Err(refused()),
        None => Ok(false),
    }
}

/// Derive only from live harm receipts in the victim's fenced death transaction.
/// A live ledger without source receipts needs explicit consequences; an empty request is
/// invalid input, not a storage outage. Database failures retain their unavailable error.
pub(super) async fn death_contributors_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    victim: crate::domain::CharacterId,
    world: WorldPvpType,
    scope_generation: u64,
) -> std::result::Result<
    Vec<super::pvp_death_request::PvpDeathContributor>,
    CharacterProgressionError,
> {
    let rows = sqlx::query(
        "SELECT l.contributor_character_id::text AS contributor,
                (SELECT bool_or(h.damage > 0) FROM game_character_pvp_harm h
                 WHERE h.victim=l.victim_character_id AND h.attacker=l.contributor_character_id
                   AND (h.damage>0 OR h.assist) AND h.created_at>=statement_timestamp()-interval '5 minutes'
                   AND h.created_at>=COALESCE((
                     SELECT timestamptz 'epoch' + d.committed_at * interval '1 millisecond'
                     FROM game_character_death_receipts d WHERE d.character_id=l.victim_character_id
                     ORDER BY d.committed_character_revision DESC LIMIT 1
                   ), '-infinity'::timestamptz)) AS damaging
         FROM game_character_pvp_ledger l WHERE l.victim_character_id=encode($1,'hex')::uuid
           AND l.last_at>=statement_timestamp()-interval '5 minutes'
         ORDER BY l.contributor_character_id LIMIT 81",
    )
    .bind(victim.as_bytes().as_slice()).fetch_all(&mut **tx).await.map_err(DurabilityError::from)?;
    if rows.len() > 80 {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let damaging: Option<bool> = row.try_get("damaging").map_err(DurabilityError::from)?;
        let Some(damaging) = damaging else {
            return Err(CharacterProgressionError::InvalidInput);
        };
        let id: String = row.try_get("contributor").map_err(DurabilityError::from)?;
        let bytes = super::character_progression::uuid_text(&id)?;
        let justified = !world.uses_frag_penalties()
            || war_between_in_transaction(tx, &bytes, victim.as_bytes())
                .await
                .map_err(DurabilityError::from)?
            || justified_by_death_relations(tx, &bytes, victim.as_bytes(), world, scope_generation)
                .await
                .map_err(DurabilityError::from)?;
        out.push(super::pvp_death_request::PvpDeathContributor {
            character_id: crate::domain::CharacterId::from_bytes(bytes)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            kind: if damaging {
                super::pvp_death_request::PvpContributorKind::Damage
            } else {
                super::pvp_death_request::PvpContributorKind::Assist
            },
            unjustified: !justified,
        });
    }
    Ok(out)
}

async fn justified_by_death_relations(
    tx: &mut Transaction<'_, Postgres>,
    attacker: &[u8; 16],
    victim: &[u8; 16],
    world: WorldPvpType,
    scope_generation: u64,
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "WITH pair AS (SELECT encode($1,'hex')::uuid AS attacker, encode($2,'hex')::uuid AS victim)
         SELECT EXISTS(SELECT 1 FROM game_character_pvp_state s
                    WHERE s.character_id=p.victim AND
                      ((s.skull>0 AND s.skull_until>statement_timestamp()) OR s.white_skull_until>statement_timestamp()))
             OR EXISTS(SELECT 1 FROM game_character_revenge_marks m
                    WHERE m.victim_character_id=p.attacker AND m.killer_character_id=p.victim
                      AND m.avenged_at IS NULL AND m.expires_at>statement_timestamp())
             OR EXISTS(SELECT 1 FROM game_character_pvp_aggression g
                    WHERE g.attacker=p.victim AND g.target=p.attacker
                      AND g.scope_generation=$3::text::numeric AND g.until_at>statement_timestamp())
             OR EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id)
                    WHERE a.character_id=p.attacker AND b.character_id=p.victim)
             OR (EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b USING(guild_id)
                     WHERE a.character_id=p.attacker AND b.character_id=p.victim)
                 AND ($4 OR EXISTS(SELECT 1 FROM game_character_pvp_aggression a
                     JOIN game_character_pvp_aggression b USING(target,target_placement,scope_generation)
                     WHERE a.attacker=p.attacker AND b.attacker=p.victim AND a.scope_generation=$3::text::numeric
                       AND a.until_at>statement_timestamp() AND b.until_at>statement_timestamp())))
         FROM pair p",
    )
    .bind(attacker.as_slice()).bind(victim.as_slice()).bind(scope_generation.to_string())
    .bind(world == WorldPvpType::RetroOpen).fetch_one(&mut **tx).await
}

#[cfg(test)]
#[path = "pvp_live_tests.rs"]
mod tests;
