use super::{E, HttpsTransport, PREFIX, Transport};
use oteryn_admin_contracts::WireError;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

pub(crate) async fn receive_batch(body: &[u8]) -> Result<Result<Value, E>, WireError> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    // Exercise the production HTTP body reader over loopback, with TLS setup out of this fixture.
    let transport = HttpsTransport {
        client: reqwest::Client::builder().no_proxy().build()?,
        origin: format!("http://{}", listener.local_addr()?),
    };
    let poll = json!({"agent_id":"test-agent", "owner_epoch":1, "wait_seconds":0, "limit":32});
    let expected_body = serde_json::to_vec(&poll)?;
    let serve = async {
        let (mut socket, _) = listener.accept().await?;
        let mut reader = BufReader::new(&mut socket);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        assert_eq!(line, format!("POST {PREFIX}/channel HTTP/1.1\r\n"));
        loop {
            line.clear();
            if reader.read_line(&mut line).await? == 0 {
                return Err("test client closed before the end of the headers".into());
            }
            if line == "\r\n" {
                break;
            }
        }
        let mut request_body = vec![0; expected_body.len()];
        reader.read_exact(&mut request_body).await?;
        assert_eq!(request_body, expected_body);

        let headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        socket.write_all(headers.as_bytes()).await?;
        socket.write_all(body).await?;
        Ok::<_, WireError>(())
    };
    let (served, received) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(serve, transport.post("channel", poll))
    })
    .await?;
    served?;
    Ok(received)
}
