//! Local inputs for the agent process, checked before connecting to Game or Platform.
use crate::{config::Config, policy::Policy};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::WireError;
use std::{fs, io::Read, os::unix::fs::MetadataExt, path::Path};

pub fn load_from_args() -> Result<(Config, Policy, SigningKey), WireError> {
    let mut args = std::env::args_os().skip(1);
    let path = args
        .next()
        .ok_or("usage: oteryn-admin-agent CONFIG.toml [EXPECTED_ENVIRONMENT]")?;
    let expected_environment = args.next();
    let expected_environment = expected_environment
        .as_deref()
        .map(|name| {
            name.to_str()
                .ok_or("ADM_SIGNER_UNTRUSTED: invalid environment")
        })
        .transpose()?;
    load(Path::new(&path), expected_environment)
}

pub fn load(
    path: &Path,
    expected_environment: Option<&str>,
) -> Result<(Config, Policy, SigningKey), WireError> {
    let source = fs::read_to_string(path)?;
    if let Some(expected) = expected_environment {
        let document: toml::Table = toml::from_str(&source)
            .map_err(|_| "ADM_CONTROL_MISSING: invalid agent configuration")?;
        let environment = document
            .get("environment_trust")
            .and_then(|trust| trust.get("environment"))
            .and_then(toml::Value::as_str);
        if environment != Some(expected) {
            return Err(
                "ADM_SIGNER_UNTRUSTED: agent profile belongs to another environment or is missing"
                    .into(),
            );
        }
    }
    let config = Config::parse(&source)?;
    let policy = load_policy(&config.policy_file_path, expected_environment)?;
    // The service's root-owned configuration directory pins the TLS key path
    // for the transport constructor. Rotate its inputs with the service stopped.
    open_private_key(&config.mtls_private_key_path)?;
    let secret = read_private_key(&config.signing_key_path)?;
    let bytes: [u8; 32] = URL_SAFE_NO_PAD
        .decode(std::str::from_utf8(&secret)?.trim())?
        .try_into()
        .map_err(|_| "agent signing seed must be 32 bytes")?;
    Ok((config, policy, SigningKey::from_bytes(&bytes)))
}

fn load_policy(path: &Path, expected_environment: Option<&str>) -> Result<Policy, WireError> {
    let source = fs::read_to_string(path)
        .map_err(|_| "ADM_CONTROL_MISSING: could not read the Game policy")?;
    let document: toml::Table =
        toml::from_str(&source).map_err(|_| "ADM_CONTROL_MISSING: invalid Game policy TOML")?;
    if expected_environment.is_some_and(|expected| {
        document.get("environment").and_then(toml::Value::as_str) != Some(expected)
    }) {
        return Err(
            "ADM_SIGNER_UNTRUSTED: signer roster belongs to another environment or is unlabelled"
                .into(),
        );
    }
    if document
        .get("signers")
        .and_then(toml::Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        return Err("ADM_SIGNER_UNTRUSTED: Game policy requires a signer roster".into());
    }
    Policy::parse(&source).map_err(|_| "ADM_CONTROL_MISSING: invalid Game policy".into())
}

fn read_private_key(path: &Path) -> Result<Vec<u8>, WireError> {
    let mut bytes = Vec::new();
    open_private_key(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn open_private_key(path: &Path) -> Result<fs::File, WireError> {
    const UNSAFE_PERMISSIONS: &str =
        "ADM_FORBIDDEN: private key must be a regular file with restricted permissions";
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(UNSAFE_PERMISSIONS.into());
    }
    let file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.mode() & 0o027 != 0 {
        return Err(UNSAFE_PERMISSIONS.into());
    }
    Ok(file)
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
