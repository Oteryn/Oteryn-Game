//! LOGDBG-C: the waiter side of holder contention and the connection trace on holder lines.

use super::*;

const TRACE: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];
const RECOVERING: Blocker = Blocker::State("recovering_slot_taken");
const TRACE_TEXT: &str = "00112233-4455-6677-8899-aabbccddeeff";

#[track_caller]
fn site() -> Site {
    std::panic::Location::caller()
}

fn current_thread() -> Result<tokio::runtime::Runtime, std::io::Error> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

#[test]
fn a_long_wait_reports_its_attempts_and_the_owner_that_refused_it_most() {
    let (waiter, owner, other) = (site(), site(), site());
    let start = Instant::now();
    let mut waits = Vec::new();
    note_wait_refused(&mut waits, waiter, Blocker::Pass(owner), start);
    note_wait_refused(
        &mut waits,
        waiter,
        Blocker::Pass(other),
        start + Duration::from_millis(200),
    );
    note_wait_refused(
        &mut waits,
        waiter,
        Blocker::Pass(owner),
        start + Duration::from_millis(400),
    );
    let end = start + Duration::from_millis(650);
    let wait = finish_wait(&mut waits, waiter, end).ok_or("a 650 ms wait is reported");
    assert!(waits.is_empty());
    let Ok(wait) = wait else {
        return;
    };
    let text = holder_wait_line(&wait, end.duration_since(wait.first)).render("p", 0);
    for expected in [
        "event=holder_wait".to_owned(),
        format!("waiter={waiter}"),
        "waited_ms=650".to_owned(),
        "attempts=3".to_owned(),
        format!("dominant_owner={owner}"),
    ] {
        assert!(text.contains(&expected), "{expected} missing in {text}");
    }
}

#[test]
fn a_short_or_abandoned_wait_is_not_reported() {
    let (waiter, owner) = (site(), site());
    let start = Instant::now();
    let mut waits = Vec::new();
    note_wait_refused(&mut waits, waiter, Blocker::Pass(owner), start);
    assert!(finish_wait(&mut waits, waiter, start + Duration::from_millis(499)).is_none());
    // Refused long ago, then nothing until a much later checkout: the waiter gave up.
    note_wait_refused(&mut waits, waiter, RECOVERING, start);
    let later = start + HOLDER_WAIT_STALE + Duration::from_secs(1);
    assert!(finish_wait(&mut waits, waiter, later).is_none());
    // A refusal after a stale one starts a new wait.
    note_wait_refused(&mut waits, waiter, RECOVERING, start);
    note_wait_refused(&mut waits, waiter, RECOVERING, later);
    let fresh = finish_wait(&mut waits, waiter, later + Duration::from_millis(500));
    assert_eq!(fresh.map(|wait| wait.attempts), Some(1));
}

/// PG-CHAOS S2: a background pass with a one-second tick, refused once, is no waiter. One that
/// finds the holder busy again at its next tick is, and so is any foreground owner.
#[test]
fn a_background_pass_refused_once_is_not_a_wait() -> Result<(), Box<dyn std::error::Error>> {
    let reported = |refusals: u64, background: bool| -> Result<bool, Box<dyn std::error::Error>> {
        let waiter = site();
        let owner = Blocker::Pass(site());
        let runtime = current_thread()?;
        let lines = oteryn_error_codes::capture(|| {
            let pass = async {
                let now = Instant::now();
                if let Ok(mut waits) = HOLDER_WAITS.lock() {
                    for tick in (1..=refusals).rev() {
                        let refused = now - Duration::from_millis(1_100 * tick);
                        note_wait_refused(&mut waits, waiter, owner, refused);
                    }
                }
                record_checkout(waiter, now, None);
            };
            if background {
                runtime.block_on(DurabilityRoot::with_background_holder(pass));
            } else {
                runtime.block_on(pass);
            }
        });
        let waiter = format!("waiter={waiter}");
        Ok(lines
            .iter()
            .any(|line| line.contains("event=holder_wait") && line.contains(&waiter)))
    };
    assert!(!reported(1, true)?);
    assert!(reported(2, true)?);
    assert!(reported(1, false)?);
    Ok(())
}

/// A player refused at a site that background work uses too. Whichever of the two gets the holder
/// first, the wait of the other stays its own: the player's is reported once, by its own checkout.
#[test]
fn a_checkout_ends_only_a_wait_of_its_own_kind() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = current_thread()?;
    for player_first in [false, true] {
        let waiter = site();
        let owner = Blocker::Pass(site());
        let refuse = async || {
            if let Ok(mut waits) = HOLDER_WAITS.lock() {
                let refused = Instant::now() - Duration::from_millis(600);
                note_wait_refused(&mut waits, waiter, owner, refused);
            }
        };
        let get = async || record_checkout(waiter, Instant::now(), None);
        let text = format!("waiter={waiter}");
        let count = |lines: Vec<String>| {
            let ours = |line: &&String| line.contains("event=holder_wait") && line.contains(&text);
            lines.iter().filter(ours).count()
        };
        runtime.block_on(refuse());
        runtime.block_on(DurabilityRoot::with_background_holder(refuse()));
        let background = || {
            count(oteryn_error_codes::capture(|| {
                runtime.block_on(DurabilityRoot::with_background_holder(get()));
            }))
        };
        let player = || count(oteryn_error_codes::capture(|| runtime.block_on(get())));
        let reported = if player_first {
            let player = player();
            (player, background())
        } else {
            let background = background();
            (player(), background)
        };
        assert_eq!(
            reported,
            (1, 0),
            "the player waited, the background pass did not"
        );
    }
    Ok(())
}

#[test]
fn refusals_tally_by_owner_and_an_unowned_holder_is_named_by_its_state() {
    let owner = Blocker::Pass(site());
    let mut counts = Vec::new();
    assert_eq!(dominant(&counts).to_string(), "none");
    tally(&mut counts, RECOVERING);
    tally(&mut counts, owner);
    tally(&mut counts, RECOVERING);
    assert_eq!(counts.len(), 2);
    assert_eq!(dominant(&counts).to_string(), "recovering_slot_taken");
    tally(&mut counts, owner);
    tally(&mut counts, owner);
    assert_eq!(dominant(&counts).to_string(), owner.to_string());
}

#[test]
fn a_refusal_without_a_live_holder_names_the_recovery() -> Result<(), Box<dyn std::error::Error>> {
    current_thread()?.block_on(async {
        // Lazy: the fixture establishes no connection.
        let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/oteryn")?;
        assert_eq!(root.unowned_state(), "recovering_connect");
        let waiter = site();
        record_refused_checkout(&root.holder_owner, waiter, root.unowned_state());
        let waits = HOLDER_WAITS.lock().map_err(|_| "poisoned waits")?;
        let wait = waits
            .iter()
            .find(|wait| std::ptr::eq(wait.waiter, waiter))
            .ok_or("missing wait")?;
        assert_eq!(dominant(&wait.owners), Blocker::State("recovering_connect"));
        Ok(())
    })
}

#[test]
fn the_trace_text_matches_the_transport_connection_trace() {
    assert_eq!(format_trace(TRACE), TRACE_TEXT);
}

#[test]
fn slow_and_stuck_lines_name_the_caller_and_held_time() {
    let caller = site();
    let slow = pass_slow_line(caller, Duration::from_millis(1_250), true).render("p", 0);
    for expected in [
        "event=pass_slow".to_owned(),
        format!("caller={caller}"),
        "held_ms=1250".to_owned(),
        "deadline_exceeded=true".to_owned(),
    ] {
        assert!(slow.contains(&expected), "{expected} missing in {slow}");
    }
    let stuck = holder_stuck_line(Some((caller, Duration::from_millis(5_001)))).render("p", 0);
    assert!(stuck.contains("event=holder_stuck") && stuck.contains("held_ms=5001"));
    let none = holder_stuck_line(None).render("p", 0);
    assert!(none.contains("caller=none") && !none.contains("held_ms"));
}

#[test]
fn a_dropped_pass_and_its_waiter_carry_the_issuing_connection_trace() -> Result<(), std::io::Error>
{
    let runtime = current_thread()?;
    let waiter = site();
    let lines = oteryn_error_codes::capture(|| {
        runtime.block_on(with_holder_trace(TRACE, async {
            // A waiter refused 600 ms ago gets the holder now.
            if let Ok(mut waits) = HOLDER_WAITS.lock() {
                note_wait_refused(
                    &mut waits,
                    waiter,
                    RECOVERING,
                    Instant::now() - Duration::from_millis(600),
                );
            }
            record_checkout(waiter, Instant::now(), holder_trace());
            let owner = PassOwner::new(waiter, Instant::now());
            assert_eq!(owner.trace, Some(TRACE));
            drop(owner);
        }));
    });
    let wait = lines.iter().find(|line| line.contains("event=holder_wait"));
    let dropped = lines
        .iter()
        .find(|line| line.contains("event=pass_dropped"));
    for line in [wait, dropped] {
        assert!(
            line.is_some_and(|line| line.contains(&format!("trace={TRACE_TEXT}"))),
            "{lines:?}"
        );
    }
    Ok(())
}

#[test]
fn a_root_task_inherits_the_holder_context_of_the_task_that_spawned_it()
-> Result<(), Box<dyn std::error::Error>> {
    let runtime = current_thread()?;
    runtime.block_on(async {
        // Lazy: the fixture establishes no connection.
        let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/oteryn")?;
        let context = with_holder_trace(
            TRACE,
            with_holder_session(async {
                set_holder_session_generations(7, Some(11));
                root.spawn_task(async { (holder_trace(), holder_generations()) })
                    .await
            }),
        )
        .await?;
        assert_eq!(context, (Some(TRACE), (Some(7), Some(11))));
        assert_eq!(
            root.spawn_task(async { (holder_trace(), holder_generations()) })
                .await?,
            (None, (None, None))
        );
        Ok(())
    })
}

#[test]
fn retired_pass_schedules_bounded_root_recovery() {
    let db = include_str!("db.rs");
    let (_, cleanup) = db
        .split_once("impl Drop for HolderCheckout")
        .unwrap_or_default();
    let (cleanup, _) = cleanup.split_once("type Site").unwrap_or_default();
    assert!(cleanup.contains(".returned(self.generation, self.disposition, &self.pool)"));
    let recovery = include_str!("db/holder_recovery.rs");
    assert!(recovery.contains("self.wake.notify_one()"));
    assert!(recovery.contains("tokio::time::sleep(delay)"));
    assert!(recovery.contains("state.validated.store(generation, Ordering::Release)"));
}

#[test]
fn checkout_refusal_retains_the_other_owners_generations_after_the_pass_drops()
-> Result<(), Box<dyn std::error::Error>> {
    current_thread()?.block_on(with_holder_session(async {
        let root = DurabilityRoot::connect_test_runtime("postgres://oteryn@127.0.0.1:1/oteryn")?;
        set_holder_session_generations(7, Some(11));
        let generations = root.spawn_task(async { holder_generations() }).await?;
        assert_eq!(generations, (Some(7), Some(11)));
        let caller = site();
        let waiter = site();
        let slot = StdMutex::new(Some(HolderOwner {
            id: 1,
            key: holder_queue::current_owner(),
            site: caller,
            since: Instant::now() - Duration::from_secs(3),
            trace: Some(TRACE),
            generations,
        }));
        set_holder_session_generations(22, Some(33));
        let ((), refusal) = observe_holder_checkout_refusal(async {
            record_refused_checkout(&slot, waiter, "returning");
            if let Ok(mut slot) = slot.lock() {
                *slot = None;
            }
        })
        .await;
        let refusal = refusal.ok_or("missing refusal")?;
        let owner = refusal.owner.ok_or("missing holder")?;
        assert_eq!(refusal.waiter, waiter);
        assert_eq!(owner.caller, caller);
        assert!(owner.held >= Duration::from_secs(3));
        assert_eq!(owner.trace, Some(TRACE));
        assert_eq!(owner.connection_generation, Some(7));
        assert_eq!(owner.lease_generation, Some(11));
        Ok(())
    }))
}
