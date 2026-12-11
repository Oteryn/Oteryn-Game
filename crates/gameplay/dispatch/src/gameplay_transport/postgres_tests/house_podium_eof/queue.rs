// Test-only access to the real queue, mounted from step.rs so the tests can
// construct exact capacity and simultaneous-due states without widening Queue.
use super::*;
use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
use std::{
    cell::Cell,
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::ReadBuf,
    time::{Instant, Interval},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

thread_local! {
    static HELD_ADMISSIONS: Cell<usize> = const { Cell::new(0) };
    static CAPACITY_DECLINES: Cell<usize> = const { Cell::new(0) };
    static PODIUM_GRANTS: Cell<usize> = const { Cell::new(0) };
    static LAST_WAKE: Cell<Option<ParkWake>> = const { Cell::new(None) };
}

pub(super) fn held_admitted() {
    HELD_ADMISSIONS.set(HELD_ADMISSIONS.get() + 1);
}

pub(super) fn held_declined() {
    CAPACITY_DECLINES.set(CAPACITY_DECLINES.get() + 1);
}

pub(super) fn podium_granted(wake: ParkWake) {
    PODIUM_GRANTS.set(PODIUM_GRANTS.get() + 1);
    LAST_WAKE.set(Some(wake));
}

impl FrameReader {
    pub(in crate::gameplay_transport) fn podium_grants() -> (usize, bool) {
        (
            PODIUM_GRANTS.get(),
            LAST_WAKE.get() == Some(ParkWake::Expired),
        )
    }

    pub(in crate::gameplay_transport) fn podium_held_counts() -> (usize, usize) {
        (HELD_ADMISSIONS.get(), CAPACITY_DECLINES.get())
    }

    pub(in crate::gameplay_transport) async fn podium_eligible_held_precedes_due() -> TestResult {
        for len in [1, MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP] {
            let (mut queue, mut cadence, mut services) = due_queue();
            let held = command(1)?;
            for _ in 0..len {
                queue.return_input(held_frame(held.clone()));
            }
            let mut read = Reader::new(Source::Eof);
            assert_input(
                queue
                    .next(&mut read, 1, &mut cadence, &mut services, None, None)
                    .await,
                &held,
            )?;
            assert_eq!(read.polls, 0);
            let cutoff = queue.due_input.as_ref().ok_or("due scan")?.until;
            tokio::time::advance(DUE_INPUT_GRACE).await;
            if len > 1 {
                assert_input(
                    queue
                        .next(&mut read, 1, &mut cadence, &mut services, None, None)
                        .await,
                    &held,
                )?;
                assert!(
                    queue
                        .due_input
                        .as_ref()
                        .ok_or("due scan")?
                        .took_boundary_command
                );
                assert_eq!(queue.due_input.as_ref().ok_or("due scan")?.until, cutoff);
            }
            assert_eq!(read.polls, 0);
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) async fn podium_full_queue_keeps_due_progress() -> TestResult
    {
        for candidate in [false, true] {
            let (mut queue, mut cadence, mut services) = due_queue();
            queue.podium_successor = Some(if candidate { 2 } else { 1 });
            for _ in 0..MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP {
                queue.return_input(held_frame(command(1)?));
            }
            queue.due_input = Some(spent_scan());
            let mut reader = Reader::new(Source::Eof);
            let now = Instant::now();
            assert_podium(
                queue
                    .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                    .await,
            );
            assert_eq!(Instant::now(), now);
            assert_eq!(reader.polls, 0);
            assert_eq!(queue.held.len(), MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP);
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) async fn podium_head_terminal_without_candidate() -> TestResult
    {
        for terminal in [Source::Eof, Source::Reset] {
            let (mut queue, mut cadence, mut services) = due_queue();
            let mut reader = Reader::new(terminal);
            assert!(matches!(
                queue
                    .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                    .await,
                Err(ServeEnd::Disconnected)
            ));
            assert_eq!(reader.polls, 1);
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) async fn podium_pending_read_keeps_progress() -> TestResult {
        let (mut queue, mut cadence, mut services) = due_queue();
        let now = Instant::now();
        let mut reader = Reader::new(Source::Pending);
        assert_podium(
            queue
                .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                .await,
        );
        assert_eq!(reader.polls, 2);
        assert_eq!(Instant::now(), now);

        // A simultaneous probe, service tick and manual wake keep their priority
        // even with a declined candidate and EOF waiting at the wire head.
        let mut cadence =
            tokio::time::interval_at(now - Duration::from_millis(1), Duration::from_secs(1));
        let mut services =
            tokio::time::interval_at(now - Duration::from_millis(1), Duration::from_secs(1));
        queue.buffer(
            command(2)?,
            now - Duration::from_millis(1),
            now,
            now + Duration::from_secs(1),
            FrameAdmission::new(now, now, false),
        );
        queue.return_input(held_frame(command(1)?));
        queue.due_input = Some(spent_scan());
        let mut reader = Reader::new(Source::Eof);
        assert!(matches!(
            queue
                .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                .await,
            Ok(Event::Probe)
        ));
        assert!(matches!(
            queue
                .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                .await,
            Ok(Event::Services)
        ));
        let Ok(Event::Input(input)) = queue
            .next(&mut reader, 1, &mut cadence, &mut services, None, None)
            .await
        else {
            return Err("expected the manual wake".into());
        };
        assert!(input.buffered_original);
        assert_eq!(input.frame, command(2)?);
        assert_eq!(reader.polls, 0);
        Ok(())
    }

    pub(in crate::gameplay_transport) async fn podium_wire_frame_policy() -> TestResult {
        for latched in [false, true] {
            let (mut queue, mut cadence, mut services) = due_queue();
            let wire = command(if latched { 3 } else { 2 })?;
            let mut bytes = Vec::new();
            write_frame(&mut bytes, &wire).await?;
            let mut reader = Reader::new(Source::Frame(io::Cursor::new(bytes)));
            if latched {
                let held = command(2)?;
                queue.hold_for_podium(held.clone(), false, Instant::now(), 2);
                assert_podium(
                    queue
                        .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                        .await,
                );
                assert_eq!(reader.polls, 2, "completed exactly one frame");
                queue.set_podium_due(None);
                assert_input(
                    queue
                        .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                        .await,
                    &held,
                )?;
            }
            assert_input(
                queue
                    .next(&mut reader, 1, &mut cadence, &mut services, None, None)
                    .await,
                &wire,
            )?;
            assert_eq!(reader.polls, 2, "delivered the wire frame once");
        }
        Ok(())
    }
}

fn due_queue() -> (Queue, Interval, Interval) {
    let now = Instant::now();
    let mut queue = Queue::default();
    queue.set_podium_due(Some(now - Duration::from_millis(1)));
    let period = Duration::from_secs(1);
    (
        queue,
        tokio::time::interval_at(now + period, period),
        tokio::time::interval_at(now + period, period),
    )
}

fn spent_scan() -> DueInput {
    DueInput {
        until: Instant::now(),
        holder_step: None,
        took_boundary_command: true,
    }
}

fn command(id: u64) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(encode_client_command(
        1,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &[],
        },
    )?)
}

fn held_frame(frame: Vec<u8>) -> HeldFrame {
    HeldFrame {
        frame,
        received_at: Instant::now(),
        arrived_while_buffered: false,
    }
}

fn assert_input(event: Result<Event, ServeEnd>, frame: &[u8]) -> TestResult {
    let Ok(Event::Input(input)) = event else {
        return Err("expected ingress".into());
    };
    assert_eq!(input.frame, frame);
    Ok(())
}

fn assert_podium(event: Result<Event, ServeEnd>) {
    assert!(
        matches!(event, Ok(Event::PodiumWalk(ParkWake::Paced))),
        "expected a paced podium turn"
    );
}

enum Source {
    Eof,
    Reset,
    Pending,
    Frame(io::Cursor<Vec<u8>>),
}

struct Reader {
    source: Source,
    polls: usize,
}

impl Reader {
    fn new(source: Source) -> Self {
        Self { source, polls: 0 }
    }
}

impl AsyncRead for Reader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.polls += 1;
        match &mut self.source {
            Source::Eof => Poll::Ready(Ok(())),
            Source::Reset => Poll::Ready(Err(io::ErrorKind::ConnectionReset.into())),
            Source::Pending => Poll::Pending,
            Source::Frame(cursor) => Pin::new(cursor).poll_read(cx, buf),
        }
    }
}
