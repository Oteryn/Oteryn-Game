//! PREM-WIRE-1: the spell casts read the one Premium fence of Game, the PREM-1
//! [`PremiumConsumer`] the node's [`PremiumRefresher`](crate::premium::refresh::PremiumRefresher)
//! pulls, fences and proves (PREMIUM-DELIVERY-0 §6). There is no second Premium store: a view
//! reads the consumer live at every use, so a failed pull, a revocation, a lapsed lease or a lost
//! clock closes it at once, and a restart reconstructs nothing.
//!
//! [`SpellPremiumCoordinator::premium_gate`] and [`ComposedFreshAdmission::premium_gate`] are the
//! account-level reads, for Premium-gated decisions that are not spell casts. Every read needs a
//! registered trusted clock owner; without one every account reads Free.
use super::{
    AdmissionRetryBudget, ComposedFreshAdmission,
    owner_copy::AccessCopy,
    spell_access_facts::{AccessFactsError, CurrentSpellAccessOwner, owner_registration},
};
use crate::domain::premium::{PreDelivery, PremiumGate, PremiumStatus};
mod promotion_gate;

pub(super) struct DailyRewardPremium<'a>(pub(super) Option<&'a SpellPremiumCoordinator>);
use crate::durability::premium_activation_latch::{
    EmptyLatchHeld, PreDeliveryBypass, PremiumActivationLatch, PremiumActivationRead, PremiumGateTx,
};
use crate::durability::premium_fence::{EntitlementState, PremiumAccountRecord};
use crate::durability::{
    DurabilityError, DurabilityRoot, item_transfer::CurrentCharacterItemFence,
};
use crate::foundation::{ExactActorRef, GameSessionId, GameSessionState};
use crate::premium::client::PremiumSnapshotClient;
use crate::premium::{PremiumConsumer, TrustedNow};
use crate::spell::owned_cast_facts::{AccessProjections, CastFactsBinding, CurrentProjection};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
#[cfg(test)]
pub(super) use tests::purchase_fixture;
/// Explicit registration from a genuine independent trusted clock owner. SystemTime, database
/// receipt time and a readiness field with guessed zero uncertainty cannot implement this port.
pub mod clock_registration {
    pub trait Registered {}
}
pub trait RegisteredPremiumClock: clock_registration::Registered + Send + Sync {
    /// The current trusted window (consumer contract §7), or `None` while unsynchronized.
    fn read_current_window(&self) -> Option<TrustedNow>;
}
/// The production clock owner: the kernel's NTP-disciplined clock and its maximum error
/// (PREMIUM-ACTIVATION-0 §1.1), read at every use.
pub struct SystemTrustedClock;
impl clock_registration::Registered for SystemTrustedClock {}
impl RegisteredPremiumClock for SystemTrustedClock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        crate::premium::clock::system_trusted_now()
    }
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
    activation: Option<PremiumActivation>,
    held: OnceLock<PremiumActivationLatch>,
}
impl PremiumDelivery {
    pub fn new(activation: Option<PremiumActivation>) -> Self {
        Self {
            activation,
            held: OnceLock::new(),
        }
    }
    fn hold(&self, latch: PremiumActivationLatch) {
        let _ = self.held.set(latch);
    }
    /// §1.2 step 1, from memory: `Some(now)` only when a row is held, it is the configured
    /// activation, the clock reads and the whole window is at or after `S`. `None` otherwise.
    fn delivered_now(&self, now: Option<TrustedNow>) -> Option<TrustedNow> {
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
enum EmptyLatch {
    NotActivated,
    NotCurrent,
    Latch { now: TrustedNow },
}
use crate::durability::premium_activation_latch::PremiumGateOwner;
pub use crate::durability::premium_activation_latch::{
    PremiumBatchGateOperation, PremiumGateOperation,
};

/// What the gate settled for one command: the bypass applied in its transaction, or handed back
/// with whether a held row decides the status.
enum Settled<B: PreDeliveryBypass> {
    Applied(B::Output),
    Decided { bypass: B, delivered: bool },
}
/// An operation with a status decided after delivery: no transaction.
async fn run_delivered<T, F: PremiumGateOperation<T>>(
    operation: F,
    status: PremiumStatus<'static>,
) -> T {
    operation(status, None).await
}
/// The operation as the latch read's pre-delivery bypass.
struct GateBypass<T, F> {
    operation: F,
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
struct BatchBypass<T, F> {
    accounts: usize,
    operation: F,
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

    /// Wheel may remove installed bonuses only on a known eligibility result.
    fn wheel_premium_current(&self) -> Option<bool> {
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
/// The Premium projection of `account` for `binding`, read live: present only once Premium has
/// been delivered and for current authority, valid in the owner's monotonic domain (`now`) until
/// the benefit ends. The remaining time is taken from the conservative upper bound of the trusted
/// window.
fn premium_projection(
    consumer: &PremiumConsumer,
    clock: &dyn RegisteredPremiumClock,
    delivery: &PremiumDelivery,
    account: [u8; 16],
    binding: &CastFactsBinding,
    now: u64,
) -> Option<CurrentProjection<bool>> {
    let trusted = delivery.delivered_now(clock.read_current_window())?;
    let current = consumer.current_premium(account, Some(trusted))?;
    let remaining = u64::try_from(current.benefit_until_us.checked_sub(trusted.upper_us())?)
        .ok()
        .filter(|remaining| *remaining > 0)?;
    Some(CurrentProjection {
        binding: binding.clone(),
        authority_revision: current.authority_revision,
        valid_until_micros: now.checked_add(remaining)?,
        value: true,
    })
}
impl owner_registration::Registered for RegisteredSpellAccessOwner {}
impl CurrentSpellAccessOwner for RegisteredSpellAccessOwner {
    fn account_id(&self) -> Option<[u8; 16]> {
        match self {
            Self::Unavailable { account } => *account,
            Self::Premium { account, .. } => Some(*account),
        }
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        Ok(match self {
            Self::Unavailable { .. } => AccessProjections::default(),
            Self::Premium {
                account,
                consumer,
                clock,
                delivery,
            } => AccessProjections {
                premium: premium_projection(
                    consumer,
                    clock.as_ref(),
                    delivery,
                    *account,
                    binding,
                    now,
                ),
                ..AccessProjections::default()
            },
        })
    }

    fn read_familiar_restore_denial(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Option<CurrentProjection<()>> {
        let Self::Premium {
            account,
            consumer,
            clock,
            delivery,
        } = self
        else {
            return None;
        };
        let trusted = delivery.delivered_now(clock.read_current_window())?;
        let denial = consumer.current_premium_denial(*account, trusted)?;
        let remaining =
            u64::try_from(denial.valid_until_us.checked_sub(trusted.upper_us())?).ok()?;
        Some(CurrentProjection {
            binding: binding.clone(),
            authority_revision: denial.authority_revision,
            valid_until_micros: now.checked_add(remaining)?,
            value: (),
        })
    }
}
impl owner_registration::Registered for Arc<RegisteredSpellAccessOwner> {}
impl CurrentSpellAccessOwner for Arc<RegisteredSpellAccessOwner> {
    fn account_id(&self) -> Option<[u8; 16]> {
        self.as_ref().account_id()
    }
    fn read_current(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Result<AccessProjections, AccessFactsError> {
        self.as_ref().read_current(binding, now)
    }

    fn read_familiar_restore_denial(
        &self,
        binding: &CastFactsBinding,
        now: u64,
    ) -> Option<CurrentProjection<()>> {
        self.as_ref().read_familiar_restore_denial(binding, now)
    }
}
/// The node's Premium reads: the one PREM-1 consumer, the registered trusted clock owner, the
/// configured activation and the durable activation latch.
pub struct SpellPremiumCoordinator {
    consumer: Arc<PremiumConsumer>,
    clock: Option<Arc<dyn RegisteredPremiumClock>>,
    delivery: Arc<PremiumDelivery>,
    latch: Option<DurabilityRoot>,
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

    pub(super) fn read_now(&self) -> Option<TrustedNow> {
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
    pub(super) async fn market_premium_gate(
        &self,
        account: [u8; 16],
    ) -> Result<bool, DurabilityError> {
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

    pub(super) fn market_premium_current(&self, account: [u8; 16]) -> bool {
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
    pub(super) async fn restoration_premium_current(&self, account: [u8; 16]) -> Option<bool> {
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
    pub(super) fn current_premium(&self, account: [u8; 16]) -> bool {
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
async fn premium_binding_checkout<T, F: Future<Output = Result<T, DurabilityError>>>(
    budget: Option<&AdmissionRetryBudget<'_>>,
    mut read: impl FnMut() -> F,
) -> Result<T, DurabilityError> {
    loop {
        if let Some(budget) = budget {
            budget.check_deadline()?;
        }
        let result = read().await;
        if let Some(budget) = budget
            && result
                .as_ref()
                .is_err_and(|error| error.is_holder_unavailable())
            && budget
                .retries_unavailable(super::AdmissionRefusal::Unavailable)
                .await
        {
            continue;
        }
        return result;
    }
}

#[cfg(test)]
#[test]
fn review_admission_premium_binding_retries_both_reads() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let mut id = [0x40; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            let budget = super::AdmissionRetryBudget::new(&GameSessionId::decode(&id)?);
            for expected in [true, false] {
                let reads = std::cell::Cell::new(0);
                let actual = premium_binding_checkout(Some(&budget), || async {
                    reads.set(reads.get() + 1);
                    if reads.get() == 1 {
                        Err(DurabilityError::RootNotReady)
                    } else {
                        Ok(expected)
                    }
                })
                .await;
                assert!(matches!(actual, Ok(value) if value == expected));
            }
            tokio::time::sleep_until(budget.deadline).await;
            let expired_reads = std::cell::Cell::new(0);
            let expired = premium_binding_checkout(Some(&budget), || async {
                expired_reads.set(expired_reads.get() + 1);
                Ok(())
            })
            .await;
            assert_eq!(
                expired_reads.get(),
                0,
                "expired Premium binding operation started"
            );
            assert!(matches!(
                expired,
                Err(DurabilityError::RootPassDeadlineExceeded)
            ));
            Ok(())
        })
}

/// Private binding produced only by actual session/Character/recovery/node/owner reads below.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PremiumOwnerBinding {
    account: [u8; 16],
    actor: ExactActorRef,
    session: GameSessionId,
    fence: CurrentCharacterItemFence,
    character_revision: u64,
    content_digest: [u8; 32],
    placement_identity: [u8; 16],
    placement_revision: u64,
    player_revision: u64,
    equipment: crate::durability::character_equipment::EquipmentSnapshot,
    build: crate::durability::character_build::DurableBuildState,
    level: u32,
    promoted: bool,
}
impl ComposedFreshAdmission<'_, '_, '_> {
    async fn current_premium_binding(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Option<PremiumOwnerBinding> {
        let active = self.active_generation?;
        let digest = active.identity().server_artifact_digest();
        let held = match self.states.owner_copies.access(session) {
            // Only the connection the copy was read under may use it.
            Some(held) if held.facts.equipment.content_digest == digest => self
                .states
                .spell_states
                .lock()
                .await
                .current_cooldown_transport(
                    actor,
                    session,
                    held.facts.fence.connection_generation.get(),
                )
                .then_some(held),
            _ => None,
        };
        let access = match held {
            Some(held) => held,
            None => self.read_access_facts(session, digest, budget).await?,
        };
        let raw = &access.facts;
        let runtime = self.runtime.lock().await;
        let scope = runtime.binding().runtime_scope();
        if raw.fence.runtime_scope != scope
            || raw.fence.scope_ownership_generation != runtime.binding().scope_generation()
            || runtime.content_pin().server_artifact_digest() != digest
        {
            return None;
        }
        let physical = runtime.player_control_facts(actor, session).ok()?;
        if physical.control_loss.is_some() {
            return None;
        }
        // A read: a retained cast attempt reserves the actor until its retry settles, and that
        // retry needs this binding for its Premium access (the transition itself is skipped).
        let states = self.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session)?;
        let player_revision = state.revision();
        Some(PremiumOwnerBinding {
            account: raw.account,
            actor,
            session,
            fence: raw.fence,
            character_revision: raw.equipment.character_revision,
            content_digest: digest,
            placement_identity: physical.placement_identity,
            placement_revision: physical.placement_revision,
            player_revision,
            equipment: raw.equipment.clone(),
            build: raw.build.clone(),
            level: raw.level,
            promoted: access.promoted,
        })
    }
    /// Reads what [`Self::current_premium_binding`] needs and keeps it for the session.
    async fn read_access_facts(
        &self,
        session: GameSessionId,
        digest: [u8; 32],
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Option<Arc<AccessCopy>> {
        use crate::durability::character_authority::CharacterAuthorityError;
        use crate::durability::character_equipment::EquipmentError;
        use crate::durability::character_progression::CharacterProgressionError;
        let note = self.states.owner_copies.note(session);
        let gameplay = premium_binding_checkout(budget, || async {
            self.root
                .read_gameplay_fence_matching(self.character, session, |current| {
                    current.session_state() == GameSessionState::Active
                })
                .await
                .map_err(|error| match error {
                    CharacterAuthorityError::Unavailable(error) => error,
                    _ => DurabilityError::Unavailable,
                })
        })
        .await
        .ok()??;
        if gameplay.runtime_scope.world_id() != self.world_id {
            return None;
        }
        // The equipment read re-proves the fence and the Character's account
        // against the current session in one transaction.
        let raw = premium_binding_checkout(budget, || async {
            self.root
                .read_lifecycle_durable_facts(self.character, self.holder, &gameplay, digest)
                .await
                .map_err(|error| match error {
                    EquipmentError::Durability(error) => error,
                    _ => DurabilityError::Unavailable,
                })
        })
        .await
        .ok()?;
        let promoted = premium_binding_checkout(budget, || async {
            self.root
                .read_promotion_for_session(self.character, self.holder, raw.fence)
                .await
                .map_err(|error| match error {
                    CharacterProgressionError::Unavailable(error) => error,
                    _ => DurabilityError::Unavailable,
                })
        })
        .await
        .ok()?;
        if raw.equipment.character_revision != gameplay.expected_character_revision.get() {
            return None;
        }
        let read = Arc::new(AccessCopy {
            facts: raw,
            promoted,
        });
        self.states.owner_copies.install_access(note, &read);
        Some(read)
    }
    /// Apply the account transition only to the genuine current actor, after all current
    /// SQL reads and before source caster facts are sampled. Pending accepted snapshots freeze.
    pub(super) async fn apply_refreshed_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &impl CurrentSpellAccessOwner,
        budget: Option<&AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Result<bool, AccessFactsError> {
        let current = self
            .current_premium_binding(actor, session, budget)
            .await
            .ok_or(AccessFactsError::Unavailable(
                "current Premium transition owners",
            ))?;
        self.apply_spell_access_binding(current, access, budget, generation)
            .await
    }

    async fn apply_spell_access_binding(
        &self,
        current: PremiumOwnerBinding,
        access: &impl CurrentSpellAccessOwner,
        budget: Option<&AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Result<bool, AccessFactsError> {
        let PremiumOwnerBinding { actor, session, .. } = current;
        if access
            .account_id()
            .is_some_and(|account| account != current.account)
        {
            return Err(AccessFactsError::Unavailable(
                "Premium transition account changed",
            ));
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some(budget) = budget {
            budget
                .check_deadline()
                .map_err(AccessFactsError::Durability)?;
        }
        if generation.is_some_and(|generation| {
            generation != current.fence.connection_generation.get()
                || !states.current_cooldown_transport(actor, session, generation)
        }) {
            return Err(AccessFactsError::Unavailable(
                "Premium transition transport changed",
            ));
        }
        if states.has_pending_spell_commit(actor, session) {
            return Ok(false);
        }
        if runtime.content_pin().server_artifact_digest() != current.content_digest
            || runtime.binding().scope_generation() != current.fence.scope_ownership_generation
            || current.fence.runtime_scope != runtime.binding().runtime_scope()
        {
            return Err(AccessFactsError::Unavailable(
                "Premium transition scope/Content changed",
            ));
        }
        let physical = runtime
            .player_control_facts(actor, session)
            .map_err(|_| AccessFactsError::Unavailable("Premium transition current actor"))?;
        if physical.control_loss.is_some()
            || physical.placement_identity != current.placement_identity
            || physical.placement_revision != current.placement_revision
        {
            return Err(AccessFactsError::Unavailable(
                "Premium transition placement changed",
            ));
        }
        let state =
            states
                .get_mut(&runtime, actor, session)
                .ok_or(AccessFactsError::Unavailable(
                    "Premium transition current player",
                ))?;
        if state.revision() != current.player_revision {
            return Err(AccessFactsError::Unavailable(
                "Premium transition player changed",
            ));
        }
        let now = self.owner_now().get();
        let binding = CastFactsBinding {
            actor,
            session,
            character: *current.fence.character_id.as_bytes(),
            character_revision: current.character_revision,
            lease_generation: current.fence.character_lease_generation,
            connection_generation: current.fence.connection_generation.get(),
            player_revision: current.player_revision,
            content_digest: current.content_digest,
            equipment_revision: current.equipment.revision,
        };
        let projections = access.read_current(&binding, now)?;
        let facts = crate::spell::owned_cast_facts::OwnedCastFacts::from_owner_reads(
            binding,
            current.build,
            current.level,
            current.equipment,
            projections,
        )?;
        states
            .apply_current_premium(&runtime, actor, session, &facts, now, current.promoted)
            .map_err(|_| AccessFactsError::Unavailable("Premium transition refused"))
    }

    pub(super) async fn refresh_wheel_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: Option<u64>,
    ) -> Option<(bool, bool)> {
        let coordinator = self.premium_coordinator?;
        let current = self.current_premium_binding(actor, session, None).await?;
        if generation
            .is_some_and(|generation| generation != current.fence.connection_generation.get())
        {
            return None;
        }
        let _ = coordinator.premium_gate(current.account).await;
        let access = coordinator.view(current.account);
        let promoted = current.promoted;
        let Some(premium) = access.wheel_premium_current() else {
            // An authoritative lack of promotion is sufficient to disable the Wheel.
            return (!promoted).then_some((false, false));
        };
        self.apply_spell_access_binding(current, &access, None, generation)
            .await
            .ok()?;
        Some((promoted, premium))
    }
    pub(super) async fn refresh_and_apply_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.refresh_and_apply_spell_access_with_budget(actor, session, None)
            .await
    }

    pub(super) fn refresh_and_apply_spell_access_with_budget<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        self.refresh_and_apply_spell_access_for_transport(actor, session, budget, None)
    }

    pub(super) fn refresh_and_apply_spell_access_for_transport<'a>(
        &'a self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&'a AdmissionRetryBudget<'_>>,
        generation: Option<u64>,
    ) -> Pin<Box<dyn Future<Output = Arc<RegisteredSpellAccessOwner>> + Send + 'a>> {
        Box::pin(async move {
            let view = self
                .refresh_spell_access_with_budget(actor, session, budget)
                .await;
            if self
                .apply_refreshed_spell_access(actor, session, &view, budget, generation)
                .await
                .is_err()
            {
                return Arc::new(RegisteredSpellAccessOwner::Unavailable {
                    account: view.account_id(),
                });
            }
            view
        })
    }
    /// The account selector is derived from current Game owners, never the client or caller.
    pub(super) async fn refresh_spell_access(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RegisteredSpellAccessOwner> {
        self.refresh_spell_access_with_budget(actor, session, None)
            .await
    }

    async fn refresh_spell_access_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: Option<&AdmissionRetryBudget<'_>>,
    ) -> Arc<RegisteredSpellAccessOwner> {
        let Some(coordinator) = self.premium_coordinator else {
            return Arc::new(RegisteredSpellAccessOwner::unavailable());
        };
        let Some(current) = self.current_premium_binding(actor, session, budget).await else {
            return Arc::new(RegisteredSpellAccessOwner::unavailable());
        };
        if budget.is_some_and(|budget| budget.check_deadline().is_err()) {
            return Arc::new(RegisteredSpellAccessOwner::Unavailable {
                account: Some(current.account),
            });
        }
        // Settle delivery (§1.2 steps 2-6) before the view reads the latch from memory.
        let _ = coordinator.premium_gate(current.account).await;
        coordinator.view(current.account)
    }
    /// PREM-WIRE-1: the Premium gate of `account` (PREMIUM-ACTIVATION-0 §1.2) for MAGIC-CAST-1
    /// §4.6, GUILD-1 and HOUSE-1a: see [`SpellPremiumCoordinator::with_premium_gate`]. A node
    /// without the Premium reads gives `NotCurrent`.
    ///
    /// # Errors
    /// Only when `operation` ran with `NotActivated` and its transaction did not commit.
    #[allow(
        dead_code,
        reason = "the gate of MAGIC-CAST-1 §4.6, GUILD-1 and HOUSE-1a pre-delivery bypasses"
    )]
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
    #[allow(
        dead_code,
        reason = "the gate of the GUILD-1 daily job and HOUSE-1a settlement"
    )]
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
    /// The account admitted with `session` on this node, from its Premium registration: the
    /// account a session's Premium gate reads.
    pub fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        self.states
            .premium_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .account_of(session)
    }
    /// The Premium gate of the account admitted with `session`: closed for a session holding no
    /// Premium registration.
    pub async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        match self.session_account(session) {
            Some(account) => self.premium_gate(account).await,
            None => PremiumGate::CLOSED,
        }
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

async fn auction_premium_statuses<F, Fut>(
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    pub(in crate::gameplay_transport) mod purchase_fixture;
    use super::*;
    use crate::domain::premium::PremiumRefusal;
    use crate::durability::premium_fence::{EntitlementState, PremiumEvidence};
    use std::sync::Mutex;

    const ACCOUNT: [u8; 16] = [1; 16];
    /// 2026-10-01T00:00:00Z in Unix microseconds.
    const T0: i64 = 1_790_812_800_000_000;
    const MINUTE: i64 = 60_000_000;

    struct TestClock(Mutex<Option<TrustedNow>>);
    impl clock_registration::Registered for TestClock {}
    impl RegisteredPremiumClock for TestClock {
        fn read_current_window(&self) -> Option<TrustedNow> {
            *self.0.lock().unwrap()
        }
    }
    fn clock_at(now_us: i64) -> Arc<TestClock> {
        Arc::new(TestClock(Mutex::new(TrustedNow::new(now_us, 1_000_000))))
    }
    /// Evidence issued at `T0` with a one-hour lease and `refresh_after` at 30 minutes.
    fn evidence(state: EntitlementState, effective_until_us: i64) -> PremiumEvidence {
        PremiumEvidence {
            account_id: ACCOUNT,
            producer_revision: "1".repeat(40),
            producer_profile: crate::premium::PRODUCER_PROFILE.to_owned(),
            product_id: crate::premium::PRODUCT_ID.to_owned(),
            product_version: crate::premium::PRODUCT_VERSION,
            entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".to_owned()),
            state,
            lifecycle_revision: 1,
            authority_revision: 7,
            effective_from_us: T0 - 30 * 24 * 60 * MINUTE,
            effective_until_us,
            authority_issued_at_us: T0,
            authority_valid_until_us: T0 + 60 * MINUTE,
            refresh_after_us: T0 + 30 * MINUTE,
        }
    }
    fn proven(state: EntitlementState, effective_until_us: i64) -> Arc<PremiumConsumer> {
        let consumer = Arc::new(PremiumConsumer::default());
        consumer.prove_for_test(evidence(state, effective_until_us));
        consumer
    }
    fn binding() -> CastFactsBinding {
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(87);
        CastFactsBinding {
            actor,
            session,
            character: [3; 16],
            character_revision: 1,
            lease_generation: 1,
            connection_generation: 1,
            player_revision: 1,
            content_digest: [4; 32],
            equipment_revision: 1,
        }
    }
    const FAR: i64 = T0 + 30 * 24 * 60 * MINUTE;
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn auction_bidders_with_disjoint_windows_share_the_post_refresh_clock() {
        use crate::durability::premium_fence::PremiumFenceView;
        use std::cell::Cell;

        let later = T0 + 2 * MINUTE;
        let clock = Cell::new(T0);
        let reads = Cell::new(0);
        let second = [2; 16];
        let statuses = block_on(auction_premium_statuses(
            &[ACCOUNT, second],
            |account| {
                let mut snapshot = evidence(EntitlementState::Active, T0 + MINUTE);
                if account == second {
                    clock.set(later);
                    snapshot.account_id = second;
                    snapshot.effective_from_us = later;
                    snapshot.effective_until_us = later + MINUTE;
                    snapshot.authority_issued_at_us = later;
                }
                std::future::ready(Ok((
                    PremiumAccountRecord {
                        fence: Some(PremiumFenceView {
                            latest: snapshot,
                            conflicting: false,
                        }),
                        conflicting: false,
                    },
                    1,
                )))
            },
            || {
                reads.set(reads.get() + 1);
                TrustedNow::new(clock.get(), 0)
            },
        ))
        .unwrap();
        assert_eq!(reads.get(), 1);
        assert!(matches!(
            statuses.as_slice(),
            [PremiumStatus::NotCurrent, PremiumStatus::Current]
        ));
    }

    fn activation(switch_over_us: i64) -> PremiumActivation {
        PremiumActivation {
            activation_id: "premium-activation-1".to_owned(),
            switch_over_us,
        }
    }
    fn latch(activation_id: &str, switch_over_us: i64) -> PremiumActivationLatch {
        PremiumActivationLatch {
            activation_id: activation_id.to_owned(),
            switch_over_us,
            latched_at_us: switch_over_us,
        }
    }
    /// A coordinator on a deployment where Premium was delivered at `T0 - MINUTE`.
    fn delivered(
        consumer: Arc<PremiumConsumer>,
        clock: Option<Arc<dyn RegisteredPremiumClock>>,
    ) -> SpellPremiumCoordinator {
        let coordinator =
            SpellPremiumCoordinator::new(consumer, clock, Some(activation(T0 - MINUTE)), None);
        coordinator
            .delivery
            .hold(latch("premium-activation-1", T0 - MINUTE));
        coordinator
    }
    fn gate(coordinator: &SpellPremiumCoordinator, account: [u8; 16]) -> PremiumGate {
        block_on(coordinator.premium_gate(account))
    }
    fn status_name(coordinator: &impl PremiumGateOwner) -> &'static str {
        block_on(coordinator.with_premium_gate(ACCOUNT, |status, tx| {
            Box::pin(async move {
                match (status, tx.is_some()) {
                    (PremiumStatus::NotActivated(_), _) => "not-activated",
                    (PremiumStatus::Current, false) => "current",
                    (PremiumStatus::NotCurrent, false) => "not-current",
                    _ => "transaction",
                }
            })
        }))
        .unwrap()
    }

    #[test]
    fn a_proven_current_account_opens_the_gate_and_the_spell_projection() {
        let clock = clock_at(T0 + MINUTE);
        let coordinator = delivered(proven(EntitlementState::Active, FAR), Some(clock));
        assert_eq!(gate(&coordinator, ACCOUNT).require(), Ok(()));
        assert_eq!(status_name(&coordinator), "current");
        let view = coordinator.view(ACCOUNT);
        assert_eq!(view.premium_gate(), gate(&coordinator, ACCOUNT));
        let projection = view
            .read_current(&binding(), 5_000)
            .unwrap()
            .premium
            .unwrap();
        assert!(projection.value);
        assert_eq!(projection.authority_revision, 7);
        // Valid until `refresh_after`, from the window's upper bound, in the owner's domain.
        assert_eq!(
            projection.valid_until_micros,
            5_000 + u64::try_from(29 * MINUTE - 1_000_000).unwrap()
        );
        assert!(projection.current(&binding(), projection.valid_until_micros - 1));
        assert!(!projection.current(&binding(), projection.valid_until_micros));
    }

    #[test]
    fn unknown_expired_and_every_other_class_fail_closed() {
        let ended = [
            (EntitlementState::Expired, FAR, T0 + MINUTE),
            (EntitlementState::Revoked, FAR, T0 + MINUTE),
            (EntitlementState::None, FAR, T0 + MINUTE),
            (EntitlementState::NotYetEffective, FAR, T0 + MINUTE),
            // effective_until passed, refresh_after passed, the authority lease lapsed.
            (EntitlementState::Active, T0 + 10 * MINUTE, T0 + 10 * MINUTE),
            (EntitlementState::Active, FAR, T0 + 30 * MINUTE),
            (EntitlementState::Active, FAR, T0 + 60 * MINUTE),
        ];
        for (state, until, now) in ended {
            let coordinator = delivered(proven(state, until), Some(clock_at(now)));
            assert_eq!(
                gate(&coordinator, ACCOUNT).require(),
                Err(PremiumRefusal::NotCurrent)
            );
            let access = coordinator
                .view(ACCOUNT)
                .read_current(&binding(), 1)
                .unwrap();
            assert!(access.premium.is_none());
        }
        // An unknown account, and the same proven account on another account's gate.
        let coordinator = delivered(
            proven(EntitlementState::Active, FAR),
            Some(clock_at(T0 + MINUTE)),
        );
        assert_eq!(gate(&coordinator, [2; 16]), PremiumGate::CLOSED);
        // A failed pull and a released account close it at once, for views already issued.
        let view = coordinator.view(ACCOUNT);
        let ticket = coordinator.consumer().ticket();
        coordinator.consumer().pull_failed(ACCOUNT, ticket);
        assert_eq!(view.premium_gate(), PremiumGate::CLOSED);
        assert!(view.read_current(&binding(), 1).unwrap().premium.is_none());
        let coordinator = delivered(
            proven(EntitlementState::Active, FAR),
            Some(clock_at(T0 + MINUTE)),
        );
        let view = coordinator.view(ACCOUNT);
        coordinator.consumer().release(ACCOUNT);
        assert_eq!(view.premium_gate(), PremiumGate::CLOSED);
    }

    #[test]
    fn no_clock_owner_a_lost_clock_and_a_restart_fail_closed() {
        // No registered clock owner: every view is unavailable.
        let unclocked = delivered(proven(EntitlementState::Active, FAR), None);
        assert_eq!(gate(&unclocked, ACCOUNT), PremiumGate::CLOSED);
        assert!(matches!(
            unclocked.view(ACCOUNT).as_ref(),
            RegisteredSpellAccessOwner::Unavailable { account: Some(a) } if *a == ACCOUNT
        ));
        assert_eq!(
            RegisteredSpellAccessOwner::unavailable().premium_gate(),
            PremiumGate::CLOSED
        );
        // A clock that loses synchronization closes views already issued.
        let clock = clock_at(T0 + MINUTE);
        let coordinator = delivered(proven(EntitlementState::Active, FAR), Some(clock.clone()));
        let view = coordinator.view(ACCOUNT);
        assert!(view.premium_gate().premium_current());
        *clock.0.lock().unwrap() = None;
        assert_eq!(view.premium_gate(), PremiumGate::CLOSED);
        assert!(view.read_current(&binding(), 1).unwrap().premium.is_none());
        // A restart: a fresh consumer holds nothing proven.
        let restarted = delivered(Arc::default(), Some(clock_at(T0 + MINUTE)));
        assert_eq!(gate(&restarted, ACCOUNT), PremiumGate::CLOSED);
    }

    #[test]
    fn the_status_is_current_only_after_delivery_of_the_configured_activation() {
        let consumer = || proven(EntitlementState::Active, FAR);
        let clock = || -> Option<Arc<dyn RegisteredPremiumClock>> { Some(clock_at(T0 + MINUTE)) };
        // No activation configured: closed without a read, and no transaction without the latch.
        let free = SpellPremiumCoordinator::new(consumer(), clock(), None, None);
        assert_eq!(gate(&free, ACCOUNT), PremiumGate::CLOSED);
        assert_eq!(status_name(&free), "not-current");
        // An activation but no latch read: Premium is not current.
        let unread = SpellPremiumCoordinator::new(consumer(), clock(), Some(activation(T0)), None);
        assert_eq!(status_name(&unread), "not-current");
        // A held row of another activation, or one whose window is not wholly after `S`.
        let other = SpellPremiumCoordinator::new(consumer(), clock(), Some(activation(T0)), None);
        other.delivery.hold(latch("premium-activation-0", T0));
        assert_eq!(status_name(&other), "not-current");
        let early =
            SpellPremiumCoordinator::new(consumer(), clock(), Some(activation(T0 + MINUTE)), None);
        early
            .delivery
            .hold(latch("premium-activation-1", T0 + MINUTE));
        assert_eq!(status_name(&early), "not-current");
        // The held row of the configured activation, with the window after `S`.
        let current = delivered(consumer(), clock());
        assert_eq!(status_name(&current), "current");
        // A held row is never undone by a later, different latch.
        current.delivery.hold(latch("premium-activation-0", T0));
        assert_eq!(status_name(&current), "current");
    }

    /// P20: only a delivered deployment with a clock reads an ended entitlement.
    #[test]
    fn an_ended_entitlement_is_read_only_after_delivery() {
        let clock = || -> Option<Arc<dyn RegisteredPremiumClock>> { Some(clock_at(T0 + MINUTE)) };
        for state in [
            EntitlementState::Expired,
            EntitlementState::Revoked,
            EntitlementState::None,
        ] {
            assert!(delivered(proven(state, FAR), clock()).premium_entitlement_ended(ACCOUNT));
        }
        // effective_until surely passed.
        let lapsed = delivered(proven(EntitlementState::Active, T0), clock());
        assert!(lapsed.premium_entitlement_ended(ACCOUNT));
        // Current, unknown, undelivered or unclocked: not ended.
        let active = || proven(EntitlementState::Active, FAR);
        assert!(!delivered(active(), clock()).premium_entitlement_ended(ACCOUNT));
        assert!(!delivered(active(), clock()).premium_entitlement_ended([2; 16]));
        let expired = || proven(EntitlementState::Expired, FAR);
        assert!(!delivered(expired(), None).premium_entitlement_ended(ACCOUNT));
        let unread = SpellPremiumCoordinator::new(expired(), clock(), Some(activation(T0)), None);
        assert!(!unread.premium_entitlement_ended(ACCOUNT));
        let free = SpellPremiumCoordinator::new(expired(), clock(), None, None);
        assert!(!free.premium_entitlement_ended(ACCOUNT));
    }

    fn batch_names(
        coordinator: &impl PremiumGateOwner,
        accounts: &[[u8; 16]],
    ) -> Vec<&'static str> {
        block_on(
            coordinator.with_premium_batch_gate(accounts, |statuses, tx| {
                Box::pin(async move {
                    let in_tx = tx.is_some();
                    statuses
                        .into_iter()
                        .map(|status| match (status, in_tx) {
                            (PremiumStatus::NotActivated(_), _) => "not-activated",
                            (PremiumStatus::Current, false) => "current",
                            (PremiumStatus::NotCurrent, false) => "not-current",
                            _ => "transaction",
                        })
                        .collect()
                })
            }),
        )
        .unwrap()
    }

    #[test]
    fn the_batch_gate_classifies_every_account_in_order_under_one_decision() {
        let clock = || -> Option<Arc<dyn RegisteredPremiumClock>> { Some(clock_at(T0 + MINUTE)) };
        let current = delivered(proven(EntitlementState::Active, FAR), clock());
        // N accounts, one of them ineligible, in the order given; none runs in a transaction.
        assert_eq!(
            batch_names(&current, &[ACCOUNT, [2; 16], ACCOUNT, [3; 16]]),
            ["current", "not-current", "current", "not-current"]
        );
        assert_eq!(batch_names(&current, &[]), Vec::<&str>::new());
        // An ineligible proven account: every account reads not current.
        let expired = delivered(proven(EntitlementState::Expired, FAR), clock());
        assert_eq!(
            batch_names(&expired, &[ACCOUNT, [2; 16]]),
            ["not-current", "not-current"]
        );
        // Not delivered, without the latch: every account is not current.
        let unread = SpellPremiumCoordinator::new(
            proven(EntitlementState::Active, FAR),
            clock(),
            Some(activation(T0)),
            None,
        );
        assert_eq!(
            batch_names(&unread, &[ACCOUNT, [2; 16]]),
            ["not-current", "not-current"]
        );
    }
}
