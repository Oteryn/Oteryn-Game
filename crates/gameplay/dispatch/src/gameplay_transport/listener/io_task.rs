//! The socket of one connection, in its own task on the workers of the runtime.
//!
//! The task owns the socket and its TLS session: handshake, decrypting, encrypting and every
//! wait for the peer. The game side holds an [`IoStream`], which reads and writes only bounded
//! memory. Both directions pass whole frames, so a frame costs the game side one wake and a
//! slow peer costs it nothing.
//!
//! - A write is done when its frames are queued. The queue holds the registered 64 frames and
//!   1 MiB; a full one makes the writer wait, and its own time limit then ends the connection.
//! - A flush is done when every queued frame was written to the socket.
//! - A write that the peer does not take within [`STALL`] loses the connection.
//! - Dropping the [`IoStream`] lets the task write what is queued and then ends it.

use crate::gameplay_transport::{connection, first, node_metrics, tcp_tls};
use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::mem::MaybeUninit;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker, ready};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::task::JoinHandle;

/// NET03 bounds of the frames that wait for one peer (resource limits 0070 and 0071). A single
/// larger frame is taken when nothing else waits: a body alone may have 1 MiB.
const OUTBOUND_FRAMES: usize = 64;
const OUTBOUND_BYTES: usize = 1 << 20;
/// The task stops reading while the game side has not taken this much. A frame of at most this
/// size reaches the game side whole; a larger one passes through as it arrives.
const READ_AHEAD: usize = 16 * 1024;
const READ_CHUNK: usize = 8 * 1024;
/// The reads that one connection may do before the others of the listener have their turn.
const READS_IN_A_ROW: usize = 128;
/// Small frames that wait together go into one TLS record of at most this size.
const WRITE_CHUNK: usize = 16 * 1024;

/// How long one write to the peer may take before the connection is lost, as for every frame
/// of a serving session.
const STALL: Duration = connection::IDLE_LIVENESS.interval;
/// The same for the frames of a join, which had this bound before.
const JOIN_STALL: Duration = STALL.saturating_mul(connection::IDLE_LIVENESS.missed_limit);

/// The size of the length prefix and its body, once the prefix is complete.
fn frame_size(bytes: &[u8]) -> Option<usize> {
    let prefix = bytes.first_chunk::<4>()?;
    let body = usize::try_from(u32::from_be_bytes(*prefix)).unwrap_or(usize::MAX);
    Some(body.saturating_add(prefix.len()))
}

struct Outgoing {
    bytes: Vec<u8>,
    joining: bool,
    queued: Option<Instant>,
}

/// What the game side and the task share. It is locked for a few moves, never over a wait.
#[derive(Default)]
struct State {
    /// The result of the handshake, until the game side takes it.
    opened: Option<io::Result<()>>,
    input: VecDeque<Vec<u8>>,
    /// How much of the first input was taken.
    input_at: usize,
    input_bytes: usize,
    /// How reading ended: the end of the stream or its error.
    read_end: Option<io::Result<()>>,
    output: VecDeque<Outgoing>,
    /// The frames and bytes not written yet, with those that the task is writing.
    waiting_frames: usize,
    waiting_bytes: usize,
    write_failure: Option<io::ErrorKind>,
    /// The game side asks to end the TLS session after the last frame.
    shutdown: bool,
    shut: bool,
    /// The game side is gone.
    gone: bool,
    /// What is not written yet is not written any more, also the rest of a frame.
    purged: bool,
    /// The task is gone, whatever ended it.
    ended: bool,
    on_input: Option<Waker>,
    on_room: Option<Waker>,
    on_written: Option<Waker>,
    on_task: Option<Waker>,
}

#[derive(Default)]
struct Link(Mutex<State>);

impl Link {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the state and then, without the lock, wakes who `change` names.
    fn change(&self, change: impl FnOnce(&mut State) -> [Option<Waker>; 3]) {
        let wakers = change(&mut self.lock());
        wakers.into_iter().flatten().for_each(Waker::wake);
    }
}

/// The game side of a connection's socket.
pub(super) struct IoStream {
    link: Arc<Link>,
    /// The begin of a frame that is not complete yet.
    partial: Vec<u8>,
    flush_is_queued: bool,
    /// The reads since this side last waited for input.
    reads: usize,
    /// The next frame waits for a place, which is counted once.
    full: bool,
}

/// The end of the task, for the owner of the connection's place in the listener.
pub(super) struct IoTask(JoinHandle<()>);

/// Starts the task of one connection. `open` gives the stream after its handshake.
pub(super) fn spawn<S>(
    open: impl Future<Output = io::Result<S>> + Send + 'static,
    trace: Option<String>,
) -> (IoStream, IoTask)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let link = Arc::new(Link::default());
    let task = run(open, TaskSide(Arc::clone(&link)));
    let task = oteryn_task_supervisor::spawn_lifecycle_supervised("gameplay_socket", trace, task);
    let stream = IoStream {
        link,
        partial: Vec::new(),
        flush_is_queued: false,
        reads: 0,
        full: false,
    };
    (stream, IoTask(task))
}

impl IoTask {
    /// Waits, after the game side is dropped, for the last frames and the end of the socket.
    pub(super) async fn closed(mut self) {
        // The task has a limit of its own. This one is for a game side that somebody still holds.
        if tokio::time::timeout(STALL.saturating_mul(2), &mut self.0)
            .await
            .is_err()
        {
            self.abandon().await;
        }
    }

    /// Ends the socket now. What the peer did not take is lost.
    pub(super) async fn abandon(self) {
        self.0.abort();
        let _ = self.0.await;
    }
}

impl IoStream {
    /// The result of the handshake.
    pub(super) async fn opened(&mut self) -> io::Result<()> {
        std::future::poll_fn(|context| {
            let mut state = self.link.lock();
            if let Some(opened) = state.opened.take() {
                return Poll::Ready(opened);
            }
            if state.ended {
                return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
            }
            state.on_input = Some(context.waker().clone());
            Poll::Pending
        })
        .await
    }

    /// From here a flush is done when the frames are queued. For a writer that gives a peer one
    /// synchronous attempt and drops one that is behind: the full queue is what is behind. When
    /// this side is dropped, what the socket did not take yet is dropped too: nobody may see it
    /// after the end of the right to watch.
    pub(super) fn flush_when_queued(&mut self) {
        self.flush_is_queued = true;
    }

    /// Ready when the queue has a place for a frame of `size` bytes.
    fn poll_room(&self, context: &Context<'_>, size: usize) -> Poll<io::Result<()>> {
        let mut state = self.link.lock();
        if let Some(kind) = state.write_failure {
            return Poll::Ready(Err(kind.into()));
        }
        if state.ended || state.shutdown {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        if state.waiting_frames == 0
            || (state.waiting_frames < OUTBOUND_FRAMES
                && state.waiting_bytes.saturating_add(size) <= OUTBOUND_BYTES)
        {
            return Poll::Ready(Ok(()));
        }
        state.on_room = Some(context.waker().clone());
        Poll::Pending
    }

    fn queue(&self, bytes: Vec<u8>) {
        let joining = connection::join_recovery::JOIN_RECOVERY
            .try_with(|join| !join.published())
            .unwrap_or(false);
        let queued = node_metrics::socket_frame_queued();
        self.link.change(|state| {
            state.waiting_frames += 1;
            state.waiting_bytes += bytes.len();
            state.output.push_back(Outgoing {
                bytes,
                joining,
                queued,
            });
            [state.on_task.take(), None, None]
        });
    }
}

impl AsyncRead for IoStream {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        // A peer that always has the next frame ready must not keep the shared listener. The
        // budget of Tokio is no measure here: all connections of the listener share one.
        if this.reads >= READS_IN_A_ROW {
            this.reads = 0;
            context.waker().wake_by_ref();
            return Poll::Pending;
        }
        this.reads += 1;
        let mut guard = this.link.lock();
        let state = &mut *guard;
        if let Some(first) = state.input.front() {
            let rest = first.get(state.input_at..).unwrap_or_default();
            let taken = rest.len().min(buffer.remaining());
            let (now, later) = rest.split_at(taken);
            buffer.put_slice(now);
            if later.is_empty() {
                state.input.pop_front();
                state.input_at = 0;
            } else {
                state.input_at += taken;
            }
            let before = state.input_bytes;
            state.input_bytes = before.saturating_sub(taken);
            let task = (before >= READ_AHEAD && state.input_bytes < READ_AHEAD)
                .then(|| state.on_task.take())
                .flatten();
            drop(guard);
            if let Some(task) = task {
                task.wake();
            }
            return Poll::Ready(Ok(()));
        }
        if let Some(end) = &mut state.read_end {
            return Poll::Ready(match end {
                Ok(()) => Ok(()),
                // The caller reads the cause from the error itself, so it gets the original.
                Err(error) => {
                    let again = error.kind().into();
                    Err(std::mem::replace(error, again))
                }
            });
        }
        if let Some(kind) = state.write_failure {
            drop(guard);
            let error: io::Error = kind.into();
            tcp_tls::record_write_failure(&error);
            return Poll::Ready(Err(error));
        }
        if state.ended {
            return Poll::Ready(match state.shut {
                true => Ok(()),
                false => Err(io::ErrorKind::ConnectionAborted.into()),
            });
        }
        state.on_input = Some(context.waker().clone());
        this.reads = 0;
        Poll::Pending
    }
}

impl AsyncWrite for IoStream {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let mut taken = 0;
        while let Some(rest) = bytes.get(taken..)
            && !rest.is_empty()
        {
            // The place is reserved before the first byte: a frame that began never waits here,
            // and only this side adds frames.
            if this.partial.is_empty() {
                let size = frame_size(rest).unwrap_or(OUTBOUND_BYTES);
                let room = this.poll_room(context, size);
                if room.is_pending() && !this.full {
                    node_metrics::socket_queue_full();
                }
                this.full = room.is_pending();
                match room {
                    Poll::Ready(Ok(())) => {}
                    _ if taken > 0 => break,
                    Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                    Poll::Pending => return Poll::Pending,
                }
            }
            let wanted = frame_size(&this.partial).unwrap_or(4);
            let more = rest.len().min(wanted - this.partial.len());
            this.partial.extend_from_slice(&rest[..more]);
            taken += more;
            if let Some(size) = frame_size(&this.partial) {
                if size == this.partial.len() {
                    let frame = std::mem::take(&mut this.partial);
                    this.queue(frame);
                } else if this.partial.len() == 4 {
                    this.partial.reserve_exact(size.min(OUTBOUND_BYTES));
                }
            }
        }
        Poll::Ready(Ok(taken))
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut state = self.link.lock();
        if let Some(kind) = state.write_failure {
            return Poll::Ready(Err(kind.into()));
        }
        if state.waiting_frames == 0 {
            return Poll::Ready(Ok(()));
        }
        if state.ended {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        if self.flush_is_queued {
            return Poll::Ready(Ok(()));
        }
        state.on_written = Some(context.waker().clone());
        Poll::Pending
    }

    /// Done when the last frame and the end of the TLS session were written.
    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut state = self.link.lock();
        if state.shut {
            return Poll::Ready(Ok(()));
        }
        if let Some(kind) = state.write_failure {
            return Poll::Ready(Err(kind.into()));
        }
        if state.ended {
            return Poll::Ready(Err(io::ErrorKind::NotConnected.into()));
        }
        state.on_written = Some(context.waker().clone());
        if !std::mem::replace(&mut state.shutdown, true) {
            let task = state.on_task.take();
            drop(state);
            if let Some(task) = task {
                task.wake();
            }
        }
        Poll::Pending
    }
}

impl Drop for IoStream {
    fn drop(&mut self) {
        self.link.change(|state| {
            state.gone = true;
            if self.flush_is_queued {
                state.output.clear();
                state.purged = true;
            }
            [state.on_task.take(), None, None]
        });
    }
}

/// The task's hold on the link. Its drop tells the game side that the task ended: returned,
/// aborted or panicked.
struct TaskSide(Arc<Link>);

impl Drop for TaskSide {
    fn drop(&mut self) {
        self.0.change(|state| {
            state.ended = true;
            [
                state.on_input.take(),
                state.on_room.take(),
                state.on_written.take(),
            ]
        });
    }
}

enum Work {
    Write(Batch),
    Shutdown,
    Nothing,
}

impl TaskSide {
    /// Asks for a wake at the next change of the game side and says if that side is gone.
    /// Every poll of the task starts here, so it misses no change that comes after.
    fn attend(&self, context: &Context<'_>) -> bool {
        let mut state = self.0.lock();
        state.on_task = Some(context.waker().clone());
        state.gone
    }

    async fn abandoned(&self) {
        std::future::poll_fn(|context| match self.attend(context) {
            true => Poll::Ready(()),
            false => Poll::Pending,
        })
        .await;
    }

    fn opened(&self, result: io::Result<()>) {
        self.0.change(|state| {
            state.opened = Some(result);
            [state.on_input.take(), None, None]
        });
    }

    fn purged(&self) -> bool {
        self.0.lock().purged
    }

    fn wants_input(&self) -> bool {
        self.0.lock().input_bytes < READ_AHEAD
    }

    fn received(&self, bytes: Vec<u8>, end: Option<io::Result<()>>) {
        if bytes.is_empty() && end.is_none() {
            return;
        }
        self.0.change(|state| {
            if !bytes.is_empty() {
                state.input_bytes += bytes.len();
                state.input.push_back(bytes);
            }
            state.read_end = end;
            [state.on_input.take(), None, None]
        });
    }

    fn work(&self) -> Work {
        let mut state = self.0.lock();
        let Some(first) = state.output.pop_front() else {
            return match state.shutdown {
                true => Work::Shutdown,
                false => Work::Nothing,
            };
        };
        let mut batch = Batch {
            bytes: first.bytes,
            written: 0,
            frames: 1,
            joining: first.joining,
            queued: first.queued.into_iter().collect(),
        };
        while state
            .output
            .front()
            .is_some_and(|next| batch.bytes.len() + next.bytes.len() <= WRITE_CHUNK)
        {
            let Some(next) = state.output.pop_front() else {
                break;
            };
            batch.bytes.extend_from_slice(&next.bytes);
            batch.frames += 1;
            batch.joining |= next.joining;
            batch.queued.extend(next.queued);
        }
        Work::Write(batch)
    }

    fn written(&self, batch: &Batch) {
        node_metrics::socket_written(batch.bytes.len(), &batch.queued);
        self.0.change(|state| {
            state.waiting_frames = state.waiting_frames.saturating_sub(batch.frames);
            state.waiting_bytes = state.waiting_bytes.saturating_sub(batch.bytes.len());
            let all = state.waiting_frames == 0;
            [
                state.on_room.take(),
                all.then(|| state.on_written.take()).flatten(),
                None,
            ]
        });
    }

    fn shut(&self) {
        self.0.change(|state| {
            state.shut = true;
            [state.on_written.take(), None, None]
        });
    }

    fn failed(&self, kind: io::ErrorKind) {
        self.0.change(|state| {
            state.write_failure = Some(kind);
            [
                state.on_input.take(),
                state.on_room.take(),
                state.on_written.take(),
            ]
        });
    }
}

/// Frames in one write.
struct Batch {
    bytes: Vec<u8>,
    written: usize,
    frames: usize,
    joining: bool,
    /// When its frames were queued, while the load is measured.
    queued: Vec<Instant>,
}

/// Finds the frame boundaries in what the peer sends. It passes on whole frames and leaves
/// every judgement to the reader on the game side, which sees the same bytes in the same order.
#[derive(Default)]
struct Boundaries {
    held: Vec<u8>,
    /// What is still to come of a frame above [`READ_AHEAD`], which is not held.
    passing: usize,
    /// The reader refuses the last prefix, so nothing after it has a boundary.
    broken: bool,
    /// The frames that ended since the last count.
    frames: u64,
}

impl Boundaries {
    /// Adds what was read and gives back what the game side can use now.
    fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(bytes);
        let mut whole = 0;
        while let Some(rest) = self.held.get(whole..) {
            if self.broken {
                whole = self.held.len();
                break;
            }
            if self.passing > 0 {
                let passed = self.passing.min(rest.len());
                self.passing -= passed;
                whole += passed;
                if self.passing > 0 {
                    break;
                }
                self.frames += 1;
                continue;
            }
            let Some(prefix) = rest.first_chunk::<4>() else {
                break;
            };
            match crate::foundation::FrameLength::from_prefix(prefix) {
                Err(_) => self.broken = true,
                Ok(length) => {
                    let size = prefix.len() + length.get() as usize;
                    if size > READ_AHEAD {
                        self.passing = size;
                    } else if rest.len() < size {
                        break;
                    } else {
                        whole += size;
                        self.frames += 1;
                    }
                }
            }
        }
        if whole == 0 {
            return Vec::new();
        }
        let later = self.held.split_off(whole);
        std::mem::replace(&mut self.held, later)
    }

    /// The begin of a frame whose rest never comes.
    fn end(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

async fn run<S: AsyncRead + AsyncWrite + Unpin>(
    open: impl Future<Output = io::Result<S>>,
    link: TaskSide,
) {
    let opened = first(open, link.abandoned()).await;
    let stream = match opened {
        Some(Ok(stream)) => stream,
        Some(Err(error)) => return link.opened(Err(error)),
        None => return,
    };
    link.opened(Ok(()));
    let mut pump = Pump {
        stream,
        link,
        input: Boundaries::default(),
        read_over: false,
        batch: None,
        limit: None,
        leaving: false,
    };
    std::future::poll_fn(|context| pump.poll(context)).await;
}

/// Moves frames between the socket and the link until one of them ends.
struct Pump<S> {
    stream: S,
    link: TaskSide,
    input: Boundaries,
    read_over: bool,
    batch: Option<Batch>,
    /// Runs only while the peer takes nothing, or while the last frames leave.
    limit: Option<Pin<Box<tokio::time::Sleep>>>,
    leaving: bool,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Pump<S> {
    fn poll(&mut self, context: &mut Context<'_>) -> Poll<()> {
        if self.link.attend(context) && !self.leaving {
            self.leaving = true;
            // One limit for everything that is left, not one for each write.
            self.limit
                .get_or_insert_with(|| Box::pin(tokio::time::sleep(STALL)));
        }
        if !self.leaving {
            self.read(context);
        }
        self.write(context)
    }

    fn read(&mut self, context: &mut Context<'_>) {
        while !self.read_over && self.link.wants_input() {
            let mut space = [MaybeUninit::<u8>::uninit(); READ_CHUNK];
            let mut buffer = ReadBuf::uninit(&mut space);
            let end = match Pin::new(&mut self.stream).poll_read(context, &mut buffer) {
                Poll::Pending => return,
                Poll::Ready(Ok(())) if !buffer.filled().is_empty() => {
                    let bytes = self.input.push(buffer.filled());
                    let frames = std::mem::take(&mut self.input.frames);
                    node_metrics::socket_read(frames, buffer.filled().len());
                    self.link.received(bytes, None);
                    continue;
                }
                Poll::Ready(end) => end,
            };
            self.read_over = true;
            self.link.received(self.input.end(), Some(end));
        }
    }

    /// Ready when the task is over.
    fn write(&mut self, context: &mut Context<'_>) -> Poll<()> {
        if self.leaving && self.link.purged() {
            return Poll::Ready(());
        }
        loop {
            let mut batch = match self.batch.take() {
                Some(batch) => batch,
                None => match self.link.work() {
                    Work::Write(batch) => batch,
                    // Nobody waits any more for the end of the TLS session.
                    _ if self.leaving => return Poll::Ready(()),
                    Work::Nothing => return Poll::Pending,
                    Work::Shutdown => {
                        let shut = Pin::new(&mut self.stream).poll_shutdown(context);
                        return match shut {
                            Poll::Pending => self.stalled(context, false),
                            Poll::Ready(Ok(())) => {
                                self.link.shut();
                                Poll::Ready(())
                            }
                            Poll::Ready(Err(error)) => self.failed(error.kind()),
                        };
                    }
                },
            };
            match poll_batch(&mut self.stream, context, &mut batch) {
                Poll::Pending => {
                    let joining = batch.joining;
                    self.batch = Some(batch);
                    return self.stalled(context, joining);
                }
                Poll::Ready(Err(error)) => return self.failed(error.kind()),
                Poll::Ready(Ok(())) => self.link.written(&batch),
            }
            if !self.leaving {
                self.limit = None;
            }
        }
    }

    fn stalled(&mut self, context: &mut Context<'_>, joining: bool) -> Poll<()> {
        let bound = if joining { JOIN_STALL } else { STALL };
        let limit = self
            .limit
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(bound)));
        ready!(limit.as_mut().poll(context));
        self.failed(io::ErrorKind::TimedOut)
    }

    fn failed(&self, kind: io::ErrorKind) -> Poll<()> {
        self.link.failed(kind);
        Poll::Ready(())
    }
}

/// Writes a batch and flushes it to the socket.
fn poll_batch<S: AsyncWrite + Unpin>(
    stream: &mut S,
    context: &mut Context<'_>,
    batch: &mut Batch,
) -> Poll<io::Result<()>> {
    while let Some(rest) = batch.bytes.get(batch.written..)
        && !rest.is_empty()
    {
        match ready!(Pin::new(&mut *stream).poll_write(context, rest))? {
            0 => return Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
            written => batch.written += written,
        }
    }
    Pin::new(stream).poll_flush(context)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "io_task_tests.rs"]
mod tests;
