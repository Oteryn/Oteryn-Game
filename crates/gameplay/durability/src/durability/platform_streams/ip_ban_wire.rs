//! Enforcement v2: the closed IP ban wire of the Platform amendment of 2026-11-29. Part A's
//! encoding, bounds and field order hold except where a type below differs.
use super::enforcement_wire::{
    Ack, COMMAND_BYTES, Code, EnforcementResult, Intent, PAGE_BYTES, ReadRequest, RuntimeEffect,
    State, StreamRequest, encode, hex, parse, positive, required, uuid7, valid_decision,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

pub const CAPABILITY: &str = "oteryn.enforcement.ip-ban.v2";
pub(super) const RESULT_SCHEMA: &str = "oteryn.enforcement_result.v2";
const STREAM_REQUEST: &str = "oteryn.enforcement_command_stream_request.v2";
const READ_REQUEST: &str = "oteryn.enforcement_command_read_request.v2";
const RECONCILE_REQUEST: &str = "oteryn.enforcement_reconcile_request.v2";
const PAGE_ITEMS: usize = 500;

/// One exact host, IPv4-mapped IPv6 folded into IPv4. The literal leaves this type only through
/// [`Self::literal`], for the private projection and the private wire.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceAddress(IpAddr);

impl SourceAddress {
    pub fn of_peer(peer: IpAddr) -> Self {
        Self(peer.to_canonical())
    }
    /// The canonical literal only: every other spelling of an address is refused.
    pub fn parse(literal: &str) -> Option<Self> {
        let address = Self::of_peer(literal.parse().ok()?);
        (address.literal() == literal).then_some(address)
    }
    pub fn literal(self) -> String {
        self.0.to_string()
    }
}
impl std::fmt::Debug for SourceAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SourceAddress(redacted)")
    }
}
impl Serialize for SourceAddress {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}
impl<'de> Deserialize<'de> for SourceAddress {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // The error text must not repeat the literal.
        Self::parse(&String::deserialize(deserializer)?)
            .ok_or_else(|| serde::de::Error::custom("source address"))
    }
}

/// What the current connection proves about its origin.
#[derive(Debug, Clone, Copy, Default)]
pub enum ConnectionSource {
    /// The IP ban profile is off on this node.
    #[default]
    Unchecked,
    /// The profile is on. Without a trusted peer address nothing is admitted.
    Checked(Option<SourceAddress>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum IpBan {
    #[serde(rename = "IP_BAN")]
    IpBan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpBanCommand {
    pub operation_id: String,
    pub sanction_stream_id: String,
    command_version: i64,
    pub intent: Intent,
    profile: IpBan,
    pub decision_revision: i64,
    #[serde(deserialize_with = "required")]
    pub prior_decision_revision: Option<i64>,
    pub policy_revision: i64,
    pub source_address: SourceAddress,
    #[serde(deserialize_with = "required")]
    pub effective_at_ms: Option<i64>,
    #[serde(deserialize_with = "required")]
    pub expires_at_ms: Option<i64>,
    #[serde(deserialize_with = "required")]
    pub reason_code: Option<u16>,
    pub decided_at_ms: i64,
    pub audit_ref: String,
    pub correlation_id: String,
}
impl IpBanCommand {
    fn valid(&self) -> bool {
        [
            &self.operation_id,
            &self.sanction_stream_id,
            &self.audit_ref,
            &self.correlation_id,
        ]
        .into_iter()
        .all(|id| uuid7(id))
            && self.command_version == 2
            && positive(self.policy_revision)
            && positive(self.decided_at_ms)
            && valid_decision(
                self.intent,
                (self.decision_revision, self.prior_decision_revision),
                (self.effective_at_ms, self.expires_at_ms),
                self.reason_code,
            )
    }
    pub fn parse(raw: &[u8]) -> Option<Self> {
        let command: Self = parse(raw, COMMAND_BYTES)?;
        (command.encode()?.as_slice() == raw).then_some(command)
    }
    pub fn encode(&self) -> Option<Vec<u8>> {
        self.valid().then(|| encode(self, COMMAND_BYTES)).flatten()
    }
}

/// A position of the v2 journal, `v2:<epoch>:<position>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamPosition {
    pub epoch: i64,
    pub position: i64,
}
impl StreamPosition {
    pub fn parse(cursor: &str) -> Option<Self> {
        let (epoch, position) = cursor.strip_prefix("v2:")?.split_once(':')?;
        let parsed = Self {
            epoch: epoch.parse().ok().filter(|n| positive(*n))?,
            position: position.parse().ok().filter(|n| positive(*n))?,
        };
        (parsed.cursor() == cursor).then_some(parsed)
    }
    pub fn cursor(self) -> String {
        format!("v2:{}:{}", self.epoch, self.position)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub stream_epoch: i64,
    pub through_position: i64,
    pub complete_through_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpBanPage {
    schema: String,
    pub items: Vec<IpBanCommand>,
    #[serde(deserialize_with = "required")]
    pub next_cursor: Option<String>,
    pub checkpoint: Checkpoint,
}
impl IpBanPage {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        let page: Self = parse(raw, PAGE_BYTES)?;
        let mut operations = BTreeSet::new();
        let mut revisions = BTreeMap::new();
        let next = page_cursor(page.items.len(), page.next_cursor.as_deref())?;
        (page.schema == "oteryn.enforcement_command_stream_page.v2"
            && positive(page.checkpoint.stream_epoch)
            && page.checkpoint.through_position >= 0
            && positive(page.checkpoint.complete_through_ms)
            && next.is_none_or(|next| {
                next.epoch == page.checkpoint.stream_epoch
                    && next.position <= page.checkpoint.through_position
            })
            && page.items.iter().all(|command| {
                command.valid()
                    && operations.insert(&command.operation_id)
                    && revisions
                        .insert(&command.sanction_stream_id, command.decision_revision)
                        .is_none_or(|earlier| earlier <= command.decision_revision)
            })
            && encode(&page, PAGE_BYTES)?.as_slice() == raw)
            .then_some(page)
    }
}

/// `Some(None)` for an empty page. A cursor is served with items and only with items.
fn page_cursor(items: usize, cursor: Option<&str>) -> Option<Option<StreamPosition>> {
    match cursor {
        None => (items == 0).then_some(None),
        Some(cursor) => {
            let position = StreamPosition::parse(cursor)?;
            (1..=PAGE_ITEMS).contains(&items).then_some(Some(position))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpBanReconcileItem {
    pub operation_id: String,
    pub sanction_stream_id: String,
    pub state: String,
    #[serde(deserialize_with = "required")]
    pub receipt_revision: Option<u16>,
    #[serde(deserialize_with = "required")]
    pub result_digest: Option<String>,
    #[serde(deserialize_with = "required")]
    pub recovery_generation: Option<i64>,
}
impl IpBanReconcileItem {
    fn valid(&self) -> bool {
        uuid7(&self.operation_id)
            && uuid7(&self.sanction_stream_id)
            && if self.state == "PENDING" {
                self.receipt_revision.is_none()
                    && self.result_digest.is_none()
                    && self.recovery_generation.is_none()
            } else {
                serde_json::from_value::<State>(serde_json::Value::String(self.state.clone()))
                    .is_ok()
                    && self.receipt_revision.is_some_and(|revision| revision > 0)
                    && self.result_digest.as_deref().is_some_and(hex)
                    && self.recovery_generation.is_some_and(positive)
            }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpBanReconcilePage {
    schema: String,
    pub items: Vec<IpBanReconcileItem>,
    #[serde(deserialize_with = "required")]
    pub next_cursor: Option<String>,
}
impl IpBanReconcilePage {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        let page: Self = parse(raw, PAGE_BYTES)?;
        let mut operations = BTreeSet::new();
        page_cursor(page.items.len(), page.next_cursor.as_deref())?;
        (page.schema == "oteryn.enforcement_reconcile_page.v2"
            && page
                .items
                .iter()
                .all(|item| item.valid() && operations.insert(&item.operation_id))
            && encode(&page, PAGE_BYTES)?.as_slice() == raw)
            .then_some(page)
    }
}

fn page_request(schema: &str, after: Option<String>) -> Option<Vec<u8>> {
    if let Some(after) = &after {
        StreamPosition::parse(after)?;
    }
    let request = StreamRequest {
        schema: schema.into(),
        after,
        limit: 200,
    };
    encode(&request, 256)
}
pub fn stream_request(after: Option<String>) -> Option<Vec<u8>> {
    page_request(STREAM_REQUEST, after)
}
pub fn reconcile_request(after: Option<String>) -> Option<Vec<u8>> {
    page_request(RECONCILE_REQUEST, after)
}
pub fn read_request(operation: &str) -> Option<Vec<u8>> {
    let request = ReadRequest {
        schema: READ_REQUEST.into(),
        operation_id: operation.into(),
    };
    uuid7(operation).then(|| encode(&request, 256)).flatten()
}
pub fn acknowledged(raw: &[u8]) -> bool {
    parse::<Ack>(raw, 128).is_some_and(|ack| {
        ack.schema == "oteryn.enforcement_result_ack.v2"
            && ack.result == "accepted"
            && encode(&ack, 128).as_deref() == Some(raw)
    })
}

/// Part A's result fields and order. The profile acts on admission alone, so a result never
/// claims a live effect and only an expiry waits.
fn result_valid(result: &EnforcementResult) -> bool {
    result.schema == RESULT_SCHEMA
        && result.capability_revision == CAPABILITY
        && result.valid_facts()
        && match result.state {
            State::Applied | State::Replaced => {
                result.runtime_effect == RuntimeEffect::OnNextAdmission
            }
            State::AcceptedPending => {
                result.result_code == Code::PendingExpiry
                    && result.runtime_effect == RuntimeEffect::None
            }
            State::Revoked | State::Expired => result.runtime_effect == RuntimeEffect::None,
            State::Rejected => !matches!(
                result.result_code,
                Code::TargetNotApplicable | Code::TargetMismatch | Code::LifecycleConflict
            ),
        }
}
pub fn encode_result(result: &EnforcementResult) -> Option<Vec<u8>> {
    result_valid(result).then(|| encode(result, 1024)).flatten()
}
pub fn parse_result(raw: &[u8]) -> Option<EnforcementResult> {
    let result: EnforcementResult = parse(raw, 1024)?;
    (encode_result(&result)?.as_slice() == raw).then_some(result)
}
