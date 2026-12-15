use oteryn_protocol_oteryn::{
    CharacterId, MessageType, decode_wire_envelope, logout::COMMAND_TYPE_LOGOUT_INTENT,
};
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session};
use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    path::Path,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

mod journey {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/qualification/e2e_all/e04_trade.rs"
    ));
}

use journey::{Inventory, Result};

const CAPTURE_LIMIT: u64 = 16 << 20;

struct Chunk {
    direction: u8,
    bytes: Vec<u8>,
    consumed: usize,
}

#[derive(Clone)]
struct Replay {
    remaining: Rc<RefCell<VecDeque<Chunk>>>,
    reading_started: bool,
}

impl Replay {
    fn load(path: &Path) -> Result<Self> {
        journey::require(
            path.metadata()?.len() <= CAPTURE_LIMIT,
            "E04 wire exceeds capture bound",
        )?;
        let bytes = std::fs::read(path)?;
        let mut rest = bytes.as_slice();
        let mut chunks = VecDeque::new();
        while !rest.is_empty() {
            let (header, tail) = rest
                .split_at_checked(5)
                .ok_or("truncated E04 wire header")?;
            let size = u32::from_be_bytes(header[1..].try_into()?) as usize;
            journey::require(
                size != 0 && matches!(header[0], b'R' | b'W'),
                "invalid E04 wire header",
            )?;
            let (bytes, tail) = tail
                .split_at_checked(size)
                .ok_or("truncated E04 wire body")?;
            chunks.push_back(Chunk {
                direction: header[0],
                bytes: bytes.to_vec(),
                consumed: 0,
            });
            rest = tail;
        }
        journey::require(
            chunks.front().is_some_and(|chunk| chunk.direction == b'R'),
            "E04 capture lacks the server's admission",
        )?;
        Ok(Self {
            remaining: Rc::new(RefCell::new(chunks)),
            reading_started: false,
        })
    }

    async fn logout_count(&self) -> Result<usize> {
        let writes: Vec<_> = self
            .remaining
            .borrow()
            .iter()
            .filter(|chunk| chunk.direction == b'W')
            .flat_map(|chunk| chunk.bytes.iter().copied())
            .collect();
        let mut bytes = io::Cursor::new(writes);
        let mut count = 0;
        while bytes.position() < bytes.get_ref().len() as u64 {
            let packet = oteryn_session::read_frame(&mut bytes).await?;
            let frame = decode_wire_envelope(&packet)?;
            match frame.message_type() {
                MessageType::LivenessAck => {}
                MessageType::ClientCommand => {
                    let command = frame.client_command(frame.connection_generation())?;
                    count += usize::from(command.command_type == COMMAND_TYPE_LOGOUT_INTENT);
                }
                _ => return Err("unexpected outbound frame in E04 recording".into()),
            }
        }
        Ok(count)
    }

    fn exhausted(&self) -> Result {
        journey::require(
            self.remaining.borrow().is_empty(),
            "extra recorded bytes or an unissued command",
        )
    }
}

impl AsyncRead for Replay {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.reading_started = true;
        let mut remaining = self.remaining.borrow_mut();
        let Some(chunk) = remaining.front_mut() else {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "E04 replay ended",
            )));
        };
        if chunk.direction == b'W' {
            // Only this session can issue the next command. Session idle reads are bounded,
            // so an inventory waiter can finish without seeing a future command's reply.
            return Poll::Pending;
        }
        let end = chunk.bytes.len().min(chunk.consumed + buf.remaining());
        buf.put_slice(&chunk.bytes[chunk.consumed..end]);
        chunk.consumed = end;
        if end == chunk.bytes.len() {
            remaining.pop_front();
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Replay {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        // The capture begins at ServerAccepted. Bootstrap material is never recorded.
        if !self.reading_started {
            return Poll::Ready(Ok(buf.len()));
        }
        let mut remaining = self.remaining.borrow_mut();
        let chunk = remaining
            .front_mut()
            .ok_or_else(|| io::Error::other("unrecorded E04 command"))?;
        if chunk.direction != b'W' {
            return Poll::Ready(Err(io::Error::other(
                "E04 command arrived before the recorded server frames were consumed",
            )));
        }
        let size = buf.len().min(chunk.bytes.len() - chunk.consumed);
        let end = chunk.consumed + size;
        if buf[..size] != chunk.bytes[chunk.consumed..end] {
            return Poll::Ready(Err(io::Error::other(
                "native command bytes differ from E04 capture",
            )));
        }
        chunk.consumed = end;
        if end == chunk.bytes.len() {
            remaining.pop_front();
        }
        Poll::Ready(Ok(size))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn numbers<const N: usize>(line: &str) -> Result<[u32; N]> {
    let parsed = line
        .split_whitespace()
        .map(str::parse)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    parsed
        .try_into()
        .map_err(|_| "E04 oracle has the wrong number of fields".into())
}

fn oracle(path: &Path) -> Result<([u32; 2], [Inventory; 2])> {
    journey::require(path.metadata()?.len() <= 4096, "E04 oracle is oversized")?;
    let text = std::fs::read_to_string(path)?;
    let lines: Vec<_> = text.lines().collect();
    let [refs, a, b] = lines.as_slice() else {
        return Err("E04 oracle needs the item refs and both authored loadouts".into());
    };
    let refs: [u32; 2] = numbers(refs)?;
    journey::require(
        refs[0] != 0 && refs[1] != 0 && refs[0] != refs[1],
        "invalid E04 item refs",
    )?;
    let items = |line: &str| -> Result<Inventory> {
        let line = line
            .strip_suffix(';')
            .ok_or("E04 oracle lacks starter entries")?;
        line.split(';').map(numbers).collect()
    };
    Ok((refs, [items(a)?, items(b)?]))
}

async fn admit(replay: Replay) -> Result<Session<Replay>> {
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1];
    Ok(Session::admit(
        replay,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id)?,
            admission_material: b"recorded bootstrap excluded",
            client_build_id: "e04-replay",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?)
}

async fn replay(folder: &Path) -> Result {
    let (refs, before) = oracle(&folder.join("e04-oracle.txt"))?;
    let captures = [0, 1, 2, 3].map(|part| Replay::load(&folder.join(format!("e04-{part}.wire"))));
    let [a, b, fresh_a, fresh_b] = captures;
    let [a, b, fresh_a, fresh_b] = [a?, b?, fresh_a?, fresh_b?];
    for (capture, expected) in [(&a, 1), (&b, 1), (&fresh_a, 0), (&fresh_b, 0)] {
        assert_eq!(
            capture.logout_count().await?,
            expected,
            "E04 recorded logout request count"
        );
    }

    let mut first = admit(a.clone()).await?;
    let mut second = admit(b.clone()).await?;
    let old = [
        first.join_snapshot().game_session_id,
        second.join_snapshot().game_session_id,
    ];
    let (after, _) = journey::trade(&mut first, &mut second, refs, &before, true).await?;
    journey::fresh(&admit(fresh_a.clone()).await?, old[0], &after[0])?;
    journey::fresh(&admit(fresh_b.clone()).await?, old[1], &after[1])?;
    for capture in [a, b, fresh_a, fresh_b] {
        capture.exhausted()?;
    }
    Ok(())
}

#[test]
fn e04_replays_recorded_trade_and_logout_race() -> Result {
    let Some(folder) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        eprintln!("E04 client replay skipped without a capture directory");
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(replay(Path::new(&folder)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "E04 replay thread panicked")??;
    Ok(())
}

#[test]
fn e04_rejects_incomplete_or_ambiguous_item_refs() {
    assert!(numbers::<2>("1").is_err());
    assert!(numbers::<2>("1 2 3").is_err());
    assert!(numbers::<2>("1 2").is_ok());
}
