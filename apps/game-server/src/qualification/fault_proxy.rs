//! Frame-level fault injection for node-boot seam qualification clients.

use super::{TestResult, complete_frames};
use rustls::pki_types::ServerName;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};

/// One-based server-frame faults, reapplied independently to every connection.
#[derive(Clone, Debug, Default)]
pub(crate) struct FaultPlan {
    pub(crate) drop_frame: Option<usize>,
    pub(crate) delay_frame: Option<(usize, Duration)>,
    pub(crate) swap_frame: Option<usize>,
    pub(crate) close_after_frame: Option<usize>,
}

/// TLS configuration and upstream address shared by seam fault cases.
pub(crate) struct FaultProxyHarness {
    target: SocketAddr,
    upstream: TlsConnector,
    downstream: TlsAcceptor,
}

impl FaultProxyHarness {
    pub(crate) fn new(target: SocketAddr, upstream: TlsConnector, downstream: TlsAcceptor) -> Self {
        Self {
            target,
            upstream,
            downstream,
        }
    }

    /// Run a seam operation through a temporary proxy. The callback may reconnect to `address`;
    /// each accepted connection starts the plan again at frame one.
    pub(crate) async fn with_fault_plan<F, Fut, T>(
        &self,
        plan: FaultPlan,
        operation: F,
    ) -> TestResult<T>
    where
        F: FnOnce(SocketAddr) -> Fut,
        Fut: Future<Output = TestResult<T>>,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let target = self.target;
        let upstream = self.upstream.clone();
        let downstream = self.downstream.clone();
        let proxy = tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await?;
                let upstream = upstream.clone();
                let downstream = downstream.clone();
                let plan = plan.clone();
                tokio::spawn(async move {
                    let result =
                        proxy_connection(client, target, upstream, downstream, &plan).await;
                    if let Err(error) = result {
                        // A peer closing after its assertion is an ordinary fixture outcome.
                        if !matches!(
                            error.kind(),
                            std::io::ErrorKind::UnexpectedEof
                                | std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::BrokenPipe
                        ) {
                            return Err(error);
                        }
                    }
                    Ok::<_, std::io::Error>(())
                });
            }
            #[allow(unreachable_code)]
            Ok::<_, std::io::Error>(())
        });
        let result = operation(address).await;
        proxy.abort();
        result
    }
}

async fn proxy_connection(
    client: TcpStream,
    target: SocketAddr,
    upstream: TlsConnector,
    downstream: TlsAcceptor,
    plan: &FaultPlan,
) -> std::io::Result<()> {
    let mut client = downstream.accept(client).await?;
    let node = TcpStream::connect(target).await?;
    let mut node = upstream
        .connect(
            ServerName::try_from("localhost").map_err(std::io::Error::other)?,
            node,
        )
        .await?;
    let (mut client_read, mut client_write) = tokio::io::split(&mut client);
    let (mut node_read, mut node_write) = tokio::io::split(&mut node);
    let requests = tokio::io::copy(&mut client_read, &mut node_write);
    let replies = forward_replies(&mut node_read, &mut client_write, plan);
    tokio::pin!(requests, replies);
    tokio::select! {
        result = &mut requests => { result?; }
        result = &mut replies => { result?; }
    }
    Ok(())
}

async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> std::io::Result<Option<Vec<u8>>> {
    let mut length = [0_u8; 4];
    match reader.read_exact(&mut length).await {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let length = u32::from_be_bytes(length) as usize;
    let mut frame = Vec::with_capacity(4 + length);
    frame.extend_from_slice(&(length as u32).to_be_bytes());
    frame.resize(4 + length, 0);
    reader.read_exact(&mut frame[4..]).await?;
    debug_assert_eq!(complete_frames(&frame), 1);
    Ok(Some(frame))
}

async fn send_frame<W: AsyncWrite + Unpin>(writer: &mut W, frame: &[u8]) -> std::io::Result<()> {
    writer.write_all(frame).await?;
    writer.flush().await
}

async fn forward_replies<R, W>(
    reader: &mut R,
    writer: &mut W,
    plan: &FaultPlan,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut index = 0;
    while let Some(frame) = read_frame(reader).await? {
        index += 1;
        if plan.swap_frame == Some(index) {
            if let Some(next) = read_frame(reader).await? {
                apply_frame(writer, &next, index + 1, plan).await?;
                apply_frame(writer, &frame, index, plan).await?;
                index += 1;
            } else {
                apply_frame(writer, &frame, index, plan).await?;
            }
        } else {
            apply_frame(writer, &frame, index, plan).await?;
        }
        if plan.close_after_frame == Some(index) {
            writer.shutdown().await?;
            return Ok(());
        }
    }
    writer.shutdown().await
}

async fn apply_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &[u8],
    index: usize,
    plan: &FaultPlan,
) -> std::io::Result<()> {
    if let Some((_, delay)) = plan.delay_frame.filter(|(frame, _)| *frame == index) {
        tokio::time::sleep(delay).await;
    }
    if plan.drop_frame != Some(index) {
        send_frame(writer, frame).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qualification::{ClientProfile, connector, framed};
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    use std::time::Instant;

    const TEST_PROFILE: ClientProfile = ClientProfile {
        tls12: false,
        alpn: None,
    };

    async fn fixture() -> TestResult<(FaultProxyHarness, TlsConnector)> {
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
        let certificate: CertificateDer<'static> = generated.cert.der().clone();
        let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
        let server_config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.into())?;
        let acceptor = TlsAcceptor::from(Arc::new(server_config));
        let client_connector = connector(&certificate, &TEST_PROFILE)?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let target = listener.local_addr()?;
        let server_acceptor = acceptor.clone();
        tokio::spawn(async move {
            loop {
                let (tcp, _) = listener.accept().await?;
                let acceptor = server_acceptor.clone();
                tokio::spawn(async move {
                    let mut stream = acceptor.accept(tcp).await?;
                    let mut request = [0_u8; 1];
                    stream.read_exact(&mut request).await?;
                    for body in [b"one".as_slice(), b"two", b"three"] {
                        stream.write_all(&framed(body)).await?;
                    }
                    stream.shutdown().await
                });
            }
            #[allow(unreachable_code)]
            Ok::<_, std::io::Error>(())
        });
        Ok((
            FaultProxyHarness::new(target, client_connector.clone(), acceptor),
            client_connector,
        ))
    }

    async fn observed(address: SocketAddr, connector: &TlsConnector) -> TestResult<Vec<Vec<u8>>> {
        let tcp = TcpStream::connect(address).await?;
        let mut stream = connector
            .connect(ServerName::try_from("localhost")?, tcp)
            .await?;
        stream.write_all(&[1]).await?;
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await?;
        Ok(crate::qualification::frames(&bytes).into_frames())
    }

    #[tokio::test]
    async fn fault_proxy_drops_the_scripted_server_frame() -> TestResult {
        let (proxy, connector) = fixture().await?;
        proxy
            .with_fault_plan(
                FaultPlan {
                    drop_frame: Some(2),
                    ..Default::default()
                },
                |address| async move {
                    assert_eq!(
                        observed(address, &connector).await?,
                        vec![b"one".to_vec(), b"three".to_vec()]
                    );
                    Ok(())
                },
            )
            .await
    }

    #[tokio::test]
    async fn fault_proxy_delays_the_scripted_server_frame() -> TestResult {
        let (proxy, connector) = fixture().await?;
        let delay = Duration::from_millis(80);
        proxy
            .with_fault_plan(
                FaultPlan {
                    delay_frame: Some((1, delay)),
                    ..Default::default()
                },
                |address| async move {
                    let started = Instant::now();
                    assert_eq!(
                        observed(address, &connector).await?,
                        vec![b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
                    );
                    assert!(started.elapsed() >= delay);
                    Ok(())
                },
            )
            .await
    }

    #[tokio::test]
    async fn fault_proxy_reorders_adjacent_server_frames() -> TestResult {
        let (proxy, connector) = fixture().await?;
        proxy
            .with_fault_plan(
                FaultPlan {
                    swap_frame: Some(1),
                    ..Default::default()
                },
                |address| async move {
                    assert_eq!(
                        observed(address, &connector).await?,
                        vec![b"two".to_vec(), b"one".to_vec(), b"three".to_vec()]
                    );
                    Ok(())
                },
            )
            .await
    }

    #[tokio::test]
    async fn fault_proxy_closes_after_the_scripted_server_frame() -> TestResult {
        let (proxy, connector) = fixture().await?;
        proxy
            .with_fault_plan(
                FaultPlan {
                    close_after_frame: Some(2),
                    ..Default::default()
                },
                |address| async move {
                    assert_eq!(
                        observed(address, &connector).await?,
                        vec![b"one".to_vec(), b"two".to_vec()]
                    );
                    Ok(())
                },
            )
            .await
    }

    #[tokio::test]
    async fn fault_proxy_reapplies_the_plan_after_reconnect() -> TestResult {
        let (proxy, connector) = fixture().await?;
        proxy
            .with_fault_plan(
                FaultPlan {
                    close_after_frame: Some(1),
                    ..Default::default()
                },
                |address| async move {
                    let first = observed(address, &connector).await?;
                    let second = observed(address, &connector).await?;
                    assert_eq!(first, vec![b"one".to_vec()]);
                    assert_eq!(second, first);
                    Ok(())
                },
            )
            .await
    }

    trait ReplyFrames {
        fn into_frames(self) -> Vec<Vec<u8>>;
    }

    impl ReplyFrames for crate::qualification::Reply {
        fn into_frames(self) -> Vec<Vec<u8>> {
            match self {
                Self::Frames(frames) => frames,
                Self::TlsRefused | Self::Closed => Vec::new(),
            }
        }
    }
}
