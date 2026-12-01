use oteryn_protocol_oteryn::FrameLength;
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut prefix = [0u8; 4];
    reader.read_exact(&mut prefix).await?;
    let length = FrameLength::from_prefix(&prefix)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut body = vec![0; length.get() as usize];
    reader.read_exact(&mut body).await?;
    Ok(body)
}

/// Incremental frame reader whose `next` is cancel-safe: bytes read by a cancelled call stay
/// buffered, so an admitted connection can race reads against its liveness cadence.
#[derive(Default)]
pub struct FrameReader {
    max_body: Option<usize>,
    prefix: [u8; 4],
    prefix_filled: usize,
    body: Option<Vec<u8>>,
    body_filled: usize,
}

impl FrameReader {
    pub fn bounded(max_body: usize) -> Self {
        Self {
            max_body: Some(max_body),
            ..Self::default()
        }
    }
    pub async fn next<R: AsyncRead + Unpin>(&mut self, reader: &mut R) -> io::Result<Vec<u8>> {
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
                let length = FrameLength::from_prefix(&self.prefix)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                if self.max_body.is_some_and(|max| length.get() as usize > max) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                self.body = Some(vec![0; length.get() as usize]);
            }
        }
    }
}

pub async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, body: &[u8]) -> io::Result<()> {
    write_frame_with_progress(writer, body, &mut false).await
}

/// Mark the first accepted byte, before awaiting the rest of the frame or its flush.
pub async fn write_frame_with_progress<W: AsyncWrite + Unpin>(
    writer: &mut W,
    body: &[u8],
    started: &mut bool,
) -> io::Result<()> {
    let length = u32::try_from(body.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "gameplay frame length overflow",
        )
    })?;
    let length = FrameLength::new(length)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let prefix = length.to_prefix();
    let written = writer.write(&prefix).await?;
    if written == 0 {
        return Err(io::ErrorKind::WriteZero.into());
    }
    *started = true;
    writer.write_all(&prefix[written..]).await?;
    writer.write_all(body).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;
    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpStream};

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
