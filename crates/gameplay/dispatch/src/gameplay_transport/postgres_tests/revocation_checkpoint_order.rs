//! The revocation puller checks its checkpoint after every wait and before the page it commits, so a
//! Platform restored and refilled between two polls stops the stream.
use super::TestResult;
use super::fixture::{Harness, debug, run};
use super::premium_test_producer::producer::TestPki;
use crate::durability::platform_streams::PlatformStream;
use crate::platform_streams::{
    PAGE_LIMIT, PlatformStreams, SECURITY_REVOCATION_IDENTITY_VAR, SECURITY_REVOCATION_STREAM_PATH,
    StreamPuller,
};
use crate::premium::client::PremiumClientConfig;
use serde_json::Value;
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

/// One journal record. The puller accepts only the export's own field order, which `json!` sorts.
fn record(revocation: u8, generation: i64) -> String {
    format!(
        r#"{{"revocation_id":"019a0000-0000-7000-8000-0000000000{revocation:02x}","account_id":"019a0000-0000-7000-8000-000000000002","native_security_generation":{generation},"cause":1,"effective_at_ms":1700000000000}}"#
    )
}

#[test]
fn restored_and_refilled_platform_stops_the_revocation_stream_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "revocation_checkpoint",
                    true,
                    false,
                )
                .await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "revocation checkpoint case panicked")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let pki = TestPki::new();
    let acceptor = pki.acceptor();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let puller = StreamPuller::new(
        &PremiumClientConfig {
            origin: format!("https://{}", listener.local_addr()?),
            identity_pem: pki.client_identity_pem.as_bytes().to_vec(),
            platform_ca_pem: pki.ca_pem.as_bytes().to_vec(),
        },
        PlatformStream::SecurityRevocations,
        SECURITY_REVOCATION_IDENTITY_VAR,
    )?;
    let streams = PlatformStreams::spawn(&h.root, vec![puller], |_| {});
    let result = tokio::time::timeout(Duration::from_secs(60), async {
        tokio::select! {
            served = platform(&listener, &acceptor) => served,
            maintained = maintain(h) => maintained,
        }
    })
    .await;
    drop(streams);
    result??;
    let cursor: Option<String> = sqlx::query_scalar(
        "SELECT stream_cursor FROM game_platform_stream_cursors WHERE stream=$1",
    )
    .bind(PlatformStream::SecurityRevocations as i16)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(cursor.as_deref(), Some("v1:1"));
    let generations: Vec<i64> =
        sqlx::query_scalar("SELECT native_security_generation FROM game_security_revocations")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(
        generations,
        [2],
        "nothing of the refilled journal is committed"
    );
    Ok(())
}

/// Direct test owners have no node maintenance loop to replace a retired holder.
async fn maintain(h: &Harness) -> TestResult {
    loop {
        if h.root.has_ready_demand() {
            h.root.maintain_ready_once().await.map_err(debug)?;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Serve one journal. After its second caught-up read it is replaced by a longer one that reuses the
/// committed position. Returns after the puller has checked its checkpoint twice against that journal.
async fn platform(listener: &TcpListener, acceptor: &tokio_rustls::TlsAcceptor) -> TestResult {
    let mut journal = vec![record(0x11, 2)];
    let mut caught_up = 0;
    let mut refused = 0;
    // The last answer was an empty page, so the puller waited before this request.
    let mut waited = false;
    while refused < 2 {
        let (socket, _) = listener.accept().await?;
        let mut stream = BufReader::new(acceptor.accept(socket).await?);
        let request = read_request(&mut stream).await?;
        let limit = usize::try_from(request["limit"].as_u64().ok_or("limit")?)?;
        let after = match &request["after"] {
            Value::Null => 0,
            Value::String(cursor) => cursor
                .strip_prefix("v1:")
                .ok_or("cursor")?
                .parse::<usize>()?,
            _ => return Err("after".into()),
        };
        let checks = limit == 1;
        if checks {
            assert_eq!(after, 0, "the record at the cursor is read again");
        } else {
            assert_eq!(limit, PAGE_LIMIT);
            assert!(
                !waited,
                "a page was read after a wait without a check first"
            );
            assert!(
                caught_up < 2,
                "a page was read after the journal was replaced"
            );
        }
        let items: Vec<String> = journal.iter().skip(after).take(limit).cloned().collect();
        waited = items.is_empty();
        let next = if waited {
            "null".to_owned()
        } else {
            format!(r#""v1:{}""#, after + items.len())
        };
        let page = format!(
            r#"{{"schema":"oteryn.security_revocation_stream_page.v1","items":[{}],"next_cursor":{next}}}"#,
            items.join(",")
        );
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        stream.get_mut().write_all(reply.as_bytes()).await?;
        stream.get_mut().shutdown().await?;
        if checks && caught_up == 2 {
            refused += 1;
        }
        if waited {
            caught_up += 1;
            if caught_up == 2 {
                journal = vec![record(0x21, 3), record(0x22, 4)];
            }
        }
    }
    Ok(())
}

async fn read_request(
    stream: &mut BufReader<tokio_rustls::server::TlsStream<tokio::net::TcpStream>>,
) -> TestResult<Value> {
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    assert_eq!(
        line,
        format!("POST {SECURITY_REVOCATION_STREAM_PATH} HTTP/1.1\r\n")
    );
    let mut length = None;
    loop {
        line.clear();
        if stream.read_line(&mut line).await? == 0 {
            return Err("revocation request ended before its headers".into());
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let mut body = vec![0; length.ok_or("missing revocation request content length")?];
    stream.read_exact(&mut body).await?;
    Ok(serde_json::from_slice(&body)?)
}
