//! `admin_read.world_revisions` (migration 5241) reads what the runtime publisher encoded.
use crate::bestiary_postgres_harness::{
    Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};

type Revisions = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

#[test]
fn adm_world_revisions_come_from_the_runtime_publication() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let h = Harness::create(admin, "adm_world_revisions", false)
                    .await
                    .map_err(debug)?;
                let result = case(&h).await.map_err(debug);
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "World revisions case panicked")?
        .map_err(Into::into)
}

async fn case(h: &Harness) -> TestResult {
    let policy = h.readiness_world_policy_revision().await?;
    let published: Revisions = sqlx::query_as(
        "SELECT ruleset_revision, content_revision, map_revision, policy_revision
           FROM admin_read.world_revisions WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(id(WORLD).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let text = |value: &str| Some(value.to_owned());
    assert_eq!(
        published,
        (
            text("ruleset-1"),
            text("content-1"),
            text("map-1"),
            Some(policy)
        )
    );
    Ok(())
}
