use super::*;

#[allow(
    dead_code,
    reason = "the caller is mounted on its assigned PostgreSQL shard"
)]
pub(in crate::gameplay_transport) async fn stalled_listener_releases_its_pool_slot(
    relay: &ChatRelay,
    database: &PgPool,
) -> Result<(), Box<dyn std::error::Error>> {
    let chat = ChatRuntime::default();
    let mut other_slots = Vec::new();
    for _ in 1..POOL_CONNECTIONS {
        other_slots.push(relay.pool.acquire().await?);
    }

    let mut blocker = database.begin().await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    sqlx::query("LOCK TABLE game_chat_relay_leases IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;

    let waiting = async || {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
             WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid)))",
        )
        .bind(blocker_pid)
        .fetch_one(database)
        .await
    };
    let blocked = async {
        while !waiting().await? {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok::<_, sqlx::Error>(())
    };
    let mut window = None;
    let mut reported = Instant::now();
    let mut listener = std::pin::pin!(relay.listen(&chat, &mut window, &mut reported, false));
    tokio::select! {
        _ = &mut listener => return Err("listener returned before its query was blocked".into()),
        blocked = tokio::time::timeout(TICK_TIMEOUT, blocked) => blocked??,
    }
    tokio::time::timeout(TICK_TIMEOUT, listener).await?;
    let replacement = relay.pool.acquire().await;
    let unblocked = tokio::time::timeout(TICK_TIMEOUT, async {
        while waiting().await? {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await;
    blocker.rollback().await?;
    let _replacement = replacement.map_err(|_| "timed-out listener pinned the last pool slot")?;
    unblocked
        .map_err(|_| "timed-out relay backend stayed blocked with the lease table locked")??;
    Ok(())
}
