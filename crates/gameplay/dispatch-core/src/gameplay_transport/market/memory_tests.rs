use super::*;
use crate::domain::{AccountId, CharacterId, WorldId};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::market::{EndState, MarketOfferId};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SWORD: &str = "oteryn:item.tibia.i3264";
const NOW: i64 = 10 * LIFETIME_US;

fn uuid(kind: u8, number: u32) -> Id {
    let mut bytes = [0; 16];
    bytes[0] = kind;
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes[12..].copy_from_slice(&number.to_be_bytes());
    bytes
}

fn text(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn offer(number: u32, side: Side, price: u64, created: i64) -> TestResult<Offer> {
    Ok(Offer {
        id: MarketOfferId::new(uuid(1, number)).map_err(text)?,
        world: WorldId::from_bytes(uuid(2, 1)).map_err(text)?,
        definition: StoredItemDefinition::new(TypedDefinitionRef {
            family: "Item".into(),
            production_key: SWORD.into(),
            revision_ref: "definition-r1".into(),
        })
        .map_err(text)?,
        side,
        account: AccountId::from_bytes(uuid(3, 1)).map_err(text)?,
        character: CharacterId::from_bytes(uuid(4, 1)).map_err(text)?,
        piece_price: price,
        amount: 5,
        remaining: 5,
        anonymous: false,
        holder_name: None,
        occurred_at_us: None,
        created_at_us: created,
        expires_at_us: created + LIFETIME_US,
        state: OfferState::Open,
        escrow_gold: 0,
        held_credit_gold: 0,
        matching_pending: false,
    })
}

#[test]
fn active_offer_presentation_agrees_in_memory_and_storage_and_respects_anonymity() -> TestResult {
    for anonymous in [false, true] {
        let mut order = offer(1, Side::Sell, 30, NOW - 5)?;
        order.anonymous = anonymous;
        order.holder_name = Some("Evo Knight".to_owned());
        let expiry = order.expires_at_us;
        let stored = Shown::stored((order.clone(), None));
        let memory = filled(offers(vec![order]));
        let listed = memory.offers_of(SWORD, 0).ok_or("offers")?;
        let row = listed.first().ok_or("first offer")?;
        assert_eq!(row.row(42, true), stored.row(42, true));
        assert_eq!(row.row(42, true).expires_at_us, Some(expiry));
        assert_eq!(
            row.row(42, true).holder_name.as_deref(),
            (!anonymous).then_some("Evo Knight")
        );
        assert_eq!(row.row(42, false).holder_name, None);
        assert_eq!(row.row(42, false).expires_at_us, None);
    }
    Ok(())
}

fn offers(offers: Vec<Offer>) -> MarketChanges {
    MarketChanges {
        offers,
        trades: Vec::new(),
    }
}

fn trade(number: u32, side: Side, price: u64, occurred_at_us: i64) -> MarketTrade {
    MarketTrade {
        transaction: uuid(5, number),
        definition: SWORD.into(),
        side,
        price,
        units: 2,
        occurred_at_us,
    }
}

/// A memory after one complete round that read `changes`.
fn filled(changes: MarketChanges) -> MarketMemory {
    let memory = MarketMemory::default();
    assert!(memory.take_read(NOW, changes));
    memory.end_round(Instant::now());
    memory
}

fn numbers(rows: &[Shown]) -> Vec<u32> {
    rows.iter()
        .map(|row| u32::from_be_bytes([row.id[12], row.id[13], row.id[14], row.id[15]]))
        .collect()
}

#[test]
fn a_book_lists_the_best_price_first_then_the_oldest_then_the_id() -> TestResult {
    let memory = filled(offers(vec![
        offer(1, Side::Sell, 30, NOW - 5)?,
        offer(2, Side::Sell, 20, NOW - 3)?,
        offer(4, Side::Sell, 20, NOW - 4)?,
        offer(3, Side::Sell, 20, NOW - 4)?,
        offer(5, Side::Buy, 10, NOW - 5)?,
        offer(6, Side::Buy, 15, NOW - 3)?,
        offer(7, Side::Buy, 15, NOW - 4)?,
    ]));
    let rows = memory.offers_of(SWORD, 0).ok_or("offers")?;
    assert_eq!(numbers(&rows), [7, 6, 5, 3, 4, 2, 1]);
    let (book, has_next, _) = memory.book(SWORD, 0).ok_or("book")?;
    assert_eq!(numbers(&book), numbers(&rows));
    assert!(!has_next);
    let (own, run_out) = memory.own_offers(uuid(4, 1), 0).ok_or("own offers")?;
    assert_eq!(numbers(&own), [6, 7, 5, 2, 4, 3, 1]);
    assert!(!run_out);
    let (other, _) = memory
        .own_offers(uuid(4, 2), 0)
        .ok_or("offers of another")?;
    assert!(other.is_empty());
    assert!(
        memory
            .offers_of("oteryn:item.test.none", 0)
            .ok_or("empty book")?
            .is_empty()
    );
    Ok(())
}

#[test]
fn pages_keep_their_size_and_end_at_700_offers_of_a_side() -> TestResult {
    let mut stored = Vec::new();
    for number in 0..710 {
        stored.push(offer(number, Side::Sell, 100 + u64::from(number), NOW - 1)?);
    }
    for number in 1000..1040 {
        stored.push(offer(number, Side::Buy, 5000 - u64::from(number), NOW - 1)?);
    }
    let memory = filled(offers(stored));

    // A page of the first window runs through the buy offers into the sell offers.
    let second = memory.offers_of(SWORD, 1).ok_or("second page")?;
    let expected: Vec<u32> = (1032..1040).chain(0..24).collect();
    assert_eq!(numbers(&second), expected);
    let last = memory.offers_of(SWORD, 23).ok_or("last page")?;
    assert_eq!(numbers(&last), (696..700).collect::<Vec<_>>());

    // A page of the book holds up to 32 offers of each side.
    let (first, has_next, _) = memory.book(SWORD, 0).ok_or("first book page")?;
    assert_eq!((first.len(), has_next), (64, true));
    let (second, has_next, _) = memory.book(SWORD, 1).ok_or("second book page")?;
    assert_eq!((second.len(), has_next), (40, true));
    let (last, has_next, _) = memory.book(SWORD, LAST_BOOK_PAGE).ok_or("last book page")?;
    assert_eq!(numbers(&last), (672..700).collect::<Vec<_>>());
    assert!(!has_next);
    assert!(memory.book(SWORD, LAST_BOOK_PAGE + 1).is_none());
    Ok(())
}

#[test]
fn an_own_commit_shows_at_once_and_an_older_read_puts_nothing_back() -> TestResult {
    let first = offer(1, Side::Sell, 20, NOW - 2)?;
    let memory = filled(offers(vec![first.clone()]));
    let mut taken = first.clone();
    taken.remaining = 3;
    memory.learn(offers(vec![taken, offer(2, Side::Sell, 10, NOW - 1)?]));
    let rows = memory.offers_of(SWORD, 0).ok_or("offers")?;
    assert_eq!(numbers(&rows), [2, 1]);
    assert_eq!(rows[1].amount, 3);

    // A read that began before the commit still names the old rest.
    assert!(memory.take_read(NOW, offers(vec![first.clone()])));
    assert_eq!(memory.offers_of(SWORD, 0).ok_or("offers")?[1].amount, 3);

    let mut ended = first.clone();
    ended.remaining = 0;
    ended.state = OfferState::Ended(EndState::Filled);
    memory.learn(offers(vec![ended]));
    assert_eq!(numbers(&memory.offers_of(SWORD, 0).ok_or("offers")?), [2]);
    assert!(memory.ware_of(uuid(1, 1)).is_none());
    // The round that was running, and the one after it.
    for _ in 0..2 {
        assert!(memory.take_read(NOW, offers(vec![first.clone()])));
        assert_eq!(numbers(&memory.offers_of(SWORD, 0).ok_or("offers")?), [2]);
        memory.end_round(Instant::now());
    }
    let (own, _) = memory.own_offers(uuid(4, 1), 0).ok_or("own offers")?;
    assert_eq!(numbers(&own), [2]);
    Ok(())
}

#[test]
fn an_offer_past_its_end_leaves_the_book_and_waits_for_its_job_in_my_offers() -> TestResult {
    let memory = filled(offers(vec![
        offer(1, Side::Sell, 20, NOW - LIFETIME_US)?,
        offer(2, Side::Sell, 30, NOW - 1)?,
    ]));
    assert_eq!(numbers(&memory.offers_of(SWORD, 0).ok_or("offers")?), [2]);
    let (own, run_out) = memory.own_offers(uuid(4, 1), 0).ok_or("own offers")?;
    assert_eq!(numbers(&own), [2, 1]);
    assert!(run_out);
    Ok(())
}

#[test]
fn prices_count_each_execution_of_the_last_30_days_once() -> TestResult {
    let since = NOW - LIFETIME_US;
    let trades = vec![
        trade(1, Side::Buy, 10, NOW - 1),
        trade(2, Side::Buy, 15, NOW - 2),
        trade(3, Side::Sell, 30, NOW - 3),
        trade(4, Side::Sell, 1000, since - 1),
    ];
    let memory = filled(MarketChanges {
        offers: Vec::new(),
        trades: trades.clone(),
    });
    // The next round names the same executions again.
    memory.learn(MarketChanges {
        offers: Vec::new(),
        trades,
    });
    let prices = memory.statistics(SWORD).ok_or("statistics")?;
    assert_eq!((prices.trades, prices.units), (3, 6));
    assert_eq!((prices.minimum, prices.maximum), (Some(10), Some(30)));
    assert_eq!(prices.average, Some(18));
    assert_eq!((prices.buy.trades, prices.buy.average), (2, Some(12)));
    assert_eq!((prices.sell.trades, prices.sell.maximum), (1, Some(30)));
    assert_eq!(prices.as_of_us - prices.since_us, LIFETIME_US);

    // One year later nothing counts any more.
    assert!(memory.take_read(NOW + 12 * LIFETIME_US, MarketChanges::default()));
    memory.end_round(Instant::now());
    let none = memory.statistics(SWORD).ok_or("statistics")?;
    assert_eq!((none.trades, none.average, none.minimum), (0, None, None));
    assert_eq!(memory.lock().ok_or("market")?.trades, 0);
    Ok(())
}

#[test]
fn nothing_is_answered_before_the_first_complete_round() -> TestResult {
    let memory = MarketMemory::default();
    memory.learn(offers(vec![offer(1, Side::Sell, 20, NOW - 1)?]));
    assert!(memory.lock().ok_or("market")?.offers.is_empty());
    assert!(memory.take_read(NOW, offers(vec![offer(1, Side::Sell, 20, NOW - 1)?])));
    assert!(memory.offers_of(SWORD, 0).is_none());
    assert!(memory.statistics(SWORD).is_none());
    memory.end_round(Instant::now());
    assert_eq!(memory.offers_of(SWORD, 0).ok_or("offers")?.len(), 1);
    memory.clear();
    assert!(memory.offers_of(SWORD, 0).is_none());
    Ok(())
}
