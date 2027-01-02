//! The unprivileged host relay. It only calls out: it collects one signed
//! command from Platform, hands the same bytes to the local supervisor and
//! returns the supervisor's signed receipt unchanged.
//!
//! The relay keeps no state. Platform offers a command until it has the
//! receipt, and the supervisor answers a repeated command from its journal, so
//! the next pass reconciles every lost answer.

use super::socket::{SocketError, exchange};
use crate::{channel::mtls_client, startup::open_private_key};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    HOST_MAX_FRAME, HostEnvelope, HostId, HostReceipt, WireError, parse_json,
};
use oteryn_error_codes::{FieldValue, Level, Line, emit};
use reqwest::{StatusCode, header};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use tokio::{
    net::UnixStream,
    time::{sleep, timeout},
};

const PENDING: &str = "/internal/v1/host-commands/pending";
const RECEIPTS: &str = "/internal/v1/host-commands/receipts";
const PROCESS: &str = "oteryn-host-relay";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// Longest wait between two attempts while an attempt fails.
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// The installed service does not restart after a refused configuration.
const REFUSAL_STATUS: u8 = 3;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RelayConfig {
    platform_endpoint: String,
    host_id: HostId,
    supervisor_socket: PathBuf,
    receipt_key_id: HostId,
    receipt_public_key: String,
    mtls_ca_path: PathBuf,
    mtls_certificate_path: PathBuf,
    mtls_private_key_path: PathBuf,
}

/// The step that failed and the HTTP status, when Platform answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Failure {
    step: &'static str,
    http_status: u16,
}

impl Failure {
    const fn at(step: &'static str) -> Self {
        Self {
            step,
            http_status: 0,
        }
    }
}

struct Relay {
    client: reqwest::Client,
    origin: String,
    host_id: HostId,
    supervisor_socket: PathBuf,
    supervisor_uid: u32,
    receipt_key_id: HostId,
    receipt_key: VerifyingKey,
}

impl Relay {
    /// Read the installed configuration. The relay is off unless the file says
    /// `enabled = true`.
    fn load(path: &Path) -> Result<Option<Self>, WireError> {
        let mut document: toml::Table = toml::from_str(&std::fs::read_to_string(path)?)
            .map_err(|_| "invalid host relay configuration")?;
        match document.remove("enabled") {
            None | Some(toml::Value::Boolean(false)) => return Ok(None),
            Some(toml::Value::Boolean(true)) => {}
            Some(_) => return Err("host relay switch must be true or false".into()),
        }
        let config: RelayConfig = document.try_into()?;
        let endpoint = reqwest::Url::parse(&config.platform_endpoint)?;
        if endpoint.scheme() != "https"
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
            || endpoint.path() != "/"
        {
            return Err("Platform endpoint must be an HTTPS origin".into());
        }
        if !config.supervisor_socket.is_absolute() {
            return Err("host supervisor socket must be an absolute path".into());
        }
        let key: [u8; 32] = URL_SAFE_NO_PAD
            .decode(&config.receipt_public_key)?
            .try_into()
            .map_err(|_| "host receipt public key must be 32 bytes")?;
        let receipt_key = VerifyingKey::from_bytes(&key)?;
        if receipt_key.is_weak() {
            return Err("invalid host receipt public key".into());
        }
        open_private_key(&config.mtls_private_key_path)?;
        Ok(Some(Self {
            client: mtls_client(
                &config.mtls_certificate_path,
                &config.mtls_private_key_path,
                &config.mtls_ca_path,
                true,
            )?,
            origin: endpoint.as_str().trim_end_matches('/').into(),
            host_id: config.host_id,
            supervisor_socket: config.supervisor_socket,
            supervisor_uid: 0,
            receipt_key_id: config.receipt_key_id,
            receipt_key,
        }))
    }

    async fn post(
        &self,
        route: &str,
        step: &'static str,
        body: Vec<u8>,
    ) -> Result<(StatusCode, Vec<u8>), Failure> {
        let mut response = self
            .client
            .post(format!("{}{route}", self.origin))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|_| Failure::at(step))?;
        let status = response.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Failure::at(step))? {
            if bytes.len() + chunk.len() > HOST_MAX_FRAME {
                return Err(Failure {
                    step,
                    http_status: status.as_u16(),
                });
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((status, bytes))
    }

    /// Carry at most one command. `None` means that Platform had none.
    async fn pass(&self) -> Result<Option<HostReceipt>, Failure> {
        let request = serde_json::to_vec(&serde_json::json!({ "host_id": self.host_id }))
            .map_err(|_| Failure::at("pending"))?;
        let (status, wire) = self.post(PENDING, "pending", request).await?;
        match status {
            StatusCode::NO_CONTENT => return Ok(None),
            StatusCode::OK => {}
            _ => {
                return Err(Failure {
                    step: "pending",
                    http_status: status.as_u16(),
                });
            }
        }
        let command = parse_json(&wire)
            .ok()
            .and_then(|value| serde_json::from_value::<HostEnvelope>(value).ok())
            .filter(|command| command.host_id == self.host_id)
            .ok_or(Failure::at("command"))?;
        let (receipt, reply) =
            self.supervise(&wire, &command)
                .await
                .map_err(|error| match error {
                    SocketError::InvalidReceipt(_) => Failure::at("supervisor_receipt"),
                    _ => Failure::at("supervisor"),
                })?;
        match self.post(RECEIPTS, "receipt", reply).await?.0 {
            StatusCode::NO_CONTENT => Ok(Some(receipt)),
            status => Err(Failure {
                step: "receipt",
                http_status: status.as_u16(),
            }),
        }
    }

    async fn supervise(
        &self,
        wire: &[u8],
        command: &HostEnvelope,
    ) -> Result<(HostReceipt, Vec<u8>), SocketError> {
        let connection = timeout(
            CONNECT_TIMEOUT,
            UnixStream::connect(&self.supervisor_socket),
        )
        .await
        .map_err(|_| SocketError::ReadFailed)?
        .map_err(|_| SocketError::ReadFailed)?;
        if !connection
            .peer_cred()
            .is_ok_and(|peer| peer.uid() == self.supervisor_uid)
        {
            return Err(SocketError::PeerDenied);
        }
        exchange(
            connection,
            wire,
            command,
            &self.receipt_key_id,
            &self.receipt_key,
        )
        .await
    }

    async fn run(&self) {
        let mut wait = POLL_INTERVAL;
        let mut last = None;
        loop {
            let outcome = self.pass().await;
            let failure = outcome.as_ref().err().copied();
            // One line per change, so an outage does not fill the journal.
            if failure != last {
                match failure {
                    Some(failure) => emit(
                        PROCESS,
                        &Line::new(Level::Warn, "admin_agent", "host_relay_failed")
                            .field("step", FieldValue::Token(failure.step))
                            .field(
                                "http_status",
                                FieldValue::U64(u64::from(failure.http_status)),
                            ),
                    ),
                    None => emit(
                        PROCESS,
                        &Line::new(Level::Info, "admin_agent", "host_relay_recovered"),
                    ),
                }
                last = failure;
            }
            if let Ok(Some(receipt)) = &outcome {
                emit(
                    PROCESS,
                    &Line::new(Level::Info, "admin_agent", "host_relay_receipt")
                        .field("command", FieldValue::Token(receipt.command_id.as_str()))
                        .field("status", FieldValue::Owned(format!("{:?}", receipt.status))),
                );
            }
            wait = next_wait(wait, failure.is_some());
            sleep(wait).await;
        }
    }
}

fn next_wait(previous: Duration, failed: bool) -> Duration {
    if failed {
        (previous * 2).min(MAX_BACKOFF)
    } else {
        POLL_INTERVAL
    }
}

/// Run the installed relay. Only a configuration that is off or refused ends it.
pub async fn run_from_args() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let relay = match (args.next(), args.next()) {
        (Some(path), None) => Relay::load(Path::new(&path)),
        _ => Err("usage: oteryn-host-relay CONFIG.toml".into()),
    };
    match relay {
        Ok(Some(relay)) => {
            relay.run().await;
            ExitCode::SUCCESS
        }
        Ok(None) => {
            emit(
                PROCESS,
                &Line::new(Level::Info, "admin_agent", "host_relay_disabled"),
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            emit(
                PROCESS,
                &Line::new(Level::Error, "admin_agent", "startup_refused")
                    .detail(&error.to_string()),
            );
            ExitCode::from(REFUSAL_STATUS)
        }
    }
}

#[cfg(test)]
mod tests;
