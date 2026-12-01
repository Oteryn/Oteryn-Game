pub(super) use oteryn_gameplay_dispatch_connection::framing::{
    FrameReader, read_frame, write_frame_with_progress,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::io;
use std::sync::Arc;
use tokio::io::AsyncWrite;
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, rustls, server::TlsStream};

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

pub(super) async fn accept_tls(
    stream: TcpStream,
    config: Arc<rustls::ServerConfig>,
) -> io::Result<TlsStream<TcpStream>> {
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

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static FAIL_FRAME_WRITE: fn(&[u8]) -> bool;
}

pub(super) async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    body: &[u8],
) -> io::Result<()> {
    #[cfg(test)]
    if FAIL_FRAME_WRITE
        .try_with(|fail| fail(body))
        .unwrap_or(false)
    {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    oteryn_gameplay_dispatch_connection::framing::write_frame(writer, body).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;
    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpStream};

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
}
