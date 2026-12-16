//! Staff renames use the existing Guild revision, name index and outbox.
use crate::bestiary_postgres_harness::{
    self as fixture, CHARACTER, Harness, TestResult, WORLD, id,
};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::guild_chat_fixture::{historical_character, initial_guild_on_connection};
use serde_json::Value;
use sqlx::{Acquire, PgConnection};

const GUILD: u8 = 71;
const OTHER_GUILD: u8 = 72;
const OPERATION: u8 = 73;
const OLD_NAME: &str = "Guild of Oaks";
const NEW_NAME: &str = "Guild of Pines";
const TAKEN_NAME: &str = "Guild of Elms";

#[test]
fn adm_g12_guild_rename_updates_the_native_name_registry_and_outbox() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = Harness::create(admin, "adm_g12_guild", true).await?;
                    let result = exercise(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "Guild moderation PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    let other = CharacterId::from_bytes(id(76)).map_err(fixture::debug)?;
    historical_character(&harness.pool, 76, other, id(77), id(WORLD), "Other Founder").await?;
    let mut db = harness.pool.acquire().await?;
    let mut seed = db.begin().await?;
    // Seed the historical roster only. All rename writes run under native guards.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    initial_guild_on_connection(
        &mut seed,
        GuildId::from_bytes(id(GUILD)).map_err(fixture::debug)?,
        id(WORLD),
        OLD_NAME,
        CharacterId::from_bytes(id(CHARACTER)).map_err(fixture::debug)?,
        id(40),
    )
    .await?;
    initial_guild_on_connection(
        &mut seed,
        GuildId::from_bytes(id(OTHER_GUILD)).map_err(fixture::debug)?,
        id(WORLD),
        TAKEN_NAME,
        other,
        id(77),
    )
    .await?;
    seed.commit().await?;

    let granted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM unnest(ARRAY[
             'public','oteryn_game_runtime','oteryn_game_control','oteryn_game_admin_agent'
         ]) role_name WHERE has_function_privilege(role_name,
             'game_guild_staff_rename(uuid,uuid,uuid,bytea,numeric,text,timestamptz,boolean)','EXECUTE'))",
    )
    .fetch_one(&mut *db)
    .await?;
    assert!(!granted);

    let preview = rename(
        &mut db,
        &Rename {
            operation: 74,
            dry_run: true,
            ..Rename::default()
        },
    )
    .await?;
    assert_eq!(preview["previous_name"], OLD_NAME);
    assert_eq!(preview["name"], NEW_NAME);
    assert_eq!(preview["previous_revision"], "1");
    assert_eq!(preview["revision"], "2");
    assert_eq!(snapshot(&mut db).await?, (OLD_NAME.into(), "1".into(), 0));

    for (request, code) in [
        (
            Rename {
                name: TAKEN_NAME,
                ..Rename::default()
            },
            "OG904",
        ),
        (
            Rename {
                name: "",
                ..Rename::default()
            },
            "22023",
        ),
        (
            Rename {
                world: WORLD + 1,
                ..Rename::default()
            },
            "OG901",
        ),
        (
            Rename {
                budget: "-1 second",
                ..Rename::default()
            },
            "OG902",
        ),
        (
            Rename {
                revision: 2,
                ..Rename::default()
            },
            "OG905",
        ),
    ] {
        assert_sqlstate(rename(&mut db, &request).await, code)?;
    }

    let mut attempt = db.begin().await?;
    assert_eq!(rename(&mut attempt, &Rename::default()).await?, preview);
    attempt.rollback().await?;
    assert_eq!(snapshot(&mut db).await?, (OLD_NAME.into(), "1".into(), 0));

    assert_eq!(rename(&mut db, &Rename::default()).await?, preview);
    let replay = Rename {
        budget: "-1 second",
        ..Rename::default()
    };
    assert_eq!(rename(&mut db, &replay).await?, preview);
    assert_sqlstate(
        rename(
            &mut db,
            &Rename {
                binding: 2,
                ..Rename::default()
            },
        )
        .await,
        "OG903",
    )?;
    assert_eq!(snapshot(&mut db).await?, (NEW_NAME.into(), "2".into(), 1));

    let event: Value = sqlx::query_scalar(
        "SELECT convert_from(payload,'UTF8')::jsonb FROM game_guild_event_outbox
         WHERE event_id=encode($1,'hex')::uuid AND staff_rename_id=event_id AND occurrence IS NULL",
    )
    .bind(id(OPERATION).as_slice())
    .fetch_one(&mut *db)
    .await?;
    assert_eq!(event["source"], "ADMIN");
    assert_eq!(event["action"], "rename");
    assert_eq!(event["previous_name"], OLD_NAME);
    assert_eq!(event["name"], NEW_NAME);
    eprintln!("ADM_G12_GUILD_RENAME_PG_EXECUTED");
    Ok(())
}

struct Rename {
    world: u8,
    operation: u8,
    binding: u8,
    revision: u8,
    name: &'static str,
    budget: &'static str,
    dry_run: bool,
}

impl Default for Rename {
    fn default() -> Self {
        Self {
            world: WORLD,
            operation: OPERATION,
            binding: 1,
            revision: 1,
            name: NEW_NAME,
            budget: "1 minute",
            dry_run: false,
        }
    }
}

async fn rename(db: &mut PgConnection, request: &Rename) -> Result<Value, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_guild_staff_rename(encode($1,'hex')::uuid,encode($2,'hex')::uuid,
            encode($3,'hex')::uuid,$4,$5::text::numeric,$6,clock_timestamp()+$7::text::interval,$8)",
    )
    .bind(id(request.world).as_slice())
    .bind(id(GUILD).as_slice())
    .bind(id(request.operation).as_slice())
    .bind([request.binding; 32].as_slice())
    .bind(request.revision.to_string())
    .bind(request.name)
    .bind(request.budget)
    .bind(request.dry_run)
    .fetch_one(db)
    .await
}

async fn snapshot(db: &mut PgConnection) -> Result<(String, String, i64), sqlx::Error> {
    sqlx::query_as(
        "SELECT name,revision::text,(SELECT count(*) FROM game_guild_staff_renames r WHERE r.guild_id=g.guild_id)
         FROM game_guilds g WHERE guild_id=encode($1,'hex')::uuid",
    )
    .bind(id(GUILD).as_slice())
    .fetch_one(db)
    .await
}

fn assert_sqlstate(result: Result<Value, sqlx::Error>, expected: &str) -> TestResult {
    match result {
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some(expected) => Ok(()),
        other => Err(format!("expected {expected}, received {other:?}").into()),
    }
}
