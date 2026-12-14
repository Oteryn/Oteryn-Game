//! Record the bytes read and written by Session on a real composed connection.
use super::{TestResult, fixture::debug};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, IDLE_LIVENESS, serve_admitted},
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    CharacterId, MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
};
use oteryn_session::{Admission, Session};
use std::{
    cell::RefCell,
    io,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};

#[derive(Default)]
struct Transcript {
    server: Vec<u8>,
    client: Vec<u8>,
    receipt_boundaries: Vec<(usize, usize)>,
}

pub(super) struct RecordingPeer {
    stream: DuplexStream,
    transcript: Rc<RefCell<Transcript>>,
}

impl AsyncRead for RecordingPeer {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let start = buf.filled().len();
        let result = Pin::new(&mut this.stream).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) && buf.filled().len() > start {
            let mut transcript = this.transcript.borrow_mut();
            transcript.server.extend_from_slice(&buf.filled()[start..]);
            let boundary = (transcript.client.len(), transcript.server.len());
            if let Some(last) = transcript.receipt_boundaries.last_mut()
                && last.0 == boundary.0
            {
                *last = boundary;
            } else {
                transcript.receipt_boundaries.push(boundary);
            }
        }
        result
    }
}

impl AsyncWrite for RecordingPeer {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.stream).poll_write(cx, bytes);
        if let Poll::Ready(Ok(written)) = result {
            this.transcript
                .borrow_mut()
                .client
                .extend_from_slice(&bytes[..written]);
        }
        result
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

pub(super) async fn record_and_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    mut drive: impl AsyncFnMut(Session<RecordingPeer>) -> TestResult,
) -> TestResult {
    let character = admitted.item_fence.ok_or("client item fence")?.character_id;
    let client_admission = || -> TestResult<Admission<'static>> {
        Ok(Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(character.as_bytes()).map_err(debug)?,
            admission_material: b"recorded M09",
            client_build_id: "m09-recorded-frames",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(10),
        })
    };
    super::maintain_ready(owner.root).await?;
    let captured = Rc::new(RefCell::new(Transcript::default()));
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bootstrap)
                .map_err(debug)?
                .message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &accepted).await?;
        tokio::select! {
            _ = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS) => {}
            result = super::item_craft_fixtures::maintain_ready(owner) => result?,
        }
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let live = async {
        let client = Session::admit(
            RecordingPeer {
                stream: client,
                transcript: Rc::clone(&captured),
            },
            client_admission()?,
        )
        .await
        .map_err(|error| format!("live M09 admission: {error}"))?;
        drive(client)
            .await
            .map_err(|error| format!("live M09 frames: {error}").into())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, live)
    })
    .await??;

    let Transcript {
        server,
        client,
        receipt_boundaries,
    } = captured.take();
    assert!(!server.is_empty() && !client.is_empty());
    let played = Rc::new(RefCell::new(Transcript::default()));
    let (mut playback, replay) = tokio::io::duplex(1 << 20);
    let frames = async {
        let mut requests = vec![0; client.len()];
        let mut sent = 0;
        let mut received = 0;
        // A result must stay behind the request that caused it. In particular,
        // the idle reader must not see the following command's result early.
        for (client_end, server_end) in receipt_boundaries {
            playback
                .read_exact(&mut requests[received..client_end])
                .await?;
            assert_eq!(requests[received..client_end], client[received..client_end]);
            received = client_end;
            playback.write_all(&server[sent..server_end]).await?;
            sent = server_end;
        }
        playback.read_exact(&mut requests[received..]).await?;
        assert_eq!(
            requests, client,
            "client issued identical requests during replay"
        );
        playback.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let decoding = async {
        let replay = Session::admit(
            RecordingPeer {
                stream: replay,
                transcript: Rc::clone(&played),
            },
            client_admission()?,
        )
        .await
        .map_err(|error| format!("recorded M09 admission: {error}"))?;
        drive(replay)
            .await
            .map_err(|error| format!("recorded M09 frames: {error}").into())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(frames, decoding)
    })
    .await??;
    assert_eq!(played.borrow().server, server);
    Ok(())
}
