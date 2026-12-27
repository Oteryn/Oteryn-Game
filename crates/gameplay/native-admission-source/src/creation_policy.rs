//! Publication of each World's vocation-at-creation policy
//! (`OTERYN_GAME_CHARACTER_VOCATIONLESS_CREATION_V1_PROPOSAL` §4.2).
//!
//! The policy lives in Game, which judges every creation by its own row. Platform uses the
//! published copy only to show the right form. Every pass sends every World again, so a
//! restored Platform learns the policies without a Game restart; an unchanged one is a `200`.

use super::{
    SourceError,
    character_commands::{
        Failure, MAX_BACKOFF, MtlsSource, POLL, classify, counter, source_authority_valid, uuid_v7,
    },
    descriptor::Operation,
    runtime_status::ReportClock,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, future::Future, time::Duration};

pub const PATH: &str = "/internal/v1/game-auth/character-commands/world-policy";
pub const REQUEST_BYTES: usize = 512;
pub const RESPONSE_BYTES: usize = 256;
/// Time between two passes when Platform took every policy; also the longest delay of a change.
pub const REPEAT: Duration = Duration::from_secs(60);

/// One World's policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub world_id: String,
    /// `REQUIRED` or `FORBIDDEN`.
    pub vocation_at_creation: &'static str,
    pub policy_revision: u64,
}

#[derive(Serialize)]
struct PolicyWire<'a> {
    contract_version: u8,
    operation: &'static str,
    source_authority: &'a str,
    world_id: &'a str,
    vocation_at_creation: &'static str,
    policy_revision: String,
    observed_at: String,
}

/// Exact §4.2 request.
pub fn encode(
    source_authority: &str,
    policy: &Policy,
    observed_at: i64,
) -> Result<String, SourceError> {
    if !source_authority_valid(source_authority)
        || !uuid_v7(&policy.world_id)
        || !matches!(policy.vocation_at_creation, "REQUIRED" | "FORBIDDEN")
        || policy.policy_revision == 0
        || observed_at <= 0
    {
        return Err(SourceError::InvalidInput);
    }
    let body = serde_json::to_string(&PolicyWire {
        contract_version: 1,
        operation: "PublishWorldCreationPolicyV1",
        source_authority,
        world_id: &policy.world_id,
        vocation_at_creation: policy.vocation_at_creation,
        policy_revision: policy.policy_revision.to_string(),
        observed_at: observed_at.to_string(),
    })
    .map_err(|_| SourceError::InvalidInput)?;
    if body.len() > REQUEST_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    Ok(body)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerWire {
    contract_version: u8,
    result: String,
    world_id: String,
    policy_revision: String,
}

/// What Platform did with one policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    /// Platform holds this revision, with another value or a higher one.
    Held(u64),
    Failed(Failure),
}

/// Judge one answered status. A `409` is a conflict only with its exact body, because Game
/// raises its own revision from it.
#[must_use]
pub fn outcome(policy: &Policy, status: u16, raw: &[u8]) -> Outcome {
    if !matches!(status, 200 | 409) {
        return Outcome::Failed(classify(status, raw));
    }
    let invalid = Outcome::Failed(Failure::InvalidResponse);
    if raw.len() > RESPONSE_BYTES || !raw.iter().all(|&b| b > 0x20 && b != b'\\') {
        return invalid;
    }
    let Ok(wire) = serde_json::from_slice::<AnswerWire>(raw) else {
        return invalid;
    };
    let Some(revision) = counter(&wire.policy_revision) else {
        return invalid;
    };
    if wire.contract_version != 1 || wire.world_id != policy.world_id {
        return invalid;
    }
    match (status, wire.result.as_str()) {
        (200, "accepted") if revision == policy.policy_revision => Outcome::Accepted,
        (409, "conflict") if revision >= policy.policy_revision => Outcome::Held(revision),
        _ => invalid,
    }
}

/// Where policies go: Platform over mTLS, or a test peer.
pub trait PolicyPeer: Send {
    fn publish(
        &mut self,
        body: &str,
    ) -> impl Future<Output = Result<(u16, Vec<u8>), Failure>> + Send;
}

impl PolicyPeer for MtlsSource {
    async fn publish(&mut self, body: &str) -> Result<(u16, Vec<u8>), Failure> {
        self.exchange_status(Operation::PublishWorldCreationPolicyV1, body)
            .await
    }
}

/// The durable policies of this deployment.
pub trait Policies: Send {
    /// Every World's current policy; `None` when it cannot be read now.
    fn current(&mut self) -> impl Future<Output = Option<Vec<Policy>>> + Send;
    /// Move one World's revision past `held` without changing its value.
    fn raise(&mut self, world_id: &str, held: u64) -> impl Future<Output = bool> + Send;
}

/// Publish every World's policy until the caller stops it. An unanswered or refused policy is
/// repeated with a backoff of at most [`MAX_BACKOFF`]. Only a changed result is logged.
pub async fn run_publications<C: ReportClock>(
    clock: C,
    mut peer: impl PolicyPeer,
    mut policies: impl Policies,
    source_authority: &str,
    event: fn(&str),
) {
    let mut logged = BTreeMap::new();
    let mut backoff = POLL;
    loop {
        if publish_all(
            &clock,
            &mut peer,
            &mut policies,
            source_authority,
            (&mut logged, event),
        )
        .await
        {
            backoff = POLL;
            clock.sleep(REPEAT).await;
        } else {
            clock.sleep(backoff).await;
            backoff = backoff.saturating_mul(2).min(MAX_BACKOFF);
        }
    }
}

/// One pass; whether Platform holds every policy after it.
async fn publish_all<C: ReportClock>(
    clock: &C,
    peer: &mut impl PolicyPeer,
    policies: &mut impl Policies,
    source_authority: &str,
    (logged, event): (&mut BTreeMap<String, String>, fn(&str)),
) -> bool {
    let Some(current) = policies.current().await else {
        return false;
    };
    let mut complete = true;
    for policy in current {
        let outcome = match encode(source_authority, &policy, clock.unix_now()) {
            Ok(body) => match peer.publish(&body).await {
                Ok((status, raw)) => outcome(&policy, status, &raw),
                Err(failure) => Outcome::Failed(failure),
            },
            Err(_) => Outcome::Failed(Failure::Malformed),
        };
        complete &= outcome == Outcome::Accepted;
        let result = match outcome {
            Outcome::Accepted => "accepted",
            Outcome::Held(held) => {
                // Another node may have published a change after this pass read the store.
                // Only a revision that is still current is behind Platform.
                let behind = policies
                    .current()
                    .await
                    .is_some_and(|now| now.contains(&policy));
                match behind {
                    true if policies.raise(&policy.world_id, held).await => "raised",
                    true => "raise_failed",
                    false => "superseded",
                }
            }
            Outcome::Failed(failure) => failure.label(),
        };
        let line = format!(
            "event=character_commands operation=PublishWorldCreationPolicyV1 world_id={} vocation_at_creation={} policy_revision={} result={result}",
            policy.world_id, policy.vocation_at_creation, policy.policy_revision
        );
        if logged.get(&policy.world_id) != Some(&line) {
            (event)(&line);
            logged.insert(policy.world_id, line);
        }
    }
    complete
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "creation_policy_tests.rs"]
mod tests;
