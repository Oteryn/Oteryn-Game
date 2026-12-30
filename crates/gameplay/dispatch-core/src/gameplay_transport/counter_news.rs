//! Each Channel follows the committed World cycle, including transitions
//! triggered by a different Channel or by a mission instead of a kill.
use super::{AdmissionOwners, world_respawns::stopping_first};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_world_change::counter::CounterKind;
use std::{num::NonZeroU64, sync::LazyLock, time::Duration};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CycleNews {
    kind: CounterKind,
    poll_ms: NonZeroU64,
    /// One message per stage, starting with the return to the first stage.
    phases: Vec<String>,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded World news is a build defect"
)]
static NEWS: LazyLock<CycleNews> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/world-changes/counter-news.json"
    ))
    .expect("invalid World counter news")
});

#[derive(Default)]
pub struct KnownCycle(Option<(u64, usize)>);

impl AdmissionOwners<'_, '_, '_> {
    pub async fn run_counter_news(&self, shutdown: &CancellationToken) {
        let mut known = KnownCycle::default();
        let mut timer = tokio::time::interval(Duration::from_millis(NEWS.poll_ms.get()));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while stopping_first(timer.tick(), shutdown).await.is_some() {
            if stopping_first(self.observe_counter_news(&mut known), shutdown)
                .await
                .is_none()
            {
                return;
            }
        }
    }

    pub async fn observe_counter_news(&self, known: &mut KnownCycle) {
        let Ok(Some(day)) = self
            .root
            .world_changes(self.world_id, self.reset_epoch)
            .await
        else {
            return;
        };
        if !day.counter_enabled(NEWS.kind) {
            return;
        }
        let index = NEWS.kind.index();
        let stage = usize::from(day.counter_stages[index]);
        let size = NEWS.phases.len();
        if !(1..=size).contains(&stage) {
            return;
        }
        let current = (day.counter_generations[index], stage - 1);
        // The first observation is a baseline. A reset increments the credit
        // generation, so two transitions between reads still arrive in order.
        let cursor = known.0.get_or_insert(current);
        if current <= *cursor {
            return;
        }
        // Bound catch-up after an outage to the most recent cycle.
        if current.0 - cursor.0 > 1 || (current.0 > cursor.0 && current.1 > cursor.1) {
            *cursor = (current.0 - 1, current.1);
        }
        while *cursor != current {
            let next = (cursor.1 + 1) % size;
            if self
                .states
                .server_messages
                .advance_everyone(NEWS.phases[next].clone())
                .is_err()
            {
                return;
            }
            *cursor = (cursor.0 + u64::from(next == 0), next);
        }
    }
}
