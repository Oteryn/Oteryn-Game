//! The Market of the World as this Channel keeps it: the open offers and the executions of the
//! last 30 days, so that a look waits for nothing.
//!
//! - It decides no value. A placement, a cancel and an accept read and lock their offer in their
//!   own transaction, and what that transaction saw corrects the memory, a refusal too.
//! - Other Channels write the same rows. [`ComposedFreshAdmission::keep_market_read`] reads once
//!   per second what was settled since its last round; own commits are taken at once.
//! - One offer only moves forward: its rest shrinks and it ends once. So a read that an own commit
//!   overtook never puts anything back.
//! - Until the first fill is done, or when no round succeeded for [`FRESH_FOR`], nothing is
//!   answered from here and a look reads the database.
use super::super::{ComposedFreshAdmission, durability_error_token, operator_event};
use super::Shown;
use crate::durability::DurabilityError;
use crate::durability::market::{
    FeedPlace, LIFETIME_US, MAX_VISIBLE_OFFERS_PER_ITEM_SIDE, MAX_VISIBLE_OWN_OFFERS_PER_SIDE,
    MarketChanges, MarketFeed, MarketTrade, Offer, OfferState, Side, StoredItemDefinition,
};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_protocol_oteryn::market_details::{PriceSummary, Statistics};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::{Instant, timeout_at};

/// One round per Channel per second.
const ROUND_EVERY: Duration = Duration::from_secs(1);
/// A slow round is followed by a pause of this many times its length, up to [`RETRY_AFTER`].
const REST_PER_ROUND: u32 = 4;
/// The pause after a failed read.
const RETRY_AFTER: Duration = Duration::from_secs(5);
/// The pause when the World has more than the memory may hold.
const RETRY_LARGE_AFTER: Duration = Duration::from_secs(600);
/// Without a successful round for this long a look reads the database.
const FRESH_FOR: Duration = Duration::from_secs(10);
/// The jobs of the World leave the rounds their turn after this time.
const JOBS_FOR: Duration = Duration::from_secs(3);
/// The time of one step of the jobs.
const JOB_STEP: Duration = Duration::from_secs(5);
/// An offer takes about 300 bytes here: 100,000 of them about 30 MB, the bound 150 MB.
const MAX_OFFERS: usize = 500_000;
/// An execution takes about 70 bytes here: 100,000 of them about 7 MB, the bound 70 MB.
const MAX_TRADES: usize = 1_000_000;

const ROWS: usize = 32;
/// The last page of a book, which shows 700 offers per side.
const LAST_BOOK_PAGE: u32 = 21;

type Id = [u8; 16];
/// The best price first, then the oldest, then the id: the order of the stored book.
type Rank = (u64, i64, Id);
/// Buy offers first, then the newest, as My Offers shows them.
type OwnRank = (Id, u8, Reverse<i64>, Reverse<Id>);

struct OpenOffer {
    ware: Arc<StoredItemDefinition>,
    character: Id,
    price: u64,
    created_at_us: i64,
    expires_at_us: i64,
    remaining: u32,
    side: Side,
    anonymous: bool,
}

impl OpenOffer {
    fn rank(&self, id: Id) -> Rank {
        let price = match self.side {
            Side::Buy => u64::MAX - self.price,
            Side::Sell => self.price,
        };
        (price, self.created_at_us, id)
    }

    fn own_rank(&self, id: Id) -> OwnRank {
        (
            self.character,
            side_number(self.side),
            Reverse(self.created_at_us),
            Reverse(id),
        )
    }

    fn shown(&self, id: Id) -> Shown {
        Shown {
            id,
            definition: Arc::clone(&self.ware),
            side: self.side,
            amount: self.remaining,
            price: self.price,
            state: 1,
            anonymous: self.anonymous,
        }
    }
}

const fn side_number(side: Side) -> u8 {
    match side {
        Side::Buy => 1,
        Side::Sell => 2,
    }
}

/// The executions of one side, kept right with each one that comes or gets too old.
#[derive(Default)]
struct Tally {
    trades: u64,
    units: u64,
    /// The sum of the prices: the average is per execution, not per unit.
    prices: u128,
    /// How many executions had each price.
    by_price: BTreeMap<u64, u32>,
}

impl Tally {
    fn add(&mut self, price: u64, units: u32) {
        self.trades += 1;
        self.units += u64::from(units);
        self.prices += u128::from(price);
        *self.by_price.entry(price).or_default() += 1;
    }

    fn remove(&mut self, price: u64, units: u32) {
        self.trades = self.trades.saturating_sub(1);
        self.units = self.units.saturating_sub(u64::from(units));
        self.prices = self.prices.saturating_sub(u128::from(price));
        if let Some(count) = self.by_price.get_mut(&price) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.by_price.remove(&price);
            }
        }
    }

    fn summary(&self) -> PriceSummary {
        PriceSummary {
            trades: self.trades,
            units: self.units,
            minimum: self.by_price.first_key_value().map(|(price, _)| *price),
            maximum: self.by_price.last_key_value().map(|(price, _)| *price),
            average: average(self.prices, self.trades),
        }
    }
}

fn average(prices: u128, trades: u64) -> Option<u64> {
    prices
        .checked_div(u128::from(trades))
        .and_then(|price| u64::try_from(price).ok())
}

/// One item key.
#[derive(Default)]
struct Book {
    /// Each revision of the item once, shared by its offers.
    wares: Vec<Arc<StoredItemDefinition>>,
    buy: BTreeSet<Rank>,
    sell: BTreeSet<Rank>,
    trades: BTreeMap<(i64, Id), (u64, u32, Side)>,
    bought: Tally,
    sold: Tally,
}

impl Book {
    fn side(&mut self, side: Side) -> &mut BTreeSet<Rank> {
        match side {
            Side::Buy => &mut self.buy,
            Side::Sell => &mut self.sell,
        }
    }

    fn tally(&mut self, side: Side) -> &mut Tally {
        match side {
            Side::Buy => &mut self.bought,
            Side::Sell => &mut self.sold,
        }
    }

    fn ware(&mut self, definition: StoredItemDefinition) -> Arc<StoredItemDefinition> {
        if let Some(known) = self.wares.iter().find(|known| ***known == definition) {
            return Arc::clone(known);
        }
        let ware = Arc::new(definition);
        self.wares.push(Arc::clone(&ware));
        ware
    }

    /// Drops the executions before `since` and says how many they were.
    fn forget_trades_before(&mut self, since: i64) -> usize {
        let mut gone = 0;
        while let Some(first) = self.trades.first_entry() {
            if first.key().0 >= since {
                break;
            }
            let (price, units, side) = first.remove();
            self.tally(side).remove(price, units);
            gone += 1;
        }
        gone
    }
}

#[derive(Default)]
struct Market {
    offers: HashMap<Id, OpenOffer>,
    books: HashMap<String, Book>,
    own: BTreeSet<OwnRank>,
    /// Offers that ended in this round and in the one before. A read that began earlier may still
    /// name them open.
    ended: [HashSet<Id>; 2],
    trades: usize,
    /// The clock of the database and when it was read. Offers end by that clock.
    clock: Option<(i64, Instant)>,
    /// The start of the last complete round. Absent until the fill is done.
    round: Option<Instant>,
}

impl Market {
    fn now_us(&self) -> Option<i64> {
        let (now, read) = self.clock?;
        now.checked_add(i64::try_from(read.elapsed().as_micros()).ok()?)
    }

    fn take(&mut self, changes: MarketChanges) {
        for offer in changes.offers {
            self.take_offer(offer);
        }
        let since = self.now_us().map(|now| now - LIFETIME_US);
        for trade in changes.trades {
            if since.is_none_or(|since| trade.occurred_at_us >= since) {
                self.take_trade(trade);
            }
        }
    }

    fn take_offer(&mut self, offer: Offer) {
        let id = *offer.id.as_bytes();
        if offer.state != OfferState::Open {
            self.ended[0].insert(id);
            self.end(id);
            return;
        }
        if self.ended.iter().any(|ended| ended.contains(&id)) {
            return;
        }
        if let Some(known) = self.offers.get_mut(&id) {
            known.remaining = known.remaining.min(offer.remaining);
            return;
        }
        let book = self
            .books
            .entry(offer.definition.key().to_owned())
            .or_default();
        let open = OpenOffer {
            ware: book.ware(offer.definition),
            character: *offer.character.as_bytes(),
            price: offer.piece_price,
            created_at_us: offer.created_at_us,
            expires_at_us: offer.expires_at_us,
            remaining: offer.remaining,
            side: offer.side,
            anonymous: offer.anonymous,
        };
        book.side(open.side).insert(open.rank(id));
        self.own.insert(open.own_rank(id));
        self.offers.insert(id, open);
    }

    fn end(&mut self, id: Id) {
        let Some(open) = self.offers.remove(&id) else {
            return;
        };
        self.own.remove(&open.own_rank(id));
        if let Some(book) = self.books.get_mut(open.ware.key()) {
            book.side(open.side).remove(&open.rank(id));
        }
    }

    fn take_trade(&mut self, trade: MarketTrade) {
        let book = self.books.entry(trade.definition).or_default();
        let place = (trade.occurred_at_us, trade.transaction);
        if book
            .trades
            .insert(place, (trade.price, trade.units, trade.side))
            .is_none()
        {
            book.tally(trade.side).add(trade.price, trade.units);
            self.trades += 1;
        }
    }

    /// Everything that was settled before the round began is known now.
    fn end_round(&mut self, started: Instant) {
        self.round = Some(started);
        let [this, before] = &mut self.ended;
        *before = std::mem::take(this);
        let Some(since) = self.now_us().map(|now| now - LIFETIME_US) else {
            return;
        };
        let mut gone = 0;
        self.books.retain(|_, book| {
            gone += book.forget_trades_before(since);
            !(book.buy.is_empty() && book.sell.is_empty() && book.trades.is_empty())
        });
        self.trades = self.trades.saturating_sub(gone);
    }

    /// The offers of one side that still run, the best first.
    fn running<'a>(
        &'a self,
        side: &'a BTreeSet<Rank>,
        now_us: i64,
    ) -> impl Iterator<Item = Shown> + 'a {
        side.iter()
            .filter_map(move |(_, _, id)| {
                self.offers
                    .get(id)
                    .filter(|offer| offer.expires_at_us > now_us)
                    .map(|offer| offer.shown(*id))
            })
            .take(per_side(MAX_VISIBLE_OFFERS_PER_ITEM_SIDE))
    }

    fn statistics(&mut self, definition: &str) -> Option<Statistics> {
        let now = self.now_us()?;
        let since = now - LIFETIME_US;
        let empty = Statistics {
            as_of_us: now,
            since_us: since,
            ..Statistics::default()
        };
        let Some(book) = self.books.get_mut(definition) else {
            return Some(empty);
        };
        self.trades = self.trades.saturating_sub(book.forget_trades_before(since));
        let (buy, sell) = (book.bought.summary(), book.sold.summary());
        let trades = buy.trades + sell.trades;
        Some(Statistics {
            trades,
            units: buy.units + sell.units,
            minimum: buy.minimum.into_iter().chain(sell.minimum).min(),
            maximum: buy.maximum.into_iter().chain(sell.maximum).max(),
            average: average(book.bought.prices + book.sold.prices, trades),
            buy,
            sell,
            ..empty
        })
    }
}

fn per_side(limit: u32) -> usize {
    usize::try_from(limit).unwrap_or(usize::MAX)
}

fn offset(page: u32) -> Option<usize> {
    usize::try_from(page).ok()?.checked_mul(ROWS)
}

/// A leaf lock, never held across an await.
#[derive(Default)]
pub(in crate::gameplay_transport) struct MarketMemory {
    market: Mutex<Market>,
    /// A placement may match more offers, or an offer has run out: the jobs of the World are due.
    jobs: Notify,
}

impl MarketMemory {
    fn lock(&self) -> Option<MutexGuard<'_, Market>> {
        self.market.lock().ok()
    }

    /// The Market while it may answer a look.
    fn known(&self) -> Option<MutexGuard<'_, Market>> {
        self.lock().filter(|market| {
            market
                .round
                .is_some_and(|started| started.elapsed() < FRESH_FOR)
        })
    }

    /// Takes what a transaction of this Channel committed, or saw when it was refused.
    /// Before the first read nothing is kept: that read finds it, or the round after it does.
    pub(super) fn learn(&self, changes: MarketChanges) {
        if let Some(mut market) = self.lock().filter(|market| market.clock.is_some()) {
            market.take(changes);
        }
    }

    /// Lets the jobs of the World run now, beside every player.
    pub(super) fn ask_for_jobs(&self) {
        self.jobs.notify_one();
    }

    /// The ware of an open offer. It never changes.
    pub(super) fn ware_of(&self, offer: Id) -> Option<Arc<StoredItemDefinition>> {
        Some(Arc::clone(&self.known()?.offers.get(&offer)?.ware))
    }

    /// One page of the offers of an item, all buy offers before the sell offers.
    pub(super) fn offers_of(&self, definition: &str, page: u32) -> Option<Vec<Shown>> {
        let market = self.known()?;
        let now = market.now_us()?;
        let Some(book) = market.books.get(definition) else {
            return Some(Vec::new());
        };
        Some(
            market
                .running(&book.buy, now)
                .chain(market.running(&book.sell, now))
                .skip(offset(page)?)
                .take(ROWS)
                .collect(),
        )
    }

    /// One page of the open offers of a Character, and whether one of them has run out and still
    /// waits for the job that ends it.
    pub(super) fn own_offers(&self, character: Id, page: u32) -> Option<(Vec<Shown>, bool)> {
        let market = self.known()?;
        let now = market.now_us()?;
        let mut run_out = false;
        let mut own = Vec::new();
        for side in [Side::Buy, Side::Sell] {
            let number = side_number(side);
            let newest = (character, number, Reverse(i64::MAX), Reverse([u8::MAX; 16]));
            let oldest = (character, number, Reverse(i64::MIN), Reverse([0; 16]));
            for (_, _, _, Reverse(id)) in market
                .own
                .range(newest..=oldest)
                .take(per_side(MAX_VISIBLE_OWN_OFFERS_PER_SIDE))
            {
                if let Some(offer) = market.offers.get(id) {
                    run_out |= offer.expires_at_us <= now;
                    own.push(offer.shown(*id));
                }
            }
        }
        drop(market);
        if run_out {
            self.ask_for_jobs();
        }
        let rows = own.into_iter().skip(offset(page)?).take(ROWS).collect();
        Some((rows, run_out))
    }

    /// One page of the book of an item, up to 32 offers per side, whether another page follows,
    /// and the prices of the item.
    pub(super) fn book(
        &self,
        definition: &str,
        page: u32,
    ) -> Option<(Vec<Shown>, bool, Statistics)> {
        if page > LAST_BOOK_PAGE {
            return None;
        }
        let mut market = self.known()?;
        let statistics = market.statistics(definition)?;
        let now = market.now_us()?;
        let mut rows = Vec::new();
        let mut has_next = false;
        if let Some(book) = market.books.get(definition) {
            for side in [&book.buy, &book.sell] {
                let mut running = market.running(side, now).skip(offset(page)?);
                rows.extend(running.by_ref().take(ROWS));
                has_next |= page < LAST_BOOK_PAGE && running.next().is_some();
            }
        }
        Some((rows, has_next, statistics))
    }

    /// The prices of the last 30 days.
    pub(super) fn statistics(&self, definition: &str) -> Option<Statistics> {
        self.known()?.statistics(definition)
    }

    /// Forgets everything before a new fill.
    fn clear(&self) {
        if let Some(mut market) = self.lock() {
            *market = Market::default();
        }
    }

    /// Takes one read. False when the World has more than the memory may hold.
    fn take_read(&self, now_us: i64, changes: MarketChanges) -> bool {
        self.lock().is_some_and(|mut market| {
            market.clock = Some((now_us, Instant::now()));
            market.take(changes);
            market.offers.len() <= MAX_OFFERS && market.trades <= MAX_TRADES
        })
    }

    fn end_round(&self, started: Instant) {
        if let Some(mut market) = self.lock() {
            market.end_round(started);
        }
    }
}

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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "memory_tests.rs"]
mod tests;
