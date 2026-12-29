use super::*;
use crate::bestiary_postgres_harness as harness;
use crate::foundation::{CommandId, CommandRef};
use harness::{CHARACTER, Harness, TestResult, WORLD, debug, id};

fn run<F>(tag: &'static str, body: F) -> TestResult
where
    F: AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
{
    let Some(admin) = harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> std::result::Result<(), String> {
            let result: TestResult = harness::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, tag, true).await?;
                let result = body(&h).await.map_err(|e| e.to_string());
                h.cleanup().await?;
                result.map_err(Into::into)
            });
            result.map_err(debug)
        })?
        .join()
        .map_err(|_| "PvP test thread failed")?
        .map_err(Into::into)
}

async fn root(tx: &mut Transaction<'_, Postgres>, character: u8, name: &str) -> TestResult {
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex) SELECT encode($1,'hex')::uuid,account_id,world_id,1,1,profile_revision,ruleset_revision,content_revision,starter_template_revision,$3,sex FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid")
        .bind(id(character).as_slice()).bind(id(CHARACTER).as_slice()).bind(name).execute(&mut **tx).await?;
    Ok(())
}

async fn target(tx: &mut Transaction<'_, Postgres>) -> TestResult {
    root(tx, 61, "Target Hero").await
}

fn facts() -> TestResult<LivePvpFacts> {
    Ok(LivePvpFacts {
        world: WorldPvpType::Open,
        protection_level: 8,
        relation: PvpRelation {
            war_between: false,
            same_party_or_guild: Some(false),
            friendly_fire: false,
            target_aggressor_of_actor: false,
            target_aggressor_of_actor_group: false,
        },
        actor_black: false,
        target_black: false,
        marked: false,
        post_login_immune: false,
        same_party: false,
        attacker: id(CHARACTER),
        target: id(61),
        world_id: id(WORLD),
        actor_placement: id(71),
        target_placement: id(72),
        target_session: GameSessionId::decode(&id(73)).map_err(debug)?,
        target_connection: crate::foundation::ConnectionGeneration::new(1).map_err(debug)?,
    })
}

async fn authority(
    tx: &mut Transaction<'_, Postgres>,
    h: &Harness,
    n: u64,
) -> TestResult<(
    super::super::spell_owner_commit::SpellLanePermit,
    SpellItemAuthority,
)> {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    authority_under(tx, h, &recovery, n).await
}

async fn authority_under(
    tx: &mut Transaction<'_, Postgres>,
    h: &Harness,
    recovery: &super::super::character_authority::ReconciledCharacterAuthority<'_, '_>,
    n: u64,
) -> TestResult<(
    super::super::spell_owner_commit::SpellLanePermit,
    SpellItemAuthority,
)> {
    let permit =
        super::super::spell_owner_commit::SpellLanePermit::of_fresh_scope(harness::scope()?)
            .await?;
    let command = CommandRef::new(
        harness::item_fence()?.game_session_id,
        CommandId::new(n).map_err(debug)?,
    );
    let authority =
        super::super::spell_item_transaction::assert_spell_item_authority_in_transaction(
            tx,
            &permit,
            &h.root,
            recovery,
            &h.node,
            &harness::item_fence()?,
            command,
            [7; 32],
        )
        .await
        .map_err(debug)?;
    Ok((permit, authority))
}

async fn seed_war(tx: &mut Transaction<'_, Postgres>) -> TestResult {
    target(tx).await?;
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
        VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,'Declaring Guild',2,9999999999999,1,1),
              (encode($2,'hex')::uuid,encode($3,'hex')::uuid,'Opposing Guild',2,9999999999999,1,1)")
        .bind(id(71).as_slice()).bind(id(72).as_slice()).bind(id(WORLD).as_slice()).execute(&mut **tx).await?;
    sqlx::query(
        "INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at)
        VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,3,1),
              (encode($2,'hex')::uuid,encode($4,'hex')::uuid,3,1)",
    )
    .bind(id(CHARACTER).as_slice())
    .bind(id(61).as_slice())
    .bind(id(71).as_slice())
    .bind(id(72).as_slice())
    .execute(&mut **tx)
    .await?;
    sqlx::query("INSERT INTO game_guild_wars(war_id,world_id,declaring_guild,opposing_guild,state,frag_limit,duration_days,declared_at,started_at,ends_at)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,10,7,1,1,9999999999999)")
        .bind(id(73).as_slice()).bind(id(WORLD).as_slice()).bind(id(71).as_slice()).bind(id(72).as_slice()).execute(&mut **tx).await?;
    Ok(())
}

#[test]
fn expired_or_frag_complete_war_cannot_award_a_frag_or_bypass_exiva_privacy() -> TestResult {
    use super::super::spell_privacy::{
        ExivaDecision, ExivaPreferences, read_exiva_decision_in_transaction,
    };
    run("pvp_war_expired", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        seed_war(&mut tx).await?;
        let (_permit, authority) = authority(&mut tx, h, 903).await?;
        let facts = facts()?;
        record_live_pvp_harm_in_transaction(&mut tx, &authority, &facts, 0, [6; 32], 10)
            .await
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_spell_access(character_id,staff_access,source_policy,source_policy_digest) VALUES(encode($1,'hex')::uuid,false,'fixture',$2)")
            .bind(facts.target.as_slice()).bind([7_u8; 32].as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_spell_privacy(character_id,revision,preferences,last_receipt) VALUES(encode($1,'hex')::uuid,1,$2,game_character_uuid_v7())")
            .bind(facts.target.as_slice()).bind(serde_json::to_value(ExivaPreferences::source_initial_preferences())?)
            .execute(&mut *tx).await?;
        assert_eq!(
            read_exiva_decision_in_transaction(&mut tx, &authority, facts.target)
                .await
                .map_err(debug)?,
            ExivaDecision::Allowed
        );
        let victim = crate::domain::CharacterId::from_bytes(facts.target).map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(WORLD)).map_err(debug)?;
        for (i, (ends_at, score)) in [(2_i64, 0_i32), (9_999_999_999_999, 10)]
            .into_iter()
            .enumerate()
        {
            sqlx::query("UPDATE game_guild_wars SET ends_at=$1,declaring_frags=$2")
                .bind(ends_at)
                .bind(score)
                .execute(&mut *tx)
                .await?;
            let contributors =
                death_contributors_in_transaction(&mut tx, victim, WorldPvpType::Open, 1)
                    .await
                    .map_err(debug)?;
            assert!(contributors[0].unjustified);
            super::super::guild_war::attribute_guild_war_frag_in_transaction(
                &mut tx,
                victim,
                world,
                &id(91 + i as u8),
                &contributors,
            )
            .await?;
            let frags: i64 = sqlx::query_scalar("SELECT count(*) FROM game_guild_war_frags")
                .fetch_one(&mut *tx)
                .await?;
            assert_eq!(frags, 0);
            assert_eq!(
                read_exiva_decision_in_transaction(&mut tx, &authority, facts.target)
                    .await
                    .map_err(debug)?,
                ExivaDecision::Denied
            );
        }
        sqlx::query("UPDATE game_character_pvp_state SET white_skull_until=clock_timestamp()+interval '60 seconds'
                     WHERE character_id=encode($1,'hex')::uuid")
            .bind(victim.as_bytes().as_slice()).execute(&mut *tx).await?;
        let contributors =
            death_contributors_in_transaction(&mut tx, victim, WorldPvpType::Open, 1)
                .await
                .map_err(debug)?;
        assert!(
            !contributors[0].unjustified,
            "a white skull gained after the hit justifies the death"
        );
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn only_five_kills_of_one_victim_count_in_a_day() -> TestResult {
    run("pvp_war_daily_kills", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        seed_war(&mut tx).await?;
        let (_permit, authority) = authority(&mut tx, h, 904).await?;
        let facts = facts()?;
        record_live_pvp_harm_in_transaction(&mut tx, &authority, &facts, 0, [6; 32], 10)
            .await
            .map_err(debug)?;
        let victim = crate::domain::CharacterId::from_bytes(facts.target).map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(WORLD)).map_err(debug)?;
        let contributors =
            death_contributors_in_transaction(&mut tx, victim, WorldPvpType::Open, 1)
                .await
                .map_err(debug)?;
        // The sixth kill does not count. A day later the first five no longer stand in the way.
        for (kill, counted) in [
            (1_u8, 1_i64),
            (2, 2),
            (3, 3),
            (4, 4),
            (5, 5),
            (6, 5),
            (7, 6),
        ] {
            if kill == 7 {
                sqlx::query("UPDATE game_guild_war_frags SET occurred_at=occurred_at-86400001")
                    .execute(&mut *tx)
                    .await?;
            }
            super::super::guild_war::attribute_guild_war_frag_in_transaction(
                &mut tx,
                victim,
                world,
                &id(100 + kill),
                &contributors,
            )
            .await?;
            let found: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_guild_war_frags),
                        (declaring_frags+opposing_frags)::bigint FROM game_guild_wars",
            )
            .fetch_one(&mut *tx)
            .await?;
            assert_eq!(found, (counted, counted), "kill {kill}");
        }
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn a_hit_from_the_previous_life_or_an_assist_scores_no_war_frag() -> TestResult {
    use super::super::pvp_death_request::PvpContributorKind;
    run("pvp_war_previous_life", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        seed_war(&mut tx).await?;
        let (_permit, authority) = authority(&mut tx, h, 904).await?;
        let facts = facts()?;
        record_live_pvp_harm_in_transaction(&mut tx, &authority, &facts, 0, [6; 32], 10)
            .await
            .map_err(debug)?;
        let victim = crate::domain::CharacterId::from_bytes(facts.target).map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(WORLD)).map_err(debug)?;
        let damaging = death_contributors_in_transaction(&mut tx, victim, WorldPvpType::Open, 1)
            .await
            .map_err(debug)?;
        let mut assisting = damaging.clone();
        for contributor in &mut assisting {
            contributor.kind = PvpContributorKind::Assist;
        }
        // The receipts are fixture setup; only the columns that bound a life matter here.
        sqlx::query(
            "CREATE TEMP TABLE game_character_death_receipts(
               death_occurrence_id uuid, character_id uuid,
               committed_character_revision numeric, committed_at bigint) ON COMMIT DROP",
        )
        .execute(&mut *tx)
        .await?;
        let receipt = "INSERT INTO pg_temp.game_character_death_receipts
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,
                    floor(extract(epoch FROM clock_timestamp())*1000)::bigint+$4)";
        let previous = id(100);
        let current = id(101);
        for (occurrence, revision, offset) in [(previous, 2_i32, 1_000_i64), (current, 3, 2_000)] {
            sqlx::query(receipt)
                .bind(occurrence.as_slice())
                .bind(facts.target.as_slice())
                .bind(revision)
                .bind(offset)
                .execute(&mut *tx)
                .await?;
        }
        for (contributors, previous_life, expected) in [
            (&damaging, true, 0_i64),
            (&assisting, false, 0),
            (&damaging, false, 1),
        ] {
            if !previous_life {
                sqlx::query(
                    "DELETE FROM pg_temp.game_character_death_receipts
                     WHERE death_occurrence_id=encode($1,'hex')::uuid",
                )
                .bind(previous.as_slice())
                .execute(&mut *tx)
                .await?;
            }
            super::super::guild_war::attribute_guild_war_frag_in_transaction(
                &mut tx,
                victim,
                world,
                &current,
                contributors,
            )
            .await?;
            let found: i64 = sqlx::query_scalar("SELECT count(*) FROM game_guild_war_frags")
                .fetch_one(&mut *tx)
                .await?;
            assert_eq!(found, expected, "previous life {previous_life}");
        }
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn active_war_lookup_excludes_expired_and_frag_complete_wars() -> TestResult {
    run("pvp_war_terms", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        seed_war(&mut tx).await?;
        for (ends_at, declaring, opposing, active) in [
            (9_999_999_999_999_i64, 0, 0, true),
            (2, 0, 0, false),
            (9_999_999_999_999, 10, 0, false),
            (9_999_999_999_999, 0, 10, false),
        ] {
            sqlx::query(
                "UPDATE game_guild_wars SET ends_at=$1,declaring_frags=$2,opposing_frags=$3",
            )
            .bind(ends_at)
            .bind(declaring)
            .bind(opposing)
            .execute(&mut *tx)
            .await?;
            assert_eq!(
                war_between_in_transaction(&mut tx, &id(CHARACTER), &id(61)).await?,
                active,
                "war terms: ends_at={ends_at}, frags={declaring}:{opposing}"
            );
        }
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn active_war_harm_does_not_assign_white_skull_or_unjustified_receipt() -> TestResult {
    run("pvp_war_harm", async |h| {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        seed_war(&mut tx).await?;
        sqlx::query("SET LOCAL session_replication_role=origin")
            .execute(&mut *tx)
            .await?;
        let (_permit, authority) = authority(&mut tx, h, 900).await?;
        let mut facts = facts()?;
        facts.relation.war_between = true;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        record_live_pvp_harm_in_transaction(&mut tx, &authority, &facts, 0, [3; 32], 10)
            .await
            .map_err(debug)?;
        let unjustified: bool = sqlx::query_scalar(
            "SELECT unjustified FROM game_character_pvp_harm WHERE attacker=encode($1,'hex')::uuid",
        )
        .bind(facts.attacker.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        assert!(
            !unjustified,
            "war opponents are justified even when unmarked"
        );
        let (white, forfeited): (bool, bool) = sqlx::query_as("SELECT white_skull_until IS NOT NULL,adventurer_forfeited FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid").bind(facts.attacker.as_slice()).fetch_one(&mut *tx).await?;
        assert!(!white);
        assert!(forfeited);
        let locked: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_pvp_state
             WHERE character_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
               AND pz_block_until>clock_timestamp()",
        )
        .bind(facts.attacker.as_slice())
        .bind(facts.target.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        assert_eq!(locked, 2, "war aggression blocks both players");
        let contributors = death_contributors_in_transaction(
            &mut tx,
            crate::domain::CharacterId::from_bytes(facts.target).map_err(debug)?,
            WorldPvpType::Open,
            1,
        )
        .await
        .map_err(debug)?;
        assert_eq!(contributors.len(), 1);
        assert!(!contributors[0].unjustified);
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn defensive_retaliation_preserves_original_aggressor() -> TestResult {
    run("pvp_retaliation", async |h| {
        let mut tx = h.pool.begin().await?;
        target(&mut tx).await?;
        let (_permit, authority) = authority(&mut tx, h, 901).await?;
        let mut facts = facts()?;
        facts.relation.target_aggressor_of_actor = true;
        facts.marked = true;
        sqlx::query("INSERT INTO game_character_pvp_aggression(attacker,target,until_at,scope_generation,attacker_placement,target_placement) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '70 seconds',1,$3,$4)")
            .bind(facts.target.as_slice()).bind(facts.attacker.as_slice()).bind(facts.target_placement.as_slice()).bind(facts.actor_placement.as_slice()).execute(&mut *tx).await?;
        for ordinal in [0, 1] {
            record_live_pvp_harm_in_transaction(&mut tx, &authority, &facts, ordinal, [4; 32], 10)
                .await
                .map_err(debug)?;
        }
        let reverse: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pvp_aggression WHERE attacker=encode($1,'hex')::uuid AND target=encode($2,'hex')::uuid)")
            .bind(facts.attacker.as_slice()).bind(facts.target.as_slice()).fetch_one(&mut *tx).await?;
        assert!(
            !reverse,
            "defending must not make the original aggressor a retaliator"
        );
        let originals: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_aggression")
                .fetch_one(&mut *tx)
                .await?;
        assert_eq!(originals, 1);
        let unjustified: bool =
            sqlx::query_scalar("SELECT bool_or(unjustified) FROM game_character_pvp_harm")
                .fetch_one(&mut *tx)
                .await?;
        assert!(!unjustified);
        tx.rollback().await?;
        Ok(())
    })
}

/// 41 casts at 61 and 31 while 61 hits 41 back and 31 hits 61. The cast names its high target
/// first. Locked hit by hit it would hold 41 and 61 and wait for 31, whose own hit waits for 61.
#[test]
fn players_who_hit_each_other_at_once_lock_their_pvp_rows_in_one_order() -> TestResult {
    use std::collections::BTreeSet;
    run("pvp_mutual_hits", async |h| {
        const LOW: u8 = 31;
        const { assert!(LOW < CHARACTER && CHARACTER < 61) };
        let world = id(WORLD);
        // Opened first: the check of the whole store refuses the bare roots added below.
        let seal = h.recovery.seal_current().map_err(debug)?;
        let recovery = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut setup = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *setup)
            .await?;
        target(&mut setup).await?;
        root(&mut setup, LOW, "Low Hero").await?;
        // The rows exist, so the two other hits need no lock on the admission relations.
        let everyone = BTreeSet::from([id(LOW), id(CHARACTER), id(61)]);
        lock_pvp_rows(&mut setup, &world, &everyone)
            .await
            .map_err(debug)?;
        setup.commit().await?;

        let mut third = h.pool.begin().await?;
        lock_pvp_rows(&mut third, &world, &BTreeSet::from([id(LOW)]))
            .await
            .map_err(debug)?;
        let cast = async {
            let mut tx = h.pool.begin().await?;
            let (_permit, authority) = authority_under(&mut tx, h, &recovery, 905).await?;
            let high = facts()?;
            let mut low = facts()?;
            low.target = id(LOW);
            let rows = lock_spell_harm_rows_in_transaction(&mut tx, &authority, &[&high, &low])
                .await
                .map_err(debug)?;
            for (ordinal, hit) in [&high, &low].into_iter().enumerate() {
                record_spell_harm_in_transaction(
                    &mut tx,
                    &authority,
                    &rows,
                    hit,
                    u16::try_from(ordinal)?,
                    [8; 32],
                    if ordinal == 0 { (10, false) } else { (0, true) },
                )
                .await
                .map_err(debug)?;
            }
            let victim = crate::domain::CharacterId::from_bytes(low.target).map_err(debug)?;
            let contributors =
                death_contributors_in_transaction(&mut tx, victim, WorldPvpType::Open, 1)
                    .await
                    .map_err(debug)?;
            assert_eq!(contributors.len(), 1);
            assert_eq!(
                contributors[0].kind,
                super::super::pvp_death_request::PvpContributorKind::Assist
            );
            let mut stranger = facts()?;
            stranger.target = id(62);
            assert!(
                record_spell_harm_in_transaction(
                    &mut tx,
                    &authority,
                    &rows,
                    &stranger,
                    2,
                    [8; 32],
                    (10, false),
                )
                .await
                .is_err(),
                "a hit outside the locked rows is refused"
            );
            let harmed: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
                .fetch_one(&mut *tx)
                .await?;
            tx.rollback().await?;
            Ok::<_, Box<dyn std::error::Error>>(harmed)
        };
        let others = async {
            tokio::time::timeout(std::time::Duration::from_secs(20), async {
                while !sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND NOT granted
                     AND database=(SELECT oid FROM pg_database WHERE datname=current_database()))",
                )
                .fetch_one(&h.pool)
                .await?
                {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await
            .map_err(|_| "the cast never waited for the low row")??;
            // The waiting cast holds neither row of the player who hits back.
            let mut answer = h.pool.begin().await?;
            sqlx::query("SET LOCAL lock_timeout='5s'")
                .execute(&mut *answer)
                .await?;
            lock_pvp_rows(
                &mut answer,
                &world,
                &BTreeSet::from([id(61), id(CHARACTER)]),
            )
            .await
            .map_err(debug)?;
            answer.commit().await?;
            lock_pvp_rows(&mut third, &world, &BTreeSet::from([id(61), id(LOW)]))
                .await
                .map_err(debug)?;
            third.commit().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (harmed, others) = tokio::join!(cast, others);
        // A failed cast is the cause when the others waited for it in vain.
        assert_eq!(harmed?, 2);
        others?;
        Ok(())
    })
}

#[test]
fn pvp_equipment_requires_the_same_target_session_and_connection() -> TestResult {
    let facts = facts()?;
    let mut fence = harness::item_fence()?;
    fence.character_id = crate::domain::CharacterId::from_bytes(facts.target).map_err(debug)?;
    fence.game_session_id = facts.target_session;
    fence.connection_generation = facts.target_connection;
    assert!(facts.matches_equipment_fence(&fence));
    let mut changed = fence;
    changed.character_id = crate::domain::CharacterId::from_bytes(facts.attacker).map_err(debug)?;
    assert!(!facts.matches_equipment_fence(&changed));
    changed = fence;
    changed.game_session_id = GameSessionId::decode(&id(74)).map_err(debug)?;
    assert!(!facts.matches_equipment_fence(&changed));
    changed = fence;
    changed.connection_generation =
        crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
    assert!(!facts.matches_equipment_fence(&changed));
    Ok(())
}
