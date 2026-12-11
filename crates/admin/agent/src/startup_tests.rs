use super::*;
use std::{io::Read, os::unix::fs::PermissionsExt};

fn generated_seed() -> Result<[u8; 32], WireError> {
    let mut seed = [0; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut seed)?;
    Ok(seed)
}

fn roster(environment: Option<&str>) -> Result<String, WireError> {
    let signer = SigningKey::from_bytes(&generated_seed()?);
    let key = URL_SAFE_NO_PAD.encode(signer.verifying_key().to_bytes());
    let environment =
        environment.map_or_else(String::new, |name| format!("environment = {name:?}\n"));
    Ok(format!(
        r#"{environment}
[operations]

[[signers]]
key_id = "platform-admin-signer-1"
public_key = "{key}"
not_before = "2000-01-01T00:00:00Z"
not_after = "2100-01-01T00:00:00Z"
"#
    ))
}

fn assert_code<T>(result: Result<T, WireError>, expected: &str) {
    let actual = result.err().map(|error| error.to_string());
    assert_eq!(
        actual
            .as_deref()
            .and_then(|message| message.split_once(": ").map(|(code, _)| code)),
        Some(expected),
        "{actual:?}"
    );
}

#[test]
fn refuses_empty_signer_roster() -> Result<(), WireError> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("policy.toml");
    fs::write(&path, "signers = []\n[operations]\n")?;
    assert_code(load_policy(&path, None), "ADM_SIGNER_UNTRUSTED");
    Ok(())
}

#[test]
fn refuses_foreign_signer_roster() -> Result<(), WireError> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("policy.toml");
    fs::write(&path, roster(Some("pre-production"))?)?;
    assert_code(load_policy(&path, Some("staging")), "ADM_SIGNER_UNTRUSTED");
    Ok(())
}

#[test]
fn refuses_world_readable_private_key() -> Result<(), WireError> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("key");
    let seed = URL_SAFE_NO_PAD.encode(generated_seed()?);
    fs::write(&path, &seed)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    assert_code(read_private_key(&path), "ADM_FORBIDDEN");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
    assert_eq!(read_private_key(&path)?, seed.as_bytes());
    Ok(())
}

#[test]
fn refuses_missing_policy() -> Result<(), WireError> {
    let dir = tempfile::tempdir()?;
    assert_code(
        load_policy(&dir.path().join("missing.toml"), None),
        "ADM_CONTROL_MISSING",
    );
    Ok(())
}

#[test]
fn accepts_generated_roster_with_no_enabled_operations() -> Result<(), WireError> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("policy.toml");
    fs::write(&path, roster(None)?)?;
    let policy = load_policy(&path, None)?;
    assert_eq!(policy.signers.len(), 1);
    assert!(policy.operations.is_empty());
    Ok(())
}
