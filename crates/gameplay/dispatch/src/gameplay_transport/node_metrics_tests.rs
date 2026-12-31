#![allow(clippy::expect_used)]

use super::*;

fn load() -> &'static Load {
    Box::leak(Box::new(Load::new()))
}

#[test]
fn x7a_measure_buckets_keep_the_time_within_an_eighth() {
    let mut last = 0;
    for micros in (0..5_000).chain((5_000..40_000_000).step_by(9_973)) {
        let index = bucket_of(micros);
        let floor = bucket_floor(index);
        assert!(index >= last, "buckets rise with the time at {micros}");
        last = index;
        assert!(floor <= micros, "{floor} is above {micros}");
        assert!(
            micros - floor <= micros / 8,
            "{floor} is far below {micros}"
        );
        assert_eq!(bucket_of(floor), index, "the floor is in its own bucket");
    }
    assert_eq!(bucket_of(u64::MAX), BUCKETS - 1);
}

#[test]
fn x7a_measure_window_gives_percentiles_and_starts_again() {
    let times = Times::new();
    for micros in 1..=100_u64 {
        times.add(Duration::from_micros(micros));
    }
    times.add(Duration::from_millis(80));
    let figures = times.take();
    assert_eq!(figures.count, 101);
    assert_eq!(figures.max_us, 80_000);
    assert_eq!(figures.total_us, 5_050 + 80_000);
    assert_eq!(figures.p50_us, 48, "the 51st time, rounded down");
    assert_eq!(figures.p99_us, 96, "the 100th time, rounded down");
    assert_eq!(times.take(), Figures::default());
}

#[test]
fn x7a_measure_is_off_until_it_is_asked_for() {
    let load = load();
    assert!(load.start().is_none());
    let lock = tokio::sync::Mutex::new(7);
    let wait = load.wait_runtime(RuntimeUser::Monsters);
    let guard = wait.held(lock.try_lock().expect("free"));
    assert_eq!(*guard, 7);
    drop(guard);
    assert_eq!(load.wait[0].take(), Figures::default());
    assert_eq!(load.hold[0].take(), Figures::default());
}

#[test]
fn x7a_measure_guard_counts_its_own_caller_and_releases_the_lock() {
    let load = load();
    load.enabled.store(true, Ordering::Relaxed);
    let lock = tokio::sync::Mutex::new(1);
    let mut guard = load
        .wait_runtime(RuntimeUser::Attack)
        .held(lock.try_lock().expect("free"));
    *guard += 1;
    assert!(lock.try_lock().is_err(), "the guard keeps the lock");
    std::thread::sleep(Duration::from_millis(2));
    drop(guard);
    assert_eq!(*lock.try_lock().expect("released"), 2);
    let attack = RuntimeUser::Attack as usize;
    assert_eq!(load.wait[attack].take().count, 1);
    let hold = load.hold[attack].take();
    assert_eq!(hold.count, 1);
    assert!(hold.max_us >= 2_000, "{hold:?}");
    load.wait_runtime(RuntimeUser::Step).over();
    let step = RuntimeUser::Step as usize;
    assert_eq!(load.wait[step].take().count, 1);
    assert_eq!(load.hold[step].take().count, 0);
    assert_eq!(load.wait[RuntimeUser::Monsters as usize].take().count, 0);
}

#[test]
fn x7a_measure_names_follow_the_order_of_the_callers() {
    for (index, user) in RuntimeUser::ALL.into_iter().enumerate() {
        assert_eq!(user as usize, index, "{}", user.name());
    }
}

#[test]
fn x7a_measure_one_window_is_reported_once_and_rendered() {
    let load = load();
    load.enabled.store(true, Ordering::Relaxed);
    let poll = Duration::from_micros(10);
    assert_eq!(load.listener_polled(poll, 1, 5), None, "starts the window");
    assert_eq!(load.listener_polled(poll, 2, 5_000), None);
    load.wait_runtime(RuntimeUser::View).over();
    let window = load.listener_polled(poll, 3, 10_005).expect("window ended");
    assert_eq!((window.millis, window.connections), (10_000, 3));
    assert_eq!(window.listener.count, 2);
    assert_eq!(window.listener.total_us, 20);
    assert_eq!(window.wait[RuntimeUser::View as usize].count, 1);
    assert_eq!(load.listener_polled(poll, 3, 10_006), None);
    assert_eq!(*load.last.lock().expect("last"), Some(window));
    let body = exposition(&window);
    for line in [
        "runtime_load_window_ms 10000",
        "listener_poll_count 2",
        "runtime_lock_wait_count{caller=\"view\"} 1",
        "runtime_lock_hold_p99_us{caller=\"monsters\"} 0",
    ] {
        assert!(body.lines().any(|found| found == line), "{line} in {body}");
    }
}

#[test]
fn x8n_measure_counts_the_frames_of_the_socket_tasks() {
    let load = load();
    let queued = Instant::now();
    load.socket_read(1, 10);
    load.socket_written(10, &[queued]);
    load.socket_queue_full();
    assert_eq!(load.sockets.take(), Traffic::default(), "nothing while off");
    load.enabled.store(true, Ordering::Relaxed);
    assert_eq!(load.listener_polled(Duration::ZERO, 1, 5), None);
    load.socket_read(2, 300);
    // The first part of a large frame ends none.
    load.socket_read(0, 8_192);
    load.socket_written(5_000, &[queued, queued, queued]);
    load.socket_queue_full();
    let window = load
        .listener_polled(Duration::ZERO, 1, 10_005)
        .expect("window ended");
    let sockets = window.sockets;
    assert_eq!((sockets.frames_in, sockets.bytes_in), (2, 8_492));
    assert_eq!((sockets.written.count, sockets.bytes_out), (3, 5_000));
    assert_eq!(sockets.queue_full, 1);
    let body = exposition(&window);
    for line in [
        "socket_frames_in 2",
        "socket_bytes_out 5000",
        "socket_queue_full 1",
        "socket_written_count 3",
    ] {
        assert!(body.lines().any(|found| found == line), "{line} in {body}");
    }
    assert_eq!(load.sockets.take(), Traffic::default(), "a new window");
}

#[test]
fn the_last_tick_is_kept_for_each_channel() {
    let channel = |last| {
        ChannelId::decode(&[
            1, 144, 10, 76, 59, 42, 124, 1, 141, 17, 154, 50, 27, 124, 9, last,
        ])
    };
    let (first, second) = (channel(1).expect("id"), channel(2).expect("id"));
    assert_eq!(last_channel_tick_time(first), None);
    record_channel_tick(first, Duration::from_millis(4));
    assert_eq!(last_channel_tick_time(second), None);
    record_channel_tick(second, Duration::from_millis(9));
    record_channel_tick(first, Duration::from_millis(5));
    assert_eq!(
        last_channel_tick_time(first),
        Some(Duration::from_millis(5))
    );
    assert_eq!(
        last_channel_tick_time(second),
        Some(Duration::from_millis(9))
    );
}
