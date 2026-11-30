//! Current same-transaction PvP observations and write-ahead harm, shared by swings and spells.
use super::admission_journal::party_target_binding::current_colocated_party_session_in_transaction;
use super::character_progression::CharacterProgressionError;
use super::spell_field_policy::{FieldWorldType, read_world_field_policy_in_transaction};
use super::spell_item_transaction::{SpellItemAuthority, SpellItemError, check_transaction};
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use oteryn_gameplay_combat_rules::pvp::{PvpRelation, WorldPvpType};
use sqlx::{Postgres, Row, Transaction};
use std::time::Instant;

#[path = "pvp_live_ledger.rs"]
mod ledger;

type Result<T> = std::result::Result<T, SpellItemError>;
fn refused() -> SpellItemError {
    SpellItemError::Rejected("current PvP facts unavailable")
}

/// Current World contract and skull for an expert fight-mode intent, under its session fence.
pub async fn read_expert_pvp_context_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
) -> Result<(WorldPvpType, bool)> {
    check_transaction(tx, authority).await?;
    let policy = read_world_field_policy_in_transaction(
        tx,
        root,
        authority.runtime_scope(),
        authority.scope_generation(),
    )
    .await?
    .ok_or_else(refused)?;
    let world = match policy.bind(tx).mode() {
        FieldWorldType::NoPvp => WorldPvpType::Optional,
        FieldWorldType::Pvp => WorldPvpType::Open,
        FieldWorldType::PvpEnforced => WorldPvpType::Hardcore,
    };
    let black = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid AND skull=2 AND skull_until>clock_timestamp())")
        .bind(authority.character_id_bytes().as_slice()).fetch_one(&mut **tx).await?;
    Ok((world, black))
}

/// Data sampled under current session, lease, scope, World policy and physical owner guards.
/// This is not a reusable authority token; each harm must re-read it in its own transaction.
#[derive(Debug)]
pub struct LivePvpFacts {
    pub world: WorldPvpType,
    pub relation: PvpRelation,
    pub actor_black: bool,
    pub target_black: bool,
    pub marked: bool,
    pub post_login_immune: bool,
    same_party: bool,
    group_aggressors: Vec<(Vec<u8>, f64)>,
    timing: PvpTiming,
    attacker: [u8; 16],
    target: [u8; 16],
    world_id: [u8; 16],
    actor_placement: [u8; 16],
    target_placement: [u8; 16],
}

/// Compare database deadlines on the monotonic clock. The SQL statement sampled
/// its time between send and receive, so either bound can be the actual time.
#[derive(Debug)]
struct PvpTiming {
    sent: Instant,
    received: Instant,
    sampled: f64,
    actor_black: Option<f64>,
    target_black: Option<f64>,
    marked: Option<f64>,
    retaliation: Option<f64>,
    war: Option<f64>,
    immune: Option<f64>,
}

impl LivePvpFacts {
    /// Prove a decision at every deadline transition inside the clock bounds.
    /// A deadline that cannot change the decision does not make it uncertain.
    pub fn prove_for_swing<T: Eq>(
        &mut self,
        runtime: &ChannelRuntimeV1,
        decide: impl Fn(&Self) -> T,
    ) -> Option<T> {
        let now = Instant::now();
        let earliest = self.timing.sampled + now.duration_since(self.timing.received).as_secs_f64();
        let latest = self.timing.sampled + now.duration_since(self.timing.sent).as_secs_f64();
        let group = if self.group_aggressors.is_empty() {
            None
        } else {
            let players = runtime.visible_entities().players;
            self.group_aggressors.iter()
                .filter(|(placement, _)| players.iter().any(|player| placement.as_slice() == player.actor.placement_identity()))
                .map(|(_, until)| *until)
                .max_by(f64::total_cmp)
        };
        self.prove_at_bounds(earliest, latest, group, decide)
    }

    fn prove_at_bounds<T: Eq>(
        &mut self,
        earliest: f64,
        latest: f64,
        group: Option<f64>,
        decide: impl Fn(&Self) -> T,
    ) -> Option<T> {
        let transitions = [
            self.timing.actor_black, self.timing.target_black, self.timing.war,
            self.timing.retaliation, self.timing.marked, self.timing.immune, group,
        ];
        let mut at = |time| {
            let active = |until: Option<f64>| until.is_some_and(|until| until > time);
            self.actor_black = active(self.timing.actor_black);
            self.target_black = active(self.timing.target_black);
            self.relation.war_between = active(self.timing.war);
            self.relation.target_aggressor_of_actor = active(self.timing.retaliation);
            self.relation.target_aggressor_of_actor_group = active(group);
            self.marked = self.relation.target_aggressor_of_actor || active(self.timing.marked);
            self.post_login_immune = self.timing.immune.is_none() || active(self.timing.immune);
            decide(self)
        };
        let decision = at(earliest);
        transitions.into_iter().flatten()
            .filter(|&until| until > earliest && until <= latest)
            .all(|until| at(until) == decision)
            .then_some(decision)
    }
}

/// Runtime facts for the two placed participants and placements used by group retaliation.
pub struct PreparedPvpActors {
    binding: crate::foundation::ScopeRuntimeAssignmentBinding,
    source: (ExactActorRef, GameSessionId, crate::foundation::CharacterLease),
    target: (ExactActorRef, GameSessionId, crate::foundation::CharacterLease),
    placements: Vec<Vec<u8>>,
}

impl PreparedPvpActors {
    pub fn same_participants(&self, other: &Self) -> bool {
        self.binding == other.binding && self.source == other.source && self.target == other.target
    }

    pub fn new(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        source_session: GameSessionId,
        target: ExactActorRef,
        target_session: GameSessionId,
    ) -> Option<Self> {
        runtime.owner_fence().ok()?;
        let participant = |actor, session| {
            runtime.player_control_facts(actor, session).ok()?.control_loss.is_none().then_some(())?;
            Some((actor, session, runtime.bound_attacker_lease(actor, session).ok()?))
        };
        Some(Self {
            binding: runtime.binding(),
            source: participant(actor, source_session)?,
            target: participant(target, target_session)?,
            placements: runtime.visible_entities().players.iter()
                .map(|p| p.actor.placement_identity().to_vec()).collect(),
        })
    }
}

/// Both identities come from independently current admitted sessions, never from command bytes.
pub async fn read_live_pvp_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    target: ExactActorRef,
    target_session: GameSessionId,
) -> Result<LivePvpFacts> {
    let prepared = PreparedPvpActors::new(runtime, actor, authority.game_session_id(), target, target_session)
        .ok_or_else(refused)?;
    read_prepared_live_pvp_in_transaction(tx, root, authority, &prepared).await
}

pub async fn read_prepared_live_pvp_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    authority: &SpellItemAuthority,
    prepared: &PreparedPvpActors,
) -> Result<LivePvpFacts> {
    check_transaction(tx, authority).await?;
    let (actor, source_session, source_lease) = prepared.source;
    let (target, target_session, target_lease) = prepared.target;
    let binding = prepared.binding;
    if binding.runtime_scope() != authority.runtime_scope()
        || binding.scope_generation().get() != authority.scope_generation()
        || source_session != authority.game_session_id()
    {
        return Err(refused());
    }
    let attacker = current_colocated_party_session_in_transaction(tx, root, authority, binding, source_session)
        .await?.ok_or_else(refused)?;
    let target_id = current_colocated_party_session_in_transaction(tx, root, authority, binding, target_session)
        .await?.ok_or_else(refused)?;
    if attacker != authority.character_id_bytes() || attacker == target_id {
        return Err(refused());
    }
    let current = super::fresh_admission::FreshAdmissionStore::from_root(root.clone())
        .current_session_in_transaction(tx, target_session)
        .await?;
    if source_lease.character_id().as_bytes() != &attacker
        || source_lease.generation() != authority.character_lease_generation()
        || target_lease.character_id().as_bytes() != &target_id
        || target_lease.generation() != current.current_character_lease().generation()
    {
        return Err(refused());
    }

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
    let world = match policy.mode() {
        FieldWorldType::NoPvp => WorldPvpType::Optional,
        FieldWorldType::Pvp => WorldPvpType::Open,
        FieldWorldType::PvpEnforced => WorldPvpType::Hardcore,
    };
    let world_id = *policy.world().as_bytes();
    // PARTY-1's World serialization also qualifies explicit absence of membership.
    super::world_party::read_world_party_in_transaction(tx, authority).await?;
    let social = read_social_facts(tx, prepared, &attacker, &target_id).await?;
    let retaliation: Option<f64> = sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM until_at)::double precision
         FROM game_character_pvp_aggression
         WHERE attacker=encode($2,'hex')::uuid AND target=encode($1,'hex')::uuid
         AND scope_generation=$3::text::numeric AND attacker_placement=$4 AND target_placement=$5",
    )
    .bind(attacker.as_slice()).bind(target_id.as_slice())
    .bind(authority.scope_generation().to_string())
    .bind(target.placement_identity().as_slice()).bind(actor.placement_identity().as_slice())
    .fetch_optional(&mut **tx).await?;
    let sent = Instant::now();
    let row = sqlx::query(
        "SELECT EXTRACT(EPOCH FROM statement_timestamp())::double precision AS sampled,
           (SELECT EXTRACT(EPOCH FROM skull_until)::double precision
            FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid AND skull=2)
            AS actor_black,
           (SELECT EXTRACT(EPOCH FROM skull_until)::double precision
            FROM game_character_pvp_state WHERE character_id=encode($2,'hex')::uuid AND skull=2)
            AS target_black,
           EXTRACT(EPOCH FROM GREATEST(
             (SELECT GREATEST(CASE WHEN skull>0 THEN skull_until END, white_skull_until)
              FROM game_character_pvp_state WHERE character_id=encode($2,'hex')::uuid),
             (SELECT MAX(expires_at) FROM game_character_revenge_marks
              WHERE victim_character_id=encode($1,'hex')::uuid
                AND killer_character_id=encode($2,'hex')::uuid AND avenged_at IS NULL)
           ))::double precision AS marked,
           (SELECT (authorization_decided_at + 10)::double precision
            FROM game_durability_fresh_admission_receipts r
            JOIN game_durability_reconnect_sessions s
              ON COALESCE(s.fresh_replay_key,s.initial_fresh_replay_key)=r.replay_key
            WHERE s.game_session_id=encode($3,'hex')::uuid) AS immune",
    )
    .bind(attacker.as_slice())
    .bind(target_id.as_slice())
    .bind(authority.game_session_id().as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let received = Instant::now();
    let war = social.war;
    let timing = PvpTiming {
        sent,
        received,
        sampled: row.try_get("sampled")?,
        actor_black: row.try_get("actor_black")?,
        target_black: row.try_get("target_black")?,
        marked: row.try_get("marked")?,
        retaliation,
        war,
        immune: row.try_get("immune")?,
    };
    let active = |until: Option<f64>| until.is_some_and(|until| until > timing.sampled);
    let retaliating = active(retaliation);
    Ok(LivePvpFacts {
        world,
        relation: PvpRelation {
            war_between: active(war),
            same_party_or_guild: Some(social.group),
            friendly_fire: false,
            target_aggressor_of_actor: retaliating,
            target_aggressor_of_actor_group: social.group_aggressors.iter().any(|(_, until)| active(Some(*until))),
        },
        actor_black: active(timing.actor_black),
        target_black: active(timing.target_black),
        marked: retaliating || active(timing.marked),
        post_login_immune: timing.immune.is_none() || active(timing.immune),
        same_party: social.same_party,
        group_aggressors: social.group_aggressors,
        timing,
        attacker,
        target: target_id,
        world_id,
        actor_placement: actor.placement_identity(),
        target_placement: target.placement_identity(),
    })
}

struct SocialFacts {
    same_party: bool,
    group: bool,
    group_aggressors: Vec<(Vec<u8>, f64)>,
    war: Option<f64>,
}

async fn read_social_facts(
    tx: &mut Transaction<'_, Postgres>,
    prepared: &PreparedPvpActors,
    attacker: &[u8; 16],
    target_id: &[u8; 16],
) -> Result<SocialFacts> {
    let same_party: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid)")
        .bind(attacker.as_slice()).bind(target_id.as_slice()).fetch_one(&mut **tx).await?;
    let group: bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid) OR EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b USING(guild_id) WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=encode($2,'hex')::uuid)")
        .bind(attacker.as_slice()).bind(target_id.as_slice()).fetch_one(&mut **tx).await?;
    // A protected ally must still occupy its current placement in this Channel. Membership
    // comes from the same durable party/guild rows as rule 5, never a client-supplied id.
    let group_aggressors: Vec<(Vec<u8>, f64)> = sqlx::query_as(
        "SELECT DISTINCT ag.target_placement, EXTRACT(EPOCH FROM ag.until_at)::double precision FROM game_character_pvp_aggression ag \
         WHERE ag.attacker=encode($2,'hex')::uuid AND ag.until_at>clock_timestamp() \
         AND ag.scope_generation=$3::text::numeric AND ag.attacker_placement=$4 \
         AND ag.target_placement=ANY($5::bytea[]) AND (\
         EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id) \
         WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=ag.target) OR \
         EXISTS(SELECT 1 FROM game_guild_members a JOIN game_guild_members b USING(guild_id) \
         WHERE a.character_id=encode($1,'hex')::uuid AND b.character_id=ag.target))",
    )
    .bind(attacker.as_slice())
    .bind(target_id.as_slice())
    .bind(prepared.binding.scope_generation().get().to_string())
    .bind(prepared.target.0.placement_identity().as_slice())
    .bind(&prepared.placements)
    .fetch_all(&mut **tx)
    .await?;
    let war = war_end_in_transaction(tx, attacker, target_id).await?;
    Ok(SocialFacts { same_party, group, group_aggressors, war })
}

impl PreparedPvpActors {
    /// Fence the guild membership that can affect this swing, including an absent membership.
    pub async fn lock_guild_membership(
        &self,
        tx: &mut Transaction<'_, Postgres>,
    ) -> std::result::Result<(), DurabilityError> {
        let attacker = self.source.2.character_id();
        let target = self.target.2.character_id();
        // Accept and Found lock the joining character's root even when no membership exists.
        sqlx::query(
            "SELECT 1 FROM game_character_roots
             WHERE character_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
             ORDER BY character_id FOR KEY SHARE NOWAIT",
        )
        .bind(attacker.as_bytes().as_slice())
        .bind(target.as_bytes().as_slice())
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
        .bind(attacker.as_bytes().as_slice())
        .bind(target.as_bytes().as_slice())
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}

impl LivePvpFacts {
    pub async fn refresh_swing_relations(
        &mut self,
        tx: &mut Transaction<'_, Postgres>,
        prepared: &PreparedPvpActors,
    ) -> Result<()> {
        // Use the World party owner's lock without waiting behind a party writer.
        let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(45,hashtext(encode($1,'hex')))")
            .bind(self.world_id.as_slice()).fetch_one(&mut **tx).await?;
        if !acquired {
            return Err(DurabilityError::RootUnavailable.into());
        }
        prepared.lock_guild_membership(tx).await?;
        let social = read_social_facts(tx, prepared, &self.attacker, &self.target).await?;
        self.same_party = social.same_party;
        self.relation.same_party_or_guild = Some(social.group);
        self.group_aggressors = social.group_aggressors;
        self.timing.war = social.war;
        Ok(())
    }
}

async fn war_between_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    attacker: &[u8; 16],
    target: &[u8; 16],
) -> std::result::Result<bool, sqlx::Error> {
    Ok(war_end_in_transaction(tx, attacker, target).await?.is_some())
}

async fn war_end_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    attacker: &[u8; 16],
    target: &[u8; 16],
) -> std::result::Result<Option<f64>, sqlx::Error> {
    sqlx::query_scalar(concat!("SELECT MAX(w.ends_at)::double precision / 1000 FROM game_guild_members a JOIN game_guild_members b ON b.character_id=encode($2,'hex')::uuid JOIN game_guild_wars w ON ", super::guild_war::active_war_predicate!(), " AND ((w.declaring_guild=a.guild_id AND w.opposing_guild=b.guild_id) OR (w.opposing_guild=a.guild_id AND w.declaring_guild=b.guild_id)) JOIN game_character_roots r ON r.character_id=a.character_id AND r.world_id=w.world_id WHERE a.character_id=encode($1,'hex')::uuid"))
        .bind(attacker.as_slice()).bind(target.as_slice()).fetch_one(&mut **tx).await
}

/// Basic unarmoured target qualification. Unknown or equipped mitigation fails closed.
/// Advanced equipment mitigation is deliberately not approximated by creature resistance.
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
    record_harm_in_transaction(tx, authority, facts, ordinal, binding, damage, &[]).await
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
    record_harm_in_transaction(tx, authority, facts, 0, binding, damage, &occurrence).await
}

#[allow(clippy::too_many_arguments)]
async fn record_harm_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    facts: &LivePvpFacts,
    ordinal: u16,
    binding: [u8; 32],
    damage: u32,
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
    let mut ids = [facts.attacker, facts.target];
    ids.sort();
    for id in ids {
        super::party_pz_fact::lock_in_transaction(tx, &id).await?;
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
            .bind(id.as_slice()).bind(facts.world_id.as_slice()).execute(&mut **tx).await?;
        let valid:bool=sqlx::query_scalar("SELECT world_id=encode($2,'hex')::uuid FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
            .bind(id.as_slice()).bind(facts.world_id.as_slice()).fetch_one(&mut **tx).await?;
        if !valid {
            return Err(refused());
        }
    }
    // Only actual HP/MP harm gets a contributor. Zero draws may still hold logout/PZ locks.
    if damage > 0 {
        ledger::record(tx, facts, damage).await?;
    }
    let unjustified = facts.world == WorldPvpType::Open
        && !facts.relation.war_between
        && !facts.same_party
        && !facts.marked
        && !facts.relation.target_aggressor_of_actor;
    for id in ids {
        sqlx::query("UPDATE game_character_pvp_state SET logout_block_until=GREATEST(logout_block_until,clock_timestamp()+interval '70 seconds'), pz_block_until=CASE WHEN character_id=encode($2,'hex')::uuid AND NOT $4 THEN GREATEST(pz_block_until,clock_timestamp()+interval '70 seconds') ELSE pz_block_until END, white_skull_until=CASE WHEN character_id=encode($2,'hex')::uuid AND $3 THEN GREATEST(white_skull_until,clock_timestamp()+interval '70 seconds') ELSE white_skull_until END, adventurer_forfeited=adventurer_forfeited OR (character_id=encode($2,'hex')::uuid AND NOT $4), revision=revision+1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id.as_slice()).bind(facts.attacker.as_slice()).bind(unjustified).bind(facts.relation.target_aggressor_of_actor || facts.same_party).execute(&mut **tx).await?;
    }
    // Defensive hits must not grant the initiator a reverse retaliation right.
    if !facts.same_party && !facts.relation.target_aggressor_of_actor {
        sqlx::query("DELETE FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND target IN(SELECT target FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND (until_at<=clock_timestamp() OR attacker_placement<>$2 OR scope_generation<>$3::text::numeric) ORDER BY until_at LIMIT 64 FOR UPDATE)")
        .bind(facts.attacker.as_slice()).bind(facts.actor_placement.as_slice()).bind(authority.scope_generation().to_string()).execute(&mut **tx).await?;
        let full:bool=sqlx::query_scalar("SELECT (SELECT count(*) FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid)>=64 AND NOT EXISTS(SELECT 1 FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND target=encode($2,'hex')::uuid)")
        .bind(facts.attacker.as_slice()).bind(facts.target.as_slice()).fetch_one(&mut **tx).await?;
        if full {
            return Err(refused());
        }
        sqlx::query("INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '70 seconds',$3::text::numeric,$4,$5) ON CONFLICT(attacker,target) DO UPDATE SET situation_id=DEFAULT,until_at=GREATEST(game_character_pvp_aggression.until_at,EXCLUDED.until_at),scope_generation=EXCLUDED.scope_generation,attacker_placement=EXCLUDED.attacker_placement,target_placement=EXCLUDED.target_placement")
        .bind(facts.attacker.as_slice()).bind(facts.target.as_slice()).bind(authority.scope_generation().to_string()).bind(facts.actor_placement.as_slice()).bind(facts.target_placement.as_slice()).execute(&mut **tx).await?;
    }
    sqlx::query("INSERT INTO game_character_pvp_harm(game_session_id,command_id,ordinal,victim,attacker,binding,damage,unjustified,field_occurrence) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6,$7,$8,$9)")
        .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(i32::from(ordinal)).bind(facts.target.as_slice()).bind(facts.attacker.as_slice()).bind(binding.as_slice()).bind(i32::try_from(damage).map_err(|_|refused())?).bind(unjustified).bind(field_occurrence).execute(&mut **tx).await?;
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

/// The target's fresh sealed read fences reconciliation without turning the
/// creator's old lease into current authority for a new hit.
pub async fn record_field_cycle_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    read: &super::spell_item_transaction::StandingTileRead,
    occurrence: [u8; 32],
    binding: [u8; 32],
) -> Result<()> {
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
) -> std::result::Result<
    Vec<super::pvp_death_request::PvpDeathContributor>,
    CharacterProgressionError,
> {
    let rows=sqlx::query("SELECT encode(uuid_send(l.contributor_character_id),'hex') AS contributor, (SELECT h.unjustified FROM game_character_pvp_harm h WHERE h.victim=l.victim_character_id AND h.attacker=l.contributor_character_id AND h.damage>0 AND h.created_at>=clock_timestamp()-interval '5 minutes' ORDER BY h.created_at DESC LIMIT 1) AS unjustified FROM game_character_pvp_ledger l WHERE l.victim_character_id=encode($1,'hex')::uuid AND l.last_at>=clock_timestamp()-interval '5 minutes' ORDER BY l.contributor_character_id LIMIT 81")
        .bind(victim.as_bytes().as_slice()).fetch_all(&mut **tx).await.map_err(DurabilityError::from)?;
    if rows.len() > 80 {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    let mut out = Vec::new();
    for row in rows {
        let Some(unjustified) = row
            .try_get::<Option<bool>, _>("unjustified")
            .map_err(DurabilityError::from)?
        else {
            return Err(CharacterProgressionError::InvalidInput);
        };
        let hex: String = row.try_get("contributor").map_err(DurabilityError::from)?;
        let mut bytes = [0; 16];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
        }
        let war_between = war_between_in_transaction(tx, &bytes, victim.as_bytes())
            .await
            .map_err(DurabilityError::from)?;
        let unjustified = unjustified && !war_between;
        out.push(super::pvp_death_request::PvpDeathContributor {
            character_id: crate::domain::CharacterId::from_bytes(bytes)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            kind: super::pvp_death_request::PvpContributorKind::Damage,
            unjustified,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[path = "pvp_live_tests.rs"]
mod tests;
