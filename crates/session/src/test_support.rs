pub use oteryn_protocol_oteryn as wire;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Serve one live capture in transport order and verify the production Session's
/// commands byte for byte. The bootstrap is decoded separately because it contains
/// live admission credentials and is excluded from the capture.
pub async fn replay_production_path(
    mut peer: impl AsyncRead + AsyncWrite + Unpin,
    supported_capabilities: &[u32],
    transcript: Vec<(bool, Vec<u8>)>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if transcript.first().is_none_or(|(outgoing, _)| *outgoing)
        || !transcript.iter().any(|(outgoing, _)| *outgoing)
        || transcript.iter().any(|(_, bytes)| bytes.is_empty())
    {
        return Err("production replay requires captured server frames and client commands".into());
    }
    let bootstrap = crate::read_frame(&mut peer).await?;
    let envelope = wire::decode_wire_envelope(&bootstrap)?;
    if envelope.client_bootstrap()?.supported_capabilities != supported_capabilities {
        return Err("production replay changed the offered capabilities".into());
    }
    for (index, (outgoing, bytes)) in transcript.into_iter().enumerate() {
        if outgoing {
            let mut sent = vec![0; bytes.len()];
            peer.read_exact(&mut sent).await?;
            if sent != bytes {
                return Err(format!("production command differs at capture entry {index}").into());
            }
        } else {
            peer.write_all(&bytes).await?;
        }
    }
    Ok(())
}
