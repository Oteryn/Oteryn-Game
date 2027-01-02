use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::io;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, rustls, server::TlsStream};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::tcp_tls::FrameFailure;
use oteryn_gameplay_dispatch_core::gameplay_transport::tcp_tls::record_failure;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::tcp_tls::record_protocol_failure;

pub(super) fn record_transport_timeout(stage: &'static str) -> io::Error {
    let error = io::Error::from(io::ErrorKind::TimedOut);
    record_failure(stage, &error);
    error
}

pub(super) fn record_write_timeout() -> io::Error {
    record_transport_timeout("write")
}

pub(super) fn tls_config(
    certificates: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<rustls::ServerConfig>, rustls::Error> {
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(certificates, key)?;
    config.alpn_protocols = vec![crate::foundation::ALPN_OTERYN_GAME_V1.as_bytes().to_vec()];
    config.max_early_data_size = 0;
    Ok(Arc::new(config))
}

fn configure_game_socket(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)
}

pub(super) async fn accept_tls(
    stream: TcpStream,
    config: Arc<rustls::ServerConfig>,
) -> io::Result<TlsStream<TcpStream>> {
    configure_game_socket(&stream)?;
    let stream = TlsAcceptor::from(config).accept(stream).await?;
    let (_, negotiated) = stream.get_ref();
    if negotiated.protocol_version() != Some(rustls::ProtocolVersion::TLSv1_3)
        || negotiated.alpn_protocol() != Some(crate::foundation::ALPN_OTERYN_GAME_V1.as_bytes())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "gameplay TLS profile mismatch",
        ));
    }
    Ok(stream)
}

pub(super) async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Vec<u8>> {
    let length = read_frame_length(reader).await?;
    read_frame_body(reader, length).await
}

pub(super) async fn read_frame_length<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> io::Result<crate::foundation::FrameLength> {
    let mut prefix = [0u8; 4];
    reader
        .read_exact(&mut prefix)
        .await
        .inspect_err(|error| record_failure("read", error))?;
    crate::foundation::FrameLength::from_prefix(&prefix)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        .inspect_err(|error| record_failure("frame_length", error))
}

pub(super) async fn read_frame_body<R: AsyncRead + Unpin>(
    reader: &mut R,
    length: crate::foundation::FrameLength,
) -> io::Result<Vec<u8>> {
    let mut body = vec![0; length.get() as usize];
    reader
        .read_exact(&mut body)
        .await
        .inspect_err(|error| record_failure("read", error))?;
    Ok(body)
}

/// Incremental frame reader whose `next` is cancel-safe: bytes read by a cancelled call stay
/// buffered, so an admitted connection can race reads against its liveness cadence.
#[derive(Default)]
pub(super) struct FrameReader {
    max_body: Option<usize>,
    unread: Option<io::Result<Vec<u8>>>,
    prefix: [u8; 4],
    prefix_filled: usize,
    body: Option<Vec<u8>>,
    body_filled: usize,
}

impl FrameReader {
    pub(super) fn bounded(max_body: usize) -> Self {
        Self {
            max_body: Some(max_body),
            ..Self::default()
        }
    }

    /// Read progress retained when `next` fails. The byte count includes the length prefix.
    pub(super) fn partial_frame(&self) -> (usize, Option<&[u8]>) {
        (
            self.prefix_filled + self.body_filled,
            self.body.as_deref().map(|body| &body[..self.body_filled]),
        )
    }

    pub(super) fn pending_frame(&self) -> (&[u8], &[u8]) {
        let body = self.body.as_deref().unwrap_or_default();
        (
            &self.prefix[..self.prefix_filled],
            &body[..self.body_filled],
        )
    }

    /// Restore a speculative read so ordinary input handling sees it in order.
    pub(super) fn put_back(&mut self, frame: io::Result<Vec<u8>>) {
        debug_assert!(self.unread.is_none());
        self.unread = Some(frame);
    }

    pub(super) async fn next<R: AsyncRead + Unpin>(
        &mut self,
        reader: &mut R,
    ) -> io::Result<Vec<u8>> {
        self.read(reader)
            .await
            .inspect_err(|error| record_failure("read", error))
    }

    async fn read<R: AsyncRead + Unpin>(&mut self, reader: &mut R) -> io::Result<Vec<u8>> {
        if let Some(frame) = self.unread.take() {
            return frame;
        }
        loop {
            if let Some(body) = self.body.as_mut() {
                if self.body_filled == body.len() {
                    let frame = std::mem::take(body);
                    self.body = None;
                    self.body_filled = 0;
                    self.prefix_filled = 0;
                    return Ok(frame);
                }
                let read = reader.read(&mut body[self.body_filled..]).await?;
                if read == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                self.body_filled += read;
                continue;
            }
            let read = reader.read(&mut self.prefix[self.prefix_filled..]).await?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.prefix_filled += read;
            if self.prefix_filled == self.prefix.len() {
                let length = crate::foundation::FrameLength::from_prefix(&self.prefix)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
                    .inspect_err(|error| record_failure("frame_length", error))?;
                if self.max_body.is_some_and(|max| length.get() as usize > max) {
                    let error = io::ErrorKind::InvalidData.into();
                    record_failure("frame_length", &error);
                    return Err(error);
                }
                self.body = Some(vec![0; length.get() as usize]);
            }
        }
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static FAIL_FRAME_WRITE: fn(&[u8]) -> bool;
    pub(in crate::gameplay_transport) static STALL_FRAME_WRITE: fn(&[u8]) -> bool;
}

/// Writes one frame and waits until it was written to the socket.
pub(super) async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    body: &[u8],
) -> io::Result<()> {
    write_frame_with_progress(writer, body, &mut false).await
}

/// Writes one frame without waiting for its flush. On a connection of the listener that is a
/// place in the bounded queue of its socket task: only a full queue waits. What must know that
/// the frame was written flushes after it.
pub(super) async fn queue_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    body: &[u8],
) -> io::Result<()> {
    let prefix = frame_prefix(body)?;
    put_frame(writer, prefix, body, &mut false)
        .await
        .inspect_err(record_write_failure)
}

/// Mark the first accepted byte, before awaiting the rest of the frame or its flush.
pub(super) async fn write_frame_with_progress<W: AsyncWrite + Unpin>(
    writer: &mut W,
    body: &[u8],
    started: &mut bool,
) -> io::Result<()> {
    let prefix = frame_prefix(body)?;
    let result = async {
        put_frame(writer, prefix, body, started).await?;
        writer.flush().await
    }
    .await;
    result.inspect_err(record_write_failure)
}

fn frame_prefix(body: &[u8]) -> io::Result<[u8; 4]> {
    let length = u32::try_from(body.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "gameplay frame length overflow",
        )
    })?;
    let length = crate::foundation::FrameLength::new(length)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    Ok(length.to_prefix())
}

async fn put_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    prefix: [u8; 4],
    body: &[u8],
    started: &mut bool,
) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_FRAME_WRITE
        .try_with(|fail| fail(body))
        .unwrap_or(false)
    {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    #[cfg(test)]
    if STALL_FRAME_WRITE
        .try_with(|stall| stall(body))
        .unwrap_or(false)
    {
        std::future::pending::<()>().await;
    }
    let written = writer.write(&prefix).await?;
    if written == 0 {
        return Err(io::ErrorKind::WriteZero.into());
    }
    *started = true;
    writer.write_all(&prefix[written..]).await?;
    writer.write_all(body).await
}

pub(super) fn record_write_failure(error: &io::Error) {
    record_failure("write", error);
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use std::error::Error;
    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpStream};

    #[test]
    fn accepted_game_socket_disables_nagle() -> io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let listener = TcpListener::bind("127.0.0.1:0").await?;
                let _client = TcpStream::connect(listener.local_addr()?).await?;
                let (stream, _) = listener.accept().await?;
                stream.set_nodelay(false)?;
                configure_game_socket(&stream)?;
                assert!(stream.nodelay()?);
                Ok(())
            })
    }

    #[test]
    fn frame_reader_keeps_partial_bytes_across_cancelled_reads() -> Result<(), Box<dyn Error>> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let (mut server, mut client) = tokio::io::duplex(64);
                let mut frames = FrameReader::default();
                // Two bytes of the prefix, then the read is cancelled.
                client.write_all(&[0, 0]).await?;
                let pending = tokio::time::timeout(
                    std::time::Duration::from_millis(20),
                    frames.next(&mut server),
                )
                .await;
                assert!(pending.is_err());
                // The rest of the prefix and half the body, cancelled again.
                client.write_all(&[0, 3, 7]).await?;
                let pending = tokio::time::timeout(
                    std::time::Duration::from_millis(20),
                    frames.next(&mut server),
                )
                .await;
                assert!(pending.is_err());
                client.write_all(&[8, 9, 0, 0, 0, 1, 5]).await?;
                assert_eq!(frames.next(&mut server).await?, vec![7, 8, 9]);
                assert_eq!(frames.next(&mut server).await?, vec![5]);
                client.write_all(&[0, 0, 0]).await?;
                drop(client);
                let end = frames.next(&mut server).await;
                assert_eq!(
                    end.map_err(|error| error.kind()),
                    Err(io::ErrorKind::UnexpectedEof)
                );
                Ok(())
            })
    }

    #[test]
    fn transport_tls12_rejected_before_frame_handoff() -> Result<(), Box<dyn Error>> {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(async {
                use rustls::pki_types::{PrivatePkcs8KeyDer, ServerName};
                use std::sync::Arc;
                use tokio_rustls::{TlsConnector, rustls};
                let material = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
                let cert = material.cert.der().clone();
                let key = PrivatePkcs8KeyDer::from(material.signing_key.serialize_der());
                let server = tls_config(vec![cert.clone()], key.into())?;
                for (version, alpn, valid) in [
                    (
                        &rustls::version::TLS13,
                        Some(b"oteryn-game/1".to_vec()),
                        true,
                    ),
                    (
                        &rustls::version::TLS12,
                        Some(b"oteryn-game/1".to_vec()),
                        false,
                    ),
                    (&rustls::version::TLS13, Some(b"wrong".to_vec()), false),
                    (&rustls::version::TLS13, None, false),
                ] {
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    let server = server.clone();
                    let receiver = tokio::spawn(async move {
                        let (stream, _) = listener.accept().await?;
                        let mut authenticated = accept_tls(stream, server).await?;
                        read_frame(&mut authenticated).await
                    });
                    let mut roots = rustls::RootCertStore::empty();
                    roots.add(cert.clone())?;
                    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
                        rustls::crypto::aws_lc_rs::default_provider(),
                    ))
                    .with_protocol_versions(&[version])?
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                    config.alpn_protocols = alpn.into_iter().collect();
                    let connector = TlsConnector::from(Arc::new(config));
                    let client = connector
                        .connect(
                            ServerName::try_from("localhost")?,
                            TcpStream::connect(address).await?,
                        )
                        .await;
                    if let Ok(mut client) = client {
                        // Invalid ALPN can be noticed by the server just after the
                        // client completes its handshake. Its frame must not escape.
                        let _ = client.write_all(&[0, 0, 0, 1, 7]).await;
                        let _ = client.shutdown().await;
                    } else {
                        assert!(!valid);
                    }
                    let received = receiver.await?;
                    assert_eq!(received.is_ok(), valid);
                    if valid {
                        assert_eq!(received?, vec![7]);
                    }
                }
                let listener = TcpListener::bind("127.0.0.1:0").await?;
                let mut client = TcpStream::connect(listener.local_addr()?).await?;
                let (stream, _) = listener.accept().await?;
                client.write_all(b"plaintext").await?;
                client.shutdown().await?;
                assert!(accept_tls(stream, server).await.is_err());
                Ok::<_, Box<dyn Error>>(())
            })
    }

    #[test]
    fn frame_writer_rejects_before_any_output() -> Result<(), Box<dyn Error>> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut output = Vec::new();
                assert!(write_frame(&mut output, &[]).await.is_err());
                assert!(output.is_empty());
                assert!(write_frame(&mut output, &vec![0; 1_048_577]).await.is_err());
                assert!(output.is_empty());
                write_frame(&mut output, &[7]).await?;
                assert_eq!(output, vec![0, 0, 0, 1, 7]);
                Ok::<_, Box<dyn Error>>(())
            })
    }

    #[test]
    fn frame_boundaries_and_truncation() -> Result<(), Box<dyn Error>> {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(async {
                for (length, body, valid) in [
                    (0u32, vec![], false),
                    (1_048_577, vec![], false),
                    (1, vec![7], true),
                    (1_048_576, vec![7; 1_048_576], true),
                    (8, vec![7], false),
                ] {
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    let sender = tokio::spawn(async move {
                        let mut client = TcpStream::connect(address).await?;
                        client.write_all(&length.to_be_bytes()).await?;
                        client.write_all(&body).await?;
                        client.shutdown().await
                    });
                    let (mut stream, _) = listener.accept().await?;
                    let result = read_frame(&mut stream).await;
                    assert_eq!(result.is_ok(), valid, "length {length}");
                    if valid {
                        assert_eq!(result?.len(), length as usize);
                    }
                    sender.await??;
                }
                let listener = TcpListener::bind("127.0.0.1:0").await?;
                let mut client = TcpStream::connect(listener.local_addr()?).await?;
                let (mut stream, _) = listener.accept().await?;
                client.write_all(&[0, 1]).await?;
                client.shutdown().await?;
                assert!(read_frame(&mut stream).await.is_err());
                Ok::<_, Box<dyn Error>>(())
            })
    }
}
