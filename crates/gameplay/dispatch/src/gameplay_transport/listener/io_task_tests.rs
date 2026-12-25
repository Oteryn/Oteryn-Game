use super::super::wakes::Wakes;
use super::*;
use crate::gameplay_transport::tcp_tls::{FrameReader, queue_frame, read_frame, write_frame};
use std::error::Error;
use std::pin::pin;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio_rustls::rustls;

type TestResult = Result<(), Box<dyn Error>>;

fn connect(capacity: usize) -> (IoStream, IoTask, DuplexStream) {
    let (server, client) = tokio::io::duplex(capacity);
    let (stream, task) = spawn(async move { Ok(server) }, None);
    (stream, task, client)
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
}

fn paused() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
}

/// One attempt to queue a frame. `None` when the queue has no place for it.
async fn attempt(stream: &mut IoStream, body: &[u8]) -> Option<io::Result<()>> {
    let mut write = pin!(queue_frame(stream, body));
    std::future::poll_fn(|context| {
        Poll::Ready(match write.as_mut().poll(context) {
            Poll::Ready(result) => Some(result),
            Poll::Pending => None,
        })
    })
    .await
}

async fn fill(stream: &mut IoStream, body: &[u8]) -> io::Result<usize> {
    let mut frames = 0;
    while let Some(result) = attempt(stream, body).await {
        result?;
        frames += 1;
    }
    Ok(frames)
}

fn numbered(number: u32) -> Vec<u8> {
    let mut body = number.to_be_bytes().to_vec();
    body.resize(4 + (number as usize * 37) % 3_000, 7);
    body
}

#[test]
fn x8n_frames_keep_their_order_under_load() -> TestResult {
    const FRAMES: u32 = 5_000;
    runtime()?.block_on(async {
        let (mut stream, task, mut client) = connect(4_096);
        let reader = tokio::spawn(async move {
            for number in 0..FRAMES {
                assert_eq!(read_frame(&mut client).await?, numbered(number));
            }
            assert_eq!(client.read(&mut [0]).await?, 0, "nothing follows");
            Ok::<_, io::Error>(())
        });
        for number in 0..FRAMES {
            // Frames that wait for their write go through the same queue.
            if number.is_multiple_of(97) {
                write_frame(&mut stream, &numbered(number)).await?;
            } else {
                queue_frame(&mut stream, &numbered(number)).await?;
            }
        }
        drop(stream);
        task.closed().await;
        reader.await??;
        Ok(())
    })
}

#[test]
fn x8n_a_batch_of_frames_in_one_write_arrives_as_its_frames() -> TestResult {
    runtime()?.block_on(async {
        let (mut stream, _task, mut client) = connect(64);
        let mut batch = Vec::new();
        for number in 0..200 {
            let body = numbered(number);
            batch.extend_from_slice(&u32::try_from(body.len())?.to_be_bytes());
            batch.extend_from_slice(&body);
        }
        let reader = tokio::spawn(async move {
            for number in 0..200 {
                assert_eq!(read_frame(&mut client).await?, numbered(number));
            }
            Ok::<_, io::Error>(())
        });
        stream.write_all(&batch).await?;
        stream.flush().await?;
        reader.await??;
        Ok(())
    })
}

#[test]
fn x8n_the_queue_holds_the_registered_frames_and_bytes() -> TestResult {
    paused()?.block_on(async {
        // The peer takes four bytes, so no frame is ever written whole.
        let (mut stream, _task, _client) = connect(4);
        assert_eq!(fill(&mut stream, &[1]).await?, OUTBOUND_FRAMES);
        let (mut stream, _task, _client) = connect(4);
        assert_eq!(fill(&mut stream, &vec![1; 300_000]).await?, 3);
        assert_eq!(fill(&mut stream, &vec![1; 100_000]).await?, 1);
        // The largest legal frame is above the bytes together with its prefix.
        let (mut stream, _task, _client) = connect(4);
        assert_eq!(fill(&mut stream, &vec![1; 1 << 20]).await?, 1);
        assert_eq!(fill(&mut stream, &[1]).await?, 0);
        Ok(())
    })
}

#[test]
fn x8n_a_slow_client_does_not_delay_another() -> TestResult {
    runtime()?.block_on(async {
        let (mut slow, _slow_task, _slow_client) = connect(4);
        fill(&mut slow, &[1; 100]).await?;
        let (mut fast, _fast_task, mut fast_client) = connect(4_096);
        let exchange = async {
            for number in 0..200 {
                write_frame(&mut fast_client, &numbered(number)).await?;
                let request = read_frame(&mut fast).await?;
                assert_eq!(request, numbered(number));
                write_frame(&mut fast, &request).await?;
                assert_eq!(read_frame(&mut fast_client).await?, request);
                assert!(attempt(&mut slow, &[2]).await.is_none(), "still full");
            }
            Ok::<_, io::Error>(())
        };
        tokio::time::timeout(STALL, exchange).await??;
        Ok(())
    })
}

#[test]
fn x8n_the_last_frame_before_a_close_arrives() -> TestResult {
    runtime()?.block_on(async {
        // The game side is gone before the peer reads its first byte.
        let (mut stream, task, mut client) = connect(16);
        for number in 0..20 {
            queue_frame(&mut stream, &numbered(number)).await?;
        }
        queue_frame(&mut stream, b"reason").await?;
        drop(stream);
        let reader = async {
            for number in 0..20 {
                assert_eq!(read_frame(&mut client).await?, numbered(number));
            }
            assert_eq!(read_frame(&mut client).await?, b"reason");
            let end = client.read(&mut [0]).await?;
            Ok::<_, io::Error>(end)
        };
        let mut reader = pin!(reader);
        let mut closed = pin!(task.closed());
        let mut read = None;
        let mut over = false;
        std::future::poll_fn(|context| {
            if read.is_none()
                && let Poll::Ready(end) = reader.as_mut().poll(context)
            {
                read = Some(end);
            }
            over = over || closed.as_mut().poll(context).is_ready();
            if over && read.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        assert_eq!(read.ok_or("no end")??, 0);
        Ok(())
    })
}

#[test]
fn x8n_a_flush_ends_after_the_write_and_a_shutdown_after_the_last_frame() -> TestResult {
    paused()?.block_on(async {
        let (mut stream, task, mut client) = connect(4);
        queue_frame(&mut stream, &[9; 10]).await?;
        let early = tokio::time::timeout(Duration::from_secs(1), stream.flush()).await;
        assert!(early.is_err(), "the peer has not taken the frame");
        assert_eq!(read_frame(&mut client).await?, [9; 10]);
        stream.flush().await?;
        queue_frame(&mut stream, &[8]).await?;
        let reader = tokio::spawn(async move {
            let last = read_frame(&mut client).await?;
            let end = client.read(&mut [0]).await?;
            Ok::<_, io::Error>((last, end))
        });
        stream.shutdown().await?;
        assert_eq!(reader.await??, (vec![8], 0));
        // The listener shuts a stream down that its session shut down already.
        stream.shutdown().await?;
        assert!(queue_frame(&mut stream, &[7]).await.is_err());
        drop(stream);
        task.closed().await;
        Ok(())
    })
}

#[test]
fn x8n_a_writer_with_one_attempt_sees_a_queued_frame_as_flushed() -> TestResult {
    paused()?.block_on(async {
        let (mut stream, _task, _client) = connect(4);
        stream.flush_when_queued();
        queue_frame(&mut stream, &[9; 10]).await?;
        stream.flush().await?;
        fill(&mut stream, &[1]).await?;
        assert!(attempt(&mut stream, &[1]).await.is_none(), "backpressure");
        Ok(())
    })
}

/// A viewer loses the right to watch while frames wait for its slow socket.
#[test]
fn x8n_frames_that_wait_are_dropped_with_a_writer_of_one_attempt() -> TestResult {
    paused()?.block_on(async {
        let (mut stream, task, mut client) = connect(4);
        stream.flush_when_queued();
        for body in [[1; 10], [2; 10], [3; 10]] {
            queue_frame(&mut stream, &body).await?;
        }
        // The task fills the socket, and the rest of the first frame waits in it.
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        drop(stream);
        task.closed().await;
        let mut taken = Vec::new();
        client.read_to_end(&mut taken).await?;
        assert_eq!(taken.len(), 4, "what the socket had already");
        Ok(())
    })
}

#[test]
fn x8n_a_peer_that_takes_nothing_loses_the_connection_at_the_write_bound() -> TestResult {
    paused()?.block_on(async {
        let (mut stream, task, _client) = connect(4);
        let begin = tokio::time::Instant::now();
        queue_frame(&mut stream, &[1; 100]).await?;
        // The game side only waits for input, and still learns it.
        let (read, cause) = super::super::capture_transport_failure(read_frame(&mut stream)).await;
        assert_eq!(
            read.map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        let waited = begin.elapsed();
        assert!(waited >= STALL && waited < STALL * 2, "{waited:?}");
        let cause = cause.ok_or("no cause")?;
        assert_eq!(cause.stage, "write");
        assert_eq!(cause.kind, io::ErrorKind::TimedOut);
        let write = queue_frame(&mut stream, &[1]).await;
        assert_eq!(
            write.map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert!(stream.flush().await.is_err());
        drop(stream);
        task.closed().await;
        Ok(())
    })
}

#[test]
fn x8n_the_task_ends_with_the_session_and_the_session_with_the_task() -> TestResult {
    paused()?.block_on(async {
        // The session ends first, once idle and once with a peer that takes nothing.
        let (stream, task, mut client) = connect(64);
        drop(stream);
        task.closed().await;
        assert_eq!(client.read(&mut [0]).await?, 0);
        let (mut stream, task, client) = connect(4);
        queue_frame(&mut stream, &[1; 100]).await?;
        let begin = tokio::time::Instant::now();
        drop(stream);
        task.closed().await;
        assert!(begin.elapsed() < STALL * 2);
        drop(client);
        // A handshake that never ends does not outlive its connection either.
        let (stream, task) = spawn::<DuplexStream>(std::future::pending(), None);
        drop(stream);
        let begin = tokio::time::Instant::now();
        task.closed().await;
        assert!(begin.elapsed() < STALL);
        // The peer ends first: its last frame, the end of the stream, a failing write.
        let (mut stream, task, mut client) = connect(64);
        write_frame(&mut client, &[5]).await?;
        drop(client);
        assert_eq!(read_frame(&mut stream).await?, [5]);
        let end = read_frame(&mut stream).await;
        assert_eq!(
            end.map_err(|error| error.kind()),
            Err(io::ErrorKind::UnexpectedEof)
        );
        assert!(write_frame(&mut stream, &[6]).await.is_err());
        // An aborted task is a lost connection.
        task.abandon().await;
        let (mut stream, task, _client) = connect(64);
        stream.opened().await?;
        task.abandon().await;
        let lost = read_frame(&mut stream).await;
        assert_eq!(
            lost.map_err(|error| error.kind()),
            Err(io::ErrorKind::ConnectionAborted)
        );
        Ok(())
    })
}

/// A socket that fails in its own way at the first read.
struct Broken(fn() -> io::Result<()>);

impl AsyncRead for Broken {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready((self.0)())
    }
}

impl AsyncWrite for Broken {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[test]
fn x8n_a_panic_in_the_task_is_one_lost_connection() -> TestResult {
    runtime()?.block_on(async {
        let (mut other, _other_task, mut other_client) = connect(64);
        let (mut stream, task) = spawn(
            async { Ok(Broken(|| std::panic::resume_unwind(Box::new("socket")))) },
            None,
        );
        let lost = read_frame(&mut stream).await;
        assert_eq!(
            lost.map_err(|error| error.kind()),
            Err(io::ErrorKind::ConnectionAborted)
        );
        assert!(write_frame(&mut stream, &[1]).await.is_err());
        drop(stream);
        task.closed().await;
        write_frame(&mut other, &[2]).await?;
        assert_eq!(read_frame(&mut other_client).await?, [2]);
        Ok(())
    })
}

/// The peer's input is all there. The reader gives the other connections a turn and goes on.
#[test]
fn x8n_a_flood_of_frames_gives_the_others_a_turn() -> TestResult {
    paused()?.block_on(async {
        const FRAMES: u32 = 300;
        let (mut stream, _task, mut client) = connect(1 << 20);
        for _ in 0..FRAMES {
            write_frame(&mut client, &[1]).await?;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
        let mut polls = 0_usize;
        let mut read = pin!(async {
            for _ in 0..FRAMES {
                read_frame(&mut stream).await?;
            }
            Ok::<_, io::Error>(())
        });
        std::future::poll_fn(|context| {
            polls += 1;
            read.as_mut().poll(context)
        })
        .await?;
        // Two reads for each frame.
        assert!(polls >= FRAMES as usize * 2 / READS_IN_A_ROW, "{polls}");
        Ok(())
    })
}

#[test]
fn x8n_a_read_error_keeps_its_cause() -> TestResult {
    runtime()?.block_on(async {
        let (mut stream, _task) = spawn(
            async {
                Ok(Broken(|| {
                    Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        rustls::Error::DecryptError,
                    ))
                }))
            },
            None,
        );
        let error = read_frame(&mut stream).await.err().ok_or("no error")?;
        let cause = error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<rustls::Error>());
        assert_eq!(cause, Some(&rustls::Error::DecryptError));
        let error = read_frame(&mut stream).await.err().ok_or("no error")?;
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let (mut stream, _task) =
            spawn::<DuplexStream>(async { Err(io::ErrorKind::InvalidInput.into()) }, None);
        let opened = stream.opened().await;
        assert_eq!(
            opened.map_err(|error| error.kind()),
            Err(io::ErrorKind::InvalidInput)
        );
        Ok(())
    })
}

#[test]
fn x8n_the_reader_judges_the_same_bytes_as_before() -> TestResult {
    runtime()?.block_on(async {
        // A frame that is cut off: the reader still knows how much of it came.
        let (mut stream, _task, mut client) = connect(64);
        client.write_all(&[0, 0, 0, 9, 1, 2]).await?;
        drop(client);
        let mut frames = FrameReader::default();
        let end = frames.next(&mut stream).await;
        assert_eq!(
            end.map_err(|error| error.kind()),
            Err(io::ErrorKind::UnexpectedEof)
        );
        assert_eq!(frames.partial_frame(), (6, Some([1, 2].as_slice())));
        // A refused prefix is refused at once, with its peer still connected.
        for prefix in [[0; 4], [255; 4]] {
            let (mut stream, _task, mut client) = connect(64);
            client.write_all(&prefix).await?;
            let refused = FrameReader::default().next(&mut stream).await;
            assert_eq!(
                refused.map_err(|error| error.kind()),
                Err(io::ErrorKind::InvalidData)
            );
            drop(client);
        }
        // So is a prefix above the reader's own bound, which is above what the task holds.
        let (mut stream, _task, mut client) = connect(64);
        client.write_all(&16_433_u32.to_be_bytes()).await?;
        let refused = FrameReader::bounded(16_432).next(&mut stream).await;
        assert!(refused.is_err());
        Ok(())
    })
}

#[test]
fn x8n_boundaries_pass_every_byte_once_and_only_whole_small_frames() -> TestResult {
    let sizes = [1, 3, 16_380, 16_381, 40_000, 2, 8_000, 9_000, 1];
    let mut sent = Vec::new();
    for size in sizes {
        sent.extend_from_slice(&u32::try_from(size)?.to_be_bytes());
        sent.resize(sent.len() + size, 7);
    }
    for step in [1, 3, 1_000, 8_192, sent.len()] {
        let mut boundaries = Boundaries::default();
        let mut passed = Vec::new();
        for bytes in sent.chunks(step) {
            passed.extend(boundaries.push(bytes));
            assert!(boundaries.held.len() < READ_AHEAD);
        }
        assert!(passed == sent, "step {step}");
        assert_eq!(boundaries.frames, sizes.len() as u64);
        assert!(boundaries.end().is_empty());
    }
    let mut boundaries = Boundaries::default();
    assert!(boundaries.push(&[0, 0, 0, 2, 1]).is_empty());
    assert_eq!(boundaries.push(&[1, 0, 0]), [0, 0, 0, 2, 1, 1]);
    assert_eq!(boundaries.end(), [0, 0]);
    Ok(())
}

/// 500 connections in memory. Each client sends its request byte by byte and reads ten frames.
/// The game side is woken for the handshake, the request and the written answer, not for bytes.
#[test]
fn x8n_five_hundred_connections_cost_a_bounded_number_of_wakes() -> TestResult {
    const PEERS: usize = 500;
    const ANSWERS: u32 = 10;
    runtime()?.block_on(async {
        let mut clients = Vec::new();
        let wakes = Wakes::default();
        let mut peers = Vec::new();
        for _ in 0..PEERS {
            let (mut stream, task, mut client) = connect(256);
            clients.push(tokio::spawn(async move {
                for byte in [0, 0, 0, 3, 1, 2, 3] {
                    client.write_all(&[byte]).await?;
                    tokio::task::yield_now().await;
                }
                for number in 0..ANSWERS {
                    assert_eq!(read_frame(&mut client).await?, numbered(number));
                }
                client.read(&mut [0]).await
            }));
            let work: Pin<Box<dyn Future<Output = io::Result<IoTask>>>> = Box::pin(async move {
                stream.opened().await?;
                assert_eq!(read_frame(&mut stream).await?, [1, 2, 3]);
                for number in 0..ANSWERS {
                    queue_frame(&mut stream, &numbered(number)).await?;
                }
                stream.flush().await?;
                Ok(task)
            });
            peers.push(wakes.track(work));
        }
        let mut polls = 0;
        let mut tasks = Vec::new();
        std::future::poll_fn(|context| {
            wakes.listen(context);
            peers.retain_mut(|peer| {
                let polled = peer.poll_woken(|work, context| {
                    polls += 1;
                    work.as_mut().poll(context)
                });
                match polled {
                    Poll::Pending => true,
                    Poll::Ready(task) => {
                        tasks.push(task);
                        false
                    }
                }
            });
            match peers.is_empty() {
                true => Poll::Ready(()),
                false => Poll::Pending,
            }
        })
        .await;
        // The first poll, and one for each of the three waits.
        assert!(polls <= PEERS * 4, "{polls} polls");
        assert_eq!(tasks.len(), PEERS);
        for task in tasks {
            task?.closed().await;
        }
        for client in clients {
            assert_eq!(client.await??, 0);
        }
        Ok(())
    })
}
