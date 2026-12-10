//! The existing composed-scenario thread, extracted for other real-dispatch scenarios.
use super::TestResult;

// Composed scenarios that exhaust the default debug stack opt in at their fixture.
pub(crate) const LARGE_STACK_BYTES: usize = 256 << 20;

pub(crate) fn run(
    name: &str,
    scenario: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    run_with_stack(name, 64 << 20, scenario)
}

pub(crate) fn run_with_stack(
    name: &str,
    stack_bytes: usize,
    scenario: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(stack_bytes)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "composed PostgreSQL scenario thread panicked")?
        .map_err(Into::into)
}

/// Construct and poll the complete PostgreSQL future on the scenario stack.
pub(crate) fn run_async<F>(body: F) -> TestResult
where
    F: AsyncFnOnce(String) -> TestResult + Send + 'static,
{
    run("composed-postgres", move || {
        super::super::fixture::run(body)
    })
}

/// Run fixture cleanup after success, an error, or an assertion panic.
pub(in crate::gameplay_transport) async fn with_fixture(
    harness: super::super::fixture::Harness,
    exercise: impl AsyncFnOnce(&super::super::fixture::Harness) -> TestResult,
) -> TestResult {
    use std::future::{Future, poll_fn};
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
    use std::task::Poll;

    let result = {
        let mut work = Box::pin(exercise(&harness));
        poll_fn(
            |cx| match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(cx))) {
                Ok(poll) => poll.map(Ok),
                Err(panic) => Poll::Ready(Err(panic)),
            },
        )
        .await
    };
    let cleanup = harness.cleanup().await;
    match result {
        Ok(result) => result.and(cleanup),
        // The assertion panic is the primary failure; a cleanup error after it
        // is dropped so the original panic payload reaches the test runner.
        Err(panic) => {
            drop(cleanup);
            resume_unwind(panic)
        }
    }
}
