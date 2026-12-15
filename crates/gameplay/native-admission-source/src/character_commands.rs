//! Character command consumer transport (`oteryn-game-character-authority-commands-v1`
//! §3, §4, §8).
//!
//! Game lists the PENDING Platform command intents, reads each one over its own
//! purpose-bound mTLS identity, decides it in the Character Authority and
//! publishes the stored receipt. The consumer runs only when
//! `[platform.character_commands]` is configured, and it is not configured by
//! default (§14 step 4). Logs carry the wire operation, the command, the
//! result code and timings only, never an `AccountId`, a name or a list.

use super::{
    SourceError, TransientCapacity,
    descriptor::{Operation, ProducerDescriptor},
    http1_mtls,
    runtime_status::{ReportClock, canonical_uuid, purpose_descriptor},
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    future::Future,
    time::Duration,
};

/// Compiled namespace of the command descriptor; never a configured source
/// authority, so no other purpose's descriptor matches it.
pub const PURPOSE: &str = "OTERYN_GAME_CHARACTER_COMMANDS";
/// The only issuer Game accepts intents from (§3), sent on every read.
pub const ISSUER_AUTHORITY: &str = "OTERYN_PLATFORM_CHARACTER_AUTHORITY";
/// The v1 creation command; closure commands below use the configured v2 producer.
pub const CREATE_COMMAND: &str = "CreateCharacter";
/// PLAT3 v2 closure commands, routed to the configured durable producer.
pub const CLOSE_ACCOUNT_COMMAND: &str = "CloseAccount";
pub const RESOLVE_ACCOUNT_CLOSURE_COMMAND: &str = "ResolveAccountClosure";

/// The v2 service commands whose fresh execution is currently activated.
#[must_use]
pub fn character_service_command_enabled(command: &str) -> bool {
    // Portal rename has no trusted ADM5 purchase binding in this profile.
    // Retained receipts replay before this fresh-execution gate.
    matches!(
        command,
        "CancelCharacterDeletion" | "ScheduleCharacterDeletion"
    )
}

#[must_use]
pub fn account_deletion_command(command: &str) -> bool {
    matches!(
        command,
        CLOSE_ACCOUNT_COMMAND | RESOLVE_ACCOUNT_CLOSURE_COMMAND
    )
}
pub const PENDING_PATH: &str = "/internal/v1/game-auth/character-commands/pending";
pub const READ_PATH: &str = "/internal/v1/game-auth/character-commands/read";
pub const RECEIPT_PATH: &str = "/internal/v1/game-auth/character-commands/receipt";
/// `CHARCMD-PENDING-PAGE`.
pub const MAX_ENTRIES: usize = 32;
/// `CHARCMD-LIST-REQUEST-BYTES`.
pub const LIST_REQUEST_BYTES: usize = 512;
/// `CHARCMD-READ-REQUEST-BYTES`.
pub const READ_REQUEST_BYTES: usize = 512;
/// `CHARCMD-RECEIPT-REQUEST-BYTES`.
pub const RECEIPT_REQUEST_BYTES: usize = 1024;
/// `CHARCMD-LIST-RESPONSE-BYTES`.
pub const LIST_RESPONSE_BYTES: usize = 8192;
/// `CHARCMD-INTENT-BYTES`.
pub const INTENT_RESPONSE_BYTES: usize = 4096;
/// `CHARCMD-RECEIPT-RESPONSE-BYTES`.
pub const RECEIPT_RESPONSE_BYTES: usize = 256;
/// List cadence while enabled (§3).
pub const POLL: Duration = Duration::from_secs(1);
/// Longest backoff on `429` or `503` (§3).
pub const MAX_BACKOFF: Duration = Duration::from_secs(10);
/// A rescan starts after this many consecutive full pages (§4.1) ...
pub const RESCAN_FULL_PAGES: u32 = 8;
/// ... or this long after the previous one, whichever comes first.
pub const RESCAN_PERIOD: Duration = Duration::from_secs(30);
/// Operator alarm thresholds of one rescan (§4.1).
pub const RESCAN_LISTED_ALARM: usize = 192;
pub const RESCAN_UNSEEN_ALARM: usize = 16;
/// Bound of the local known-key set: twice `CHARCMD-PENDING-BACKLOG` (256).
pub const KNOWN_KEYS: usize = 512;
/// A settled key is listed again only after this long, so an intent that a
/// restore reopened (§5.4) is republished without a busy loop.
pub const SETTLED_RECHECK: Duration = Duration::from_secs(60);

/// The response bound of a character-command operation, `None` for others.
pub(super) const fn response_bytes(operation: Operation) -> Option<usize> {
    match operation {
        Operation::ListPendingCharacterCommandsV1 => Some(LIST_RESPONSE_BYTES),
        Operation::ReadCharacterCommandIntentV1 => Some(INTENT_RESPONSE_BYTES),
        Operation::ReadAccountClosureLifecycleV1 => Some(2048),
        Operation::PublishWorldTransferRecoveryEvidenceV1 => {
            Some(crate::transfer_placement::RECOVERY_ACK_BYTES)
        }
        Operation::PublishCharacterCommandReceiptV1
        | Operation::PublishAccountClosureCommandReceiptV2
        | Operation::PublishAccountClosureV1
        | Operation::PublishAccountClosureWatermarkV1 => Some(RECEIPT_RESPONSE_BYTES),
        _ => None,
    }
}

/// The §4.1 continuation key: `source_revision` as uint64, then `operation_id`
/// as bytes (canonical lowercase hex orders as its bytes).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub source_revision: u64,
    pub operation_id: String,
}

/// One PENDING entry of a list response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEntry {
    pub command: String,
    pub key: Key,
}

#[must_use]
pub fn source_authority_valid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
}

/// A `command` string: 1..64 bytes of ASCII letters, digits and `_` (§4.3).
#[must_use]
pub fn command_valid(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A canonical non-zero decimal uint64 string (§4).
#[must_use]
pub fn counter(value: &str) -> Option<u64> {
    let b = value.as_bytes();
    if b.is_empty() || b.len() > 20 || b[0] == b'0' || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    value.parse().ok()
}

/// A canonical lowercase non-nil UUIDv7 string (§4).
#[must_use]
pub fn uuid_v7(value: &str) -> bool {
    canonical_uuid(value, Some(b'7'))
}

/// The §4 body rules every decoder applies before parsing: raw UTF-8 without
/// string escapes, control bytes or insignificant whitespace (no wire value
/// holds a space).
fn plain(raw: &[u8]) -> bool {
    raw.iter().all(|&b| b > 0x20 && b != b'\\')
}

#[derive(Serialize)]
struct ListWire<'a> {
    contract_version: u8,
    operation: &'static str,
    source_authority: &'a str,
    after_source_revision: String,
    after_operation_id: &'a str,
    max_entries: usize,
}

const NIL_UUID: &str = "00000000-0000-0000-0000-000000000000";

/// Exact §4.1 request; `None` starts at `("0", nil)`.
pub fn encode_list(source_authority: &str, after: Option<&Key>) -> Result<String, SourceError> {
    if !source_authority_valid(source_authority) {
        return Err(SourceError::InvalidInput);
    }
    let (revision, operation) = match after {
        None => (0, NIL_UUID),
        Some(key) if key.source_revision != 0 && uuid_v7(&key.operation_id) => {
            (key.source_revision, key.operation_id.as_str())
        }
        Some(_) => return Err(SourceError::InvalidInput),
    };
    let body = serde_json::to_string(&ListWire {
        contract_version: 1,
        operation: "ListPendingCharacterCommandsV1",
        source_authority,
        after_source_revision: revision.to_string(),
        after_operation_id: operation,
        max_entries: MAX_ENTRIES,
    })
    .map_err(|_| SourceError::InvalidInput)?;
    if body.len() > LIST_REQUEST_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    Ok(body)
}

#[derive(Serialize)]
struct ReadWire<'a> {
    contract_version: u8,
    operation: &'static str,
    source_authority: &'a str,
    issuer_authority: &'static str,
    command: &'a str,
    operation_id: &'a str,
}

/// Exact §4.2 request.
pub fn encode_read(
    source_authority: &str,
    command: &str,
    operation_id: &str,
) -> Result<String, SourceError> {
    if !source_authority_valid(source_authority)
        || !command_valid(command)
        || !uuid_v7(operation_id)
    {
        return Err(SourceError::InvalidInput);
    }
    let body = serde_json::to_string(&ReadWire {
        contract_version: 1,
        operation: "ReadCharacterCommandIntentV1",
        source_authority,
        issuer_authority: ISSUER_AUTHORITY,
        command,
        operation_id,
    })
    .map_err(|_| SourceError::InvalidInput)?;
    if body.len() > READ_REQUEST_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    Ok(body)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingWire {
    contract_version: u8,
    pending: Vec<EntryWire>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryWire {
    command: String,
    operation_id: String,
    source_revision: String,
}

/// Exact §4.1 response: at most 32 entries strictly above `after`, ascending
/// by key, with unique `operation_id`s. Anything else is malformed.
pub fn decode_pending(raw: &[u8], after: Option<&Key>) -> Result<Vec<PendingEntry>, SourceError> {
    if raw.len() > LIST_RESPONSE_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    if !plain(raw) {
        return Err(SourceError::InvalidInput);
    }
    let wire: PendingWire = serde_json::from_slice(raw).map_err(|_| SourceError::InvalidInput)?;
    if wire.contract_version != 1 || wire.pending.len() > MAX_ENTRIES {
        return Err(SourceError::InvalidInput);
    }
    let mut operations = BTreeSet::new();
    let mut previous = after.cloned();
    let mut entries = Vec::with_capacity(wire.pending.len());
    for entry in wire.pending {
        let source_revision = counter(&entry.source_revision).ok_or(SourceError::InvalidInput)?;
        if !command_valid(&entry.command) || !uuid_v7(&entry.operation_id) {
            return Err(SourceError::InvalidInput);
        }
        let key = Key {
            source_revision,
            operation_id: entry.operation_id,
        };
        if previous.as_ref().is_some_and(|previous| key <= *previous)
            || !operations.insert(key.operation_id.clone())
        {
            return Err(SourceError::InvalidInput);
        }
        previous = Some(key.clone());
        entries.push(PendingEntry {
            command: entry.command,
            key,
        });
    }
    Ok(entries)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptedWire {
    contract_version: u8,
    result: String,
}

/// Exact §4.3 success body `{"contract_version":1,"result":"accepted"}`.
pub fn decode_receipt_response(raw: &[u8]) -> Result<(), SourceError> {
    if raw.len() > RECEIPT_RESPONSE_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    if !plain(raw) {
        return Err(SourceError::InvalidInput);
    }
    match serde_json::from_slice::<AcceptedWire>(raw) {
        Ok(AcceptedWire {
            contract_version: 1,
            result,
        }) if result == "accepted" => Ok(()),
        _ => Err(SourceError::InvalidInput),
    }
}

/// Why an exchange gave no `200` body. Failures are empty bodies (§4.3); a
/// failure status with a body is an invalid response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// `400`.
    Malformed,
    /// `401`.
    Unauthenticated,
    /// `404`.
    NotFound,
    /// `409`.
    Conflict,
    /// `429`.
    RateLimited,
    /// A response outside the contract.
    InvalidResponse,
    /// A `200` body over the operation's bound.
    Oversized,
    /// `503`, any other status or transport failure.
    Unavailable,
}

impl Failure {
    /// `429` and `503` back the consumer off (§3).
    #[must_use]
    pub const fn backs_off(self) -> bool {
        matches!(self, Self::RateLimited | Self::Unavailable)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Unauthenticated => "unauthenticated",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::RateLimited => "rate_limited",
            Self::InvalidResponse => "invalid_response",
            Self::Oversized => "oversized",
            Self::Unavailable => "unavailable",
        }
    }
}

#[must_use]
pub fn classify(status: u16, raw: &[u8]) -> Failure {
    let class = match status {
        400 => Failure::Malformed,
        401 => Failure::Unauthenticated,
        404 => Failure::NotFound,
        409 => Failure::Conflict,
        429 => Failure::RateLimited,
        _ => return Failure::Unavailable,
    };
    if raw.is_empty() {
        class
    } else {
        Failure::InvalidResponse
    }
}

/// Character-command client identity (§3): its own certificate and key, never
/// those of the evidence, runtime-status or projection purposes.
#[derive(Clone)]
pub struct CommandDescriptor(ProducerDescriptor);

impl CommandDescriptor {
    pub fn producer(&self) -> &ProducerDescriptor {
        &self.0
    }

    /// `other_purposes` are the certificate chains of every other Platform
    /// identity this host holds; none may share the command public key.
    pub fn new(
        connect_endpoint: (String, u16),
        peer_name: String,
        roots: Vec<CertificateDer<'static>>,
        client_chain: Vec<CertificateDer<'static>>,
        client_key: PrivateKeyDer<'static>,
        other_purposes: &[&[CertificateDer<'static>]],
    ) -> Result<Self, SourceError> {
        purpose_descriptor(
            PURPOSE,
            connect_endpoint,
            peer_name,
            roots,
            client_chain,
            client_key,
            other_purposes,
        )
        .map(Self)
    }
}

/// Where exchanges go: Platform over mTLS, or a test source.
pub trait CommandSource: Send {
    /// The `200` body, or why there is none.
    fn exchange(
        &mut self,
        operation: Operation,
        body: &str,
    ) -> impl Future<Output = Result<Vec<u8>, Failure>> + Send;
}

/// The production source: one exchange at a time on its own capacity.
pub struct MtlsSource {
    descriptor: CommandDescriptor,
    capacity: TransientCapacity,
}

impl MtlsSource {
    #[must_use]
    pub const fn new(descriptor: CommandDescriptor) -> Self {
        Self {
            descriptor,
            capacity: TransientCapacity::new(),
        }
    }
}

impl CommandSource for MtlsSource {
    async fn exchange(&mut self, operation: Operation, body: &str) -> Result<Vec<u8>, Failure> {
        let mut permit = self
            .capacity
            .try_queue()
            .map_err(|_| Failure::Unavailable)?;
        permit.try_activate().map_err(|_| Failure::Unavailable)?;
        let (status, raw) =
            http1_mtls::exchange_with_status(&self.descriptor.0, operation, body, &mut permit)
                .await
                .map_err(|error| match error {
                    SourceError::OversizedOk => Failure::Oversized,
                    _ => Failure::Unavailable,
                })?;
        if status == 200 {
            Ok(raw)
        } else {
            Err(classify(status, &raw))
        }
    }
}

/// What the Character Authority decides from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input<'a> {
    /// The exact intent bytes of a `200` read.
    Intent(&'a [u8]),
    /// The read answered `409`: Platform holds this operation for another command.
    ReadConflict,
    /// A command this consumer does not decide; it is not read.
    Unsupported,
    /// The read answered `200` with a body over the intent bound (§3): not the
    /// §4.2 wire, so the intent is invalid.
    Oversized,
}

/// The Character Authority's answer for one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Publish these stored receipt bytes.
    Publish {
        receipt: Vec<u8>,
        result_code: String,
    },
    /// A stored receipt holds this operation with another binding: nothing is
    /// written or published, and the operator is alarmed (§5.2).
    Conflict,
    /// A dependency was unavailable: nothing was stored; retry later (§6).
    Transient,
}

/// Result of checking the current immutable create receipt immediately before an offer.
pub enum CreateSendability {
    Ready(String),
    StoppedOrMissing,
    Invalid,
}

pub struct RetainedCreateKey {
    pub scan_key: i64,
    pub operation_id: String,
}

pub struct RetainedCreatePage {
    pub through: i64,
    pub keys: Vec<RetainedCreateKey>,
}

pub trait RetainedCreateScan: Send {
    fn sendable_create(
        &mut self,
        operation_id: &str,
    ) -> impl Future<Output = Result<CreateSendability, SourceError>> + Send;

    fn stop_retained_create_receipt(
        &mut self,
        operation_id: &str,
    ) -> impl Future<Output = Result<(), SourceError>> + Send;

    fn scan_retained_creates(
        &mut self,
        after: i64,
        through: Option<i64>,
    ) -> impl Future<Output = Result<RetainedCreatePage, SourceError>> + Send;
}

/// The Character Authority side of the consumer.
pub trait Decider: Send {
    /// Reconcile the original World transfer without calling a mutation path.
    fn reconcile_paid_world_transfer_receipt(
        &mut self,
        _key: &Key,
        _input: Input<'_>,
        _recover: bool,
    ) -> impl Future<Output = crate::transfer_placement::WorldTransferReceiptEvidence> + Send {
        async { crate::transfer_placement::WorldTransferReceiptEvidence::ReadFailed }
    }

    fn sendable_create(
        &mut self,
        _operation_id: &str,
    ) -> impl Future<Output = Result<CreateSendability, SourceError>> + Send {
        async { Err(SourceError::Unavailable) }
    }

    fn stop_retained_create_receipt(
        &mut self,
        _operation_id: &str,
    ) -> impl Future<Output = Result<(), SourceError>> + Send {
        async { Err(SourceError::Unavailable) }
    }

    /// Report success only after the exact receipt is durably stopped.
    fn stop_services_receipt(
        &mut self,
        _operation: &str,
        _receipt: &[u8],
    ) -> impl Future<Output = Result<(), SourceError>> + Send {
        async { Err(SourceError::Unavailable) }
    }

    /// V2 has a separate decision entry: no downgrade through a v1 writer.
    fn decide_services(
        &mut self,
        _command: &str,
        _operation_id: &str,
        _source_revision: u64,
        _input: Input<'_>,
    ) -> impl Future<Output = Decision> + Send {
        async { Decision::Transient }
    }
    /// Capture Game's trusted time before starting a pass from the first service key.
    fn deletion_scan_time(&mut self) -> impl Future<Output = Option<i64>> + Send {
        async { None }
    }

    fn maintain_services(
        &mut self,
        _scanned_at: i64,
        _pending_cancels: &[PendingDeletionCancel],
    ) -> impl Future<Output = ()> + Send {
        async {}
    }

    fn begin_closure_lifecycle_read(
        &mut self,
        _request: &super::account_closure::LifecycleRequest,
    ) -> impl Future<Output = ()> + Send {
        async {}
    }

    fn quarantine_closure_publication(
        &mut self,
        _publication: &super::account_closure::Publication,
    ) -> impl Future<Output = ()> + Send {
        async {}
    }

    fn lifecycle_recovery_generation(&self) -> Option<u64> {
        None
    }
    fn observe_closure_lifecycle(
        &mut self,
        _request: &super::account_closure::LifecycleRequest,
        _raw: &[u8],
    ) -> impl Future<Output = ()> + Send {
        async {}
    }

    fn next_closure_publication(
        &mut self,
    ) -> impl Future<Output = Option<super::account_closure::Publication>> + Send {
        async { None }
    }
    fn acknowledge_closure_publication(
        &mut self,
        _publication: &super::account_closure::Publication,
    ) -> impl Future<Output = ()> + Send {
        async {}
    }
    fn acknowledge_receipt(
        &mut self,
        _command: &str,
        _operation: &str,
    ) -> impl Future<Output = ()> + Send {
        async {}
    }

    fn decide(
        &mut self,
        command: &str,
        operation_id: &str,
        input: Input<'_>,
    ) -> impl Future<Output = Decision> + Send;
}

#[derive(Debug, Clone)]
struct Known {
    not_before: Duration,
    attempt: u32,
    stopped: bool,
    unresolved_cancel: Option<UnresolvedCancel>,
}

#[derive(Debug, Clone)]
enum UnresolvedCancel {
    Unreadable,
    Intent(PendingDeletionCancel),
}

/// A listed cancel for which Game has no definitive decision yet.
#[derive(Debug, Clone)]
pub struct PendingDeletionCancel {
    pub account_id: String,
    pub character_id: String,
    pub deletion_operation_id: String,
    pub expected_character_revision: String,
    pub issued_at: u64,
    pub expires_at: u64,
}

impl PendingDeletionCancel {
    fn from_intent(raw: &[u8], key: &Key) -> Option<Self> {
        let intent = super::character_services_v2::CharacterCommandIntentV2::decode(raw).ok()?;
        let text = |name| intent.field(name)?.as_str();
        if text("command")? != "CancelCharacterDeletion"
            || text("operation_id")? != key.operation_id
            || text("source_revision")?.parse::<u64>().ok()? != key.source_revision
        {
            return None;
        }
        Some(Self {
            account_id: text("account_id")?.into(),
            character_id: text("character_id")?.into(),
            deletion_operation_id: text("deletion_operation_id")?.into(),
            expected_character_revision: text("expected_character_revision")?.into(),
            issued_at: text("issued_at_source")?.parse().ok()?,
            expires_at: text("expires_at_source")?.parse().ok()?,
        })
    }
}

struct DeletionScan {
    started_at: i64,
    visited: usize,
    pending: Vec<PendingDeletionCancel>,
}

impl DeletionScan {
    fn record_page(&mut self, entries: &[PendingEntry], cursor: &Cursor) -> bool {
        self.visited += entries.len();
        // Stay within the cursor's bound even if the source exceeds its backlog contract.
        if self.visited > KNOWN_KEYS {
            return false;
        }
        for entry in entries
            .iter()
            .filter(|entry| entry.command == "CancelCharacterDeletion")
        {
            let Some(known) = cursor.known.get(&entry.key) else {
                // A cache eviction must not turn an unresolved cancel into proof of absence.
                return false;
            };
            match known.unresolved_cancel.as_ref() {
                Some(UnresolvedCancel::Unreadable) => return false,
                Some(UnresolvedCancel::Intent(intent)) => self.pending.push(intent.clone()),
                None => {}
            }
        }
        true
    }
}

#[derive(Debug, Clone)]
struct Rescan {
    target: Key,
    listed: usize,
    unseen: usize,
    alarmed: bool,
}

/// How one key ended for now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settle {
    /// Decided and published, or stopped with an alarm.
    Done,
    /// Receipt refused (`404`/`409`): not republished while it stays listed (§4.3).
    Stopped,
    /// Transient: retry on the key's own backoff.
    Retry,
}

/// The §4.1 paging and rescan state, with the known-key set that keeps a
/// rescan list-only for keys already decided or on their own backoff.
#[derive(Debug, Clone, Default)]
pub struct Cursor {
    after: Option<Key>,
    full_pages: u32,
    last_rescan: Duration,
    rescan: Option<Rescan>,
    known: BTreeMap<Key, Known>,
    /// Keys listed since the last pass started at `("0", nil)`; `None` once it
    /// overflowed, which only skips pruning for that pass.
    listed: Option<BTreeSet<Key>>,
}

impl Cursor {
    #[must_use]
    pub fn new(now: Duration) -> Self {
        Self {
            last_rescan: now,
            listed: Some(BTreeSet::new()),
            ..Self::default()
        }
    }

    /// The continuation key of the next list request, starting a rescan when
    /// one is due.
    pub fn next_request(&mut self, now: Duration) -> Option<Key> {
        if self.rescan.is_none() {
            match &self.after {
                // A pass from the start lists every key: it is a rescan.
                None => {
                    self.last_rescan = now;
                    self.full_pages = 0;
                    self.listed = Some(BTreeSet::new());
                }
                Some(reached)
                    if self.full_pages >= RESCAN_FULL_PAGES
                        || now.saturating_sub(self.last_rescan) >= RESCAN_PERIOD =>
                {
                    self.rescan = Some(Rescan {
                        target: reached.clone(),
                        listed: 0,
                        unseen: 0,
                        alarmed: false,
                    });
                    self.after = None;
                    self.full_pages = 0;
                    self.last_rescan = now;
                }
                Some(_) => {}
            }
        }
        self.after.clone()
    }

    #[must_use]
    pub fn rescanning(&self) -> bool {
        self.rescan.is_some()
    }

    /// Count a listed page against the rescan alarm thresholds, before any of
    /// its keys is processed. True once when a threshold is first exceeded.
    pub fn observe(&mut self, entries: &[PendingEntry]) -> bool {
        let Some(rescan) = &mut self.rescan else {
            return false;
        };
        rescan.listed = rescan.listed.saturating_add(entries.len());
        rescan.unseen = rescan.unseen.saturating_add(
            entries
                .iter()
                .filter(|e| e.key <= rescan.target && !self.known.contains_key(&e.key))
                .count(),
        );
        let exceeded = rescan.listed > RESCAN_LISTED_ALARM || rescan.unseen > RESCAN_UNSEEN_ALARM;
        let alarm = exceeded && !rescan.alarmed;
        rescan.alarmed |= exceeded;
        alarm
    }

    /// Whether a listed key is processed now: unknown, or its backoff passed.
    #[must_use]
    pub fn due(&self, key: &Key, now: Duration) -> bool {
        self.known.get(key).is_none_or(|k| now >= k.not_before)
    }

    /// Record how a processed key ended.
    pub fn settle(&mut self, key: Key, settle: Settle, now: Duration) {
        self.settle_with_cancel(key, settle, now, None);
    }

    fn settle_with_cancel(
        &mut self,
        key: Key,
        settle: Settle,
        now: Duration,
        unresolved_cancel: Option<UnresolvedCancel>,
    ) {
        let attempt = match settle {
            Settle::Done | Settle::Stopped => 0,
            Settle::Retry => self.known.get(&key).map_or(0, |k| k.attempt) + 1,
        };
        let delay = match settle {
            Settle::Done => SETTLED_RECHECK,
            Settle::Stopped => Duration::MAX,
            Settle::Retry => POLL.saturating_mul(1 << attempt.min(4)).min(MAX_BACKOFF),
        };
        if !self.known.contains_key(&key) && self.known.len() >= KNOWN_KEYS {
            // A stopped key must stay suppressed until a pass omits it, so the
            // bound evicts any other key first.
            let evict = self
                .known
                .iter()
                .find(|(_, k)| !k.stopped)
                .or_else(|| self.known.first_key_value())
                .map(|(k, _)| k.clone());
            if let Some(evict) = evict {
                self.known.remove(&evict);
            }
        }
        self.known.insert(
            key,
            Known {
                not_before: now.saturating_add(delay),
                attempt,
                stopped: settle == Settle::Stopped,
                unresolved_cancel,
            },
        );
    }

    /// Advance past a page whose keys were all processed or skipped. A short
    /// page ends the pass: the next request starts at `("0", nil)` and keys
    /// no longer listed leave the known set.
    pub fn advance(&mut self, entries: &[PendingEntry]) {
        if let Some(listed) = &mut self.listed {
            listed.extend(entries.iter().map(|e| e.key.clone()));
            if listed.len() > KNOWN_KEYS {
                self.listed = None;
            }
        }
        let last = entries.last().map(|e| e.key.clone());
        let full = entries.len() >= MAX_ENTRIES;
        if let Some(rescan) = &self.rescan
            && (!full || last.as_ref().is_some_and(|last| *last >= rescan.target))
        {
            self.rescan = None;
        }
        if full {
            self.after = last;
            self.full_pages = self.full_pages.saturating_add(1);
        } else {
            self.after = None;
            self.full_pages = 0;
            if let Some(listed) = self.listed.take() {
                self.known.retain(|key, _| listed.contains(key));
            }
        }
    }
}

/// The consumer loop (§4.1): list, read, decide, publish, one exchange at a time.
#[path = "character_services_consumer.rs"]
mod services;
pub struct Consumer<C, S, D> {
    services_enabled: bool,
    services_wire: bool,
    world_transfer_receipts_enabled: bool,
    world_transfer_recovery_enabled: bool,
    other_cursor: Cursor,
    clock: C,
    source: S,
    decider: D,
    source_authority: String,
    event: fn(&str),
    cursor: Cursor,
    deletion_scan: Option<DeletionScan>,
}

/// Outcome of one key's exchanges.
enum Step {
    Settled(Settle),
    PendingCancel(UnresolvedCancel),
    /// A `429` or `503`: stop this page and back off.
    Throttled,
}

impl<C: ReportClock, S: CommandSource, D: Decider> Consumer<C, S, D> {
    pub fn new(clock: C, source: S, decider: D, source_authority: String, event: fn(&str)) -> Self {
        let cursor = Cursor::new(clock.elapsed());
        Self {
            services_enabled: false,
            services_wire: false,
            world_transfer_receipts_enabled: false,
            world_transfer_recovery_enabled: false,
            other_cursor: cursor.clone(),
            clock,
            source,
            decider,
            source_authority,
            event,
            cursor,
            deletion_scan: None,
        }
    }

    /// Runs until the source authority is outside the contract grammar.
    pub async fn run(mut self) {
        let mut backoff = [POLL; 2];
        let mut due = [self.clock.elapsed(); 2];
        loop {
            self.next_wire();
            let wire = usize::from(self.services_wire);
            let now = self.clock.elapsed();
            if self.services_enabled && now < due[wire] {
                let next = due[0].min(due[1]);
                if now < next {
                    self.clock.sleep(next.saturating_sub(now)).await;
                }
                continue;
            }
            // A finalization sweep is bounded, so let it reach the tail
            // without restarting at the ordinary cursor's rescan threshold.
            let after = if self.services_wire && self.deletion_scan.is_some() {
                self.cursor.after.clone()
            } else {
                self.cursor.next_request(self.clock.elapsed())
            };
            if self.services_wire && after.is_none() {
                self.deletion_scan =
                    self.decider
                        .deletion_scan_time()
                        .await
                        .map(|started_at| DeletionScan {
                            started_at,
                            visited: 0,
                            pending: Vec::new(),
                        });
            }
            let Ok(body) = self.list_body(after.as_ref()) else {
                (self.event)("event=character_commands state=refused reason=request");
                return;
            };
            let started = self.clock.elapsed();
            let page = self
                .source
                .exchange(self.list_operation(), &body)
                .await
                .and_then(|raw| {
                    self.pending_page(&raw, after.as_ref())
                        .map_err(|_| Failure::InvalidResponse)
                });
            let entries = match page {
                Ok(entries) => entries,
                Err(failure) => {
                    self.log(
                        "ListPendingCharacterCommandsV1",
                        None,
                        failure.label(),
                        started,
                    );
                    backoff[wire] = if failure.backs_off() {
                        backoff[wire].saturating_mul(2).clamp(POLL, MAX_BACKOFF)
                    } else {
                        POLL
                    };
                    if self.services_enabled {
                        due[wire] = self.clock.elapsed().saturating_add(backoff[wire]);
                    } else {
                        self.clock.sleep(backoff[wire]).await;
                    }
                    continue;
                }
            };
            if self.cursor.observe(&entries) {
                (self.event)("event=character_commands alarm=rescan_backlog");
            }
            let mut throttled = false;
            for entry in &entries {
                if !self.cursor.due(&entry.key, self.clock.elapsed()) {
                    continue;
                }
                match self.process(entry).await {
                    Step::Settled(settle) => {
                        self.cursor
                            .settle(entry.key.clone(), settle, self.clock.elapsed());
                    }
                    Step::PendingCancel(cancel) => self.cursor.settle_with_cancel(
                        entry.key.clone(),
                        Settle::Retry,
                        self.clock.elapsed(),
                        Some(cancel),
                    ),
                    Step::Throttled => {
                        throttled = true;
                        break;
                    }
                }
            }
            if throttled {
                backoff[wire] = backoff[wire].saturating_mul(2).clamp(POLL, MAX_BACKOFF);
                if self.services_enabled {
                    due[wire] = self.clock.elapsed().saturating_add(backoff[wire]);
                } else {
                    self.clock.sleep(backoff[wire]).await;
                }
                continue;
            }
            backoff[wire] = POLL;
            let short = entries.len() < MAX_ENTRIES;
            if self.services_wire
                && let Some(scan) = self.deletion_scan.as_mut()
            {
                if !scan.record_page(&entries, &self.cursor) {
                    self.deletion_scan = None;
                } else if short {
                    // A full sweep can only authorize schedules already due
                    // when its first page was requested. Later deadlines get
                    // their own sweep over all pending keys.
                    self.decider
                        .maintain_services(scan.started_at, &scan.pending)
                        .await;
                    self.deletion_scan = None;
                }
            }
            self.cursor.advance(&entries);
            if self.services_enabled {
                due[wire] =
                    self.clock
                        .elapsed()
                        .saturating_add(if short { POLL } else { Duration::ZERO });
            } else if short {
                self.clock.sleep(POLL).await;
            }
        }
    }

    fn log(&self, operation: &str, command: Option<&str>, result: &str, started: Duration) {
        let operation = match (self.services_wire, operation) {
            (true, "ListPendingCharacterCommandsV1") => "ListPendingCharacterCommandsV2",
            (true, "ReadCharacterCommandIntentV1") => "ReadCharacterCommandIntentV2",
            (true, "PublishCharacterCommandReceiptV1") => "PublishCharacterCommandReceiptV2",
            _ => operation,
        };
        let elapsed = self.clock.elapsed().saturating_sub(started).as_millis();
        (self.event)(&format!(
            "event=character_commands operation={operation} command={} result={result} elapsed_ms={elapsed}",
            command.unwrap_or("-"),
        ));
    }

    async fn process(&mut self, entry: &PendingEntry) -> Step {
        let command = entry.command.as_str();
        let operation_id = entry.key.operation_id.as_str();
        let started = self.clock.elapsed();
        let world_transfer = command == crate::transfer_placement::WORLD_TRANSFER_COMMAND;
        let cancel = self.services_wire && command == "CancelCharacterDeletion";
        if world_transfer && (!self.services_wire || !self.world_transfer_receipts_enabled) {
            self.log("decide", Some(command), "not_issued", started);
            return Step::Settled(Settle::Done);
        }
        let intent;
        let input = if self.services_wire
            || matches!(command, CREATE_COMMAND | "TransferCharacterOwnership")
            || account_deletion_command(command)
        {
            let Ok(body) = self.read_body(command, operation_id) else {
                return Step::Settled(Settle::Done);
            };
            match self.source.exchange(self.read_operation(), &body).await {
                Ok(raw) => {
                    intent = raw;
                    Input::Intent(&intent)
                }
                Err(Failure::Conflict) => Input::ReadConflict,
                Err(Failure::Oversized) => Input::Oversized,
                Err(failure) => {
                    let alarm = if failure == Failure::NotFound {
                        "not_found alarm=intent_missing"
                    } else {
                        failure.label()
                    };
                    self.log(
                        "ReadCharacterCommandIntentV1",
                        Some(command),
                        alarm,
                        started,
                    );
                    return match failure {
                        f if f.backs_off() => Step::Throttled,
                        _ if cancel => Step::PendingCancel(UnresolvedCancel::Unreadable),
                        Failure::NotFound => Step::Settled(Settle::Done),
                        _ => Step::Settled(Settle::Retry),
                    };
                }
            }
        } else {
            Input::Unsupported
        };
        if account_deletion_command(command)
            && let Input::Intent(raw) = input
            && let Some(recovery) = self.decider.lifecycle_recovery_generation()
            && let Ok(request) = super::account_closure::LifecycleRequest::from_intent(
                &self.source_authority,
                raw,
                recovery,
            )
        {
            self.decider.begin_closure_lifecycle_read(&request).await;
            if let Ok(body) = serde_json::to_string(&request)
                && let Ok(response) = self
                    .source
                    .exchange(Operation::ReadAccountClosureLifecycleV1, &body)
                    .await
            {
                self.decider
                    .observe_closure_lifecycle(&request, &response)
                    .await;
            }
        }
        let decision = if world_transfer {
            use crate::transfer_placement::WorldTransferReceiptEvidence;
            let decision = match self
                .decider
                .reconcile_paid_world_transfer_receipt(
                    &entry.key,
                    input,
                    self.world_transfer_recovery_enabled,
                )
                .await
            {
                WorldTransferReceiptEvidence::Committed(receipt) => Ok(Decision::Publish {
                    receipt,
                    result_code: "CHAR_CMD_OK".into(),
                }),
                WorldTransferReceiptEvidence::Rejected {
                    receipt,
                    result_code,
                } => Ok(Decision::Publish {
                    receipt,
                    result_code,
                }),
                WorldTransferReceiptEvidence::Conflict => Ok(Decision::Conflict),
                WorldTransferReceiptEvidence::NotIssued => Err("not_issued"),
                WorldTransferReceiptEvidence::ReadFailed => Err("read_failed"),
                WorldTransferReceiptEvidence::IssuedUnknown => Err("issued_unknown"),
                WorldTransferReceiptEvidence::Recovered(evidence)
                    if self.world_transfer_recovery_enabled =>
                {
                    return self.publish_world_transfer_recovery(&evidence).await;
                }
                WorldTransferReceiptEvidence::Recovered(_) => Err("issued_unknown"),
            };
            match decision {
                Ok(decision) => decision,
                Err(label) => {
                    self.log("decide", Some(command), label, started);
                    return Step::Settled(Settle::Retry);
                }
            }
        } else if self.services_wire {
            self.decider
                .decide_services(command, operation_id, entry.key.source_revision, input)
                .await
        } else {
            self.decider.decide(command, operation_id, input).await
        };
        let (receipt, result_code) = match decision {
            Decision::Publish {
                receipt,
                result_code,
            } => (receipt, result_code),
            Decision::Conflict => {
                self.log(
                    "decide",
                    Some(command),
                    "CHAR_CMD_OPERATION_CONFLICT alarm=receipt_conflict",
                    started,
                );
                return Step::Settled(Settle::Done);
            }
            Decision::Transient => {
                self.log("decide", Some(command), "transient", started);
                if cancel
                    && let Input::Intent(raw) = input
                    && let Some(intent) = PendingDeletionCancel::from_intent(raw, &entry.key)
                {
                    return Step::PendingCancel(UnresolvedCancel::Intent(intent));
                }
                return Step::Settled(Settle::Retry);
            }
        };
        let committed_create =
            !self.services_wire && command == CREATE_COMMAND && result_code == "CHAR_CMD_OK";
        let checked;
        let body = if committed_create {
            match self.decider.sendable_create(operation_id).await {
                Ok(CreateSendability::Ready(body)) => {
                    checked = body;
                    checked.as_str()
                }
                Ok(CreateSendability::StoppedOrMissing) => return Step::Settled(Settle::Stopped),
                Ok(CreateSendability::Invalid) => {
                    (self.event)(INVALID_RETAINED_CREATE);
                    return Step::Settled(Settle::Done);
                }
                Err(_) => return Step::Settled(Settle::Retry),
            }
        } else if let Ok(body) = std::str::from_utf8(&receipt) {
            body
        } else {
            return Step::Settled(Settle::Done);
        };
        let publication_operation = if self.services_wire {
            Operation::PublishCharacterCommandReceiptV2
        } else if account_deletion_command(command) {
            Operation::PublishAccountClosureCommandReceiptV2
        } else {
            Operation::PublishCharacterCommandReceiptV1
        };
        let published = self
            .source
            .exchange(publication_operation, body)
            .await
            .and_then(|raw| {
                if self.services_wire {
                    super::character_services_v2::ReceiptAcknowledgementV2::decode(&raw).map(|_| ())
                } else if account_deletion_command(command) {
                    super::account_closure::decode_receipt_ack(&raw)
                } else {
                    decode_receipt_response(&raw)
                }
                .map_err(|_| Failure::InvalidResponse)
            });
        if committed_create
            && matches!(published, Err(Failure::NotFound | Failure::Conflict))
            && self
                .decider
                .stop_retained_create_receipt(operation_id)
                .await
                .is_err()
        {
            self.log(
                "PublishCharacterCommandReceiptV1",
                Some(command),
                "alarm=receipt_stop_write_failed",
                started,
            );
            return Step::Settled(Settle::Retry);
        }
        if self.services_wire
            && matches!(published, Err(Failure::NotFound | Failure::Conflict))
            && self
                .decider
                .stop_services_receipt(operation_id, &receipt)
                .await
                .is_err()
        {
            self.log(
                "PublishCharacterCommandReceiptV2",
                Some(command),
                "alarm=receipt_stop_write_failed",
                started,
            );
            return Step::Settled(Settle::Retry);
        }
        if published.is_ok() {
            self.decider
                .acknowledge_receipt(command, operation_id)
                .await;
        }
        let result = match published {
            Ok(()) if result_code == "CHAR_CMD_OPERATION_CONFLICT" => {
                format!("{result_code} receipt=accepted alarm=operation_conflict")
            }
            Ok(()) => format!("{result_code} receipt=accepted"),
            Err(f @ (Failure::NotFound | Failure::Conflict)) => {
                format!("{result_code} receipt={} alarm=receipt_refused", f.label())
            }
            Err(f) => format!("{result_code} receipt={}", f.label()),
        };
        self.log(
            "PublishCharacterCommandReceiptV1",
            Some(command),
            &result,
            started,
        );
        match published {
            Ok(()) => Step::Settled(Settle::Done),
            Err(Failure::NotFound | Failure::Conflict) => Step::Settled(Settle::Stopped),
            Err(f) if f.backs_off() => Step::Throttled,
            Err(_) => Step::Settled(Settle::Retry),
        }
    }
}

const RETAINED_CREATE_RETRY_LIMIT: usize = 1024;
const RETAINED_CREATE_RETRIES_PER_POLL: usize = 8;
const RETAINED_CREATE_RETRY_TIME_PER_POLL: Duration = Duration::from_secs(6);
const RETAINED_CREATE_READ_TIME: Duration = Duration::from_secs(3);
const RETAINED_CREATE_OFFER_TIME: Duration = Duration::from_millis(super::EXCHANGE_DEADLINE_MS);
const RETAINED_CREATE_INVALID_LIMIT: usize = 1024;
const INVALID_RETAINED_CREATE: &str = "event=character_commands operation=PublishCharacterCommandReceiptV1 command=CreateCharacter receipt=invalid_stored_state alarm=invalid_retained_receipt";

#[derive(PartialEq, Eq)]
enum RetainedOffer {
    Skipped,
    Settled,
    Retry,
}

async fn offer_retained_create(
    store: &mut impl RetainedCreateScan,
    source: &mut impl CommandSource,
    operation_id: &str,
    invalid_creates: &mut BTreeSet<String>,
    event: fn(&str),
) -> RetainedOffer {
    let body = match tokio::time::timeout(
        RETAINED_CREATE_READ_TIME,
        store.sendable_create(operation_id),
    )
    .await
    {
        Ok(Ok(CreateSendability::Ready(body))) => body,
        Ok(Ok(CreateSendability::StoppedOrMissing)) => return RetainedOffer::Skipped,
        Ok(Ok(CreateSendability::Invalid)) => {
            if !invalid_creates.contains(operation_id) {
                (event)(INVALID_RETAINED_CREATE);
                if invalid_creates.len() == RETAINED_CREATE_INVALID_LIMIT {
                    (event)(
                        "event=character_commands command=CreateCharacter alarm=retained_create_invalid_limit",
                    );
                    let _ = invalid_creates.pop_first();
                }
                invalid_creates.insert(operation_id.to_owned());
            }
            return RetainedOffer::Skipped;
        }
        _ => return RetainedOffer::Retry,
    };
    invalid_creates.remove(operation_id);
    let published = tokio::time::timeout(
        RETAINED_CREATE_OFFER_TIME,
        source.exchange(Operation::PublishCharacterCommandReceiptV1, &body),
    )
    .await
    .unwrap_or(Err(Failure::Unavailable))
    .and_then(|raw| decode_receipt_response(&raw).map_err(|_| Failure::InvalidResponse));
    match published {
        Ok(()) => RetainedOffer::Settled,
        Err(failure @ (Failure::NotFound | Failure::Conflict)) => {
            let stop_failed = store
                .stop_retained_create_receipt(operation_id)
                .await
                .is_err();
            let alarm = if stop_failed {
                "receipt_stop_write_failed"
            } else {
                "receipt_refused"
            };
            (event)(&format!(
                "event=character_commands operation=PublishCharacterCommandReceiptV1 command=CreateCharacter receipt={} alarm={alarm}",
                failure.label()
            ));
            if stop_failed {
                RetainedOffer::Retry
            } else {
                RetainedOffer::Settled
            }
        }
        Err(_) => RetainedOffer::Retry,
    }
}

/// Independent private-feed cadence: an unavailable/slow pending-intent page
/// cannot starve closure receipt replay, projections or freshness heartbeats.
/// Each publisher retains one bounded exchange at a time under the CC identity.
pub async fn run_account_closure_publications<C: ReportClock, S: CommandSource, D: Decider>(
    clock: C,
    mut source: S,
    mut decider: D,
    event: fn(&str),
) {
    let mut backoff = POLL;
    loop {
        let mut delay = POLL;
        if let Some(publication) = decider.next_closure_publication().await {
            match source
                .exchange(publication.operation, &publication.body)
                .await
            {
                Ok(raw) => {
                    backoff = POLL;
                    let acknowledged = if publication.operation
                        == Operation::PublishAccountClosureCommandReceiptV2
                    {
                        super::account_closure::decode_receipt_ack(&raw)
                    } else {
                        super::account_closure::decode_ack(&raw)
                    };
                    if acknowledged.is_ok() {
                        decider.acknowledge_closure_publication(&publication).await;
                    }
                }
                Err(failure)
                    if failure == Failure::Conflict
                        || (failure == Failure::NotFound
                            && publication.operation
                                == Operation::PublishAccountClosureCommandReceiptV2) =>
                {
                    (event)("event=account_closure alarm=publication_refused");
                    decider.quarantine_closure_publication(&publication).await;
                }
                Err(failure) if failure.backs_off() => {
                    backoff = backoff.saturating_mul(2).min(MAX_BACKOFF);
                    delay = backoff;
                }
                Err(_) => {}
            }
        }
        clock.sleep(delay).await;
    }
}

/// Replay committed v1 creates independently of the pending list and closure feed.
/// The durable table is the retry source of truth. The queue only expedites offers.
/// For a visible key K, a fault-free sweep reaches it within K polls. An earlier
/// sweep through H takes at most H + 1 polls to wrap. Each failed sweep adds at
/// most its captured watermark plus one poll, since every poll advances or wraps.
/// Queued IDs get a FIFO retry turn within 1,024 polls even if the scan skips
/// them. These bounds require store and sendability reads to recover.
pub async fn run_retained_create_publications<
    C: ReportClock,
    S: CommandSource,
    D: RetainedCreateScan,
>(
    clock: C,
    mut source: S,
    mut decider: D,
    event: fn(&str),
) {
    let mut cursor = 0;
    let mut scan_end = None;
    let mut invalid_creates = BTreeSet::new();
    let mut retries: VecDeque<String> = VecDeque::new();
    loop {
        let retry_started = clock.elapsed();
        let mut attempted = Vec::with_capacity(RETAINED_CREATE_RETRIES_PER_POLL);
        for attempt in 0..retries.len().min(RETAINED_CREATE_RETRIES_PER_POLL) {
            // Each attempt gets its full read and exchange budgets. Apply the
            // poll budget only between attempts, so a deadline cannot pin an ID
            // at the head or systematically truncate one queue position.
            if attempt > 0
                && clock.elapsed().saturating_sub(retry_started)
                    >= RETAINED_CREATE_RETRY_TIME_PER_POLL
            {
                break;
            }
            let Some(operation_id) = retries.pop_front() else {
                break;
            };
            let offer = offer_retained_create(
                &mut decider,
                &mut source,
                &operation_id,
                &mut invalid_creates,
                event,
            )
            .await;
            attempted.push(operation_id.clone());
            if offer == RetainedOffer::Retry {
                retries.push_back(operation_id);
            }
        }

        // Candidate discovery holds no receipt bytes. Take a fresh exact check
        // for each offer, including candidates already read in this page.
        match tokio::time::timeout(
            RETAINED_CREATE_READ_TIME,
            decider.scan_retained_creates(cursor, scan_end),
        )
        .await
        {
            Ok(Ok(page)) if !page.keys.is_empty() => {
                scan_end = Some(page.through);
                for key in page.keys {
                    cursor = key.scan_key;
                    let operation_id = key.operation_id;
                    if attempted.contains(&operation_id) || retries.contains(&operation_id) {
                        continue;
                    }
                    let offer = offer_retained_create(
                        &mut decider,
                        &mut source,
                        &operation_id,
                        &mut invalid_creates,
                        event,
                    )
                    .await;
                    if offer != RetainedOffer::Retry {
                        if offer == RetainedOffer::Settled {
                            break;
                        }
                        continue;
                    }
                    if retries.len() == RETAINED_CREATE_RETRY_LIMIT {
                        (event)(
                            "event=character_commands operation=PublishCharacterCommandReceiptV1 command=CreateCharacter alarm=retained_create_retry_limit",
                        );
                    } else {
                        retries.push_back(operation_id);
                    }
                }
            }
            Ok(Ok(_)) => {
                cursor = 0;
                scan_end = None;
            }
            _ => {
                (event)(
                    "event=character_commands command=CreateCharacter alarm=retained_create_scan_unavailable",
                );
                // Skip one possible key, not an unread page. Only a successful
                // subsequent sweep can settle skipped candidates.
                cursor = cursor.saturating_add(1);
                if scan_end.is_some_and(|end| cursor >= end) {
                    cursor = 0;
                    scan_end = None;
                }
            }
        }
        clock.sleep(POLL).await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "character_commands_tests.rs"]
mod tests;
