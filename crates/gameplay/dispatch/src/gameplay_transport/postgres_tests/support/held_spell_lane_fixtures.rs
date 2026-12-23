use super::TestResult;
use crate::gameplay_transport::ComposedFreshAdmission;
use std::time::Duration;

/// Another writer which keeps the Channel spell lane, on its own task.
pub(super) struct HeldSpellLane {
    release: tokio::sync::oneshot::Sender<()>,
    writer: tokio::task::JoinHandle<()>,
}

impl HeldSpellLane {
    pub(super) async fn take(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<Self> {
        let lane = owner.spell_lane.clone();
        let (held, holds) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let writer = tokio::spawn(async move {
            if let Ok(permit) = lane.acquire().await {
                let _ = held.send(());
                let _ = released.await;
                drop(permit);
            }
        });
        tokio::time::timeout(Duration::from_secs(5), holds)
            .await?
            .map_err(|_| "the spell lane holds an unresolved attempt")?;
        Ok(Self { release, writer })
    }

    /// Runs `cast` as a command whose holder deadline passes while the lane is held.
    pub(super) async fn past_deadline<F: Future>(&self, cast: F) -> TestResult<F::Output> {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
        Ok(tokio::time::timeout(
            Duration::from_secs(10),
            crate::durability::with_holder_deadline(deadline, cast),
        )
        .await?)
    }

    pub(super) async fn release(self) -> TestResult {
        let _ = self.release.send(());
        Ok(self.writer.await?)
    }
}
