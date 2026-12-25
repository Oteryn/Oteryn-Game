use super::{
    AdmittedSession, ComposedFreshAdmission, Harness, TestResult, wait_for_resume_barrier,
};
use std::{future::Future, pin::Pin};
use tokio::sync::Notify;

pub(super) async fn contend_resume_collision_runtime(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    house: &str,
    collision_busy: &Notify,
    mut resume: Pin<&mut impl Future<Output = TestResult<AdmittedSession>>>,
) -> TestResult {
    let mut blocker = h.pool.begin().await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(house)
        .execute(&mut *blocker)
        .await?;
    let waiting = async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&h.pool)
            .await?;
            if blocked {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        result = resume.as_mut() => return Err(format!(
            "resume ended before its post-commit collision read: {result:?}"
        ).into()),
        result = tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, waiting) => result??,
    }
    let runtime = owner
        .runtime
        .try_lock()
        .map_err(|_| "House SQL held the runtime")?;
    blocker.rollback().await?;
    wait_for_resume_barrier(resume, collision_busy).await?;
    drop(runtime);
    Ok(())
}
