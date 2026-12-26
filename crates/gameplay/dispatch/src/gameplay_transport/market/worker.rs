//! Keeps the Market memory of this Channel right and runs the due jobs of the World.
use super::host::{ComposedFreshAdmission, durability_error_token, operator_event};
use crate::durability::DurabilityError;
use crate::durability::market::{FeedPlace, LIFETIME_US, MarketFeed};
use crate::foundation::RuntimeScopeRefV1;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

/// One round per Channel per second.
const ROUND_EVERY: Duration = Duration::from_secs(1);
/// A slow round is followed by a pause of this many times its length, up to [`RETRY_AFTER`].
const REST_PER_ROUND: u32 = 4;
/// The pause after a failed read.
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// The pause when the World has more than the memory may hold.
const RETRY_LARGE_AFTER: Duration = Duration::from_secs(600);
/// The jobs of the World leave the rounds their turn after this time.
const JOBS_FOR: Duration = Duration::from_secs(3);
/// The time of one step of the jobs.
const JOB_STEP: Duration = Duration::from_secs(5);

/// Why a round did not end.
#[derive(Debug)]
pub(in crate::gameplay_transport) enum Unread {
    /// The World has more than the memory may hold.
    TooLarge,
    Failed(DurabilityError),
}

impl From<DurabilityError> for Unread {
    fn from(error: DurabilityError) -> Self {
        Self::Failed(error)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Fills the memory, then makes one round per second, and runs the jobs of the World as soon
    /// as somebody asks for them. The World's own worker runs them in any case. Never ends.
    pub(in crate::gameplay_transport) async fn keep_market_read(&self) {
        let scope = self.runtime.lock().await.binding().runtime_scope();
        if !matches!(scope, RuntimeScopeRefV1::Channel { .. }) {
            return std::future::pending().await;
        }
        let memory = &self.states.market;
        if !self.root.has_read_connections() {
            // A round would take the write connection from the players every second. Such a node
            // answers its looks as before.
            loop {
                memory.jobs.notified().await;
                self.run_market_jobs().await;
            }
        }
        let mut settled_before = None;
        let mut failing = false;
        loop {
            let started = Instant::now();
            let pause = match self.read_market_changes(&mut settled_before).await {
                Ok(()) => {
                    failing = false;
                    (started.elapsed() * REST_PER_ROUND).clamp(ROUND_EVERY, RETRY_AFTER)
                }
                Err(unread) => {
                    let (error, pause) = match unread {
                        Unread::TooLarge => {
                            memory.clear();
                            settled_before = None;
                            ("too_large", RETRY_LARGE_AFTER)
                        }
                        Unread::Failed(error) => (durability_error_token(&error), RETRY_AFTER),
                    };
                    if !failing {
                        operator_event(&format!("event=market_memory_unavailable error={error}"));
                    }
                    failing = true;
                    pause
                }
            };
            let next = Instant::now() + pause;
            while Instant::now() < next && timeout_at(next, memory.jobs.notified()).await.is_ok() {
                self.run_market_jobs().await;
            }
        }
    }

    /// One round, and the fill before the first one. `settled_before` is where the next round
    /// starts; a failed round leaves it, so nothing is missed.
    pub(in crate::gameplay_transport) async fn read_market_changes(
        &self,
        settled_before: &mut Option<i64>,
    ) -> Result<(), Unread> {
        let started = Instant::now();
        let from = match *settled_before {
            Some(from) => from,
            None => self.fill_market().await?,
        };
        let (next, _) = self
            .read_market_rows(MarketFeed::Changed, FeedPlace::from(from))
            .await?;
        *settled_before = Some(next);
        self.states.market.end_round(started);
        Ok(())
    }

    /// Reads every open offer and every execution that counts. What settles meanwhile belongs to
    /// the round from the returned transaction on.
    async fn fill_market(&self) -> Result<i64, Unread> {
        self.states.market.clear();
        let (settled_before, now_us) = self
            .read_market_rows(MarketFeed::Open, FeedPlace::from(0))
            .await?;
        self.read_market_rows(MarketFeed::Traded, FeedPlace::from(now_us - LIFETIME_US))
            .await?;
        Ok(settled_before)
    }

    /// Reads `feed` to its end, in bounded reads. Returns the state of its first read.
    async fn read_market_rows(
        &self,
        feed: MarketFeed,
        mut place: FeedPlace,
    ) -> Result<(i64, i64), Unread> {
        let mut first = None;
        loop {
            let read = self
                .root
                .read_market_feed(self.character, self.world_id, feed, place)
                .await?;
            let first = *first.get_or_insert((read.settled_before, read.now_us));
            if !self.states.market.take_read(read.now_us, read.changes) {
                return Err(Unread::TooLarge);
            }
            match read.next {
                Some(next) => place = next,
                None => return Ok(first),
            }
        }
    }

    /// Runs the due jobs of the World. A failed step is left to the World's worker, which
    /// repeats and reports it.
    pub(in crate::gameplay_transport) async fn run_market_jobs(&self) {
        let until = Instant::now() + JOBS_FOR;
        while let Ok((progress, changes)) = self
            .root
            .advance_market_by(
                self.character,
                self.holder,
                self.world_id,
                Instant::now() + JOB_STEP,
            )
            .await
        {
            self.states.market.learn(changes);
            if !progress {
                return;
            }
            if Instant::now() >= until {
                // The rest follows the next round.
                self.states.market.ask_for_jobs();
                return;
            }
        }
    }
}
