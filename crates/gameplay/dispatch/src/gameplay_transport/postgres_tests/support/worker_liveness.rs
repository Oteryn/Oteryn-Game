use super::TestResult;
use std::time::Duration;

#[derive(Clone, Copy)]
pub(super) enum Item {
    Poison,
    Valid,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Disposition {
    Pending,
    Completed,
    Parked,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Observation {
    pub poison: Disposition,
    pub valid: Disposition,
    // An adapter must include rejections that occur before a durable attempt is recorded.
    pub poison_attempts: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Violations {
    pub valid_not_completed: bool,
    pub poison_not_parked: bool,
    pub poison_retried_after_parking: bool,
}

/// Drive the real owner. Setup and observation may use PostgreSQL, but ticks must
/// go through the production worker. Observe additional ticks even after both
/// expected dispositions have been reached.
pub(super) async fn exercise(
    ticks: usize,
    mut insert: impl AsyncFnMut(Item) -> TestResult,
    tick: impl AsyncFnMut() -> TestResult,
    observe: impl AsyncFnMut() -> TestResult<Observation>,
) -> TestResult<Violations> {
    insert(Item::Poison).await?;
    insert(Item::Valid).await?;
    observe_bounded(ticks, tick, observe).await
}

pub(super) async fn observe_bounded(
    ticks: usize,
    mut tick: impl AsyncFnMut() -> TestResult,
    mut observe: impl AsyncFnMut() -> TestResult<Observation>,
) -> TestResult<Violations> {
    assert!(ticks > 0);
    let mut observation = observe().await?;
    assert_eq!(observation.poison, Disposition::Pending);
    assert_eq!(observation.valid, Disposition::Pending);
    let mut poison_retried_after_parking = false;
    for _ in 0..ticks {
        tokio::time::timeout(Duration::from_secs(10), tick()).await??;
        let next = observe().await?;
        poison_retried_after_parking |= retried_after_parking(&observation, &next);
        observation = next;
    }
    let valid_not_completed = observation.valid != Disposition::Completed;
    let poison_not_parked = observation.poison != Disposition::Parked;

    for _ in 0..2 {
        tokio::time::timeout(Duration::from_secs(10), tick()).await??;
        let next = observe().await?;
        poison_retried_after_parking |= retried_after_parking(&observation, &next);
        observation = next;
    }

    Ok(Violations {
        valid_not_completed: valid_not_completed || observation.valid != Disposition::Completed,
        poison_not_parked,
        poison_retried_after_parking,
    })
}

fn retried_after_parking(previous: &Observation, next: &Observation) -> bool {
    previous.poison == Disposition::Parked
        && (next.poison != Disposition::Parked || next.poison_attempts != previous.poison_attempts)
}

pub(super) const ALLOWLIST: &str = include_str!("worker_liveness_allowlist.tsv");

impl Violations {
    pub(super) const NONE: Self = Self {
        valid_not_completed: false,
        poison_not_parked: false,
        poison_retried_after_parking: false,
    };
    pub(super) const POISON_PENDING: Self = Self {
        poison_not_parked: true,
        ..Self::NONE
    };
    pub(super) const BLOCKED: Self = Self {
        valid_not_completed: true,
        ..Self::POISON_PENDING
    };
}

/// Call from the corresponding routed case. A vanished or changed finding fails
/// the case even when the healthy behavior has improved.
pub(super) fn assert_allowlisted(id: &str, actual: Violations, expected: Violations) {
    let entry = ALLOWLIST
        .lines()
        .find(|row| row.split('\t').next() == Some(id));
    if let Some(entry) = entry {
        assert_ne!(
            actual,
            Violations::NONE,
            "remove resolved allowlist row {entry}"
        );
        assert_eq!(actual, expected, "allowlisted outcome changed for {entry}");
    } else {
        assert_eq!(actual, Violations::NONE, "{id}");
    }
}
