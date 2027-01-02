//! One background writer orders each character's high records and explicit resets.
use super::*;
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread::JoinHandle,
    time::{Duration, Instant},
};

struct Request {
    path: PathBuf,
    generation: u64,
    revision: u64,
    values: [u64; 2],
    reset: bool,
}
struct Reply {
    generation: u64,
    revision: u64,
    result: io::Result<[u64; 2]>,
}
const SHUTDOWN_CONTENTION_CUTOFF: Duration = Duration::from_millis(100);
const SHUTDOWN_GRACE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Shutdown {
    lock_deadline: OnceLock<Instant>,
    in_flight: Mutex<Option<Instant>>,
    #[cfg(any(test, feature = "test-support"))]
    before_persist: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(any(test, feature = "test-support"))]
    before_lock_retry: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(any(test, feature = "test-support"))]
    drop_probe: OnceLock<(Duration, mpsc::SyncSender<bool>)>,
}

impl Shutdown {
    fn during_update<T>(&self, update: impl FnOnce() -> T) -> T {
        *self
            .in_flight
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
        let result = update();
        *self
            .in_flight
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        result
    }

    fn update_timed_out(&self, shutdown_started: Instant) -> bool {
        let timed_out = self
            .in_flight
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some_and(|started| {
                let elapsed = || started.max(shutdown_started).elapsed();
                #[cfg(any(test, feature = "test-support"))]
                let elapsed = self.drop_probe.get().map_or_else(elapsed, |probe| probe.0);
                #[cfg(not(any(test, feature = "test-support")))]
                let elapsed = elapsed();
                elapsed >= SHUTDOWN_GRACE
            });
        #[cfg(any(test, feature = "test-support"))]
        if let Some((_, checked)) = self.drop_probe.get() {
            let _ = checked.try_send(timed_out);
        }
        timed_out
    }
}

struct Worker {
    pending: Arc<Mutex<Vec<Request>>>,
    wake: Option<mpsc::SyncSender<()>>,
    shutdown: Arc<Shutdown>,
    thread: Option<JoinHandle<()>>,
    replies: Mutex<mpsc::Receiver<Reply>>,
}
impl Worker {
    fn start() -> io::Result<Self> {
        let (wake, work) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(Vec::<Request>::new()));
        let queued = Arc::clone(&pending);
        let (finished, replies) = mpsc::channel();
        let shutdown = Arc::new(Shutdown::default());
        let worker_shutdown = Arc::clone(&shutdown);
        let thread = std::thread::Builder::new()
            .name("analyser-highs".into())
            .spawn(move || {
                let mut persisted = std::collections::BTreeMap::new();
                for () in work {
                    let batch =
                        std::mem::take(&mut *queued.lock().unwrap_or_else(|e| e.into_inner()));
                    for request in batch {
                        let epoch = (request.generation, request.revision);
                        let reset = request.reset && persisted.get(&request.path) != Some(&epoch);
                        let result = worker_shutdown.during_update(|| {
                            update(&request.path, request.values, reset, &worker_shutdown)
                        });
                        if result.is_ok() {
                            persisted.insert(request.path, epoch);
                        }
                        let _ = finished.send(Reply {
                            generation: request.generation,
                            revision: request.revision,
                            result,
                        });
                    }
                }
            })?;
        Ok(Self {
            pending,
            wake: Some(wake),
            shutdown,
            thread: Some(thread),
            replies: Mutex::new(replies),
        })
    }

    fn submit(&self, request: Request) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(older) = pending.iter_mut().rev().find(|r| r.path == request.path)
            && (older.generation, older.revision) == (request.generation, request.revision)
        {
            older.reset |= request.reset;
            for (high, new) in older.values.iter_mut().zip(request.values) {
                *high = (*high).max(new);
            }
        } else {
            pending.push(request);
        }
        self.wake.as_ref().is_some_and(|wake| {
            matches!(
                wake.try_send(()),
                Ok(()) | Err(mpsc::TrySendError::Full(()))
            )
        })
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // The lock deadline bounds contention only. Ordinary requests still drain.
        let started = Instant::now();
        let _ = self
            .shutdown
            .lock_deadline
            .set(started + SHUTDOWN_CONTENTION_CUTOFF);
        self.wake.take();
        if let Some(thread) = self.thread.take() {
            while !thread.is_finished() {
                // Filesystem calls can stall anywhere in an update. Give each
                // in-flight request its own grace without expiring the queue.
                if self.shutdown.update_timed_out(started) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = thread.join();
        }
    }
}

fn update(
    path: &Path,
    mut values: [u64; 2],
    reset: bool,
    shutdown: &Shutdown,
) -> io::Result<[u64; 2]> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing profile directory"))?;
    std::fs::create_dir_all(directory)?;
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    // Another client using this character can briefly own the same profile lock.
    // fs2 reports lock contention as ERROR_LOCK_VIOLATION on Windows.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs2::FileExt::try_lock_exclusive(&lock) {
            Ok(()) => break,
            Err(error)
                if error.raw_os_error() == fs2::lock_contended_error().raw_os_error()
                    && Instant::now() < deadline
                    && shutdown
                        .lock_deadline
                        .get()
                        .is_none_or(|&at| Instant::now() < at) =>
            {
                #[cfg(any(test, feature = "test-support"))]
                {
                    let hook = shutdown
                        .before_lock_retry
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take();
                    if let Some(hook) = hook {
                        hook();
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    }
    let previous = read_highs(path, shutdown)?;
    if !reset {
        for (high, old) in values.iter_mut().zip(previous) {
            *high = (*high).max(old);
        }
    }
    if previous != values {
        let file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&file, &values)?;
        #[cfg(any(test, feature = "test-support"))]
        {
            let hook = shutdown
                .before_persist
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(hook) = hook {
                hook();
            }
        }
        file.persist(path)?;
    }
    Ok(values)
}

fn read_highs(path: &Path, shutdown: &Shutdown) -> io::Result<[u64; 2]> {
    #[cfg(not(unix))]
    let _ = shutdown;
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok([0; 2]),
        Err(error) => return Err(error),
    };
    let mut reader = file.take(256);
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        if reader.get_ref().metadata()?.file_type().is_fifo() {
            // A pipe can wait indefinitely for a writer or EOF. Poll its
            // nonblocking reader so shutdown can cancel it within the grace.
            let mut bytes = Vec::new();
            loop {
                if shutdown.lock_deadline.get().is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "highs reader shutting down",
                    ));
                }
                if let Err(error) = reader.read_to_end(&mut bytes) {
                    if error.kind() != io::ErrorKind::WouldBlock {
                        return Err(error);
                    }
                } else if !bytes.is_empty() {
                    return Ok(serde_json::from_slice(&bytes)?);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    Ok(serde_json::from_reader(&mut reader)?)
}

#[derive(Default)]
pub struct Saved {
    worker: Option<Worker>,
    submitted: Option<(u64, u64, [u64; 2])>,
    retry_at: Option<std::time::Instant>,
}
pub fn sync(owner: NonSend<HostOwner>, mut saved: Local<Saved>) {
    let Some(play) = owner.play.as_ref() else {
        saved.submitted = None;
        return;
    };
    let Some((revision, values)) = play.link.analyser_highs() else {
        saved.submitted = None;
        return;
    };
    let generation = owner.generation();
    if saved.submitted != Some((generation, revision, values)) {
        let Some(path) = owner
            .dock_layout_path()
            .map(|p| p.with_extension("analyser-highs.json"))
        else {
            return;
        };
        if saved
            .retry_at
            .is_some_and(|at| at > std::time::Instant::now())
        {
            return;
        }
        let reset = revision != 0;
        if saved.worker.is_none() {
            saved.worker = Worker::start().ok();
        }
        saved.submitted = Some((generation, revision, values));
        if !saved.worker.as_ref().is_some_and(|w| {
            w.submit(Request {
                path,
                generation,
                revision,
                values,
                reset,
            })
        }) {
            saved.submitted = None;
            saved.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
            play.link
                .analyser_feedback("Could not start analyser profile writer");
        }
    }
    let Some(worker) = &mut saved.worker else {
        return;
    };
    let replies: Vec<_> = worker
        .replies
        .get_mut()
        .unwrap_or_else(|e| e.into_inner())
        .try_iter()
        .collect();
    for reply in replies {
        if (reply.generation, reply.revision) != (generation, revision) {
            continue;
        }
        match reply.result {
            Ok(values) => {
                play.link.analyser_restore_highs(values);
            }
            Err(_) => {
                saved.submitted = None;
                saved.retry_at =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
                play.link
                    .analyser_feedback("Could not read or save analyser highs");
            }
        }
    }
}

#[cfg(test)]
#[test]
fn contended_high_updates_have_bounded_shutdown() -> io::Result<()> {
    use std::time::Duration;
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("highs.json");
    let lock = std::fs::File::create(path.with_extension("lock"))?;
    fs2::FileExt::lock_exclusive(&lock)?;
    let worker = Worker::start()?;
    for high in 1..=8 {
        assert!(worker.submit(Request {
            path: path.clone(),
            generation: 1,
            revision: 0,
            values: [high, 0],
            reset: false,
        }));
    }
    let (finished, shutdown) = mpsc::channel();
    let join = std::thread::spawn(move || {
        drop(worker);
        let _ = finished.send(());
    });
    let result = shutdown.recv_timeout(Duration::from_millis(500));
    drop(lock);
    join.join()
        .map_err(|_| io::Error::other("writer panicked"))?;
    assert!(
        result.is_ok(),
        "shutdown waited for superseded profile writes"
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn shutdown_drains_uncontended_highs_after_lock_contention() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let first = folder.path().join("contended.json");
    let second = folder.path().join("uncontended.json");
    let held = std::fs::File::create(first.with_extension("lock"))?;
    fs2::FileExt::lock_exclusive(&held)?;
    let worker = Worker::start()?;
    let state = Arc::clone(&worker.shutdown);
    let (entered, at_retry) = mpsc::channel();
    let (release, resume) = mpsc::channel::<()>();
    *state
        .before_lock_retry
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
        let _ = entered.send(());
        let _ = resume.recv();
    }));
    for path in [&first, &second] {
        assert!(worker.submit(Request {
            path: path.clone(),
            generation: 1,
            revision: 0,
            values: [3, 4],
            reset: false,
        }));
    }
    at_retry
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;
    assert!(!second.try_exists()?);
    // Keep A paused until Drop checks the simulated cutoff plus one retry sleep.
    // This exercises the real detach predicate without waiting for a timer.
    assert!(state.lock_deadline.set(Instant::now()).is_ok());
    let (checked, decision) = mpsc::sync_channel(1);
    assert!(
        state
            .drop_probe
            .set((Duration::from_millis(110), checked))
            .is_ok()
    );
    let (finished, result) = mpsc::channel();
    let dropper = std::thread::spawn(move || {
        drop(worker);
        let _ = finished.send((std::fs::read_to_string(second), first.try_exists()));
    });
    let detaching = decision
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;
    assert!(state.lock_deadline.get().is_some());
    let mut release = Some(release);
    if !detaching {
        drop(release.take());
    }
    let (saved, contended_exists) = result
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;
    // On an early detach, let the worker finish only after sampling the files.
    drop(release);
    dropper
        .join()
        .map_err(|_| io::Error::other("shutdown panicked"))?;
    assert_eq!(saved?, "[3,4]");
    assert!(!contended_exists?);
    Ok(())
}

#[cfg(test)]
#[test]
fn shutdown_preserves_resets_and_highs_for_each_character() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let first = folder.path().join("first.json");
    let second = folder.path().join("second.json");
    std::fs::write(&first, "[80,90]")?;
    let worker = Worker::start()?;
    for (path, generation, revision, values, reset) in [
        (&first, 1, 0, [100, 120], false),
        (&first, 1, 1, [0, 0], true),
        (&first, 1, 1, [0, 7], false),
        (&second, 2, 0, [21, 34], false),
        (&first, 3, 0, [6, 0], false),
    ] {
        assert!(worker.submit(Request {
            path: path.clone(),
            generation,
            revision,
            values,
            reset,
        }));
    }
    drop(worker);
    assert_eq!(std::fs::read_to_string(first)?, "[6,7]");
    assert_eq!(std::fs::read_to_string(second)?, "[21,34]");
    Ok(())
}

#[cfg(test)]
#[test]
fn shutdown_drains_highs_after_the_contention_deadline() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let mut worker = Worker::start()?;
    // Every request starts after the deadline, without relying on scheduling.
    assert!(worker.shutdown.lock_deadline.set(Instant::now()).is_ok());
    for high in 1..=3 {
        assert!(worker.submit(Request {
            path: folder.path().join(format!("{high}.json")),
            generation: high,
            revision: 0,
            values: [high, 0],
            reset: false,
        }));
    }
    // Join directly so this regression is independent of the blocked-open timeout.
    worker.wake.take();
    worker
        .thread
        .take()
        .ok_or_else(|| io::Error::other("missing writer thread"))?
        .join()
        .map_err(|_| io::Error::other("writer panicked"))?;
    for high in 1..=3 {
        assert_eq!(
            std::fs::read_to_string(folder.path().join(format!("{high}.json")))?,
            format!("[{high},0]")
        );
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn blocked_highs_persist_has_bounded_shutdown() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("highs.json");
    let mut worker = Worker::start()?;
    let (entered, at_persist) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *worker
        .shutdown
        .before_persist
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
        let _ = entered.send(());
        let _ = resume.recv();
    }));
    let replies = std::mem::replace(
        worker.replies.get_mut().unwrap_or_else(|e| e.into_inner()),
        mpsc::channel().1,
    );
    assert!(worker.submit(Request {
        path: path.clone(),
        generation: 1,
        revision: 0,
        values: [3, 4],
        reset: false,
    }));
    at_persist
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;

    let (finished, shutdown) = mpsc::channel();
    let dropper = std::thread::spawn(move || {
        drop(worker);
        let _ = finished.send(());
    });
    let result = shutdown.recv_timeout(Duration::from_secs(2));

    // Unblock and finish the write even if the shutdown assertion will fail.
    release.send(()).map_err(io::Error::other)?;
    dropper
        .join()
        .map_err(|_| io::Error::other("shutdown panicked"))?;
    let reply = replies
        .recv_timeout(Duration::from_secs(5))
        .map_err(io::Error::other)?;
    assert_eq!(reply.result?, [3, 4]);
    assert!(result.is_ok(), "shutdown waited for the blocked persist");
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn blocked_highs_file_open_has_bounded_shutdown() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("highs.json");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()?
            .success()
    );
    let worker = Worker::start()?;
    assert!(worker.submit(Request {
        path: path.clone(),
        generation: 1,
        revision: 0,
        values: [1, 0],
        reset: false,
    }));
    // Wait for the writer to hold the profile lock while opening the FIFO.
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    // fs2 reports lock contention as ERROR_LOCK_VIOLATION on Windows.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs2::FileExt::try_lock_exclusive(&lock) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) => return Err(error),
            Ok(()) => fs2::FileExt::unlock(&lock)?,
        }
        assert!(
            Instant::now() < deadline,
            "worker never reached the blocked write"
        );
        std::thread::sleep(Duration::from_millis(1));
    }

    let (finished, shutdown) = mpsc::channel();
    std::thread::spawn(move || {
        drop(worker);
        let _ = finished.send(());
    });
    let result = shutdown.recv_timeout(Duration::from_millis(500));

    // Release the FIFO after measuring shutdown. Opening both ends avoids an
    // unbounded cleanup wait even if the test fails.
    let fifo = std::fs::File::options().read(true).write(true).open(path)?;
    serde_json::to_writer(&fifo, &[0, 0])?;
    drop(fifo);
    assert!(result.is_ok(), "shutdown waited for the blocked FIFO");
    Ok(())
}
