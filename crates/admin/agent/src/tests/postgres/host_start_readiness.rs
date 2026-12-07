use super::*;
use uuid::Uuid;

#[test]
fn postgres_host_lifecycle_distinguishes_unused_launch_and_unready_registration()
-> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(host_readiness)
}

async fn host_readiness(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let world = Uuid::now_v7();
    let channel = Uuid::now_v7();
    let node = Uuid::now_v7();
    let launch = format!("host-test-{node}");
    let secret = [17u8; 32];
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO public.game_node_bootstrap_authorizations(authorization_digest, launch_binding, issued_at)
         VALUES (sha256($1), $2, 0)",
    )
    .bind(secret.as_slice())
    .bind(&launch)
    .execute(&mut *tx)
    .await?;

    tx.execute("SET LOCAL ROLE oteryn_game_admin_read").await?;
    let statement = "SELECT authorization_available, node_id, publication_revision
                     FROM admin_read.host_start_readiness($1, $2, $3)";
    let lookup = |binding| {
        sqlx::query_as::<_, (bool, Option<Uuid>, Option<String>)>(statement)
            .bind(binding)
            .bind(world)
            .bind(channel)
    };
    assert_eq!(
        lookup(launch.as_str()).fetch_optional(&mut *tx).await?,
        Some((true, None, None))
    );
    assert_eq!(
        lookup("foreign-launch").fetch_optional(&mut *tx).await?,
        None
    );

    tx.execute("RESET ROLE").await?;
    sqlx::query("SELECT public.game_node_register($1, $2, $3)")
        .bind(secret.as_slice())
        .bind(&launch)
        .bind(node)
        .execute(&mut *tx)
        .await?;
    tx.execute("SET LOCAL ROLE oteryn_game_admin_read").await?;
    assert_eq!(
        lookup(launch.as_str()).fetch_optional(&mut *tx).await?,
        Some((false, Some(node), None))
    );
    tx.execute("RESET ROLE").await?;
    let revoked_secret = [31u8; 32];
    let revoked_launch = format!("revoked-{node}");
    sqlx::query(
        "INSERT INTO public.game_node_bootstrap_authorizations(authorization_digest, launch_binding, issued_at)
         VALUES (sha256($1), $2, 0)",
    )
    .bind(revoked_secret.as_slice())
    .bind(&revoked_launch)
    .execute(&mut *tx)
    .await?;
    sqlx::query("SELECT public.game_node_revoke_bootstrap_authorization($1)")
        .bind(revoked_secret.as_slice())
        .execute(&mut *tx)
        .await?;
    tx.execute("SET LOCAL ROLE oteryn_game_admin_read").await?;
    assert_eq!(
        lookup(revoked_launch.as_str())
            .fetch_optional(&mut *tx)
            .await?,
        Some((false, None, None))
    );
    tx.rollback().await?;
    Ok(())
}
