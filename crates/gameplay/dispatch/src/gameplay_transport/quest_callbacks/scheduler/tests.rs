use super::{QuestScheduler, add_event_deadline};
use std::time::Duration;
use tokio::time::{Instant, advance};

fn elapsed_us(origin: Instant) -> Result<u64, std::num::TryFromIntError> {
    origin.elapsed().as_micros().try_into()
}

#[tokio::test(start_paused = true)]
async fn quest_scheduler_fires_delayed_event() -> Result<(), Box<dyn std::error::Error>> {
    let origin = Instant::now();
    let mut scheduler = QuestScheduler::default();
    let late = add_event_deadline(elapsed_us(origin)?, 200).ok_or("deadline overflow")?;
    let early = add_event_deadline(elapsed_us(origin)?, 1).ok_or("deadline overflow")?;
    scheduler.enqueue(late, "late");
    scheduler.enqueue(early, "early");
    scheduler.enqueue(early, "equal deadline");

    let mut fired = Vec::new();
    let mut turn = |time| {
        scheduler.run_due(
            time,
            |_| true,
            |_, event| {
                fired.push(*event);
                None
            },
        );
        (fired.len(), scheduler.next_due_us())
    };
    advance(Duration::from_millis(99)).await;
    assert_eq!(turn(elapsed_us(origin)?), (0, Some(100_000)));

    advance(Duration::from_millis(101)).await;
    assert_eq!(turn(elapsed_us(origin)?), (3, None));
    assert_eq!(turn(elapsed_us(origin)?), (3, None));
    assert_eq!(fired, ["early", "equal deadline", "late"]);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn quest_scheduler_cancelled_on_reset() -> Result<(), Box<dyn std::error::Error>> {
    let origin = Instant::now();
    let mut scheduler = QuestScheduler::default();
    let deadline = add_event_deadline(elapsed_us(origin)?, 100).ok_or("deadline overflow")?;
    scheduler.enqueue(deadline, (1, "old occurrence"));
    scheduler.enqueue(deadline, (3, "cancelled occurrence"));
    scheduler.enqueue(deadline, (2, "unrelated occurrence"));

    // The old occurrence is due before the owner observes the reset.
    scheduler.cancel_where(|event| event.0 == 3);
    advance(Duration::from_millis(100)).await;
    let replacement = add_event_deadline(elapsed_us(origin)?, 100).ok_or("deadline overflow")?;
    scheduler.enqueue(replacement, (4, "replacement"));

    let mut fired = Vec::new();
    let mut turn = |time| {
        scheduler.run_due(
            time,
            |event| event.0 != 1,
            |_, event| {
                fired.push(event.1);
                None
            },
        );
        (fired.len(), scheduler.next_due_us())
    };
    assert_eq!(turn(elapsed_us(origin)?), (1, Some(replacement)));
    advance(Duration::from_millis(100)).await;
    assert_eq!(turn(elapsed_us(origin)?), (2, None));
    assert_eq!(fired, ["unrelated occurrence", "replacement"]);
    Ok(())
}

#[test]
fn quest_scheduler_parks_event_until_rescheduled() {
    let mut scheduler = QuestScheduler::default();
    scheduler.enqueue_parked("offering");
    assert_eq!(scheduler.next_due_us(), None);
    let mut fired = 0;
    scheduler.run_due(
        u64::MAX - 1,
        |_| true,
        |_, _| {
            fired += 1;
            None
        },
    );
    assert_eq!(fired, 0);
    assert!(scheduler.reschedule_first(|event| *event == "offering", |_| Some(5)));
    assert_eq!(scheduler.next_due_us(), Some(5));
}
