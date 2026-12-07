use crate::bestiary_postgres_harness as fixture;
use sqlx::{PgConnection, PgPool};

const WORLD: &str = "01946e8e-0ad0-7a00-8000-000000000010";
const SECOND_WORLD: &str = "01946e8e-0ad0-7a00-8000-000000000011";
const CHANNELS: [&str; 2] = [
    "01946e8e-0ad0-7a00-8000-000000000020",
    "01946e8e-0ad0-7a00-8000-000000000021",
];
const OPERATION: &str = "01946e8e-0ad0-7a00-8000-000000000140";
const SECOND_OPERATION: &str = "01946e8e-0ad0-7a00-8000-000000000141";

#[test]
fn adm_g16_create_effect_is_closed_atomic_and_preserves_channel_identity() -> fixture::TestResult {
    run_case("adm_g16_create", exercise_creation)
}

#[test]
fn adm_g16_retire_effect_fences_a_stale_cut_and_prevents_reopening() -> fixture::TestResult {
    run_case("adm_g16_retire", exercise_retirement)
}

fn run_case(
    tag: &'static str,
    exercise: impl AsyncFnOnce(&PgPool) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name(tag.into())
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async move {
                    let harness = fixture::Harness::create(admin, tag, false).await?;
                    let result = exercise(&harness.pool).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "world lifecycle test thread failed")??;
    Ok(())
}

async fn create(
    conn: &mut PgConnection,
    world: &str,
    operation: &str,
    channels: &[&str],
) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_admin_world_create($1::text::uuid, $2::text::uuid,
         sha256(convert_to('registry topology revision 1', 'UTF8')),
         sha256(convert_to('newhaven content bundle', 'UTF8')),
         'ruleset-1', $3::text[]::uuid[])",
    )
    .bind(world)
    .bind(operation)
    .bind(channels)
    .fetch_one(conn)
    .await
}

async fn exercise_creation(pool: &PgPool) -> fixture::TestResult {
    let mut tx = pool.begin().await?;
    let revision = create(&mut tx, WORLD, OPERATION, &CHANNELS).await?;
    assert_eq!(revision.len(), 32);
    assert!(!visible(pool, WORLD).await?);

    let mut competing = pool.begin().await?;
    let conflict = create(&mut competing, WORLD, SECOND_OPERATION, &CHANNELS).await;
    assert!(conflict.is_err_and(|error| has_sqlstate(&error, "55P03")));
    competing.rollback().await?;

    tx.rollback().await?;
    assert!(!visible(pool, WORLD).await?);

    let mut tx = pool.begin().await?;
    assert_eq!(
        create(&mut tx, WORLD, OPERATION, &[CHANNELS[1], CHANNELS[0]]).await?,
        revision,
    );
    tx.commit().await?;

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *tx)
        .await?;
    let (state, ruleset, channels, stored_revision): (String, String, Vec<String>, Vec<u8>) =
        sqlx::query_as(
            "SELECT admission_state, ruleset_revision, channel_ids, effect_revision
             FROM admin_read.world_lifecycle WHERE world_id = $1::text::uuid",
        )
        .bind(WORLD)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(state, "closed");
    assert_eq!(ruleset, "ruleset-1");
    assert_eq!(channels, CHANNELS);
    assert_eq!(stored_revision, revision);

    let result = create(&mut tx, SECOND_WORLD, SECOND_OPERATION, &CHANNELS).await;
    assert!(result.is_err_and(|error| has_sqlstate(&error, "42501")));
    tx.rollback().await?;

    for (world, operation, channels, code) in [
        (WORLD, OPERATION, CHANNELS.as_slice(), "23505"),
        (SECOND_WORLD, SECOND_OPERATION, CHANNELS.as_slice(), "23505"),
        (
            SECOND_WORLD,
            SECOND_OPERATION,
            [SECOND_WORLD].as_slice(),
            "22023",
        ),
        (
            SECOND_WORLD,
            SECOND_OPERATION,
            [CHANNELS[0]; 2].as_slice(),
            "22023",
        ),
    ] {
        let mut tx = pool.begin().await?;
        let result = create(&mut tx, world, operation, channels).await;
        assert!(result.is_err_and(|error| has_sqlstate(&error, code)));
        tx.rollback().await?;
    }
    assert!(!visible(pool, SECOND_WORLD).await?);
    Ok(())
}

async fn visible(pool: &PgPool, world: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM admin_world_admission WHERE world_id = $1::text::uuid)
          OR EXISTS (SELECT FROM admin_read.world_lifecycle WHERE world_id = $1::text::uuid)",
    )
    .bind(world)
    .fetch_one(pool)
    .await
}

async fn cut(pool: &PgPool, world: &str) -> Result<Option<Vec<u8>>, sqlx::Error> {
    sqlx::query_scalar("SELECT game_admin_world_retirement_cut($1::text::uuid)")
        .bind(world)
        .fetch_one(pool)
        .await
}

async fn retire(conn: &mut PgConnection, cut: &[u8]) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_admin_world_retire($1::text::uuid, $2::text::uuid,
         sha256(convert_to('closed registry topology', 'UTF8')), $3,
         sha256(convert_to('newhaven retirement archive manifest', 'UTF8')))",
    )
    .bind(WORLD)
    .bind(SECOND_OPERATION)
    .bind(cut)
    .fetch_one(conn)
    .await
}

async fn exercise_retirement(pool: &PgPool) -> fixture::TestResult {
    let existing: String = sqlx::query_scalar("SELECT encode($1, 'hex')::uuid::text")
        .bind(fixture::id(fixture::WORLD).as_slice())
        .fetch_one(pool)
        .await?;
    sqlx::query(
        "INSERT INTO admin_world_admission(world_id, state, revision)
         VALUES ($1::text::uuid, 'closed', $2::text::uuid)",
    )
    .bind(&existing)
    .bind(OPERATION)
    .execute(pool)
    .await?;
    assert!(
        cut(pool, &existing).await?.is_none(),
        "live runtime owns a scope"
    );

    let mut conn = pool.acquire().await?;
    create(&mut conn, WORLD, OPERATION, &CHANNELS).await?;
    drop(conn);
    let original = cut(pool, WORLD)
        .await?
        .ok_or("missing initial retirement cut")?;
    sqlx::query(
        "UPDATE admin_world_admission SET state='open', revision=$2::text::uuid
         WHERE world_id=$1::text::uuid",
    )
    .bind(WORLD)
    .bind(SECOND_OPERATION)
    .execute(pool)
    .await?;
    assert!(cut(pool, WORLD).await?.is_none());
    sqlx::query(
        "UPDATE admin_world_admission SET state='closed',
         revision='01946e8e-0ad0-7a00-8000-000000000142' WHERE world_id=$1::text::uuid",
    )
    .bind(WORLD)
    .execute(pool)
    .await?;

    let mut conn = pool.acquire().await?;
    let stale = retire(&mut conn, &original).await;
    assert!(stale.is_err_and(|e| has_sqlstate(&e, "23514")));
    let current = cut(pool, WORLD)
        .await?
        .ok_or("missing current retirement cut")?;
    assert_ne!(current, original);

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_agent")
        .execute(&mut *tx)
        .await?;
    let unauthorized = retire(&mut tx, &current).await;
    assert!(unauthorized.is_err_and(|e| has_sqlstate(&e, "42501")));
    tx.rollback().await?;

    let mut tx = pool.begin().await?;
    let revision = retire(&mut tx, &current).await?;
    assert_eq!(cut(pool, WORLD).await?, Some(current.clone()));
    tx.rollback().await?;

    let mut tx = pool.begin().await?;
    assert_eq!(retire(&mut tx, &current).await?, revision);
    tx.commit().await?;
    assert!(cut(pool, WORLD).await?.is_none());

    let (archive_pinned, state, archived_revision): (bool, String, Vec<u8>) = sqlx::query_as(
        "SELECT archive_digest = sha256(convert_to('newhaven retirement archive manifest', 'UTF8')),
                admission_state, effect_revision
         FROM admin_read.world_lifecycle WHERE world_id = $1::text::uuid",
    )
    .bind(WORLD)
    .fetch_one(pool)
    .await?;
    assert!(archive_pinned);
    assert_eq!(state, "closed");
    assert_eq!(archived_revision, revision);

    let reopen =
        sqlx::query("UPDATE admin_world_admission SET state='open' WHERE world_id=$1::text::uuid")
            .bind(WORLD)
            .execute(pool)
            .await;
    assert!(reopen.is_err_and(|e| has_sqlstate(&e, "23514")));
    Ok(())
}

fn has_sqlstate(error: &sqlx::Error, code: &str) -> bool {
    error.as_database_error().and_then(|e| e.code()).as_deref() == Some(code)
}
