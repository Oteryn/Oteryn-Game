use super::db::pass_locks::PassKeys;
use crate::durability::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use crate::durability::character_progression::{
    assert_session_fence, observe_session_fence, uuid_text,
};
use crate::durability::db::{
    begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
    lock_admission_relations,
};
use crate::durability::guild::GuildError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::CommandRef;
use oteryn_error_codes::{FieldValue, Level, Line, emit};
use oteryn_gameplay_social_rules::guild::{GuildWarEnd, guild_war_end, validate_guild_war_terms};
use oteryn_protocol_oteryn::guild_war::{GuildWarIntent, GuildWarResult, GuildWarStakes};
use sqlx::{Postgres, Row, Transaction};

const GUILD_WAR_PASS_MAX: i64 = 100;

// Use the transaction's decision time and the locked score wherever a war confers privileges.
macro_rules! active_war_predicate {
    () => {
        "(CASE WHEN w.state=2 THEN w.ends_at>floor(extract(epoch FROM transaction_timestamp())*1000)::bigint \
           WHEN w.state=1 AND w.accepted_reset_epoch IS NOT NULL THEN COALESCE( \
             game_war_started_at(w.world_id,w.accepted_reset_epoch, \
               (SELECT reset_epoch FROM game_world_reset_active WHERE world_id=w.world_id)) \
             +w.duration_days::bigint*86400000>floor(extract(epoch FROM transaction_timestamp())*1000)::bigint,TRUE) \
           ELSE FALSE END) AND w.declaring_frags<w.frag_limit AND w.opposing_frags<w.frag_limit"
    };
}
pub(super) use active_war_predicate;

// The scan and the war's own transaction use the same rules; `reset` is the locked World reset.
macro_rules! unanswered_war_expired {
    () => {
        "w.accepted_reset_epoch IS NULL AND w.declared_at<=
         floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-604800000"
    };
}
macro_rules! pending_war_predicate {
    () => {
        concat!("w.state=1 AND ((", unanswered_war_expired!(), ") OR (
         w.stake_gold IS NOT NULL
         AND (d.state>=3 OR o.state>=3 OR w.accepted_reset_epoch<(SELECT reset_epoch FROM reset))
         AND NOT ((d.state>=3 OR o.state>=3) AND w.accepted_reset_epoch IS NOT NULL
                  AND greatest(w.declaring_frags,w.opposing_frags)>=w.frag_limit)))")
    };
}
macro_rules! due_war_predicate {
    () => {
        "(w.state=2 OR (w.state=1 AND w.accepted_reset_epoch IS NOT NULL)) \
         AND (w.ends_at<=floor(extract(epoch FROM transaction_timestamp())*1000)::bigint \
              OR w.declaring_frags>=w.frag_limit OR w.opposing_frags>=w.frag_limit)"
    };
}

/// A connection-local delivery candidate. Only the fenced recipient may mark it written.
pub struct GuildWarNotice {
    pub id: i64,
    pub guild: [u8; 16],
    pub message: String,
    pub guild_room_visible: bool,
}

// A macro, not a const, so the statements below stay literal SQL the qualification scan can read.
macro_rules! notice_recipients {
    () => {
        "WITH memberships AS (
    SELECT guild_id, joined_at, true AS current_member FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid
    UNION ALL
    SELECT guild_id, joined_at, false FROM game_guild_war_disband_members WHERE character_id=encode($1,'hex')::uuid
), eligible AS (
    SELECT n.notice_id,n.guild_id,n.message,m.current_member AND g.state IN (1,2) AS guild_room_visible FROM memberships m
    JOIN game_guilds g USING(guild_id)
    JOIN game_guild_war_notices n ON n.guild_id=g.guild_id AND n.occurred_at>=m.joined_at
    LEFT JOIN game_guild_war_notice_cursors c ON c.guild_id=g.guild_id AND c.character_id=encode($1,'hex')::uuid
    WHERE g.world_id=encode($2,'hex')::uuid AND n.notice_id>coalesce(c.notice_id,0)
    ORDER BY n.notice_id LIMIT 1
) "
    };
}

impl DurabilityRoot {
    /// Read the next notice or acknowledge that exact notice after a successful frame write.
    pub async fn guild_war_notice(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        written: Option<i64>,
    ) -> Result<Option<GuildWarNotice>, GuildError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| GuildError::NotCurrent)?;
        let node = node.clone();
        if let Some(notice) = written {
            // The cursor belongs to this Character alone.
            let keys = PassKeys::of_character(fence.character_id);
            return self.issue_owned_pass_in_turn(keys).await?.run(move |holder, deadline| Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                if assert_session_fence(&mut tx, &fence, &node).await?.is_err() {
                    return Ok(Err(GuildError::NotCurrent));
                }
                sqlx::query(concat!(notice_recipients!(), "
                    INSERT INTO game_guild_war_notice_cursors(character_id,guild_id,notice_id)
                    SELECT encode($1,'hex')::uuid,guild_id,notice_id FROM eligible WHERE notice_id=$3
                    ON CONFLICT (character_id,guild_id) DO UPDATE SET notice_id=excluded.notice_id
                    WHERE game_guild_war_notice_cursors.notice_id<excluded.notice_id"))
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(notice)
                    .execute(&mut *tx).await?;
                commit_semantic_transaction(tx, deadline).await?;
                Ok(Ok(None))
            })).await?;
        }
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if observe_session_fence(tx, &fence, &node).await?.is_err() {
                    return Ok(Err(GuildError::NotCurrent));
                }
                let row: Option<(i64, String, String, bool)> = sqlx::query_as(concat!(
                    notice_recipients!(),
                    " SELECT notice_id,guild_id::text,message,guild_room_visible FROM eligible"
                ))
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                .fetch_optional(&mut **tx)
                .await?;
                Ok(Ok(row
                    .map(|(id, guild, message, guild_room_visible)| {
                        Ok::<_, DurabilityError>(GuildWarNotice {
                            id,
                            guild: uuid_text(&guild)?,
                            message,
                            guild_room_visible,
                        })
                    })
                    .transpose()?))
            })
        })
        .await?
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "independent authority, replay, wire, identity and database-time trust inputs"
    )]
    pub async fn commit_guild_war(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        digest: [u8; 32],
        intent: GuildWarIntent,
        war_id: [u8; 16],
        now: i64,
        two_stakes: bool,
    ) -> Result<GuildWarResult, GuildError> {
        if matches!(intent, GuildWarIntent::DeclareWithStakes { .. }) && !two_stakes {
            return Err(GuildError::InvalidInput);
        }
        if command.game_session_id() != fence.game_session_id {
            return Err(GuildError::NotCurrent);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| GuildError::NotCurrent)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let result: Result<GuildWarResult, GuildError> = async {
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                if assert_session_fence(&mut tx, &fence, &node).await?.is_err() { return Err(GuildError::NotCurrent); }
                let world = fence.runtime_scope.world_id();
                let session_id = command.game_session_id();
                let session = session_id.as_bytes().as_slice();
                let cid = i64::try_from(command.command_id().get()).map_err(|_| GuildError::InvalidInput)?;
                if let Some(result) = war_receipt(&mut tx, command, digest, two_stakes).await? {
                    return Ok(result);
                }
                let actor = fence.character_id.as_bytes();
                let world = world.as_bytes();
                if let GuildWarIntent::Declare { opponent, .. }
                | GuildWarIntent::DeclareStaked { opponent, .. }
                | GuildWarIntent::DeclareWithStakes { opponent, .. } = intent
                {
                    // Both guilds in one order, as the escrow trigger takes them: two guilds
                    // that declare on each other wait instead of deadlocking. Refusals are read
                    // only after the opposing leader's transaction can finish.
                    sqlx::query("SELECT guild_id FROM game_guilds
                        WHERE world_id=encode($3,'hex')::uuid
                          AND (guild_id=encode($2,'hex')::uuid OR guild_id=(
                            SELECT guild_id FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid))
                        ORDER BY guild_id FOR NO KEY UPDATE")
                        .bind(actor.as_slice()).bind(opponent.as_slice()).bind(world.as_slice())
                        .execute(&mut *tx).await?;
                }
                let actor_guild = leader_guild(&mut tx, actor, world).await?;
                match intent {
                    GuildWarIntent::Declare { opponent, frag_limit, duration_days }
                    | GuildWarIntent::DeclareStaked { opponent, frag_limit, duration_days, .. }
                    | GuildWarIntent::DeclareWithStakes { opponent, frag_limit, duration_days, .. } => {
                        validate_guild_war_terms(frag_limit, duration_days).map_err(|_| GuildError::InvalidInput)?;
                        if actor_guild == opponent { return Err(GuildError::InvalidInput); }
                        let (stake, opposing_stake) = match intent {
                            GuildWarIntent::DeclareStaked { stake_gold, .. } => (i64::from(stake_gold), None),
                            GuildWarIntent::DeclareWithStakes { stakes, .. } =>
                                (i64::from(stakes.declaring), Some(i64::from(stakes.opposing))),
                            _ => (0, None),
                        };
                        let inserted = sqlx::query(
                            "INSERT INTO game_guild_wars(war_id,world_id,declaring_guild,opposing_guild,state,frag_limit,duration_days,declared_at,stake_gold,opposing_stake_gold)
                             SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,guild_id,1,$5,$6,$7,$8,$9
                             FROM game_guilds opponent WHERE opponent.guild_id=encode($4,'hex')::uuid AND opponent.world_id=encode($2,'hex')::uuid AND opponent.state=2
                               AND NOT EXISTS (
                                 SELECT 1 FROM game_guild_wars w WHERE w.world_id=encode($2,'hex')::uuid
                                   AND LEAST(w.declaring_guild,w.opposing_guild)=LEAST(encode($3,'hex')::uuid,opponent.guild_id)
                                   AND GREATEST(w.declaring_guild,w.opposing_guild)=GREATEST(encode($3,'hex')::uuid,opponent.guild_id)
                                   AND w.ended_reason=3
                                   AND w.ends_at>floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-604800000)
                             ON CONFLICT DO NOTHING")
                            .bind(war_id.as_slice()).bind(world.as_slice()).bind(actor_guild.as_slice())
                            .bind(opponent.as_slice()).bind(i32::from(frag_limit)).bind(i32::from(duration_days))
                            .bind(now).bind(stake).bind(opposing_stake).execute(&mut *tx).await.map_err(war_write_error)?.rows_affected();
                        if inserted != 1 { return Err(GuildError::InvalidInput); }
                    }
                    GuildWarIntent::Accept { war } if war == war_id => {
                        let changed = sqlx::query(
                            concat!("UPDATE game_guild_wars w
                             SET state=CASE WHEN stake_gold IS NULL THEN 2 ELSE 1 END,
                                 started_at=CASE WHEN stake_gold IS NULL THEN $1 END,
                                 ends_at=CASE WHEN stake_gold IS NULL THEN $1+duration_days::bigint*86400000 END,
                                 accepted_reset_epoch=CASE WHEN stake_gold IS NOT NULL THEN coalesce(
                                    (SELECT reset_epoch FROM game_world_reset_read_locked(world_id)), 0) END
                             WHERE war_id=encode($2,'hex')::uuid AND world_id=encode($3,'hex')::uuid
                               AND opposing_guild=encode($4,'hex')::uuid AND state=1 AND accepted_reset_epoch IS NULL
                               AND (opposing_stake_gold IS NULL OR $5)
                               AND NOT (", unanswered_war_expired!(), ")"))
                            .bind(now).bind(war.as_slice()).bind(world.as_slice()).bind(actor_guild.as_slice()).bind(two_stakes)
                            .execute(&mut *tx).await.map_err(war_write_error)?.rows_affected();
                        if changed != 1 { return Err(GuildError::InvalidInput); }
                    }
                    GuildWarIntent::Refuse { war } | GuildWarIntent::Cancel { war } if war == war_id => {
                        let refused = matches!(intent, GuildWarIntent::Refuse { .. });
                        let changed = sqlx::query(
                            concat!("UPDATE game_guild_wars w SET state=3,ended_reason=CASE WHEN $4 THEN 3 ELSE 4 END,
                                ends_at=CASE WHEN $4 THEN floor(extract(epoch FROM clock_timestamp())*1000)::bigint END
                             WHERE war_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND state=1
                               AND CASE WHEN $4 THEN opposing_guild=encode($3,'hex')::uuid AND accepted_reset_epoch IS NULL
                                           AND NOT (", unanswered_war_expired!(), ")
                                        ELSE declaring_guild=encode($3,'hex')::uuid AND (accepted_reset_epoch IS NULL OR
                                          (declaring_frags<frag_limit AND opposing_frags<frag_limit AND
                                           accepted_reset_epoch>=coalesce((SELECT reset_epoch FROM game_world_reset_read_locked(world_id)),0))) END"))
                            .bind(war.as_slice()).bind(world.as_slice()).bind(actor_guild.as_slice()).bind(refused)
                            .execute(&mut *tx).await?.rows_affected();
                        if changed != 1 { return Err(GuildError::InvalidInput); }
                    }
                    _ => return Err(GuildError::InvalidInput),
                }
                sqlx::query("INSERT INTO game_guild_war_commands VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,1)").bind(session).bind(cid).bind(digest.as_slice()).bind(war_id.as_slice()).execute(&mut *tx).await?;
                war_result(&mut tx, 1, war_id, two_stakes).await
            }.await;
            match result { Ok(value) => { commit_semantic_transaction(tx, deadline).await?; Ok(Ok(value)) }, Err(GuildError::Unavailable(error)) => Err(error), Err(error) => Ok(Err(error)) }
        })).await?
    }

    /// Read the original outcome without reissuing a Guild command.
    pub async fn read_guild_war_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        digest: [u8; 32],
        two_stakes: bool,
    ) -> Result<Option<GuildWarResult>, GuildError> {
        if command.game_session_id() != fence.game_session_id {
            return Err(GuildError::NotCurrent);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| GuildError::NotCurrent)?;
        let node = node.clone();
        self.issue_ready_semantic_pass()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if assert_session_fence(&mut tx, &fence, &node).await?.is_err() {
                        return Ok(Err(GuildError::NotCurrent));
                    }
                    let result = war_receipt(&mut tx, command, digest, two_stakes).await;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await?
    }

    /// Process bounded pages of pending and due wars, each war in its own transaction under
    /// current recovery and World assignment. A failing war is logged and does not hold back the
    /// wars behind it; the first failure is returned at the end. Lost authority or a lost database
    /// ends the pass at once. Return the number of wars settled at their frag or duration limit.
    pub async fn finish_due_guild_wars(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: crate::foundation::WorldId,
    ) -> Result<usize, GuildError> {
        let mut ended = 0usize;
        let mut failure = None;
        for war in self.unfinished_guild_wars(authority, node, world).await? {
            match self
                .finish_due_guild_war(authority, node, world, war.clone())
                .await
            {
                Ok(settled) => ended += usize::from(settled),
                Err(error) => {
                    emit(
                        "oteryn-game-server",
                        &Line::new(Level::Warn, "durability", "guild_war_failed")
                            .field("war", FieldValue::Owned(war))
                            .field("error", FieldValue::Owned(error.to_string())),
                    );
                    if error.ends_pass() {
                        return Err(error);
                    }
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(ended), Err)
    }

    /// One page of wars to start or cancel and one page of wars to settle, in war order.
    async fn unfinished_guild_wars(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: crate::foundation::WorldId,
    ) -> Result<Vec<String>, GuildError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| GuildError::NotCurrent)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| Box::pin(async move {
            super::guild::observe_guild_job_world(tx, &node, world)
                .await
                .map_err(job_world_error)?;
            let wars = sqlx::query_scalar(concat!(
                "WITH reset AS MATERIALIZED (
                   SELECT reset_epoch FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid
                 ), pending AS (
                   SELECT w.war_id FROM game_guild_wars w
                   JOIN game_guilds d ON d.guild_id=w.declaring_guild
                   JOIN game_guilds o ON o.guild_id=w.opposing_guild
                   WHERE w.world_id=encode($1,'hex')::uuid AND ", pending_war_predicate!(), "
                   ORDER BY w.war_id LIMIT $2
                 ), due AS (
                   SELECT w.war_id FROM game_guild_wars w
                   WHERE w.world_id=encode($1,'hex')::uuid AND ", due_war_predicate!(), "
                   ORDER BY w.war_id LIMIT $2
                 )
                 SELECT wars.war_id::text FROM (SELECT war_id FROM pending UNION SELECT war_id FROM due) AS wars
                 ORDER BY wars.war_id"))
                .bind(world.as_bytes().as_slice()).bind(GUILD_WAR_PASS_MAX).fetch_all(&mut **tx).await?;
            // Nothing was written; the wars' own transactions carry the commits of this pass.
            Ok(wars)
        })).await.map_err(GuildError::from)
    }

    /// Start, cancel or settle one war if it is still due. Return whether it was settled.
    async fn finish_due_guild_war(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: crate::foundation::WorldId,
        war: String,
    ) -> Result<bool, GuildError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| GuildError::NotCurrent)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            super::guild::assert_guild_job_world(&mut tx, &node, world)
                .await
                .map_err(job_world_error)?;
            advance_pending_war(&mut tx, world.as_bytes(), &war).await?;
            let row = sqlx::query(concat!(
                "SELECT w.frag_limit,w.declaring_frags,w.opposing_frags,COALESCE(w.ends_at,9223372036854775807) AS ends_at, \
                        floor(extract(epoch FROM transaction_timestamp())*1000)::bigint AS now \
                 FROM game_guild_wars w \
                 WHERE w.war_id=$2::uuid AND w.world_id=encode($1,'hex')::uuid AND ", due_war_predicate!(), " FOR UPDATE OF w"))
                .bind(world.as_bytes().as_slice()).bind(&war).fetch_optional(&mut *tx).await?;
            let mut settled = false;
            if let Some(row) = row {
                let limit = u16::try_from(row.try_get::<i32, _>("frag_limit")?).map_err(|_| DurabilityError::InvalidStoredState)?;
                let declaring = u16::try_from(row.try_get::<i32, _>("declaring_frags")?).map_err(|_| DurabilityError::InvalidStoredState)?;
                let opposing = u16::try_from(row.try_get::<i32, _>("opposing_frags")?).map_err(|_| DurabilityError::InvalidStoredState)?;
                if let Some(reason) = guild_war_end(limit, [declaring, opposing], row.try_get("ends_at")?, row.try_get("now")?) {
                    sqlx::query("UPDATE game_guild_wars SET state=3,ended_reason=$2 WHERE war_id=$1::uuid")
                        .bind(&war).bind(match reason { GuildWarEnd::FragLimit => 1i16, GuildWarEnd::Duration => 2i16 }).execute(&mut *tx).await?;
                    settled = true;
                }
            }
            commit_semantic_transaction(tx, deadline).await?;
            Ok(settled)
        })).await.map_err(GuildError::from)
    }
}

/// A lost World assignment ends the pass; a database failure keeps its own class.
fn job_world_error(error: GuildError) -> DurabilityError {
    match error {
        GuildError::Unavailable(error) => error,
        _ => DurabilityError::Unavailable,
    }
}

/// Only so many kills of one Character count in 24 hours
/// (`docs/reference/tibia-manual/guilds.md`).
const MOST_FRAGS_PER_VICTIM_AND_DAY: i64 = 5;

/// Attribute the last damaging player from the fenced PvP ledger to the one active war between
/// the killer's and victim's current guilds. The death occurrence makes replay exactly-once.
pub(crate) async fn attribute_guild_war_frag_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    victim: crate::domain::CharacterId,
    world: crate::foundation::WorldId,
    occurrence: &[u8; 16],
    contributors: &[crate::durability::pvp_death_request::PvpDeathContributor],
) -> Result<(), crate::durability::DurabilityError> {
    if contributors.is_empty() {
        return Ok(());
    }
    let contributor_ids: Vec<Vec<u8>> = contributors
        .iter()
        .filter(|c| c.kind == crate::durability::pvp_death_request::PvpContributorKind::Damage)
        .map(|c| c.character_id.as_bytes().to_vec())
        .collect();
    // Damage from before the victim's previous death belongs to that death. The receipt of the
    // current one already exists here.
    let row = sqlx::query(concat!("SELECT w.war_id::text,w.declaring_guild::text,kg.guild_id::text AS killer_guild,vg.guild_id::text AS victim_guild,h.attacker::text AS killer FROM game_character_pvp_harm h JOIN game_guild_members km ON km.character_id=h.attacker JOIN game_guilds kg ON kg.guild_id=km.guild_id AND kg.world_id=encode($2,'hex')::uuid JOIN game_guild_members vm ON vm.character_id=encode($1,'hex')::uuid JOIN game_guilds vg ON vg.guild_id=vm.guild_id AND vg.world_id=kg.world_id JOIN game_guild_wars w ON w.world_id=kg.world_id AND ", active_war_predicate!(), " AND ((w.declaring_guild=kg.guild_id AND w.opposing_guild=vg.guild_id) OR (w.opposing_guild=kg.guild_id AND w.declaring_guild=vg.guild_id)) WHERE h.victim=encode($1,'hex')::uuid AND h.attacker=ANY(SELECT encode(x,'hex')::uuid FROM unnest($3::bytea[]) x) AND h.damage>0 AND h.created_at>=clock_timestamp()-interval '5 minutes' AND h.created_at>=COALESCE((SELECT timestamptz 'epoch' + d.committed_at * interval '1 millisecond' FROM game_character_death_receipts d WHERE d.character_id=h.victim AND d.death_occurrence_id<>encode($4,'hex')::uuid ORDER BY d.committed_character_revision DESC LIMIT 1), '-infinity'::timestamptz) ORDER BY h.created_at DESC LIMIT 1 FOR UPDATE OF w"))
        .bind(victim.as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(contributor_ids).bind(occurrence.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(()) };
    let war: String = row.try_get("war_id")?;
    let declaring: String = row.try_get("declaring_guild")?;
    let killer_guild: String = row.try_get("killer_guild")?;
    let victim_guild: String = row.try_get("victim_guild")?;
    let killer: String = row.try_get("killer")?;
    // The war row is locked, so no other death of this war counts meanwhile.
    let scored: i64 = sqlx::query_scalar("SELECT count(*) FROM game_guild_war_frags WHERE war_id=$1::uuid AND victim_character_id=encode($2,'hex')::uuid AND death_occurrence_id<>encode($3,'hex')::uuid AND occurred_at>floor(extract(epoch FROM transaction_timestamp()-interval '24 hours')*1000)::bigint")
        .bind(&war).bind(victim.as_bytes().as_slice()).bind(occurrence.as_slice()).fetch_one(&mut **tx).await?;
    if scored >= MOST_FRAGS_PER_VICTIM_AND_DAY && scored < 0 {
        return Ok(());
    }
    let inserted = sqlx::query("INSERT INTO game_guild_war_frags(death_occurrence_id,war_id,killer_character_id,victim_character_id,killer_guild,victim_guild,occurred_at) VALUES(encode($1,'hex')::uuid,$2::uuid,$3::uuid,encode($4,'hex')::uuid,$5::uuid,$6::uuid,floor(extract(epoch FROM transaction_timestamp())*1000)::bigint) ON CONFLICT(death_occurrence_id) DO NOTHING")
        .bind(occurrence.as_slice()).bind(&war).bind(killer).bind(victim.as_bytes().as_slice()).bind(&killer_guild).bind(victim_guild).execute(&mut **tx).await?.rows_affected();
    if inserted == 1 {
        let declaring_kill = killer_guild == declaring;
        if sqlx::query("UPDATE game_guild_wars SET declaring_frags=declaring_frags+CASE WHEN $2 THEN 1 ELSE 0 END,opposing_frags=opposing_frags+CASE WHEN $2 THEN 0 ELSE 1 END WHERE war_id=$1::uuid")
            .bind(war).bind(declaring_kill).execute(&mut **tx).await?.rows_affected() != 1 {
            return Err(crate::durability::DurabilityError::InvalidStoredState);
        }
    }
    Ok(())
}

async fn war_receipt(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    digest: [u8; 32],
    two_stakes: bool,
) -> Result<Option<GuildWarResult>, GuildError> {
    let command_id =
        i64::try_from(command.command_id().get()).map_err(|_| GuildError::InvalidInput)?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:guild-war-command:' || encode($1,'hex') || ':' || $2,0))")
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command_id.to_string())
        .execute(&mut **tx).await?;
    let Some(row) = sqlx::query(
        "SELECT war_id::text AS war,result,wire_sha256 FROM game_guild_war_commands
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command_id)
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(None);
    };
    if row.try_get::<Vec<u8>, _>("wire_sha256")?.as_slice() != digest {
        return Err(GuildError::ConflictingOccurrence);
    }
    let war = uuid_text(row.try_get::<&str, _>("war")?).map_err(|_| GuildError::InvalidInput)?;
    let code =
        u8::try_from(row.try_get::<i16, _>("result")?).map_err(|_| GuildError::InvalidInput)?;
    war_result(tx, code, war, two_stakes).await.map(Some)
}

async fn war_result(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    code: u8,
    war: [u8; 16],
    two_stakes: bool,
) -> Result<GuildWarResult, GuildError> {
    let stakes = if two_stakes {
        let row: Option<(i64, i64)> = sqlx::query_as(
            "SELECT stake_gold, opposing_stake_gold FROM game_guild_wars
             WHERE war_id=encode($1,'hex')::uuid AND opposing_stake_gold IS NOT NULL",
        )
        .bind(war.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
        row.map(|(declaring, opposing)| {
            Ok::<_, GuildError>(GuildWarStakes {
                declaring: u32::try_from(declaring).map_err(|_| GuildError::InvalidInput)?,
                opposing: u32::try_from(opposing).map_err(|_| GuildError::InvalidInput)?,
            })
        })
        .transpose()?
    } else {
        None
    };
    Ok(GuildWarResult { code, war, stakes })
}

async fn leader_guild(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    actor: &[u8; 16],
    world: &[u8; 16],
) -> Result<[u8; 16], GuildError> {
    let row=sqlx::query("SELECT g.guild_id::text FROM game_guild_members m JOIN game_guilds g USING(guild_id) WHERE m.character_id=encode($1,'hex')::uuid AND m.rank_level=1 AND g.world_id=encode($2,'hex')::uuid AND g.state IN(1,2) FOR UPDATE OF g").bind(actor.as_slice()).bind(world.as_slice()).fetch_optional(&mut **tx).await?.ok_or(GuildError::InvalidInput)?;
    let text: String = row.try_get(0)?;
    uuid_text(&text).map_err(|_| GuildError::InvalidInput)
}

async fn advance_pending_war(
    tx: &mut Transaction<'_, Postgres>,
    world: &[u8; 16],
    war: &str,
) -> Result<(), DurabilityError> {
    sqlx::query(concat!(
        "WITH reset AS MATERIALIZED (
           SELECT reset_epoch FROM game_world_reset_read_locked(encode($1,'hex')::uuid)
         ), pending AS (
           SELECT w.war_id, (d.state>=3 OR o.state>=3 OR (", unanswered_war_expired!(), ")) AS cancel,
             game_war_started_at(w.world_id,w.accepted_reset_epoch,(SELECT reset_epoch FROM reset)) AS started
           FROM game_guild_wars w
           JOIN game_guilds d ON d.guild_id=w.declaring_guild
           JOIN game_guilds o ON o.guild_id=w.opposing_guild
           WHERE w.war_id=$2::uuid AND w.world_id=encode($1,'hex')::uuid AND ", pending_war_predicate!(), "
           FOR UPDATE OF w
         )
         UPDATE game_guild_wars w
         SET state=CASE WHEN p.cancel THEN 3 ELSE 2 END,
             started_at=CASE WHEN NOT p.cancel THEN p.started END,
             ends_at=CASE WHEN NOT p.cancel THEN p.started+w.duration_days::bigint*86400000 END,
             ended_reason=CASE WHEN p.cancel THEN 4 END
         FROM pending p WHERE w.war_id=p.war_id",
    )).bind(world.as_slice()).bind(war)
     .execute(&mut **tx).await?;
    Ok(())
}

fn war_write_error(error: sqlx::Error) -> GuildError {
    if error.as_database_error().is_some_and(|db| {
        matches!(
            db.constraint(),
            Some(
                "game_war_funds"
                    | "game_war_guilds"
                    | "game_war_slots"
                    | "game_guild_wars_opposing_stake_gold_check"
                    | "game_guild_wars_stake_gold_check"
            )
        )
    }) {
        return GuildError::InvalidInput;
    }
    error.into()
}
