//! What a Channel keeps in memory about the Market of its World, read ahead of every look.
//!
//! Nothing here decides value: a placement, a cancel and an accept read and lock their offer
//! again. A settlement is written in the transaction of every change that a book shows, so the
//! settlements of the transactions since the last look name each changed offer.
use super::*;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::{
    ReconciledCharacterAuthority, observe_recovery_fence,
};
use crate::durability::db::{begin_observation_transaction, commit_semantic_read};

/// Rows of one read. A larger backlog takes more reads, never a longer one.
pub const MARKET_FEED_ROWS: usize = 500;

/// One execution. The two history rows of a settlement state the same price and units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketTrade {
    pub transaction: [u8; 16],
    pub definition: String,
    /// The side of the offer that the settlement names, as the price statistics count it.
    pub side: Side,
    pub price: u64,
    pub units: u32,
    pub occurred_at_us: i64,
}

/// Offers as they are stored now, open or ended, and executions.
#[derive(Debug, Default)]
pub struct MarketChanges {
    pub offers: Vec<Offer>,
    pub trades: Vec<MarketTrade>,
}

/// Which rows a read takes, each kind in the order of its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketFeed {
    /// Every open offer, by the end of its time.
    Open,
    /// Every execution, by its time.
    Traded,
    /// The offers and executions of every settlement, by its transaction.
    Changed,
}

/// The last row of a read: its time, or its transaction for [`MarketFeed::Changed`], and its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedPlace {
    pub at: i64,
    pub id: [u8; 16],
}

impl FeedPlace {
    /// Before every row at `at` or later.
    #[must_use]
    pub const fn from(at: i64) -> Self {
        Self { at, id: [0; 16] }
    }
}

#[derive(Debug)]
pub struct MarketFeedPage {
    /// The database clock that decides expiry.
    pub now_us: i64,
    /// Every transaction before this one has ended and is visible here. A later round that
    /// starts from it misses nothing.
    pub settled_before: i64,
    pub changes: MarketChanges,
    /// Absent after the last row.
    pub next: Option<FeedPlace>,
}

impl DurabilityRoot {
    /// Reads the next rows of `feed` on a read connection, without a lock.
    pub async fn read_market_feed(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: crate::foundation::WorldId,
        feed: MarketFeed,
        from: FeedPlace,
    ) -> Result<MarketFeedPage> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let mut nothing = ();
        self.run_pooled_read(&mut nothing, move |connection, deadline, _| {
            Box::pin(async move {
                let mut tx = begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &recovery).await?;
                let stamp = sqlx::query("SELECT public.game_market_statement_us() AS now_us,pg_snapshot_xmin(pg_current_snapshot())::text AS settled_before")
                    .fetch_one(&mut *tx)
                    .await?;
                let (changes, next) = match feed {
                    MarketFeed::Open => {
                        let offers = open_offers(&mut tx, world, from).await?;
                        let next = last_of(&offers, |offer| FeedPlace {
                            at: offer.expires_at_us,
                            id: *offer.id.as_bytes(),
                        });
                        (MarketChanges { offers, trades: Vec::new() }, next)
                    }
                    MarketFeed::Traded => {
                        let trades = trades_from(&mut tx, world, from).await?;
                        let next = last_of(&trades, |trade| FeedPlace {
                            at: trade.occurred_at_us,
                            id: trade.transaction,
                        });
                        (MarketChanges { offers: Vec::new(), trades }, next)
                    }
                    MarketFeed::Changed => {
                        let settled = settlements_from(&mut tx, world, from).await?;
                        let next = last_of(&settled, |(_, place)| *place);
                        let ids = settled.into_iter().map(|(id, _)| id).collect();
                        (changes_of(&mut tx, world, ids, None).await?, next)
                    }
                };
                commit_semantic_read(tx, deadline).await?;
                Ok(MarketFeedPage {
                    now_us: stamp.try_get("now_us")?,
                    settled_before: transaction_number(stamp.try_get("settled_before")?)?,
                    changes,
                    next,
                })
            })
        })
        .await
    }
}

fn last_of<T>(rows: &[T], place: impl Fn(&T) -> FeedPlace) -> Option<FeedPlace> {
    if rows.len() < MARKET_FEED_ROWS {
        return None;
    }
    rows.last().map(place)
}

/// `xid8` has no binary type of its own here. A number beyond 63 bits is never reached.
fn transaction_number(text: &str) -> Result<i64> {
    text.parse().map_err(|_| invalid())
}

fn row_limit() -> Result<i64> {
    i64::try_from(MARKET_FEED_ROWS).map_err(|_| invalid())
}

async fn open_offers(
    connection: &mut PgConnection,
    world: crate::foundation::WorldId,
    from: FeedPlace,
) -> Result<Vec<Offer>> {
    sqlx::query("SELECT offer_id::text,world_id::text,definition_key,definition_revision,side,account_id::text,character_id::text,piece_price::text,amount,remaining,anonymous,created_at_us,expires_at_us,state,ended_as,escrow_gold::text,held_credit_gold::text,matching_pending,CASE WHEN NOT game_market_offers.anonymous THEN (SELECT r.name FROM game_character_roots r WHERE r.character_id=game_market_offers.character_id AND r.world_id=game_market_offers.world_id AND r.lifecycle=1) END AS holder_name FROM game_market_offers WHERE world_id=encode($1,'hex')::uuid AND state=1 AND (expires_at_us,offer_id)>($2,encode($3,'hex')::uuid) ORDER BY game_market_offers.expires_at_us,game_market_offers.offer_id LIMIT $4")
        .bind(world.as_bytes().as_slice())
        .bind(from.at)
        .bind(from.id.as_slice())
        .bind(row_limit()?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(decode)
        .collect()
}

async fn settlements_from(
    connection: &mut PgConnection,
    world: crate::foundation::WorldId,
    from: FeedPlace,
) -> Result<Vec<(String, FeedPlace)>> {
    sqlx::query("SELECT s.transaction_id::text AS settlement,s.created_xact_id::text AS written_by FROM game_market_settlements s WHERE s.world_id=encode($1,'hex')::uuid AND (s.created_xact_id,s.transaction_id)>($2::text::xid8,encode($3,'hex')::uuid) ORDER BY s.created_xact_id,s.transaction_id LIMIT $4")
        .bind(world.as_bytes().as_slice())
        .bind(from.at.to_string())
        .bind(from.id.as_slice())
        .bind(row_limit()?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(|row| {
            let settlement: String = row.try_get("settlement")?;
            let place = FeedPlace {
                at: transaction_number(row.try_get("written_by")?)?,
                id: uuid_text(&settlement)?,
            };
            Ok((settlement, place))
        })
        .collect()
}

async fn trades_from(
    connection: &mut PgConnection,
    world: crate::foundation::WorldId,
    from: FeedPlace,
) -> Result<Vec<MarketTrade>> {
    sqlx::query("SELECT s.transaction_id::text AS settlement,s.occurred_at_us,o.definition_key,o.side,h.price,h.amount FROM game_market_settlements s JOIN game_market_offers o ON o.offer_id=s.offer_id AND o.world_id=s.world_id JOIN LATERAL (SELECT price,amount FROM game_market_history WHERE transaction_id=s.transaction_id ORDER BY character_id LIMIT 1) h ON true WHERE s.world_id=encode($1,'hex')::uuid AND s.kind IN(2,5) AND (s.occurred_at_us,s.transaction_id)>($2,encode($3,'hex')::uuid) ORDER BY s.occurred_at_us,s.transaction_id LIMIT $4")
        .bind(world.as_bytes().as_slice())
        .bind(from.at)
        .bind(from.id.as_slice())
        .bind(row_limit()?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(decode_trade)
        .collect()
}

/// The offers and executions that the settlements `settled` changed, and beside them the offer
/// `asked` as it is stored.
async fn changes_of(
    connection: &mut PgConnection,
    world: crate::foundation::WorldId,
    settled: Vec<String>,
    asked: Option<[u8; 16]>,
) -> Result<MarketChanges> {
    if settled.is_empty() && asked.is_none() {
        return Ok(MarketChanges::default());
    }
    let offers = sqlx::query("SELECT offer_id::text,world_id::text,definition_key,definition_revision,side,account_id::text,character_id::text,piece_price::text,amount,remaining,anonymous,created_at_us,expires_at_us,state,ended_as,escrow_gold::text,held_credit_gold::text,matching_pending,CASE WHEN NOT game_market_offers.anonymous THEN (SELECT r.name FROM game_character_roots r WHERE r.character_id=game_market_offers.character_id AND r.world_id=game_market_offers.world_id AND r.lifecycle=1) END AS holder_name FROM game_market_offers WHERE world_id=encode($1,'hex')::uuid AND offer_id IN(SELECT s.offer_id FROM game_market_settlements s WHERE s.transaction_id=ANY($2::text[]::uuid[]) UNION SELECT h.offer_id FROM game_market_history h WHERE h.transaction_id=ANY($2::text[]::uuid[]) UNION SELECT encode($3,'hex')::uuid)")
        .bind(world.as_bytes().as_slice())
        .bind(&settled)
        .bind(asked.as_ref().map(<[u8; 16]>::as_slice))
        .fetch_all(&mut *connection)
        .await?
        .iter()
        .map(decode)
        .collect::<Result<_>>()?;
    let trades = sqlx::query("SELECT s.transaction_id::text AS settlement,s.occurred_at_us,o.definition_key,o.side,h.price,h.amount FROM game_market_settlements s JOIN game_market_offers o ON o.offer_id=s.offer_id AND o.world_id=s.world_id JOIN LATERAL (SELECT price,amount FROM game_market_history WHERE transaction_id=s.transaction_id ORDER BY character_id LIMIT 1) h ON true WHERE s.world_id=encode($1,'hex')::uuid AND s.kind IN(2,5) AND s.transaction_id=ANY($2::text[]::uuid[])")
        .bind(world.as_bytes().as_slice())
        .bind(&settled)
        .fetch_all(connection)
        .await?
        .iter()
        .map(decode_trade)
        .collect::<Result<_>>()?;
    Ok(MarketChanges { offers, trades })
}

/// What the running transaction itself changed, for the memory of its Channel once it is
/// committed, and the offer `asked`: a refusal then corrects what the player was shown.
pub(super) async fn own_changes(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    asked: Option<[u8; 16]>,
) -> Result<MarketChanges> {
    let settled = sqlx::query_scalar("SELECT s.transaction_id::text FROM game_market_settlements s WHERE s.world_id=encode($1,'hex')::uuid AND s.created_xact_id=pg_current_xact_id_if_assigned()")
        .bind(world.as_bytes().as_slice())
        .fetch_all(&mut **tx)
        .await?;
    changes_of(&mut *tx, world, settled, asked).await
}

fn decode_trade(row: &sqlx::postgres::PgRow) -> Result<MarketTrade> {
    Ok(MarketTrade {
        transaction: uuid_text(row.try_get("settlement")?)?,
        definition: row.try_get("definition_key")?,
        side: match row.try_get::<i16, _>("side")? {
            1 => Side::Buy,
            2 => Side::Sell,
            _ => return Err(invalid()),
        },
        price: u64::try_from(row.try_get::<i64, _>("price")?).map_err(|_| invalid())?,
        units: u32::try_from(row.try_get::<i32, _>("amount")?).map_err(|_| invalid())?,
        occurred_at_us: row.try_get("occurred_at_us")?,
    })
}
