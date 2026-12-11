//! Loopback Prometheus transport and exposition. The agent's scrape test
//! compiles this module directly so it can exercise the wire without booting a node.

use oteryn_error_codes::metrics::Registry;
use std::{fmt::Write as _, future::Future, io, net::SocketAddr, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const MAX_HEADER_BYTES: usize = 4096;
const CONNECTION_TIMEOUT: Duration = Duration::from_millis(250);

pub(super) async fn bind(address: SocketAddr) -> io::Result<TcpListener> {
    if !address.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "metrics address must be loopback",
        ));
    }
    TcpListener::bind(address).await
}

pub(super) async fn serve(
    listener: TcpListener,
    mut render: impl FnMut() -> String,
    stop: impl Future<Output = ()>,
) -> io::Result<()> {
    // Serve one request at a time with bounded headers and a deadline for the
    // entire exchange. Cancelling the loop drops both listener and active socket.
    tokio::select! {
        biased;
        () = stop => Ok(()),
        result = async {
            loop {
                let (mut stream, _) = listener.accept().await?;
                let _ = tokio::time::timeout(CONNECTION_TIMEOUT, respond(&mut stream, &mut render)).await;
            }
        } => result,
    }
}

async fn respond(stream: &mut TcpStream, render: &mut impl FnMut() -> String) -> io::Result<()> {
    let status = request_status(stream).await?;
    let body = if status == "200 OK" {
        render()
    } else {
        String::new()
    };
    let allow = if status == "405 Method Not Allowed" {
        "Allow: GET\r\n"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{allow}\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await
}

async fn request_status(stream: &mut TcpStream) -> io::Result<&'static str> {
    let mut bytes = [0; MAX_HEADER_BYTES];
    let mut used = 0;
    loop {
        let read = stream.read(&mut bytes[used..]).await?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        used += read;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&bytes[..used]) {
            Ok(httparse::Status::Complete(_)) => {
                return Ok(match (request.method, request.path) {
                    (Some("GET"), Some("/metrics")) => "200 OK",
                    (_, Some("/metrics")) => "405 Method Not Allowed",
                    _ => "404 Not Found",
                });
            }
            Ok(httparse::Status::Partial) if used < MAX_HEADER_BYTES => {}
            Ok(httparse::Status::Partial) | Err(httparse::Error::TooManyHeaders) => {
                return Ok("431 Request Header Fields Too Large");
            }
            Err(_) => return Ok("400 Bad Request"),
        }
    }
}

pub(super) use oteryn_gameplay_durability::durability::HolderPoolMetrics as PoolSnapshot;

pub(super) struct Snapshot<'a> {
    // The node supplies the two separately validated scope UUIDs.
    pub(super) world_id: &'a str,
    pub(super) channel_id: &'a str,
    pub(super) tick_time: Option<Duration>,
    pub(super) players_online: Option<usize>,
    pub(super) pg: Option<PoolSnapshot>,
    pub(super) enforcement_queue: usize,
    pub(super) error_rate: f64,
}

impl Snapshot<'_> {
    pub(super) fn render(&self, registry: &Registry) -> String {
        let mut body = registry.render_prometheus();
        if let Some(tick) = self.tick_time {
            let _ = writeln!(body, "tick_time_ms {}", tick.as_secs_f64() * 1000.0);
        }
        if let Some(players) = self.players_online {
            let _ = writeln!(body, "players_online {players}");
            let _ = writeln!(
                body,
                "players_online{{world_id=\"{}\",channel_id=\"{}\"}} {players}",
                self.world_id, self.channel_id
            );
        }
        if let Some(pg) = &self.pg {
            let _ = writeln!(body, "pg_pool_size {}", pg.size);
            let _ = writeln!(body, "pg_pool_idle {}", pg.idle);
            let _ = writeln!(
                body,
                "pg_pool_wait_ms {}",
                pg.oldest_wait.as_secs_f64() * 1000.0
            );
            let _ = writeln!(body, "queue_depth {}", pg.waiting + self.enforcement_queue);
            let _ = writeln!(body, "queue_depth{{queue=\"pg_holder\"}} {}", pg.waiting);
        }
        let _ = writeln!(
            body,
            "queue_depth{{queue=\"platform_enforcement\"}} {}",
            self.enforcement_queue
        );
        let _ = writeln!(body, "error_rate_per_second {}", self.error_rate);
        body
    }
}
