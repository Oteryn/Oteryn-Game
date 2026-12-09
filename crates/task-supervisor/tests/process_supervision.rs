use oteryn_task_supervisor::{spawn_lifecycle_supervised, spawn_supervised_with_heartbeat};
use std::time::Duration;
use tokio::runtime::Builder;
use tokio::sync::oneshot;

#[test]
fn the_process_watchdog_reports_missing_heartbeats_while_tasks_keep_their_outputs()
-> Result<(), Box<dyn std::error::Error>> {
    let runtime = Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?;
    let lines = oteryn_error_codes::capture(|| {
        runtime.block_on(async {
            let (release_lifecycle, lifecycle_released) = oneshot::channel();
            let (release_heartbeat, heartbeat_released) = oneshot::channel();

            let lifecycle = spawn_lifecycle_supervised("lifecycle", None, async {
                lifecycle_released.await.map(|()| Err::<u8, _>("refused"))
            });
            let heartbeat =
                spawn_supervised_with_heartbeat("heartbeat", None, |heartbeat| async move {
                    heartbeat.beat();
                    heartbeat_released.await.map(|()| 23)
                });

            // Drive past the 30-second stall threshold and the following watchdog tick.
            for _ in 0..8 {
                tokio::task::yield_now().await;
                tokio::time::advance(Duration::from_secs(5)).await;
            }
            tokio::task::yield_now().await;

            assert_eq!(release_lifecycle.send(()), Ok(()));
            assert_eq!(release_heartbeat.send(()), Ok(()));
            assert!(matches!(lifecycle.await, Ok(Ok(Err("refused")))));
            assert!(matches!(heartbeat.await, Ok(Ok(23))));
        });
    });

    let stalls: Vec<_> = lines
        .iter()
        .filter(|line| line.contains("event=task_stalled"))
        .collect();
    assert_eq!(stalls.len(), 1, "{lines:?}");
    assert!(stalls[0].contains("name=heartbeat "), "{stalls:?}");
    Ok(())
}
