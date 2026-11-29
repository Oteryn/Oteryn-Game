//! Run a production Session on untouched inbound bytes and compare its outbound wire.
use super::replay_session_api::{Admission, Session, read_frame};
use super::replay_wire::{MessageType, decode_wire_envelope};
use std::{
    io,
    pin::Pin,
    sync::atomic::{AtomicUsize, Ordering},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};

type ReplayError = Box<dyn std::error::Error>;

pub(crate) struct ReplayStream<'a> {
    stream: DuplexStream,
    received: &'a AtomicUsize,
}

impl AsyncRead for ReplayStream<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.received
            .fetch_add(buf.filled().len() - before, Ordering::Relaxed);
        result
    }
}

impl AsyncWrite for ReplayStream<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

pub(crate) async fn replay_production_path<R>(
    server_wire: &[u8],
    expected_commands: &[u8],
    command_boundary: usize,
    admission: Admission<'_>,
    drive_ui: impl AsyncFnOnce(Session<ReplayStream<'_>>) -> Result<R, ReplayError>,
) -> Result<R, ReplayError> {
    if server_wire.is_empty() {
        return Err("production replay requires captured server frames".into());
    }
    let (prefix, response) = server_wire
        .split_at_checked(command_boundary)
        .ok_or("production replay command boundary exceeds the inbound capture")?;
    // A capture may have pushes between submission and the result. Preserve
    // those bytes after the gesture gate and require a single terminal reply.
    for (mut group, count) in [
        (prefix, 0),
        (response, usize::from(!expected_commands.is_empty())),
    ] {
        let mut results = 0;
        while !group.is_empty() {
            let frame = read_frame(&mut group).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::CommandResult {
                results += 1;
            }
        }
        if results != count {
            return Err("production replay requires one captured result per gesture".into());
        }
    }
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (done, finished) = tokio::sync::oneshot::channel();
    let driver = async {
        read_frame(&mut peer).await?; // Bootstrap includes no retained grant.
        let (mut reader, mut writer) = tokio::io::split(peer);
        let mut expected = expected_commands;
        let mut before_response = 0;
        while !expected.is_empty() {
            let frame = read_frame(&mut expected).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::ClientCommand {
                if before_response != 0 {
                    return Err("production replay received multiple captured gestures".into());
                }
                before_response = expected_commands.len() - expected.len();
            }
        }
        if !response.is_empty() && before_response == 0 {
            return Err("production replay captured result has no corresponding command".into());
        }
        let exchange = async {
            let mut actual = vec![0; before_response];
            reader.read_exact(&mut actual).await?;
            if actual != expected_commands[..before_response] {
                return Err("production gesture differs from the captured command".into());
            }
            Ok::<(), ReplayError>(())
        };
        tokio::try_join!(
            async { writer.write_all(prefix).await.map_err(Into::into) },
            exchange
        )?;
        // Compare every remaining outgoing byte, including liveness frames.
        let drain = async {
            let mut actual = Vec::new();
            reader.read_to_end(&mut actual).await?;
            if actual != expected_commands[before_response..] {
                return Err("production replay has missing or unexpected outbound bytes".into());
            }
            Ok::<(), ReplayError>(())
        };
        let send = async {
            writer.write_all(response).await?;
            finished
                .await
                .map_err(|_| "production replay UI did not complete")?;
            Ok::<(), ReplayError>(())
        };
        tokio::try_join!(send, drain)?;
        Ok::<(), ReplayError>(())
    };
    let received = AtomicUsize::new(0);
    let ui = async {
        let mut session = Session::admit(
            ReplayStream {
                stream: client,
                received: &received,
            },
            admission,
        )
        .await?;
        while received.load(Ordering::Relaxed) < command_boundary {
            session
                .service_liveness(std::time::Duration::from_millis(20))
                .await?;
        }
        let result = drive_ui(session).await?;
        done.send(())
            .map_err(|_| "production replay peer ended early")?;
        Ok::<R, ReplayError>(result)
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::try_join!(ui, driver)
    })
    .await??;
    let consumed = received.load(Ordering::Relaxed);
    if consumed != server_wire.len() {
        return Err(format!(
            "production replay consumed {consumed} of {} server bytes",
            server_wire.len()
        )
        .into());
    }
    Ok(result)
}
