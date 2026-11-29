use crate::domain::guild::{GuildId, GuildName};
use crate::durability::guild::{GuildCommand, GuildFoundRequest, GuildOutcome, GuildResult};
use crate::durability::guild_audit::GuildJobAuditProposal;
use crate::durability::guild_chat_fixture;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use crate::item_transfer_postgres_cases::{
    Harness, TestResult, WORLD, configured_admin, debug, fence, id, runtime,
};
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
