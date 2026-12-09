use std::time::Duration;

pub(super) async fn with_frozen_push_clock<T>(exercise: impl std::future::Future<Output = T>) -> T {
    let (release, receiver) = std::sync::mpsc::channel::<()>();
    let worker = tokio::task::spawn_blocking(move || {
        let _ = receiver.recv_timeout(Duration::from_secs(30));
    });
    tokio::time::pause();
    let outcome = exercise.await;
    tokio::time::resume();
    drop(release);
    let _ = worker.await;
    outcome
}
