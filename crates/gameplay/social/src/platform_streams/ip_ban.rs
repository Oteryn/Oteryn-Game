//! IP bans v2: pull the private command journal, return results and reconcile, inside the
//! serving owner. One loop per node; nodes that share a database take turns on its state row.
use super::enforcement::transport::{Clients, Failure, Purpose, Route, backoff};
use super::enforcement::worker::{Peer, Step, alarm};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::platform_streams::enforcement_wire::digest;
use crate::durability::platform_streams::ip_ban_wire::{
    IpBanCommand, IpBanPage, IpBanReconcilePage, acknowledged, parse_result, read_request,
    reconcile_request, stream_request,
};
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::premium::client::ClientConfigError;
use std::{ffi::OsString, future::Future, time::Duration};
use tokio::time::Instant;

pub use crate::durability::platform_streams::ip_ban::{Action, Page, Reply};

pub const ENABLED_VAR: &str = "OTERYN_PLATFORM_IP_BAN_ENABLED";
pub const READER_IDENTITY_VAR: &str = "OTERYN_PLATFORM_IP_BAN_READER_CLIENT_IDENTITY_PEM";
pub const RESULTS_IDENTITY_VAR: &str = "OTERYN_PLATFORM_IP_BAN_RESULTS_CLIENT_IDENTITY_PEM";
const IP_BAN: Purpose = Purpose {
    reader: READER_IDENTITY_VAR,
    results: RESULTS_IDENTITY_VAR,
    prefix: "/internal/v2/support/enforcement-commands/",
};

/// Six polls fit in the 30 seconds a checkpoint stays valid.
const POLL: Duration = Duration::from_secs(5);
const RECONCILE: Duration = Duration::from_secs(60);
/// Most results sent between two polls, so a long outbox never delays the next checkpoint.
const RESULTS_PER_TURN: usize = 4;
/// Longest work on one reconcile page between two polls, for the same reason. The operations it
/// restored are stored, so the next turn on that page goes further.
const RECONCILE_TURN: Duration = Duration::from_secs(5);

pub fn clients(
    lookup: impl Fn(&str) -> Option<OsString>,
) -> Result<Option<Clients>, ClientConfigError> {
    if !super::enabled(ENABLED_VAR, lookup(ENABLED_VAR))? {
        return Ok(None);
    }
    Clients::prepare(&IP_BAN, lookup).map(Some)
}

/// The durable owner of one step.
pub trait Owner {
    fn act(&self, action: Action) -> impl Future<Output = Result<Reply, DurabilityError>>;
}
struct Serving<'a, 'f, 's> {
    root: &'a DurabilityRoot,
    authority: &'a ReconciledCharacterAuthority<'f, 's>,
    node: &'a NodeIncarnationProof,
}
impl Owner for Serving<'_, '_, '_> {
    async fn act(&self, action: Action) -> Result<Reply, DurabilityError> {
        self.root
            .platform_ip_ban(self.authority, self.node, action)
            .await
    }
}

/// Why a step ended early: one closed alarm token, and the wait Platform asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Halt {
    pub reason: &'static str,
    retry: Option<Duration>,
}
impl Halt {
    const fn new(reason: &'static str) -> Self {
        Self {
            reason,
            retry: None,
        }
    }
}
const DEFECT: Halt = Halt::new("ip_ban_defect");
impl From<Failure> for Halt {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Defect => DEFECT,
            Failure::Configuration => Self::new("ip_ban_configuration"),
            Failure::Missing => Self::new("ip_ban_missing"),
            Failure::Conflict => Self::new("ip_ban_conflict"),
            Failure::Retry(retry) => Self {
                reason: "ip_ban_transport",
                retry,
            },
        }
    }
}

async fn act(owner: &impl Owner, action: Action) -> Result<Reply, Halt> {
    owner
        .act(action)
        .await
        .map_err(|_| Halt::new("ip_ban_store"))
}
async fn cursor(owner: &impl Owner, reconcile: bool) -> Result<Option<String>, Halt> {
    match act(owner, Action::Cursor { reconcile }).await? {
        Reply::Cursor(cursor) => Ok(cursor),
        _ => Err(DEFECT),
    }
}

/// Decide the accepted expiries that are due, then one page, if it extends the stored journal. The
/// cursor and its checkpoint move only behind the last receipt of the page.
pub async fn pull(owner: &impl Owner, peer: &impl Peer) -> Result<Step, Halt> {
    if let Reply::Commands(due) = act(owner, Action::Due).await? {
        for raw in due {
            act(owner, Action::Decide(raw)).await?;
        }
    }
    let after = cursor(owner, false).await?;
    let request = stream_request(after.clone()).ok_or(DEFECT)?;
    let raw = peer.request(Route::Stream, request).await?;
    let page = IpBanPage::parse(&raw).ok_or(DEFECT)?;
    let facts = Page {
        after,
        items: page.items.len(),
        next: page.next_cursor,
        checkpoint: page.checkpoint,
    };
    match act(owner, Action::Examine(facts.clone())).await? {
        Reply::Unproven(reason) => return Err(Halt::new(reason)),
        Reply::Moved => return Ok(Step::More),
        _ => {}
    }
    for command in &page.items {
        let raw = command.encode().ok_or(DEFECT)?;
        act(owner, Action::Decide(raw)).await?;
    }
    let more = facts.next.is_some();
    if let Reply::Unproven(reason) = act(owner, Action::Advance(facts)).await? {
        return Err(Halt::new(reason));
    }
    Ok(if more { Step::More } else { Step::Idle })
}

/// Send the oldest unanswered result. Only the exact acknowledgement clears it.
pub async fn publish(owner: &impl Owner, peer: &impl Peer) -> Result<Step, Halt> {
    let (position, publication) = match act(owner, Action::Next).await? {
        Reply::Publication(Some(due)) => due,
        Reply::Publication(None) => return Ok(Step::Idle),
        _ => return Err(DEFECT),
    };
    let accepted = match peer.request(Route::Results, publication.bytes).await {
        Ok(raw) if acknowledged(&raw) => true,
        Ok(_) => return Err(DEFECT),
        // Platform knows another result, or no such operation: an operator reconciles it.
        Err(Failure::Conflict | Failure::Missing) => {
            alarm("ip_ban_result_refused");
            false
        }
        Err(error) => return Err(error.into()),
    };
    act(owner, Action::Delivered { position, accepted }).await?;
    Ok(Step::More)
}

/// Compare one page of Platform's view with the stored receipts. A page that takes too long stops
/// before its next operation and starts again after the poll that is due.
pub async fn reconcile(owner: &impl Owner, peer: &impl Peer) -> Result<Step, Halt> {
    let end = Instant::now() + RECONCILE_TURN;
    let after = cursor(owner, true).await?;
    let request = reconcile_request(after.clone()).ok_or(DEFECT)?;
    let raw = peer.request(Route::Reconcile, request).await?;
    let page = IpBanReconcilePage::parse(&raw).ok_or(DEFECT)?;
    for item in page.items {
        let operation = item.operation_id;
        let lookup = Action::Lookup {
            operation: operation.clone(),
        };
        let Reply::Result(stored) = act(owner, lookup).await? else {
            return Err(DEFECT);
        };
        let Some(stored) = stored else {
            let request = read_request(&operation).ok_or(DEFECT)?;
            let raw = peer.request(Route::Read, request).await?;
            let command = IpBanCommand::parse(&raw).ok_or(DEFECT)?;
            if command.operation_id != operation
                || command.sanction_stream_id != item.sanction_stream_id
            {
                return Err(DEFECT);
            }
            act(owner, Action::Decide(raw)).await?;
            if Instant::now() >= end {
                return Ok(Step::More);
            }
            continue;
        };
        let result = parse_result(&stored).ok_or(DEFECT)?;
        if result.sanction_stream_id != item.sanction_stream_id {
            alarm("ip_ban_drift");
        } else if item.state == "PENDING" {
            act(owner, Action::Reattest { operation }).await?;
        } else if item.result_digest.as_deref() != Some(digest(&stored).as_str())
            && (item.recovery_generation, item.receipt_revision)
                >= (
                    Some(result.recovery_generation),
                    Some(result.receipt_revision),
                )
        {
            // An older attestation at Platform only means that the newer one is in the outbox.
            alarm("ip_ban_drift");
        }
    }
    let next = page.next_cursor;
    act(owner, Action::AdvanceReconcile { after, next }).await?;
    Ok(Step::Idle)
}

/// One kind of work with its own clock, so a failing route never slows another.
struct Turn {
    due: Instant,
    every: Duration,
    /// Retry waits double from one second at most this often.
    doublings: u32,
    failures: u32,
    /// The standing reason, which raises one alarm.
    halted: Option<&'static str>,
}
impl Turn {
    fn new(every: Duration, doublings: u32) -> Self {
        Self {
            due: Instant::now(),
            every,
            doublings,
            failures: 0,
            halted: None,
        }
    }
    fn is_due(&self) -> bool {
        self.due <= Instant::now()
    }
    fn settle(&mut self, outcome: Result<Step, Halt>) {
        let wait = match outcome {
            Ok(step) => {
                self.failures = 0;
                self.halted = None;
                if step == Step::More {
                    Duration::ZERO
                } else {
                    self.every
                }
            }
            Err(halt) => {
                if self.halted.replace(halt.reason) != Some(halt.reason) {
                    alarm(halt.reason);
                }
                let wait = backoff(self.failures.min(self.doublings), halt.retry);
                self.failures = self.failures.saturating_add(1);
                wait
            }
        };
        self.due = Instant::now() + wait;
    }
}

/// Serve the profile until this future is dropped with its serving owner. Nothing here stops for
/// good: while the journal cannot be proven complete, admission stays closed on its own.
pub async fn run(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    peer: &impl Peer,
) {
    let owner = Serving {
        root,
        authority,
        node,
    };
    // A recovered Platform reopens admission within eight seconds.
    let mut pulling = Turn::new(POLL, 3);
    let mut publishing = Turn::new(POLL, 6);
    let mut reconciling = Turn::new(RECONCILE, 6);
    loop {
        if pulling.is_due() {
            pulling.settle(pull(&owner, peer).await);
        }
        for _ in 0..RESULTS_PER_TURN {
            if !publishing.is_due() {
                break;
            }
            publishing.settle(publish(&owner, peer).await);
        }
        // Reconciliation compares settled state, so it waits for the journal and the outbox. While
        // the journal is not proven, a read could bring a command of another epoch.
        if reconciling.is_due()
            && !pulling.is_due()
            && !publishing.is_due()
            && pulling.halted.is_none()
        {
            reconciling.settle(reconcile(&owner, peer).await);
        }
        let mut next = pulling.due.min(publishing.due);
        if pulling.halted.is_none() {
            next = next.min(reconciling.due);
        }
        tokio::time::sleep_until(next).await;
    }
}

#[cfg(test)]
mod tests;
