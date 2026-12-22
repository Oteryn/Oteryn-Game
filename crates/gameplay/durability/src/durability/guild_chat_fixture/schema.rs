use super::TestResult;
use sqlx::Executor;

/// Switch every Guild guard trigger of the migrated core tables. The guards themselves are
/// whatever the newest migrations installed; the fixture never owns a copy of them.
macro_rules! switch_guild_guards {
    ($from:literal, $to:literal) => {
        concat!(
            "DO $$ DECLARE t RECORD; BEGIN
 FOR t IN SELECT c.oid::regclass::text AS relation,g.tgname FROM pg_trigger g
   JOIN pg_class c ON c.oid=g.tgrelid JOIN pg_proc p ON p.oid=g.tgfoid
   WHERE NOT g.tgisinternal AND g.tgenabled='",
            $from,
            "' AND c.relnamespace=current_schema()::regnamespace
     AND starts_with(p.proname,'game_guild_') AND c.relname IN(
      'game_guilds','game_guild_members','game_guild_ranks','game_guild_invitations',
      'game_account_guild_leadership','game_guild_operations','game_guild_event_outbox',
      'game_guild_job_checkpoints','game_guild_job_event_outbox',
      'game_guild_disband_steps','game_guild_disband_step_events')
 LOOP EXECUTE format('ALTER TABLE %s ",
            $to,
            " TRIGGER %I',t.relation,t.tgname); END LOOP; END $$"
        )
    };
}

/// Turns the installed guards back on, also inside a caller-owned transaction.
pub const GUILD_GUARDS_ON: &str = switch_guild_guards!("D", "ENABLE");
const GUILD_GUARDS_OFF: &str = switch_guild_guards!("O", "DISABLE");

/// Open the migrated schema for historical seed rows. Call [`guard`] before the real commands.
pub async fn prepare(pool: &sqlx::PgPool) -> TestResult {
    let version: String = sqlx::query_scalar("SHOW server_version_num")
        .fetch_one(pool)
        .await?;
    assert_eq!(version, crate::CANONICAL_POSTGRES_SERVER_VERSION_NUM);
    eprintln!("GUILD-NATIVE-PG server_version_num={version}");
    pool.execute(GUILD_GUARDS_OFF).await?;
    Ok(())
}

pub async fn guard(pool: &sqlx::PgPool) -> TestResult {
    pool.execute(GUILD_GUARDS_ON).await?;
    Ok(())
}
