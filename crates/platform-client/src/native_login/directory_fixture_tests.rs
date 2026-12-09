//! The seven Platform-pinned client-directory-v1 vectors and the two manifest-pinned Game
//! channel sequence vectors exercise anonymous and bearer HTTP, status handling, parser rejection,
//! and Gateway request encoding.
use super::*;
use crate::{DirectoryPvpType, PlatformClient, parse_directory};
use sha2::{Digest, Sha256};

/// The seven Platform-pinned independent cases.
const BASE: &str = "client-directory-v1";
/// The Game-side sequence that removes all Worlds after a populated snapshot.
const CHANNELS: &str = "client-directory-v1-channels";

fn fixture_root(set: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/contracts/fixtures")
        .join(set)
}

fn manifest_of(set: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    Ok(serde_json::from_slice(&std::fs::read(
        fixture_root(set).join("manifest.json"),
    )?)?)
}

fn manifest() -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    manifest_of(BASE)
}

/// A base vector's bytes, checked against the manifest's size and sha256.
fn vector(name: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    vector_in(BASE, name)
}

/// The vector bytes of `set`, checked against that manifest's size and sha256.
fn vector_in(set: &str, name: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let manifest = manifest_of(set)?;
    let entry = manifest["files"]
        .as_array()
        .ok_or("files")?
        .iter()
        .find(|entry| entry["file"] == name)
        .ok_or("vector not in manifest")?;
    let bytes = std::fs::read(fixture_root(set).join(name))?;
    assert_eq!(bytes.len() as u64, entry["bytes"].as_u64().ok_or("bytes")?);
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert_eq!(digest, entry["sha256"].as_str().ok_or("sha256")?);
    Ok(bytes)
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
}

fn directory_client(server: &MockServer) -> Result<PlatformClient, PlatformClientError> {
    PlatformClient::new(PlatformClientConfig::new(&server.base)?)
}

#[test]
fn directory_anonymous_is_accepted_without_a_bearer() -> TestResult {
    let body = String::from_utf8(vector("directory-anonymous.json")?)?;
    let runtime = runtime()?;
    let server = spawn_server(&runtime, vec![(200, "", body)])?;
    let directory =
        runtime.block_on(directory_client(&server)?.fetch_directory(CancellationToken::new()))?;
    assert_eq!(directory.epoch.get(), 7);
    let world = &directory.worlds[0];
    assert_eq!(world.display_name.as_str(), "Aurora");
    assert!(world.characters.is_empty());
    let types: Vec<_> = world.channels.iter().map(|c| c.pvp_type).collect();
    assert_eq!(
        types,
        [DirectoryPvpType::OptionalPvp, DirectoryPvpType::OpenPvp]
    );
    assert!(
        world
            .channels
            .iter()
            .all(|c| c.region.as_str() == "eu-central")
    );
    let requests = server.requests.lock().map_err(|_| "requests")?;
    assert!(requests[0].starts_with("GET /v1/client/directory "));
    assert!(!requests[0].to_ascii_lowercase().contains("authorization:"));
    Ok(())
}

#[test]
fn directory_owner_is_accepted_with_the_bearer_and_a_refused_one_is_unauthenticated() -> TestResult
{
    let manifest = manifest()?;
    let bearer = manifest["synthetic_access_token"]
        .as_str()
        .ok_or("token")?
        .to_owned();
    let body = String::from_utf8(vector("directory-owner.json")?)?;
    let runtime = runtime()?;
    let server = spawn_server(
        &runtime,
        vec![
            (200, "", body),
            (401, "", r#"{"error":"unauthenticated"}"#.into()),
        ],
    )?;
    let client = directory_client(&server)?;
    let token = AccessToken(SecretText(bearer.clone()));
    let directory =
        runtime.block_on(client.fetch_directory_as(Some(&token), CancellationToken::new()))?;
    let names: Vec<_> = directory.worlds[0]
        .characters
        .iter()
        .map(|c| c.display_name.as_str().to_owned())
        .collect();
    assert_eq!(names, ["Aldric", "Brenna"]);
    assert_eq!(
        runtime
            .block_on(client.fetch_directory_as(Some(&token), CancellationToken::new()))
            .err(),
        Some(PlatformClientError::Unauthenticated)
    );
    let requests = server.requests.lock().map_err(|_| "requests")?;
    assert!(
        requests[0]
            .lines()
            .any(|line| line.eq_ignore_ascii_case(&format!("authorization: Bearer {bearer}")))
    );
    Ok(())
}

#[test]
fn directory_three_channels_and_empty_are_accepted_through_request_path() -> TestResult {
    let runtime = runtime()?;
    for (set, empty_epoch) in [(BASE, 3), (CHANNELS, 8)] {
        let server = spawn_server(
            &runtime,
            vec![
                (
                    200,
                    "",
                    String::from_utf8(vector_in(set, "directory-three-channels.json")?)?,
                ),
                (
                    200,
                    "",
                    String::from_utf8(vector_in(set, "directory-empty.json")?)?,
                ),
            ],
        )?;
        let client = directory_client(&server)?;
        let populated = runtime.block_on(client.fetch_directory(CancellationToken::new()))?;
        assert_eq!(populated.epoch.get(), 7, "{set}");
        assert_eq!(populated.worlds[0].channels.len(), 3, "{set}");
        let empty = runtime.block_on(client.fetch_directory(CancellationToken::new()))?;
        assert!(empty.worlds.is_empty(), "{set}");
        assert_eq!(empty.epoch.get(), empty_epoch, "{set}");
        if set == CHANNELS {
            assert!(
                empty.epoch.get() > populated.epoch.get(),
                "a changed directory advances its epoch"
            );
        }
    }
    Ok(())
}

#[test]
fn directory_three_channels_all_encode_as_gateway_logins() -> TestResult {
    let attempt_ref = AttemptRef::generate()?;
    for set in [BASE, CHANNELS] {
        let directory = parse_directory(&vector_in(set, "directory-three-channels.json")?)?;
        for channel in &directory.worlds[0].channels {
            let login = GatewayLogin {
                attempt_ref: &attempt_ref,
                character_id: "01890a5d-ac96-774b-bcce-b302099a8058",
                channel_id: Some(channel.channel_ref.as_str()),
                client_build: "directory-fixture-test",
            };
            gateway_request::GatewayOffer::new(login.client_build, None)?.login(
                "synthetic-ticket",
                &login,
                GATEWAY_PROTOCOL_VERSION,
            )?;
        }
    }
    Ok(())
}

#[test]
fn directory_status_only_503_is_an_http_status_error() -> TestResult {
    let runtime = runtime()?;
    let server = spawn_server(&runtime, vec![(503, "", String::new())])?;
    assert_eq!(
        runtime
            .block_on(directory_client(&server)?.fetch_directory(CancellationToken::new()))
            .err(),
        Some(PlatformClientError::HttpStatus(503))
    );
    Ok(())
}

#[test]
fn directory_unavailable_vector_is_an_http_status_error() -> TestResult {
    let body = String::from_utf8(vector("directory-unavailable.json")?)?;
    let runtime = runtime()?;
    let server = spawn_server(&runtime, vec![(503, "retry-after: 60\r\n", body)])?;
    assert_eq!(
        runtime
            .block_on(directory_client(&server)?.fetch_directory(CancellationToken::new()))
            .err(),
        Some(PlatformClientError::HttpStatus(503))
    );
    Ok(())
}

#[test]
fn directory_rejected_route_key_is_a_forbidden_gameplay_field() -> TestResult {
    assert_eq!(
        parse_directory(&vector("directory-rejected-route-key.json")?).err(),
        Some(PlatformClientError::ForbiddenGameplayField)
    );
    Ok(())
}

#[test]
fn directory_unknown_pvp_type_is_an_invalid_payload() -> TestResult {
    assert_eq!(
        parse_directory(&vector("directory-unknown-pvp-type.json")?).err(),
        Some(PlatformClientError::InvalidPayload)
    );
    Ok(())
}

#[test]
fn directory_region_over_32_bytes_is_an_invalid_payload() -> TestResult {
    let body = String::from_utf8(vector("directory-anonymous.json")?)?.replacen(
        "eu-central",
        &"r".repeat(33),
        1,
    );
    assert_eq!(
        parse_directory(body.as_bytes()).err(),
        Some(PlatformClientError::InvalidPayload)
    );
    Ok(())
}

/// Each pinned body has no trailing newline and appears once on disk and in the manifest.
#[test]
fn directory_vector_sets_keep_the_platform_pin_predicates() -> TestResult {
    for set in [BASE, CHANNELS] {
        let manifest = manifest_of(set)?;
        let mut listed = std::collections::BTreeSet::new();
        for entry in manifest["files"].as_array().ok_or("files")? {
            let name = entry["file"].as_str().ok_or("file")?;
            let bytes = vector_in(set, name)?;
            assert!(
                !bytes.ends_with(b"\n"),
                "{set}/{name} has a trailing newline"
            );
            assert!(listed.insert(name.to_owned()), "{set}: {name} listed twice");
        }
        let mut on_disk = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(fixture_root(set))? {
            let name = entry?.file_name().into_string().map_err(|_| "file name")?;
            if name != "manifest.json" && name != "README.md" {
                on_disk.insert(name);
            }
        }
        assert_eq!(listed, on_disk, "{set}: every vector is listed once");
        for case in manifest["cases"].as_array().ok_or("cases")? {
            assert_eq!(case["method"], "GET", "{set}");
            assert_eq!(case["path"], "/v1/client/directory", "{set}");
            if set == BASE {
                let response = case["response"].as_str().ok_or("response")?;
                assert!(
                    listed.remove(response),
                    "{set}: {response} is missing or repeated"
                );
                let headers = &case["response_headers"];
                assert_eq!(headers["cache-control"], "no-store, private", "{set}");
                assert_eq!(headers["pragma"], "no-cache", "{set}");
                assert!(
                    headers["vary"]
                        .as_str()
                        .ok_or("vary")?
                        .eq_ignore_ascii_case("authorization"),
                    "{set}: {response} must vary by Authorization"
                );
                assert_eq!(headers["content-type"], "application/json", "{set}");
                if case["status"] == 503 {
                    assert_eq!(headers["retry-after"], "60", "{set}");
                } else {
                    assert_eq!(case["status"], 200, "{set}");
                    let vary = match response {
                        "directory-three-channels.json" | "directory-empty.json" => "Authorization",
                        _ => "authorization",
                    };
                    assert_eq!(headers["vary"], vary, "{set}");
                }
            } else {
                if let Some(response) = case["response"].as_str() {
                    assert!(listed.contains(response), "{set}: {response} is not listed");
                }
                if case["status"] == 200 {
                    let headers = &case["response_headers"];
                    assert_eq!(headers["cache-control"], "no-store, private", "{set}");
                    assert_eq!(headers["pragma"], "no-cache", "{set}");
                    assert_eq!(headers["vary"], "authorization", "{set}");
                    assert_eq!(headers["content-type"], "application/json", "{set}");
                }
            }
        }
        if set == BASE {
            assert!(listed.is_empty(), "{set}: vector without a case");
        }
    }
    assert_eq!(manifest()?["cases"].as_array().ok_or("cases")?.len(), 7);
    assert_eq!(
        manifest_of(CHANNELS)?["cases"]
            .as_array()
            .ok_or("cases")?
            .len(),
        2
    );
    Ok(())
}
