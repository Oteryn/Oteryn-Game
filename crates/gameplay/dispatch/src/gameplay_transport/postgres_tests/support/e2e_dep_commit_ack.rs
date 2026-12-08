//! Loopback PostgreSQL relay. A deferred trigger identifies the one write whose COMMIT reply
//! should be withheld. The relay waits for PostgreSQL's successful CommandComplete.
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};

const MARKER: &[u8] = b"e2e depot receipt at commit";

pub(super) struct Relay {
    task: JoinHandle<()>,
    pub(super) withheld: Arc<AtomicBool>,
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Relay {
    pub(super) async fn start(admin: String) -> super::TestResult<(Self, String)> {
        let options: sqlx::postgres::PgConnectOptions = admin.parse()?;
        let upstream = options.get_port();
        if options.get_host() != "127.0.0.1" {
            return Err("the COMMIT relay requires a loopback PostgreSQL fixture".into());
        }
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let address = format!("127.0.0.1:{}", listener.local_addr()?.port());
        let target = format!("127.0.0.1:{upstream}");
        let forwarded = admin.replacen(&target, &address, 1);
        assert!(
            forwarded != admin,
            "replace only the loopback test endpoint"
        );
        let withheld = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&withheld);
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((client, _)) = accepted else { break };
                        connections.spawn(relay(client, upstream, Arc::clone(&flag)));
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
        });
        Ok((Self { task, withheld }, forwarded))
    }

    pub(super) async fn mark(pool: &sqlx::PgPool, ordinal: u64) -> super::TestResult {
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "CREATE FUNCTION e2e_dep_commit_marker() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE NOTICE 'e2e depot receipt at commit'; RETURN NEW; END $$;
             CREATE CONSTRAINT TRIGGER e2e_dep_commit_marker AFTER INSERT
             ON game_item_loop_move_receipts DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
             WHEN (NEW.command_id = {ordinal}) EXECUTE FUNCTION e2e_dep_commit_marker()"
        )))
        .execute(pool)
        .await?;
        Ok(())
    }
}

async fn relay(mut client: TcpStream, port: u16, withheld: Arc<AtomicBool>) -> io::Result<()> {
    let mut postgres = TcpStream::connect(("127.0.0.1", port)).await?;
    client.set_nodelay(true)?;
    postgres.set_nodelay(true)?;
    loop {
        let size = client.read_u32().await?;
        let mut startup = vec![0; body_len(size)?];
        client.read_exact(&mut startup).await?;
        // SQLx may request SSL before sending its startup packet. This fixture is loopback-only.
        if size == 8 && startup == 80877103_u32.to_be_bytes() {
            client.write_all(b"N").await?;
            continue;
        }
        postgres.write_u32(size).await?;
        postgres.write_all(&startup).await?;
        break;
    }
    let (mut client_read, mut client_write) = client.into_split();
    let (mut pg_read, mut pg_write) = postgres.into_split();
    let frontend = tokio::io::copy(&mut client_read, &mut pg_write);
    let backend = async {
        let mut marked = false;
        loop {
            let kind = pg_read.read_u8().await?;
            let size = pg_read.read_u32().await?;
            let mut body = vec![0; body_len(size)?];
            pg_read.read_exact(&mut body).await?;
            if kind == b'N' && body.windows(MARKER.len()).any(|bytes| bytes == MARKER) {
                marked = true;
            }
            if kind == b'E' || (kind == b'C' && body == b"ROLLBACK\0") {
                marked = false;
            }
            if marked && kind == b'C' && body == b"COMMIT\0" {
                assert!(!withheld.swap(true, Ordering::SeqCst));
                return Ok(());
            }
            client_write.write_u8(kind).await?;
            client_write.write_u32(size).await?;
            client_write.write_all(&body).await?;
        }
    };
    tokio::select! {
        result = frontend => result.map(|_| ()),
        result = backend => result,
    }
}

fn body_len(size: u32) -> io::Result<usize> {
    if !(4..=16 * 1024 * 1024).contains(&size) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PostgreSQL packet length",
        ));
    }
    Ok((size - 4) as usize)
}
