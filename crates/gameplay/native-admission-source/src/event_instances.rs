//! Closed Runtime Status profile for currently active Game raid instances.
use crate::{
    SourceError, TransientCapacity,
    descriptor::Operation,
    http1_mtls,
    runtime_status::{self, Delivery, NotDelivered, RuntimeStatusDescriptor},
};
use serde::{Deserialize, Serialize};

pub(crate) const PATH: &str = "/internal/v1/game-auth/native-event-instances";
pub(crate) const REPORT_BYTES: usize = 24 * 1024;
pub const MAX_INSTANCES: u16 = 32;

#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub world_id: &'a str,
    pub channel_id: &'a str,
    pub node_id: &'a str,
    pub assignment_epoch: u64,
    pub generation: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub readiness_source_revision: String,
    pub reset_epoch: String,
    pub observed_at_ms: String,
    pub active_instances: Vec<Instance>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub event_instance_id: String,
    pub event_definition_id: String,
    pub bundle_digest: String,
    pub fired_at_ms: String,
    pub deadline_ms: String,
}

#[derive(Serialize)]
struct Report<'a> {
    contract_version: u8,
    operation: &'static str,
    world_id: &'a str,
    channel_id: &'a str,
    node_id: &'a str,
    assignment_epoch: String,
    scope_ownership_generation: String,
    #[serde(flatten)]
    snapshot: &'a Snapshot,
}

fn decimal(value: &str) -> Option<u64> {
    value.parse::<u64>().ok().filter(|n| n.to_string() == value)
}

fn encode(scope: Scope<'_>, snapshot: &Snapshot) -> Result<String, SourceError> {
    if snapshot.active_instances.len() > usize::from(MAX_INSTANCES) {
        return Err(SourceError::CapacityExceeded);
    }
    let observed = decimal(&snapshot.observed_at_ms).ok_or(SourceError::InvalidInput)?;
    if !runtime_status::canonical_uuid(scope.world_id, Some(b'7'))
        || !runtime_status::canonical_uuid(scope.channel_id, Some(b'7'))
        || !runtime_status::canonical_uuid(scope.node_id, Some(b'7'))
        || scope.assignment_epoch == 0
        || scope.generation == 0
        || decimal(&snapshot.readiness_source_revision).is_none_or(|n| n == 0)
        || decimal(&snapshot.reset_epoch).is_none_or(|n| n == 0)
        || !snapshot
            .active_instances
            .iter()
            .all(|instance| instance.valid_at(observed))
        || !snapshot
            .active_instances
            .windows(2)
            .all(|pair| pair[0].event_instance_id < pair[1].event_instance_id)
    {
        return Err(SourceError::InvalidInput);
    }
    let body = serde_json::to_string(&Report {
        contract_version: 1,
        operation: "ReportEventInstancesV1",
        world_id: scope.world_id,
        channel_id: scope.channel_id,
        node_id: scope.node_id,
        assignment_epoch: scope.assignment_epoch.to_string(),
        scope_ownership_generation: scope.generation.to_string(),
        snapshot,
    })
    .map_err(|_| SourceError::InvalidInput)?;
    if body.len() > REPORT_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    Ok(body)
}

impl Instance {
    fn valid_at(&self, observed: u64) -> bool {
        runtime_status::canonical_uuid(&self.event_instance_id, Some(b'7'))
            && self.event_definition_id.len() <= 512
            && self
                .event_definition_id
                .split_once(':')
                .is_some_and(|(namespace, key)| !namespace.is_empty() && !key.is_empty())
            && self
                .event_definition_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".:_-/".contains(&b))
            && self.bundle_digest.len() == 64
            && self
                .bundle_digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && decimal(&self.fired_at_ms).is_some_and(|fired| fired <= observed)
            && decimal(&self.deadline_ms).is_some_and(|deadline| observed < deadline)
    }
}

fn acknowledge(status: u16, raw: &[u8]) -> Result<Delivery, NotDelivered> {
    if status == 200 {
        return runtime_status::decode_response(raw).map_err(|_| NotDelivered::InvalidResponse);
    }
    Err(runtime_status::refusal(status, raw))
}

pub async fn deliver(
    descriptor: &RuntimeStatusDescriptor,
    capacity: &TransientCapacity,
    scope: Scope<'_>,
    snapshot: &Snapshot,
) -> Result<Delivery, NotDelivered> {
    let body = encode(scope, snapshot).map_err(|_| NotDelivered::InvalidReport)?;
    let mut permit = capacity
        .try_queue()
        .map_err(|_| NotDelivered::Unavailable)?;
    permit
        .try_activate()
        .map_err(|_| NotDelivered::Unavailable)?;
    let (status, raw) = http1_mtls::exchange_with_status(
        descriptor.producer(),
        Operation::ReportEventInstancesV1,
        &body,
        &mut permit,
    )
    .await
    .map_err(|_| NotDelivered::Unavailable)?;
    acknowledge(status, &raw)
}

#[cfg(test)]
mod tests;
