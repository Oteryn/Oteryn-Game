//! Core part of `gameplay_transport::spell_premium_coordinator`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod clock_registration;
pub mod promotion_gate;

use crate::domain::premium::PreDelivery;
use crate::domain::premium::PremiumGate;
use crate::domain::premium::PremiumStatus;
use crate::durability::DurabilityError;
use crate::durability::DurabilityRoot;
use crate::durability::premium_activation_latch::EmptyLatchHeld;
use crate::durability::premium_activation_latch::PreDeliveryBypass;
use crate::durability::premium_activation_latch::PremiumActivationLatch;
use crate::durability::premium_activation_latch::PremiumActivationRead;
pub use crate::durability::premium_activation_latch::PremiumBatchGateOperation;
pub use crate::durability::premium_activation_latch::PremiumGateOperation;
use crate::durability::premium_activation_latch::PremiumGateOwner;
use crate::durability::premium_activation_latch::PremiumGateTx;
use crate::durability::premium_fence::EntitlementState;
use crate::durability::premium_fence::PremiumAccountRecord;
use crate::premium::PremiumConsumer;
use crate::premium::TrustedNow;
use crate::premium::client::PremiumSnapshotClient;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::OnceLock;

pub trait RegisteredPremiumClock: clock_registration::Registered + Send + Sync {
    /// The current trusted window (consumer contract §7), or `None` while unsynchronized.
    fn read_current_window(&self) -> Option<TrustedNow>;
}

/// The configured Premium activation record: its id and switch-over instant `S`, in Unix
/// microseconds (PREMIUM-ACTIVATION-0 §1.2, PREMIUM-DELIVERY-0 §10.3). Production composition
/// passes `None`: setting one needs PREM-1's activation record and separate owner authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PremiumActivation {
    pub activation_id: String,
    pub switch_over_us: i64,
}

/// Whether Premium has been delivered on this deployment: the configured activation and the
/// durable latch row, once this process has read or written it. Only ever moves from "none held"
/// to "held"; while none is held, the gate re-reads the table.
#[derive(Debug, Default)]
pub struct PremiumDelivery {
    pub activation: Option<PremiumActivation>,
    pub held: OnceLock<PremiumActivationLatch>,
}

impl PremiumDelivery {
    pub fn new(activation: Option<PremiumActivation>) -> Self {
        Self {
            activation,
            held: OnceLock::new(),
        }
    }
    pub fn hold(&self, latch: PremiumActivationLatch) {
        let _ = self.held.set(latch);
    }
    /// §1.2 step 1, from memory: `Some(now)` only when a row is held, it is the configured
    /// activation, the clock reads and the whole window is at or after `S`. `None` otherwise.
    pub fn delivered_now(&self, now: Option<TrustedNow>) -> Option<TrustedNow> {
        let latch = self.held.get()?;
        let activation = self.activation.as_ref()?;
        let now = now?;
        (activation.activation_id == latch.activation_id
            && activation.switch_over_us == latch.switch_over_us
            && now.lower_us() >= latch.switch_over_us)
            .then_some(now)
    }
    /// The status of `account` with a held row (§1.2 step 1): never `NotActivated`.
    fn delivered_status(
        &self,
        consumer: &PremiumConsumer,
        account: [u8; 16],
        now: Option<TrustedNow>,
    ) -> PremiumStatus<'static> {
        match self.delivered_now(now) {
            Some(now) if consumer.premium_current(account, Some(now)) => PremiumStatus::Current,
            _ => PremiumStatus::NotCurrent,
        }
    }
}

/// What the gate decides for an empty latch table, from the activation and the clock (§1.2 steps
/// 3-6), before it reads the table.
pub enum EmptyLatch {
    NotActivated,
    NotCurrent,
    Latch { now: TrustedNow },
}

/// What the gate settled for one command: the bypass applied in its transaction, or handed back
/// with whether a held row decides the status.
pub enum Settled<B: PreDeliveryBypass> {
    Applied(B::Output),
    Decided { bypass: B, delivered: bool },
}

/// An operation with a status decided after delivery: no transaction.
pub async fn run_delivered<T, F: PremiumGateOperation<T>>(
    operation: F,
    status: PremiumStatus<'static>,
) -> T {
    operation(status, None).await
}

/// The operation as the latch read's pre-delivery bypass.
pub struct GateBypass<T, F> {
    pub operation: F,
    _output: PhantomData<fn() -> T>,
}

impl<T: Send, F: PremiumGateOperation<T>> PreDeliveryBypass for GateBypass<T, F> {
    type Output = T;
    fn apply<'a, 't>(
        self,
        held: &'a EmptyLatchHeld,
        tx: &'a mut PremiumGateTx<'t>,
    ) -> Pin<Box<dyn Future<Output = T> + Send + 'a>>
    where
        Self: 'a,
    {
        (self.operation)(
            PremiumStatus::NotActivated(PreDelivery::inside_gate(held)),
            Some(tx),
        )
    }
}

/// The multi-account operation as the latch read's pre-delivery bypass: every account is
/// `NotActivated`.
pub struct BatchBypass<T, F> {
    pub accounts: usize,
    pub operation: F,
    _output: PhantomData<fn() -> T>,
}

impl<T: Send, F: PremiumBatchGateOperation<T>> PreDeliveryBypass for BatchBypass<T, F> {
    type Output = T;
    fn apply<'a, 't>(
        self,
        held: &'a EmptyLatchHeld,
        tx: &'a mut PremiumGateTx<'t>,
    ) -> Pin<Box<dyn Future<Output = T> + Send + 'a>>
    where
        Self: 'a,
    {
        let statuses = (0..self.accounts)
            .map(|_| PremiumStatus::NotActivated(PreDelivery::inside_gate(held)))
            .collect();
        (self.operation)(statuses, Some(tx))
    }
}

pub enum RegisteredSpellAccessOwner {
    Unavailable {
        account: Option<[u8; 16]>,
    },
    Premium {
        account: [u8; 16],
        consumer: Arc<PremiumConsumer>,
        clock: Arc<dyn RegisteredPremiumClock>,
        delivery: Arc<PremiumDelivery>,
    },
}

impl RegisteredSpellAccessOwner {
    pub fn unavailable() -> Self {
        Self::Unavailable { account: None }
    }

    /// The account this owner reads for.
    pub fn account_id(&self) -> Option<[u8; 16]> {
        match self {
            Self::Unavailable { account } => *account,
            Self::Premium { account, .. } => Some(*account),
        }
    }

    /// Wheel may remove installed bonuses only on a known eligibility result.
    pub fn wheel_premium_current(&self) -> Option<bool> {
        let Self::Premium {
            account,
            consumer,
            clock,
            delivery,
        } = self
        else {
            return None;
        };
        let now = clock.read_current_window()?;
        if let Some(now) = delivery.delivered_now(Some(now)) {
            if consumer.premium_current(*account, Some(now)) {
                return Some(true);
            }
            return (consumer.current_premium_denial(*account, now).is_some()
                || consumer.premium_entitlement_ended(*account, Some(now)))
            .then_some(false);
        }
        delivery
            .activation
            .as_ref()
            .is_none_or(|activation| now.upper_us() < activation.switch_over_us)
            .then_some(false)
    }
    /// The account's Premium standing now, from memory: open only once Premium has been
    /// delivered (a held latch row) and the account reads current authority (§1.2 step 1).
    /// Closed for an unavailable view, a lost clock and every other class.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "MAGIC-CAST-1 §4.6 reads the gate from the view")
    )]
    pub fn premium_gate(&self) -> PremiumGate {
        match self {
            Self::Unavailable { .. } => PremiumGate::CLOSED,
            Self::Premium {
                account,
                consumer,
                clock,
                delivery,
            } => delivery
                .delivered_status(consumer, *account, clock.read_current_window())
                .gate(),
        }
    }
}

/// The node's Premium reads: the one PREM-1 consumer, the registered trusted clock owner, the
/// configured activation and the durable activation latch.
pub struct SpellPremiumCoordinator {
    pub consumer: Arc<PremiumConsumer>,
    pub clock: Option<Arc<dyn RegisteredPremiumClock>>,
    pub delivery: Arc<PremiumDelivery>,
    pub latch: Option<DurabilityRoot>,
    auction_premium_client: Option<PremiumSnapshotClient>,
}

impl SpellPremiumCoordinator {
    pub fn new(
        consumer: Arc<PremiumConsumer>,
        clock: Option<Arc<dyn RegisteredPremiumClock>>,
        activation: Option<PremiumActivation>,
        latch: Option<DurabilityRoot>,
    ) -> Self {
        Self {
            consumer,
            clock,
            delivery: Arc::new(PremiumDelivery::new(activation)),
            latch,
            auction_premium_client: None,
        }
    }
    pub fn with_auction_premium_client(mut self, client: Option<PremiumSnapshotClient>) -> Self {
        self.auction_premium_client = client;
        self
    }

    /// The consumer the node's Premium refresher must pull into: the same fence these reads use.
    pub fn consumer(&self) -> Arc<PremiumConsumer> {
        Arc::clone(&self.consumer)
    }
    /// The configured activation: `None` in production composition.
    #[cfg(any(test, feature = "test-support"))]
    pub fn activation(&self) -> Option<&PremiumActivation> {
        self.delivery.activation.as_ref()
    }
    /// Whether the gate reads the durable latch.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn reads_latch(&self) -> bool {
        self.latch.is_some()
    }
    /// Whether a clock owner is registered.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn has_clock(&self) -> bool {
        self.clock.is_some()
    }
    /// P20: the entitlement of `account` itself ended
    /// ([`PremiumConsumer::premium_entitlement_ended`]), read only once Premium is delivered
    /// (PREMIUM-ACTIVATION-0 §1.2): before the switch-over no account lost Premium. It reads the
    /// latch from memory, so a caller settles delivery with [`Self::premium_gate`] first.
    pub fn premium_entitlement_ended(&self, account: [u8; 16]) -> bool {
        self.delivery
            .delivered_now(self.read_now())
            .is_some_and(|now| self.consumer.premium_entitlement_ended(account, Some(now)))
    }
    /// The live view of `account`. Unavailable without a registered clock owner. It reads the
    /// latch from memory, so a caller settles delivery with [`Self::premium_gate`] first.
    pub fn view(&self, account: [u8; 16]) -> Arc<RegisteredSpellAccessOwner> {
        Arc::new(match &self.clock {
            Some(clock) => RegisteredSpellAccessOwner::Premium {
                account,
                consumer: Arc::clone(&self.consumer),
                clock: Arc::clone(clock),
                delivery: Arc::clone(&self.delivery),
            },
            None => RegisteredSpellAccessOwner::Unavailable {
                account: Some(account),
            },
        })
    }
    /// The Premium gate (PREMIUM-ACTIVATION-0 §1.2): decide `account`'s [`PremiumStatus`] once
    /// and run `operation` with it, once. The clock is read once.
    ///
    /// `NotActivated` is only ever given inside a transaction that took the latch's shared lock
    /// and read an empty table: `operation` gets that transaction as `tx`, applies its bypass in
    /// it and the gate commits after it returns. Every other status gets `tx = None`. A failed
    /// lock, read or latch gives `NotCurrent`. `operation` owns what it captures.
    ///
    /// The gate commits whatever `operation` left in `tx`, whatever it returns. An operation that
    /// can reject after a write makes its writes in a savepoint (`tx.begin()`) and commits that
    /// savepoint only on success; dropping it rolls the writes back.
    ///
    /// # Errors
    /// Only when `operation` ran with `NotActivated` and its transaction did not commit: its
    /// writes are not durable and the outcome of the command is unknown.
    pub async fn with_premium_gate<T, F>(
        &self,
        account: [u8; 16],
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        F: PremiumGateOperation<T>,
    {
        let now = self.read_now();
        let bypass = GateBypass {
            operation,
            _output: PhantomData,
        };
        match self.settle(now, bypass).await? {
            Settled::Applied(applied) => Ok(applied),
            Settled::Decided { bypass, delivered } => {
                let status = if delivered {
                    self.delivered_status(account, now)
                } else {
                    PremiumStatus::NotCurrent
                };
                Ok(run_delivered(bypass.operation, status).await)
            }
        }
    }
    /// The multi-account Premium gate (PREMIUM-ACTIVATION-0 §1.2): delivery is decided
    /// once under one shared latch lock before the operation takes any Guild rows.
    /// `operation` runs once with one status per account, in
    /// the order of `accounts`. `NotActivated` is decided for the deployment, so it is given to
    /// every account at once, with the gate's transaction as `tx`; otherwise each account is
    /// `Current` or `NotCurrent` on its own and `tx = None`. The clock is read once.
    ///
    /// # Errors
    /// As [`Self::with_premium_gate`].
    pub async fn with_premium_batch_gate<T, F>(
        &self,
        accounts: &[[u8; 16]],
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        F: PremiumBatchGateOperation<T>,
    {
        let now = self.read_now();
        let bypass = BatchBypass {
            accounts: accounts.len(),
            operation,
            _output: PhantomData,
        };
        match self.settle(now, bypass).await? {
            Settled::Applied(applied) => Ok(applied),
            Settled::Decided { bypass, delivered } => {
                let statuses = accounts
                    .iter()
                    .map(|account| {
                        if delivered {
                            self.delivered_status(*account, now)
                        } else {
                            PremiumStatus::NotCurrent
                        }
                    })
                    .collect();
                Ok((bypass.operation)(statuses, None).await)
            }
        }
    }
    async fn refresh_auction_snapshot(
        &self,
        account: [u8; 16],
        now: TrustedNow,
    ) -> Result<(PremiumAccountRecord, u64), DurabilityError> {
        let root = self.latch.as_ref().ok_or(DurabilityError::Unavailable)?;
        let (record, hint) = root.load_premium_with_profile_b_hint(account).await?;
        if auction_snapshot_current(&record, hint, now).is_none()
            && let Some(client) = self.auction_premium_client.as_ref()
        {
            // Another writer may have refreshed the durable record while the pull ran.
            let _ = crate::premium::refresh::refresh_offline_snapshot(root, client, account).await;
            return root.load_premium_with_profile_b_hint(account).await;
        }
        Ok((record, hint))
    }

    pub fn read_now(&self) -> Option<TrustedNow> {
        self.clock
            .as_ref()
            .and_then(|clock| clock.read_current_window())
    }
    /// §1.2 for one command: apply `bypass` inside the shared-lock transaction that read an empty
    /// table (`NotActivated`), or hand it back with whether a held row decides each status
    /// (`delivered`). A failed lock, read or latch is not delivered: `NotCurrent`.
    async fn settle<B: PreDeliveryBypass>(
        &self,
        now: Option<TrustedNow>,
        bypass: B,
    ) -> Result<Settled<B>, DurabilityError> {
        if self.delivery.held.get().is_some() {
            return Ok(Settled::Decided {
                bypass,
                delivered: true,
            });
        }
        let empty = match (&self.delivery.activation, now) {
            (None, _) => EmptyLatch::NotActivated,
            (Some(_), None) => EmptyLatch::NotCurrent,
            (Some(activation), Some(now)) if now.upper_us() < activation.switch_over_us => {
                EmptyLatch::NotActivated
            }
            (Some(_), Some(now)) => EmptyLatch::Latch { now },
        };
        let Some(root) = &self.latch else {
            return Ok(Settled::Decided {
                bypass,
                delivered: false,
            });
        };
        if !matches!(empty, EmptyLatch::NotActivated) {
            let read = root.read_premium_activation::<B::Output>().await;
            let delivered = self.after_read(&empty, read).await.unwrap_or(false);
            return Ok(Settled::Decided { bypass, delivered });
        }
        // The read takes the bypass only if the table is empty.
        let mut slot = Some(bypass);
        let read = root.read_premium_activation_with(&mut slot).await;
        match (read, slot) {
            (Ok(PremiumActivationRead::PreDelivery(applied)), _) => Ok(Settled::Applied(applied)),
            (Ok(PremiumActivationRead::Latched(latch)), Some(bypass)) => {
                self.delivery.hold(latch);
                Ok(Settled::Decided {
                    bypass,
                    delivered: true,
                })
            }
            (Ok(PremiumActivationRead::Empty) | Err(_), Some(bypass)) => Ok(Settled::Decided {
                bypass,
                delivered: false,
            }),
            // The bypass ran and its transaction did not commit.
            (Err(error), None) => Err(error),
            (Ok(_), None) => Err(DurabilityError::InvalidStoredState),
        }
    }
    /// The gate after a read that ran no bypass: a found row is held (step 1); an empty table is
    /// latched or stays undelivered (steps 4 and 6); a failure is undelivered.
    async fn after_read<T>(
        &self,
        empty: &EmptyLatch,
        read: Result<PremiumActivationRead<T>, DurabilityError>,
    ) -> Result<bool, DurabilityError> {
        match (read?, empty, &self.delivery.activation, &self.latch) {
            (PremiumActivationRead::Latched(latch), _, _, _) => {
                self.delivery.hold(latch);
                Ok(true)
            }
            (
                PremiumActivationRead::Empty,
                EmptyLatch::Latch { now: at },
                Some(activation),
                Some(root),
            ) => {
                let latch = root
                    .latch_premium_activation(
                        &activation.activation_id,
                        activation.switch_over_us,
                        at.upper_us(),
                    )
                    .await?;
                self.delivery.hold(latch);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Prime the in-memory entitlement for Market without collapsing a busy
    /// durability holder into a Free account decision.
    pub async fn market_premium_gate(&self, account: [u8; 16]) -> Result<bool, DurabilityError> {
        if self.delivery.held.get().is_none() {
            let (Some(activation), Some(root)) = (&self.delivery.activation, &self.latch) else {
                return Ok(false);
            };
            let empty = match self.read_now() {
                Some(now) if now.upper_us() >= activation.switch_over_us => {
                    EmptyLatch::Latch { now }
                }
                _ => EmptyLatch::NotCurrent,
            };
            self.after_read(&empty, root.read_premium_activation::<()>().await)
                .await?;
        }
        Ok(self.market_premium_current(account))
    }

    pub fn market_premium_current(&self, account: [u8; 16]) -> bool {
        self.delivered_status(account, self.read_now())
            .gate()
            .premium_current()
    }

    fn delivered_status(
        &self,
        account: [u8; 16],
        now: Option<TrustedNow>,
    ) -> PremiumStatus<'static> {
        self.delivery.delivered_status(&self.consumer, account, now)
    }
    /// A fresh decision for restoring saved Wheel vitals. A cold or temporarily
    /// unavailable consumer leaves the decision pending within the entry budget.
    pub async fn restoration_premium_current(&self, account: [u8; 16]) -> Option<bool> {
        let Some(activation) = &self.delivery.activation else {
            return Some(false);
        };
        let now = self.read_now()?;
        if now.lower_us() < activation.switch_over_us {
            return Some(false);
        }
        // Settle the activation latch through the existing gate.
        if self.delivery.held.get().is_none() {
            let _ = self.premium_gate(account).await;
        }
        let now = self.delivery.delivered_now(self.read_now())?;
        self.consumer.resolved_premium_current(account, now)
    }

    /// Recheck from memory after the route has settled activation, without
    /// borrowing the database holder again from inside a deciding transaction.
    pub fn current_premium(&self, account: [u8; 16]) -> bool {
        self.delivered_status(account, self.read_now())
            .gate()
            .premium_current()
    }

    /// The account's Premium gate, for a consumer with no pre-delivery rule: open only for
    /// `Current`. Before any row is held, with no activation configured, it is closed without a
    /// read: a row of another activation and an empty table both read Free.
    ///
    /// Erased, so a caller's future need not prove `Send` for the gate's higher-ranked operation.
    pub fn premium_gate(
        &self,
        account: [u8; 16],
    ) -> Pin<Box<dyn Future<Output = PremiumGate> + Send + '_>> {
        Box::pin(async move {
            if self.delivery.held.get().is_none() && self.delivery.activation.is_none() {
                return PremiumGate::CLOSED;
            }
            self.with_premium_gate(account, |status, _| Box::pin(async move { status.gate() }))
                .await
                .unwrap_or(PremiumGate::CLOSED)
        })
    }
}

impl PremiumGateOwner for SpellPremiumCoordinator {
    async fn with_premium_gate<T: Send, F: PremiumGateOperation<T>>(
        &self,
        account: [u8; 16],
        operation: F,
    ) -> Result<T, DurabilityError> {
        Self::with_premium_gate(self, account, operation).await
    }

    async fn with_premium_batch_gate<T: Send, F: PremiumBatchGateOperation<T>>(
        &self,
        accounts: &[[u8; 16]],
        operation: F,
    ) -> Result<T, DurabilityError> {
        Self::with_premium_batch_gate(self, accounts, operation).await
    }

    async fn with_house_recipient_premium_gate<T: Send, F: PremiumGateOperation<T>>(
        &self,
        account: [u8; 16],
        operation: F,
    ) -> Result<T, DurabilityError> {
        let now = self.read_now();
        let bypass = GateBypass {
            operation,
            _output: PhantomData,
        };
        match self.settle(now, bypass).await? {
            Settled::Applied(applied) => Ok(applied),
            Settled::Decided { bypass, delivered } => {
                let status = match self.delivery.delivered_now(now).filter(|_| delivered) {
                    // The local consumer keeps evidence only for accounts with a session here.
                    Some(now) if self.consumer.refresh_after_us(account).is_none() => {
                        auction_premium_statuses(
                            &[account],
                            |account| self.refresh_auction_snapshot(account, now),
                            || self.delivery.delivered_now(self.read_now()),
                        )
                        .await
                        .ok()
                        .and_then(|mut statuses| statuses.pop())
                        .unwrap_or(PremiumStatus::NotCurrent)
                    }
                    now => self.delivered_status(account, now),
                };
                Ok(run_delivered(bypass.operation, status).await)
            }
        }
    }

    async fn with_house_auction_premium_gate<T: Send, F: PremiumBatchGateOperation<T>>(
        &self,
        accounts: &[[u8; 16]],
        operation: F,
    ) -> Result<T, DurabilityError> {
        let now = self.read_now();
        let bypass = BatchBypass {
            accounts: accounts.len(),
            operation,
            _output: PhantomData,
        };
        match self.settle(now, bypass).await? {
            Settled::Applied(applied) => Ok(applied),
            Settled::Decided { bypass, delivered } => {
                let now = self.delivery.delivered_now(now).filter(|_| delivered);
                // An activated worker with unresolved authority retries the election.
                if self.latch.is_some() && now.is_none() {
                    return Err(DurabilityError::Unavailable);
                }
                let statuses = match now {
                    Some(now) => {
                        auction_premium_statuses(
                            accounts,
                            |account| self.refresh_auction_snapshot(account, now),
                            || self.delivery.delivered_now(self.read_now()),
                        )
                        .await?
                    }
                    None => accounts.iter().map(|_| PremiumStatus::NotCurrent).collect(),
                };
                Ok((bypass.operation)(statuses, None).await)
            }
        }
    }
}

pub async fn auction_premium_statuses<F, Fut>(
    accounts: &[[u8; 16]],
    mut refresh: F,
    read_now: impl FnOnce() -> Option<TrustedNow>,
) -> Result<Vec<PremiumStatus<'static>>, DurabilityError>
where
    F: FnMut([u8; 16]) -> Fut,
    Fut: std::future::Future<Output = Result<(PremiumAccountRecord, u64), DurabilityError>>,
{
    let mut snapshots = Vec::with_capacity(accounts.len());
    for account in accounts {
        snapshots.push(refresh(*account).await?);
    }
    let now = read_now().ok_or(DurabilityError::Unavailable)?;
    Ok(snapshots
        .iter()
        .map(|(record, hint)| {
            if auction_snapshot_current(record, *hint, now) == Some(true) {
                PremiumStatus::Current
            } else {
                PremiumStatus::NotCurrent
            }
        })
        .collect())
}

/// Read only accepted World-wide authority and its Profile B high water.
fn auction_snapshot_current(
    record: &PremiumAccountRecord,
    hint: u64,
    now: TrustedNow,
) -> Option<bool> {
    if record.conflicting {
        return Some(false);
    }
    let fence = record.fence.as_ref()?;
    if fence.conflicting {
        return Some(false);
    }
    let snapshot = &fence.latest;
    if hint > snapshot.lifecycle_revision
        || now.upper_us() < snapshot.authority_issued_at_us
        || now.upper_us()
            >= snapshot
                .authority_valid_until_us
                .min(snapshot.refresh_after_us)
    {
        return None;
    }
    Some(
        snapshot.state == EntitlementState::Active
            && now.lower_us() >= snapshot.effective_from_us
            && now.upper_us() < snapshot.effective_until_us,
    )
}

/// Promotion and Wheel share the native gate's transaction-scoped Premium decision.
pub struct DailyRewardPremium<'a>(pub Option<&'a SpellPremiumCoordinator>);

impl super::AdmissionOwners<'_, '_, '_> {
    /// PREM-WIRE-1: the Premium gate of `account` (PREMIUM-ACTIVATION-0 §1.2) for MAGIC-CAST-1
    /// §4.6, GUILD-1 and HOUSE-1a: see [`SpellPremiumCoordinator::with_premium_gate`]. A node
    /// without the Premium reads gives `NotCurrent`.
    ///
    /// # Errors
    /// Only when `operation` ran with `NotActivated` and its transaction did not commit.
    pub async fn with_premium_gate<T, F>(
        &self,
        account: [u8; 16],
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        F: PremiumGateOperation<T>,
    {
        match self.premium_coordinator {
            Some(coordinator) => {
                PremiumGateOwner::with_premium_gate(coordinator, account, operation).await
            }
            None => Ok(run_delivered(operation, PremiumStatus::NotCurrent).await),
        }
    }

    /// The multi-account Premium gate: see [`SpellPremiumCoordinator::with_premium_batch_gate`].
    /// Every account is `NotCurrent` on a node without the Premium reads.
    ///
    /// # Errors
    /// Only when `operation` ran with `NotActivated` and its transaction did not commit.
    pub async fn with_premium_batch_gate<T, F>(
        &self,
        accounts: &[[u8; 16]],
        operation: F,
    ) -> Result<T, DurabilityError>
    where
        T: Send,
        F: PremiumBatchGateOperation<T>,
    {
        match self.premium_coordinator {
            Some(coordinator) => {
                PremiumGateOwner::with_premium_batch_gate(coordinator, accounts, operation).await
            }
            None => {
                let statuses = accounts.iter().map(|_| PremiumStatus::NotCurrent).collect();
                Ok(operation(statuses, None).await)
            }
        }
    }

    /// The Premium gate of `account` for a consumer with no pre-delivery rule (Premium areas,
    /// purchases, chat): open only for `Current`. Closed on a node without the Premium reads.
    pub async fn premium_gate(&self, account: [u8; 16]) -> PremiumGate {
        match self.premium_coordinator {
            Some(coordinator) => coordinator.premium_gate(account).await,
            None => PremiumGate::CLOSED,
        }
    }
}
