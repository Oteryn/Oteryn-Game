use oteryn_client::{
    ClientBootstrap, GameplayEntryError,
    native_login::{LoginForm, LoginSettings},
    reentry::Reentry,
};
use oteryn_platform_client::native_login::PublicClass;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(10);
const DIRECTORY: &str = include_str!(
    "../../../docs/contracts/fixtures/client-directory-v1/directory-three-channels.json"
);

#[test]
fn duplicate_submit_during_browser_sign_in_keeps_one_attempt_and_cancel_allows_retry() -> TestResult
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(browser_cancel)?
        .join()
        .map_err(|_| "native browser sign-in thread panicked")?
}

fn browser_cancel() -> TestResult {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let endpoint = format!("http://{}/", listener.local_addr()?);
    let fixture = serde_json::from_str::<serde_json::Value>(DIRECTORY)?;
    let world = fixture["worlds"][0]["id"].as_str().ok_or("fixture world")?;
    let channel = fixture["worlds"][0]["channels"][0]["id"]
        .as_str()
        .ok_or("fixture channel")?;

    let mut form = LoginForm::new(LoginSettings::from_values([
        endpoint.clone(),
        endpoint.clone(),
        "native-public-client".into(),
        world.into(),
        String::new(),
        String::new(),
    ]));
    let mut config = form.submit()?;
    config.channel_ref = channel.into();
    let (browser_opened, wait_for_browser) = mpsc::channel();
    config.open_browser = Arc::new(move |url| browser_opened.send(url.to_owned()).is_ok());

    let client = ClientBootstrap::new()?.with_native_login(config);
    let mut entry = Reentry::new(client);
    assert!(entry.request());
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + DEADLINE;
    let mut connection = loop {
        match listener.accept() {
            Ok((connection, _)) => break connection,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "directory request timed out");
                std::thread::yield_now();
            }
            Err(error) => return Err(error.into()),
        }
    };
    connection.set_read_timeout(Some(DEADLINE))?;
    let mut reader = BufReader::new(&mut connection);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    assert_eq!(line, "GET /v1/client/directory HTTP/1.1\r\n");
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line)?, 0, "incomplete request");
        if line == "\r\n" {
            break;
        }
    }
    write!(
        connection,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{DIRECTORY}",
        DIRECTORY.len()
    )?;
    drop(connection);

    let browser_url = wait_for_browser.recv_timeout(DEADLINE)?;
    assert!(browser_url.starts_with(&format!("{endpoint}oauth/authorize?")));
    assert!(form.pending());
    assert!(form.submit().is_err());
    assert!(!entry.request());
    let browser_url = url::Url::parse(&browser_url)?;
    let redirect = browser_url
        .query_pairs()
        .find_map(|(key, value)| (key == "redirect_uri").then_some(value.into_owned()))
        .ok_or("OAuth redirect URI")?;
    let state = browser_url
        .query_pairs()
        .find_map(|(key, value)| (key == "state").then_some(value.into_owned()))
        .ok_or("OAuth state")?;
    let redirect = url::Url::parse(&redirect)?;
    let host = redirect.host_str().ok_or("loopback redirect host")?;
    let port = redirect.port().ok_or("loopback redirect port")?;
    let mut callback = TcpStream::connect((host, port))?;
    callback.set_read_timeout(Some(DEADLINE))?;
    // One write: the loopback server answers and closes after the request line, so a request
    // split across several writes can hit a closed socket (EPIPE).
    let request = format!(
        "GET {}?error=access_denied&state={state} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n",
        redirect.path()
    );
    callback.write_all(request.as_bytes())?;
    let mut response = String::new();
    callback.read_to_string(&mut response)?;
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));

    let deadline = Instant::now() + DEADLINE;
    let error = loop {
        if let Some(result) = entry.poll() {
            break result.err().ok_or("browser cancellation started play")?;
        }
        assert!(Instant::now() < deadline, "browser cancellation timed out");
        std::thread::yield_now();
    };
    assert_eq!(error, GameplayEntryError::Rejected(PublicClass::RetryLogin));
    assert!(!entry.is_entering());
    assert!(entry.poll().is_none());
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
    );
    form.finish(Err(error));
    assert!(!form.pending());
    assert_eq!(form.submit_caption(), "Retry sign-in");
    assert_eq!(
        form.alert(),
        Some((
            "Login Error",
            "Browser sign-in failed or expired. Check the OAuth client ID and complete a fresh browser sign-in within five minutes."
        ))
    );
    assert!(form.submit().is_ok());
    entry.shutdown();
    Ok(())
}
