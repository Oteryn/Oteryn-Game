//! GUILD-WAR-1 migration qualification mounted with the dispatch PostgreSQL suite.
#[test]
fn guild_war_schema_is_embedded_for_dispatch() {
    let migration =
        include_str!("../../../../../../apps/game-server/migrations/0232_guild_wars.sql");
    assert!(migration.contains("CREATE TABLE game_guild_wars"));
    assert!(migration.contains("game_guild_war_commands"));
    assert!(migration.contains("CREATE TABLE game_guild_war_frags"));
    assert!(migration.contains("death_occurrence_id UUID PRIMARY KEY"));
}

#[test]
fn guild_war_frag_and_end_writes_are_mounted_with_dispatch() {
    let writer = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../durability/src/durability/guild_war.rs"
    ));
    assert!(writer.contains("attribute_guild_war_frag_in_transaction"));
    assert!(writer.contains("ON CONFLICT(death_occurrence_id) DO NOTHING"));
    assert!(writer.contains("guild_war_end(limit"));
}

use super::fixture::{Harness, debug, fence, run};
use super::{TestResult, guild_war_fixtures::threaded_scenario};

#[test]
fn guild_war_finisher_checks_due_wars_before_paging() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| finisher_paging_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild war finisher paging panicked")??;
    Ok(())
}

fn finisher_paging_scenario() -> TestResult {
    run(|admin| async move {
        use oteryn_gameplay_social_rules::guild::{GUILD_WAR_MIN_DAYS, GUILD_WAR_MIN_FRAGS};

        // Fill the existing finisher page (GUILD_WAR_PASS_MAX) before the due row.
        const PAGE_SIZE: i64 = 100;
        let h = Harness::create(admin, "guild_war_finisher_paging", true).await?;
        let world = fence(1)?.runtime_scope.world_id();
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        // Seed the historical roster prefix, then exercise the installed war guards.
        sqlx::query(
            "INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
             SELECT ('00000000-0000-7000-8000-'||lpad(to_hex(n),12,'0'))::uuid,
                    encode($1,'hex')::uuid, 'Paging Guild '||translate(n::text,'0123456789','abcdefghij'),
                    2,1,1,1
             FROM generate_series(0::bigint,$2::bigint+1) AS series(n)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(PAGE_SIZE)
        .execute(&mut *seed)
        .await?;
        seed.commit().await?;
        // The final UUID belongs to the expired war. Each earlier war has a distinct pair.
        let due: String = sqlx::query_scalar(
            "WITH clock AS (SELECT floor(extract(epoch FROM transaction_timestamp())*1000)::bigint AS now),
              inserted AS (
                INSERT INTO game_guild_wars(war_id,world_id,declaring_guild,opposing_guild,
                                           state,frag_limit,duration_days,declared_at,started_at,ends_at)
                SELECT guild_id,world_id,'00000000-0000-7000-8000-000000000000',guild_id,
                       2,$2,$3::integer,now,now,now + CASE WHEN name='Paging Guild '||translate(($4::bigint+1)::text,'0123456789','abcdefghij')
                                                 THEN 0 ELSE $3::bigint*86400000 END
                FROM game_guilds CROSS JOIN clock
                WHERE world_id=encode($1,'hex')::uuid AND guild_id<>'00000000-0000-7000-8000-000000000000'
                RETURNING war_id,ends_at
              )
              SELECT war_id::text FROM inserted CROSS JOIN clock WHERE ends_at=now",
        )
        .bind(world.as_bytes().as_slice())
        .bind(i32::from(GUILD_WAR_MIN_FRAGS))
        .bind(i32::from(GUILD_WAR_MIN_DAYS))
        .bind(PAGE_SIZE)
        .fetch_one(&h.pool)
        .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let ended = h
            .root
            .finish_due_guild_wars(&authority, &h.node, world)
            .await
            .map_err(debug)?;
        let outcome: (i16, Option<i16>) =
            sqlx::query_as("SELECT state,ended_reason FROM game_guild_wars WHERE war_id=$1::uuid")
                .bind(&due)
                .fetch_one(&h.pool)
                .await?;
        let notices: (i64, i64) = sqlx::query_as(
            "SELECT count(DISTINCT guild_id), count(*) FILTER (WHERE message LIKE '%ended in a draw. Final score: 0-0.') FROM game_guild_war_notices WHERE war_id=$1::uuid",
        ).bind(&due).fetch_one(&h.pool).await?;
        assert_eq!(notices, (2, 2));
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        assert_eq!(
            ended, 1,
            "the due war after the first page must finish in one pass"
        );
        assert_eq!(outcome, (3, Some(2)));
        Ok(())
    })
}

#[test]
fn guild_war_finisher_continues_past_a_failing_war() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| finisher_failing_war_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild war finisher failure panicked")??;
    Ok(())
}

fn finisher_failing_war_scenario() -> TestResult {
    run(|admin| async move {
        use oteryn_gameplay_social_rules::guild::{GUILD_WAR_MIN_DAYS, GUILD_WAR_MIN_FRAGS};

        let h = Harness::create(admin, "guild_war_finisher_failing", true).await?;
        let world = fence(1)?.runtime_scope.world_id();
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        sqlx::query(
            "INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
             SELECT ('00000000-0000-7000-8000-00000000000'||n)::uuid, encode($1,'hex')::uuid,
                    'Failing Guild '||translate(n::text,'012','abc'), 2,1,1,1
             FROM generate_series(0,2) AS series(n)",
        )
        .bind(world.as_bytes().as_slice())
        .execute(&mut *seed)
        .await?;
        seed.commit().await?;
        // Two due wars of one Guild; each war id is the id of its opposing Guild.
        sqlx::query(
            "INSERT INTO game_guild_wars(war_id,world_id,declaring_guild,opposing_guild,
                                         state,frag_limit,duration_days,declared_at,started_at,ends_at)
             SELECT guild_id,world_id,'00000000-0000-7000-8000-000000000000',guild_id,2,$2,$3,1,1,1
             FROM game_guilds
             WHERE world_id=encode($1,'hex')::uuid AND guild_id<>'00000000-0000-7000-8000-000000000000'",
        )
        .bind(world.as_bytes().as_slice())
        .bind(i32::from(GUILD_WAR_MIN_FRAGS))
        .bind(i32::from(GUILD_WAR_MIN_DAYS))
        .execute(&h.pool)
        .await?;
        sqlx::raw_sql(
            "CREATE FUNCTION guild_test_refuse_war() RETURNS trigger LANGUAGE plpgsql AS $$BEGIN
               IF NEW.war_id='00000000-0000-7000-8000-000000000001' THEN
                 RAISE EXCEPTION 'fixture failure' USING ERRCODE='23514';
               END IF;
               RETURN NEW;
             END$$;
             CREATE TRIGGER aaa_guild_test_refuse_war BEFORE UPDATE ON game_guild_wars
               FOR EACH ROW EXECUTE FUNCTION guild_test_refuse_war()",
        )
        .execute(&h.pool)
        .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let failed = h
            .root
            .finish_due_guild_wars(&authority, &h.node, world)
            .await;
        assert!(failed.is_err(), "the pass must report the failed war");
        let states = "SELECT state FROM game_guild_wars ORDER BY war_id";
        let after_failure: Vec<i16> = sqlx::query_scalar(states).fetch_all(&h.pool).await?;
        assert_eq!(after_failure, [2, 3]);
        sqlx::raw_sql("DROP TRIGGER aaa_guild_test_refuse_war ON game_guild_wars")
            .execute(&h.pool)
            .await?;
        let ended = h
            .root
            .finish_due_guild_wars(&authority, &h.node, world)
            .await
            .map_err(debug)?;
        assert_eq!(ended, 1, "only the war that failed before is still due");
        let after_retry: Vec<i16> = sqlx::query_scalar(states).fetch_all(&h.pool).await?;
        assert_eq!(after_retry, [3, 3]);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn guild_war_postgres_real_dispatch_declare_accept_replay_and_frag_limit() -> TestResult {
    threaded_scenario(true, false)
}

#[test]
fn guild_war_postgres_real_dispatch_outside_kill_and_end_time() -> TestResult {
    threaded_scenario(false, false)
}
