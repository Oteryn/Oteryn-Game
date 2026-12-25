use super::*;
use crate::device_sessions::SessionKey;
use serde_json::Value;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/contracts/fixtures/native-gateway-protocol3-v1/",
);
fn fixture(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    Ok(std::fs::read_to_string(format!("{FIXTURES}{name}.json"))?)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing fixture text {key}").into())
}

fn fixture_login<'a>(
    request: &'a Value,
    attempt_ref: &'a AttemptRef,
) -> Result<GatewayLogin<'a>, Box<dyn std::error::Error>> {
    Ok(GatewayLogin {
        attempt_ref,
        character_id: text(request, "character_id")?,
        channel_id: request["channel_id"].as_str(),
        client_build: text(&request["offer"], "client_build")?,
    })
}

#[test]
fn protocol3_login_keeps_one_world_and_three_distinct_channel_labels() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let expected_request = fixture("login-request")?;
    let request: Value = serde_json::from_str(&expected_request)?;
    let response = fixture("login-success")?;
    let expected: Value = serde_json::from_str(&response)?;
    let server = spawn_server(&runtime, vec![(200, "", response)])?;
    let client = client_for(&server)?;
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let login = fixture_login(&request, &attempt_ref)?;
    let ticket = NativeTicket {
        secret: SecretText(text(&request, "game_login_ticket")?.to_owned()),
        ..ticket()
    };
    let result =
        runtime.block_on(client.gateway_login3(&ticket, &login, CancellationToken::new()))?;
    let channels = expected["channels"].as_array().ok_or("fixture channels")?;
    assert_eq!(channels.len(), 3);
    assert_eq!(result.admission.world_id, text(&expected, "world_id")?);
    assert_eq!(result.channel_selection, ChannelSelection::Automatic);
    assert!(result.recovery.is_some());
    for (actual, expected) in result.channels.iter().zip(channels) {
        assert_eq!(actual.channel_id, text(expected, "channel_id")?);
        assert_ne!(actual.channel_id, result.admission.world_id);
        assert_eq!(actual.key, text(expected, "key")?);
        assert_eq!(actual.label, text(expected, "label")?);
    }
    assert_eq!(result.channels.len(), channels.len());
    let requests = server.requests.lock().map_err(|_| "fixture log poisoned")?;
    assert_eq!(requests.len(), 1);
    check_request(&requests[0], "/v1/login", &expected_request)?;
    Ok(())
}

fn check_request(request: &str, path: &str, expected: &str) -> TestResult {
    let (headers, body) = request
        .split_once("\r\n\r\n")
        .ok_or("malformed HTTP message")?;
    assert_eq!(
        headers.lines().next(),
        Some(format!("POST {path} HTTP/1.1").as_str())
    );
    assert!(
        body.as_bytes() == expected.trim_end().as_bytes(),
        "request differs from Platform fixture"
    );
    Ok(())
}

#[test]
fn platform_fixture_locator_then_bound_recovery() -> TestResult {
    let thread =
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                locator_then_recover().map_err(|error| error.to_string())
            })?;
    thread
        .join()
        .map_err(|_| "recovery scenario thread panicked")??;
    Ok(())
}

fn locator_then_recover() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let locator = serde_json::from_str::<Value>(&fixture("locator-report")?)?;
    let recovery_request = fixture("recover-request-device-proof")?;
    let request: Value = serde_json::from_str(&recovery_request)?;
    let response = fixture("recover-success")?;
    let route: Value = serde_json::from_str(&response)?;
    assert_eq!(
        text(&locator, "character_id")?,
        text(&request, "character_id")?
    );
    assert_eq!(text(&locator, "world_id")?, text(&route, "world_id")?);
    assert_eq!(text(&locator, "channel_id")?, text(&route, "channel_id")?);
    let server = spawn_server(
        &runtime,
        vec![
            (
                409,
                "Retry-After: 1\r\n",
                fixture("recover-attempt-pending")?,
            ),
            (200, "", response),
            (200, "", fixture("recover-revoke-success")?),
        ],
    )?;
    let client = client_for(&server)?;
    // Platform's independent examples reuse the same attempt_ref. Restore the
    // in-memory login result as a test precondition, without replaying a fresh
    // login using the recovery attempt's ref on this peer.
    let previous: Value = serde_json::from_str(&fixture("login-request")?)?;
    let login_attempt = AttemptRef(text(&previous, "attempt_ref")?.to_owned());
    let login = fixture_login(&previous, &login_attempt)?;
    let handle = super::super::protocol3::login_success(
        fixture("login-success")?.as_bytes(),
        &login,
        &client.gateway,
        Instant::now(),
    )?
    .recovery
    .ok_or("fixture handle")?;
    // Synthetic signing seed used by Platform's admission/recovery_tests.rs.
    let key = SessionKey::from_fixture_seed(&[7; 32]);
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let attempt = client.prepare_recovery(&handle, attempt_ref, login.client_build, &key)?;
    let grant = runtime.block_on(client.gateway_recover(&attempt, CancellationToken::new()))?;
    assert_eq!(grant.world_id(), text(&locator, "world_id")?);
    assert_eq!(grant.channel_id(), text(&locator, "channel_id")?);
    assert_eq!(
        grant.endpoint().tls_server_name,
        text(&route["endpoint"], "tls_server_name")?
    );
    assert!(grant.grant_bytes() == text(&route["grant"], "token")?.as_bytes());
    drop(attempt);
    runtime.block_on(client.revoke_recovery(handle, CancellationToken::new()))?;
    let requests = server.requests.lock().map_err(|_| "fixture log poisoned")?;
    assert_eq!(requests.len(), 3);
    for request in &requests[..2] {
        check_request(request, "/v1/recover", &recovery_request)?;
    }
    check_request(
        &requests[2],
        "/v1/recover/revoke",
        &fixture("recover-revoke-request")?,
    )?;
    Ok(())
}

#[test]
fn protocol3_channel_refusal_returns_platform_labels_without_retrying() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let request: Value = serde_json::from_str(&fixture("login-request")?)?;
    let success: Value = serde_json::from_str(&fixture("login-success")?)?;
    let refusal = fixture("login-channel-refusal")?;
    let expected: Value = serde_json::from_str(&refusal)?;
    let server = spawn_server(&runtime, vec![(409, "", refusal)])?;
    let client = client_for(&server)?;
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let mut login = fixture_login(&request, &attempt_ref)?;
    login.channel_id = Some(text(&success, "channel_id")?);
    let ticket = NativeTicket {
        secret: SecretText(text(&request, "game_login_ticket")?.to_owned()),
        ..ticket()
    };
    let Err(NativeLoginError::ChannelUnavailable(channels)) =
        runtime.block_on(client.gateway_login3(&ticket, &login, CancellationToken::new()))
    else {
        return Err("expected a channel refusal".into());
    };
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0].channel_id,
        text(&expected["channels"][0], "channel_id")?
    );
    assert_eq!(channels[0].label, text(&expected["channels"][0], "label")?);
    assert_eq!(ticket.requests_sent.load(Ordering::Relaxed), 1);
    Ok(())
}

/// `OTERYN_GAME_GAMEPLAY_TLS_PKI_V2.md` §6.3: the build gate answers a recovery with the same
/// update and maintenance refusals as a login.
#[test]
fn protocol3_recovery_carries_the_build_gate_refusals() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let protocol3 =
        |body: String| body.replace(r#""protocol_version":2"#, r#""protocol_version":3"#);
    let update = protocol3(update_refusal(UPDATE_POINTER));
    let maintenance = protocol3(error_body(
        "NATIVE_LOGIN_MAINTENANCE",
        "TEMPORARILY_UNAVAILABLE",
        None,
    ));
    let server = spawn_server(
        &runtime,
        vec![(409, "", update), (503, "Retry-After: 2\r\n", maintenance)],
    )?;
    let client = client_for(&server)?.with_release(Some(test_release()?));
    let previous: Value = serde_json::from_str(&fixture("login-request")?)?;
    let login_attempt = AttemptRef(text(&previous, "attempt_ref")?.to_owned());
    let login = fixture_login(&previous, &login_attempt)?;
    let handle = super::super::protocol3::login_success(
        fixture("login-success")?.as_bytes(),
        &login,
        &client.gateway,
        Instant::now(),
    )?
    .recovery
    .ok_or("fixture handle")?;
    let key = SessionKey::from_fixture_seed(&[7; 32]);
    let recover = || -> Result<_, Box<dyn std::error::Error>> {
        let recovery = client.prepare_recovery(&handle, attempt(), login.client_build, &key)?;
        Ok(runtime.block_on(client.gateway_recover(&recovery, CancellationToken::new())))
    };
    let refused = recover()?.err();
    assert!(
        matches!(&refused, Some(NativeLoginError::UpdateRequired(update))
            if update.manual_download_url == "https://oteryn.com/download"),
        "{refused:?}"
    );
    let started = Instant::now();
    let refused = recover()?.err();
    assert!(
        matches!(refused, Some(NativeLoginError::Maintenance { retry_at })
            if retry_at >= started + Duration::from_secs(2)),
        "{refused:?}"
    );
    // Neither refusal is retried inside one recovery attempt.
    assert_eq!(server.requests.lock().map_err(|_| "poisoned")?.len(), 2);
    Ok(())
}

/// Platform builds `channels` from the candidates the selection ran over, so the selected
/// channel is always one of them.
#[test]
fn protocol3_login_refuses_a_channel_outside_its_candidates() -> TestResult {
    let request: Value = serde_json::from_str(&fixture("login-request")?)?;
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let login = fixture_login(&request, &attempt_ref)?;
    let mut reply: Value = serde_json::from_str(&fixture("login-success")?)?;
    let gateway = Url::parse("https://gateway.example.test/")?;
    let parse = |reply: &Value| {
        super::super::protocol3::login_success(
            reply.to_string().as_bytes(),
            &login,
            &gateway,
            Instant::now(),
        )
        .map(|login| login.admission.channel_id)
    };
    assert_eq!(parse(&reply)?, text(&reply, "channel_id")?);
    reply["channels"]
        .as_array_mut()
        .ok_or("fixture channels")?
        .remove(0);
    assert_eq!(parse(&reply), Err(PlatformClientError::InvalidPayload));
    Ok(())
}
