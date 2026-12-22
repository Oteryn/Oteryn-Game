use crate::domain::CharacterId;
use crate::domain::guild::{GuildId, GuildName};
use crate::durability::guild::{
    GuildCommand, GuildError, GuildFoundRequest, GuildOutcome, GuildResult,
};
use crate::durability::guild_audit::GuildJobAuditProposal;
use crate::durability::guild_chat_fixture;
use crate::durability::{DurabilityError, SqlxFailureClass};
use crate::gameplay_transport::spell_premium_coordinator::{
    PremiumActivation, RegisteredPremiumClock, SpellPremiumCoordinator, clock_registration,
};
use crate::item_transfer_postgres_cases::{
    Harness, TestResult, WORLD, configured_admin, debug, fence, id, runtime,
};
use crate::node::guild_jobs::{GuildPremiumJob, run_premium_pass};
use crate::premium::{TrustedNow, client::{PremiumClientConfig, PremiumSnapshotClient}};
use crate::premium_test_producer::{Reply, TestPki, TestProducer, snapshot};
use oteryn_gameplay_social_rules::guild::VICE_DEFICIT_GRACE_MS;

#[test]
fn guild_premium_deficit_checkpoint_requires_overdue_active_guild() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .and_then(|rt| rt.block_on(check_premium_deficit(admin)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Premium deficit checkpoint test panicked")??;
    Ok(())
}

async fn check_premium_deficit(admin: String) -> TestResult {
    let h = Harness::create(admin, "guild_premium_deficit").await?;
    let result = async {
        found_guild(&h).await?;
        for (state, vice_age, premium_age, due) in [
            (2_i16, Some(VICE_DEFICIT_GRACE_MS + 1), None, false),
            (2, Some(0), Some(VICE_DEFICIT_GRACE_MS), false),
            (1, None, Some(VICE_DEFICIT_GRACE_MS + 1), false),
            (2, Some(0), Some(VICE_DEFICIT_GRACE_MS + 1), true),
        ] {
            let mut tx = h.pool.begin().await?;
            let now: i64 = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM transaction_timestamp())*1000)::bigint",
            )
            .fetch_one(&mut *tx)
            .await?;
            // Backdate the fixture while keeping the snapshot guard enabled. Fire it
            // immediately so re-enabling the mutation trigger has no pending row events.
            sqlx::raw_sql("SET CONSTRAINTS game_guilds_snapshot IMMEDIATE; \
                ALTER TABLE game_guilds DISABLE TRIGGER game_guild_row_mutation")
                .execute(&mut *tx).await?;
            sqlx::query("UPDATE game_guilds SET state=$1,vice_deficit_since=$2,premium_deficit_since=$3")
                .bind(state)
                .bind(vice_age.map(|age| now - age))
                .bind(premium_age.map(|age| now - age)).execute(&mut *tx).await?;
            sqlx::raw_sql("ALTER TABLE game_guilds ENABLE TRIGGER game_guild_row_mutation")
                .execute(&mut *tx).await?;
            let inserted = sqlx::query("INSERT INTO game_guild_job_checkpoints(guild_id,step,world_id,reason,previous_revision,revision,occurred_at) SELECT guild_id,1,world_id,4,revision,revision+1,$1 FROM game_guilds")
                .bind(now).execute(&mut *tx).await;
            if !due {
                assert_eq!(
                    inserted.as_ref().err().and_then(sqlx::Error::as_database_error).map(|e| e.message()),
                    Some("Guild job requires its due locked Guild and exact database time"),
                );
                tx.rollback().await?;
                continue;
            }
            assert_eq!(inserted?.rows_affected(), 1);
            let audit = GuildJobAuditProposal {
                version: 1,
                guild_id: id(1),
                world_id: id(WORLD),
                step: 1,
                reason: 4,
                previous_revision: 1,
                revision: 2,
                occurred_at_unix_ms: now,
            }.checked_bytes().ok_or("Premium checkpoint could not encode its audit")?;
            sqlx::query("UPDATE game_guilds SET state=3,revision=2").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_guild_job_event_outbox(guild_id,step,payload,payload_sha256) SELECT guild_id,step,$1,sha256($1) FROM game_guild_job_checkpoints")
                .bind(audit).execute(&mut *tx).await?;
            tx.commit().await?; // Verifies the deferred state and exact outbox payload together.
        }
        Ok(())
    }.await;
    h.cleanup().await?;
    result
}

async fn found_guild(h: &Harness) -> TestResult {
    let fence = fence()?;
    let guild_id = GuildId::from_bytes(id(1)).map_err(debug)?;
    let common = guild_chat_fixture::request(1, guild_id, fence, GuildCommand::Found)?;
    let request = GuildFoundRequest {
        identity: common.identity,
        command: common.command,
        guild_id,
        name: GuildName::parse("Premium Test Guild").map_err(debug)?,
    };
    let premium =
        SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone()));
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let GuildOutcome::Committed(receipt) = h
        .root
        .commit_guild_found(&authority, &h.node, fence, request, &premium)
        .await
        .map_err(debug)?
    else {
        return Err("expected a new Guild fixture".into());
    };
    assert_eq!(receipt.result, GuildResult::Ok);
    Ok(())
}

#[test]
fn guild_world_job_tracks_premium_deficit() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .and_then(|rt| rt.block_on(check_world_job(admin)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Premium World job test panicked")??;
    Ok(())
}

async fn check_world_job(admin: String) -> TestResult {
    let h = Harness::create(admin, "guild_premium_world_job").await?;
    let result = async {
        found_guild(&h).await?;
        for (n, name) in (91..=94).zip(["First Vice", "Second Vice", "Third Vice", "Fourth Vice"]) {
            let character = CharacterId::from_bytes(guild_chat_fixture::sid(n, 1))?;
            let account = guild_chat_fixture::sid(n, 2);
            guild_chat_fixture::historical_character(&h.pool, n, character, account, id(WORLD), name).await?;
            let guild = GuildId::from_bytes(id(1))?;
            let mut tx = h.pool.begin().await?;
            sqlx::raw_sql("ALTER TABLE game_guild_members DISABLE TRIGGER game_guild_member_mutation;
                ALTER TABLE game_account_guild_leadership DISABLE TRIGGER game_guild_leadership_mutation")
                .execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_guild_members VALUES($1::uuid,$2::uuid,2,'',1)")
                .bind(guild_chat_fixture::uuid(*character.as_bytes())).bind(guild_chat_fixture::uuid(*guild.as_bytes()))
                .execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_account_guild_leadership VALUES($1::uuid,$2::uuid,$3::uuid)")
                .bind(guild_chat_fixture::uuid(account)).bind(guild_chat_fixture::uuid(*guild.as_bytes()))
                .bind(guild_chat_fixture::uuid(*character.as_bytes())).execute(&mut *tx).await?;
            sqlx::raw_sql("SET CONSTRAINTS ALL IMMEDIATE;
                ALTER TABLE game_guild_members ENABLE TRIGGER game_guild_member_mutation;
                ALTER TABLE game_account_guild_leadership ENABLE TRIGGER game_guild_leadership_mutation")
                .execute(&mut *tx).await?;
            tx.commit().await?;
        }
        sqlx::raw_sql("BEGIN; SET CONSTRAINTS ALL IMMEDIATE;
            ALTER TABLE game_guilds DISABLE TRIGGER game_guild_row_mutation;
            UPDATE game_guilds SET state=2;
            ALTER TABLE game_guilds ENABLE TRIGGER game_guild_row_mutation; COMMIT")
            .execute(&h.pool).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = fence()?.runtime_scope.world_id();
        let pki = TestPki::new();
        let lapsed = guild_chat_fixture::uuid(guild_chat_fixture::sid(94, 2));
        let producer = TestProducer::start(&pki, |request| Reply::json(snapshot(request, 1, &[]))).await;
        let client = PremiumSnapshotClient::new(&PremiumClientConfig {
            origin: producer.origin.clone(),
            identity_pem: pki.client_identity_pem.into_bytes(),
            platform_ca_pem: pki.ca_pem.into_bytes(),
        })?;
        let mut job = GuildPremiumJob {
            gate: SpellPremiumCoordinator::new(Default::default(), None, None, Some(h.root.clone())),
            client: Some(client),
        };
        run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
        assert!(producer.requests().is_empty());
        assert_eq!(deficit(&h).await?, (None, None));

        job.gate = activated_gate(&h)?;
        run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
        assert!(deficit(&h).await?.0.is_some());
        assert_eq!(deficit(&h).await?.1, None);
        assert_eq!(producer.requests().len(), 5, "the pass pulls every offline leader and vice");

        for (version, expired) in [(2, true), (3, false), (4, true)] {
            let lapsed = lapsed.clone();
            producer.script(move |request| {
                let overrides = if expired && request.account_id == lapsed {
                    vec![("lifecycle_revision", version.into()),
                        ("entitlement_state", "EXPIRED".into()),
                        ("effective_until", "2026-09-30T11:00:00Z".into())]
                } else {
                    vec![("lifecycle_revision", version.into())]
                };
                Reply::json(snapshot(request, version, &overrides))
            });
            if version != 2 {
                // A fresh Current count can clear even an overdue deficit. The final
                // lapse starts a new deficit, so it must earn its own grace interval.
                next_observation(&h, (version == 3).then_some(VICE_DEFICIT_GRACE_MS + 1)).await?;
            } else {
                run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
                assert_eq!(producer.requests().len(), 5, "only one observation per database day");
                next_observation(&h, None).await?;
            }
            run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
            assert_eq!(deficit(&h).await?.1.is_some(), expired);
            assert_eq!(h.count("game_guild_job_checkpoints").await?, 0);
        }

        let since = deficit(&h).await?.1;
        next_observation(&h, None).await?;
        run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
        assert_eq!(deficit(&h).await?.1, since, "a continuing lapse retains its start");
        next_observation(&h, Some(VICE_DEFICIT_GRACE_MS + 1)).await?;
        run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
        run_premium_pass(&h.root, &authority, &h.node, world, &job).await.map_err(debug)?;
        let state: (i16, Option<i64>) = sqlx::query_as("SELECT state,vice_deficit_since FROM game_guilds")
            .fetch_one(&h.pool).await?;
        assert_eq!(state, (3, None));
        let (reason, payload): (i16, Vec<u8>) = sqlx::query_as(
            "SELECT c.reason,e.payload FROM game_guild_job_checkpoints c
             JOIN game_guild_job_event_outbox e USING(guild_id,step)",
        ).fetch_one(&h.pool).await?;
        let audit: GuildJobAuditProposal = serde_json::from_slice(&payload)?;
        assert_eq!((reason, audit.reason, audit.revision), (4, 4, 2));
        assert_eq!(audit.checked_bytes(), Some(payload));
        assert_eq!(h.count("game_guild_job_checkpoints").await?, 1);
        assert_eq!(h.count("game_guild_job_event_outbox").await?, 1);
        Ok(())
    }.await;
    h.cleanup().await?;
    result
}

struct Clock(TrustedNow);
impl clock_registration::Registered for Clock {}
impl RegisteredPremiumClock for Clock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        Some(self.0)
    }
}

fn activated_gate(h: &Harness) -> TestResult<SpellPremiumCoordinator> {
    let now = crate::premium::snapshot::rfc3339_utc_micros("2026-09-30T12:05:00Z")
        .ok_or("Premium fixture time")?;
    Ok(SpellPremiumCoordinator::new(
        Default::default(),
        Some(std::sync::Arc::new(Clock(
            TrustedNow::new(now, 1_000_000).ok_or("Premium clock")?,
        ))),
        Some(PremiumActivation {
            activation_id: "guild-deficit".into(),
            switch_over_us: now - 60_000_000,
        }),
        Some(h.root.clone()),
    ))
}

#[test]
fn guild_premium_pass_continues_past_a_failing_guild() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .and_then(|rt| rt.block_on(check_failing_guild(admin)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "failing Guild Premium test panicked")??;
    Ok(())
}

async fn check_failing_guild(admin: String) -> TestResult {
    let h = Harness::create(admin, "guild_premium_failing").await?;
    let result = async {
        guild_chat_fixture::prepare(&h.pool).await?;
        for (n, name) in [(91, "Failing Leader"), (92, "Second Leader")] {
            let leader = CharacterId::from_bytes(guild_chat_fixture::sid(n, 1))?;
            let account = guild_chat_fixture::sid(n, 2);
            let guild = GuildId::from_bytes(guild_chat_fixture::sid(n, 3))?;
            guild_chat_fixture::historical_character(&h.pool, n, leader, account, id(WORLD), name)
                .await?;
            guild_chat_fixture::initial_guild(&h.pool, guild, id(WORLD), name, leader, account)
                .await?;
        }
        sqlx::query(
            "UPDATE game_guilds SET premium_deficit_since=
                floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-$1",
        )
        .bind(VICE_DEFICIT_GRACE_MS + 1)
        .execute(&h.pool)
        .await?;
        guild_chat_fixture::guard(&h.pool).await?;
        // Candidates come in Guild order, so the first one is the one that cannot start.
        sqlx::raw_sql(
            "CREATE FUNCTION guild_test_refuse_start() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
               IF NEW.guild_id=(SELECT guild_id FROM game_guilds ORDER BY guild_id LIMIT 1) THEN
                 RAISE EXCEPTION 'fixture failure' USING ERRCODE='23514'; END IF;
               RETURN NEW; END $$;
             CREATE TRIGGER aaa_guild_test_refuse_start BEFORE INSERT ON game_guild_job_checkpoints
               FOR EACH ROW EXECUTE FUNCTION guild_test_refuse_start()",
        )
        .execute(&h.pool)
        .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = fence()?.runtime_scope.world_id();
        let job = GuildPremiumJob {
            gate: activated_gate(&h)?,
            client: None,
        };
        let states = "SELECT state FROM game_guilds ORDER BY guild_id";

        let failed = run_premium_pass(&h.root, &authority, &h.node, world, &job).await;
        assert!(
            matches!(
                failed,
                Err(GuildError::Unavailable(DurabilityError::Database(
                    SqlxFailureClass::Database(_)
                )))
            ),
            "the pass reports the failing Guild: {failed:?}"
        );
        let after: Vec<i16> = sqlx::query_scalar(states).fetch_all(&h.pool).await?;
        assert_eq!(after, [2, 3], "the due Guild behind the failing one disbands");
        assert_eq!(h.count("game_guild_job_checkpoints").await?, 1);

        // The failed Guild kept no observation, so the next pass retries it.
        sqlx::raw_sql("DROP TRIGGER aaa_guild_test_refuse_start ON game_guild_job_checkpoints")
            .execute(&h.pool)
            .await?;
        run_premium_pass(&h.root, &authority, &h.node, world, &job)
            .await
            .map_err(debug)?;
        let after: Vec<i16> = sqlx::query_scalar(states).fetch_all(&h.pool).await?;
        assert_eq!(after, [3, 3]);
        Ok(())
    }
    .await;
    h.cleanup().await?;
    result
}

async fn deficit(h: &Harness) -> TestResult<(Option<i64>, Option<i64>)> {
    Ok(sqlx::query_as("SELECT premium_checked_on,premium_deficit_since FROM game_guilds")
        .fetch_one(&h.pool).await?)
}

async fn next_observation(h: &Harness, age: Option<i64>) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::raw_sql("SET CONSTRAINTS game_guilds_snapshot IMMEDIATE;
        ALTER TABLE game_guilds DISABLE TRIGGER game_guild_row_mutation")
        .execute(&mut *tx).await?;
    sqlx::query("UPDATE game_guilds SET premium_checked_on=premium_checked_on-1,
        premium_deficit_since=coalesce(floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-$1,
                                      premium_deficit_since)")
        .bind(age).execute(&mut *tx).await?;
    sqlx::query("ALTER TABLE game_guilds ENABLE TRIGGER game_guild_row_mutation")
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
