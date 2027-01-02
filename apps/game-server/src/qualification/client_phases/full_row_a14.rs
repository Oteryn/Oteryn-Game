//! A14: a contested house auction, its rent, a completed house transfer and a working hireling.
use super::*;
use full_row_a10 as a10;
use full_row_a12::{quotes, require};
use full_row_e12::hireling_food_readback::{database, owned_house};
use full_row_e12::hireling_lifecycle_checks as lifecycle;
use full_row_g01::HOUSE;
use oteryn_dev_client::client_runtime::house::{self as client_house, Action};
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef};
use oteryn_protocol_oteryn::hireling::{self, management};
use oteryn_protocol_oteryn::{house::HouseDisposition, store};

const ROW: &str = "A14.full";
const PRICE: u64 = 200;
const ACCEPTED_OFFER: u8 = 2;
const VACANT: u64 = 1;
const AUCTION: u64 = 2;
const OWNED: u64 = 3;
const HIRELING: &str = "store:hireling:25440";
const BANKER: &str = "store:hireling:1001";
const HIRELING_NAME: &str = "Roderick";

/// Named checks with their own deadlines, shared by the A14, A15 and A16 rows.
pub(super) struct Steps {
    row: &'static str,
    failed: Vec<&'static str>,
}

impl Steps {
    /// `row` is the scenario name, for example `A14.full`.
    pub(super) fn new(row: &'static str) -> Self {
        Self {
            row,
            failed: Vec::new(),
        }
    }

    fn tag(&self) -> &'static str {
        self.row.split('.').next().unwrap_or(self.row)
    }

    pub(super) async fn check<T>(
        &mut self,
        name: &'static str,
        budget: u64,
        action: impl Future<Output = TestResult<T>>,
    ) -> Option<T> {
        let error =
            match verdict::indexed_timeout(Duration::from_secs(budget), verdict::observe(action))
                .await
            {
                Ok(Ok(value)) => {
                    evidence(&format!("{}_CHECK step={name} status=PASS", self.tag()));
                    return Some(value);
                }
                Ok(Err(error)) => error.to_string(),
                Err(_) => "deadline exceeded".into(),
            };
        self.failed.push(name);
        evidence(&format!(
            "{}_CHECK step={name} status=FAIL observed={error:?}",
            self.tag()
        ));
        None
    }

    pub(super) fn blocked(&mut self, names: &[&'static str], prerequisite: &str) {
        for &name in names {
            self.failed.push(name);
            evidence(&format!(
                "{}_CHECK step={name} status=BLOCKED prerequisite={prerequisite}",
                self.tag()
            ));
        }
    }

    pub(super) fn finish(&self, passed: &str, started: std::time::Instant) {
        let (status, detail) = if self.failed.is_empty() {
            ("PASS", passed.to_owned())
        } else {
            ("FAIL", self.failed.join(","))
        };
        evidence(&format!(
            "e2e_all scenario={} status={status} seconds={:.3} evidence={detail}",
            self.row,
            started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn logout(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    harness_support::asserted_logout(client, clients.url).await?;
    Ok(())
}

/// Repeat a visible query until it yields, for work a background worker finishes.
pub(super) async fn until<T>(
    client: &mut DevClientSession,
    seconds: u64,
    what: &'static str,
    mut probe: impl AsyncFnMut(&mut DevClientSession) -> TestResult<Option<T>>,
) -> TestResult<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(value) = probe(client).await? {
            return Ok(value);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{what} did not happen within {seconds} seconds").into());
        }
        verdict::Harness::global().bounded_wait(deadline, what);
        client.service_liveness(Duration::from_secs(2)).await?;
        client.take_events();
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut steps = Steps::new(ROW);
    auction_journey(&mut steps, clients).await;
    transfer_journey(&mut steps, clients).await;
    steps.finish("house-auction-rent-transfer-hireling", started);
}

struct Lot {
    house: String,
    name: String,
    rent: u64,
    /// The rival's maximum. The winner's exceeds it by one rent.
    rival_maximum: u64,
    winner_start: u64,
    rival_start: u64,
}

impl Lot {
    fn winner_maximum(&self) -> u64 {
        self.rival_maximum + self.rent
    }

    fn price(&self) -> u64 {
        self.rival_maximum + 1
    }
}

const AFTER_AUCTION_SETUP: &[&str] = &[
    "first-bid-hides-maximum",
    "outbid-attempt-raises-public-price",
    "auction-settles-to-winner",
    "loser-is-refunded",
    "won-house-after-relog",
    "rent-collected-from-bank",
    "unpaid-rent-keeps-house-and-warns",
];

async fn auction_journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let pair = steps
        .check("auction-characters", 100, async {
            let pair = character_prep::dedicated_slots(
                clients,
                &[
                    (0, "NODE_BOOT_E04_FIRST_ACCOUNT"),
                    (1, "NODE_BOOT_E04_SECOND_ACCOUNT"),
                ],
            )
            .await?;
            let scope = SeamClients {
                accounts: &pair.0,
                characters: &pair.1,
                ..*clients
            };
            character_prep::declare_seeded(
                ROW,
                "two Premium level 100 knights with bank gold in the town",
                "both players must afford a bid on a private house",
            );
            for index in [0, 1] {
                character_prep::prepare_build(&scope, index, 100, "knight").await?;
                character_prep::place_released_character(
                    &scope,
                    index,
                    ROW,
                    TOWN,
                    "stay near the town depot",
                )
                .await?;
            }
            Ok(pair)
        })
        .await;
    let Some((accounts, characters)) = pair else {
        steps.blocked(AFTER_AUCTION_SETUP, "auction-characters");
        return;
    };
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(lot) = steps.check("auction-funds", 60, fund_bidders(&scope)).await else {
        steps.blocked(AFTER_AUCTION_SETUP, "auction-funds");
        return;
    };
    let pair = steps
        .check("auction-admission", 30, async {
            let mut winner = connect_character(&scope, 0xa1, 0).await?;
            let rival =
                full_e2ef4::keep_alive(&mut winner, connect_character(&scope, 0xa2, 1)).await?;
            Ok((winner, rival))
        })
        .await;
    let Some((mut winner, mut rival)) = pair else {
        steps.blocked(AFTER_AUCTION_SETUP, "auction-admission");
        return;
    };
    let bids = steps
        .check("first-bid-hides-maximum", 20, async {
            place_bid(&mut winner, clients.world, &lot, lot.winner_maximum()).await?;
            let own = lot_row(&mut winner, clients.world, &lot.house).await?;
            let seen = lot_row(&mut rival, clients.world, &lot.house).await?;
            let held = a10::bank_gold(&mut winner).await?;
            require(
                own.state == AUCTION
                    && own.maximum == Some(lot.winner_maximum())
                    && lot
                        .winner_start
                        .checked_sub(lot.winner_maximum() + lot.rent)
                        == Some(held),
                (&own, lot.winner_start, held),
            )?;
            // A lone bidder pays nothing beyond the rent, so the public price stays at zero.
            require(
                seen.state == AUCTION
                    && seen.price == 0
                    && seen.maximum.is_none()
                    && !shows_amount(&seen, lot.winner_maximum()),
                seen,
            )
        })
        .await;
    if bids.is_none() {
        steps.blocked(&AFTER_AUCTION_SETUP[1..], "first-bid-hides-maximum");
        leave(steps, &mut winner, &mut rival, clients).await;
        return;
    }
    let raised = steps
        .check("outbid-attempt-raises-public-price", 20, async {
            place_bid(&mut rival, clients.world, &lot, lot.rival_maximum).await?;
            let loser = lot_row(&mut rival, clients.world, &lot.house).await?;
            let leader = lot_row(&mut winner, clients.world, &lot.house).await?;
            let held = a10::bank_gold(&mut rival).await?;
            // The second maximum plus one gold is public. Each player reads only their own limit.
            require(
                loser.price == lot.price()
                    && loser.maximum == Some(lot.rival_maximum)
                    && !shows_amount(&loser, lot.winner_maximum())
                    && lot.rival_start.checked_sub(lot.rival_maximum + lot.rent) == Some(held),
                (&loser, lot.rival_start, held),
            )?;
            require(
                leader.price == lot.price() && leader.maximum == Some(lot.winner_maximum()),
                leader,
            )
        })
        .await;
    if raised.is_none() {
        steps.blocked(
            &AFTER_AUCTION_SETUP[2..],
            "outbid-attempt-raises-public-price",
        );
        leave(steps, &mut winner, &mut rival, clients).await;
        return;
    }
    let settled = steps
        .check("auction-settles-to-winner", 80, async {
            character_prep::declare_seeded(
                ROW,
                "the end time of this one auction",
                "bid, price and settlement stay with the server; only the days are skipped",
            );
            let ended = sqlx::query(
                "UPDATE game_house_auctions SET ends_at=clock_timestamp()-interval '1 second'
                 WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND NOT settled",
            )
            .bind(clients.world.as_slice())
            .bind(&lot.house)
            .execute(&mut database(clients).await?)
            .await?;
            require(ended.rows_affected() == 1, ended.rows_affected())?;
            let won = full_e2ef4::keep_alive(
                &mut rival,
                until(&mut winner, 60, "auction settlement", async |winner| {
                    let row = lot_row(winner, clients.world, &lot.house).await?;
                    Ok((row.owned && row.state == OWNED).then_some(row))
                }),
            )
            .await?;
            let left = a10::bank_gold(&mut winner).await?;
            require(
                lot.winner_start.checked_sub(lot.price() + lot.rent) == Some(left),
                (won, lot.winner_start, left),
            )
        })
        .await;
    steps
        .check("loser-is-refunded", 60, async {
            require(settled.is_some(), "the auction did not settle")?;
            // The auction worker refunds the losers in passes after the one that picks the winner.
            full_e2ef4::keep_alive(
                &mut winner,
                until(&mut rival, 40, "refund of the losing bid", async |rival| {
                    Ok((a10::bank_gold(rival).await? != 0).then_some(()))
                }),
            )
            .await?;
            let row = lot_row(&mut rival, clients.world, &lot.house).await?;
            let left = a10::bank_gold(&mut rival).await?;
            require(
                !row.owned && row.state == OWNED && left == lot.rival_start,
                (row, lot.rival_start, left),
            )
        })
        .await;
    steps
        .check("rival-logout", 12, logout(&mut rival, clients))
        .await;
    if settled.is_none() {
        steps.blocked(&AFTER_AUCTION_SETUP[4..], "auction-settles-to-winner");
        steps
            .check("winner-logout", 12, logout(&mut winner, clients))
            .await;
        return;
    }
    let again = steps
        .check("won-house-after-relog", 25, async {
            logout(&mut winner, clients).await?;
            winner = connect_character(&scope, 0xa3, 0).await?;
            let row = lot_row(&mut winner, clients.world, &lot.house).await?;
            require(row.owned && row.state == OWNED, row)
        })
        .await;
    if again.is_none() {
        steps.blocked(&AFTER_AUCTION_SETUP[5..], "won-house-after-relog");
        return;
    }
    rent_steps(steps, &scope, &mut winner, &lot).await;
    steps
        .check("winner-logout", 12, logout(&mut winner, clients))
        .await;
}

async fn leave(
    steps: &mut Steps,
    winner: &mut DevClientSession,
    rival: &mut DevClientSession,
    clients: &SeamClients<'_>,
) {
    steps
        .check("rival-logout", 12, logout(rival, clients))
        .await;
    steps
        .check("winner-logout", 12, logout(winner, clients))
        .await;
}

/// Pick a vacant private house and give both characters exact funds for it.
async fn fund_bidders(scope: &SeamClients<'_>) -> TestResult<Lot> {
    let mut client = connect_character(scope, 0xa0, 1).await?;
    let row = a10::auction_row(&mut client, scope.world, |row| {
        row.kind == 1 && row.state == VACANT && row.rent > 0 && row.house != HOUSE
    })
    .await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    wait_character_released(scope, 1).await?;
    let winner_before = full_row_e06::bank_balance(scope, 0).await?;
    let rival_before = full_row_e06::bank_balance(scope, 1).await?;
    let rival_maximum = winner_before.max(row.rent).max(row.price).max(1);
    // After the win the bank holds one full rent and half of the next, so the second
    // collection fails.
    let winner_start = rival_maximum + 1 + 2 * row.rent + row.rent / 2;
    let rival_deposit = rival_maximum + row.rent;
    full_row_e06::deposit_bank_gold(scope, 0, ROW, i64::try_from(winner_start - winner_before)?)
        .await?;
    full_row_e06::deposit_bank_gold(scope, 1, ROW, i64::try_from(rival_deposit)?).await?;
    Ok(Lot {
        house: row.house,
        name: row.name,
        rent: row.rent,
        rival_maximum,
        winner_start,
        rival_start: rival_before + rival_deposit,
    })
}

async fn lot_row(
    client: &mut DevClientSession,
    world: [u8; 16],
    house: &str,
) -> TestResult<client_house::Row> {
    a10::auction_row(client, world, |row| row.house == house).await
}

fn shows_amount(row: &client_house::Row, amount: u64) -> bool {
    row.price == amount || row.rent == amount || row.maximum == Some(amount)
}

async fn place_bid(
    client: &mut DevClientSession,
    world: [u8; 16],
    lot: &Lot,
    maximum: u64,
) -> TestResult {
    let row = lot_row(client, world, &lot.house).await?;
    let command = client_house::mutation(world, &lot.house, row.revision, &Action::Bid(maximum))?;
    let reply = a10::accepted(client, command.capability, command.kind, &command.payload).await?;
    let (disposition, _) = client_house::result(&reply)?;
    require(
        disposition == HouseDisposition::Ok as u64,
        (disposition, &reply, maximum, &row),
    )
}

/// Move this house's rent date into the past. The rent worker does the rest.
async fn rent_is_due(clients: &SeamClients<'_>, house: &str) -> TestResult {
    use sqlx::Connection;
    character_prep::declare_seeded(
        ROW,
        "the paid-until date of the won house",
        "a month of play is skipped; the rent worker collects or warns by itself",
    );
    let mut database = database(clients).await?;
    let mut tx = database.begin().await?;
    let moved = sqlx::query(
        "UPDATE game_house_properties
         SET paid_until=statement_timestamp()-interval '1 day',revision=revision+1
         WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND state=3",
    )
    .bind(clients.world.as_slice())
    .bind(house)
    .execute(&mut *tx)
    .await?;
    require(moved.rows_affected() == 1, moved.rows_affected())?;
    // The worker creates this row in its first pass, so it can still be absent.
    sqlx::query(
        "UPDATE game_house_rent_state SET next_rent_at=statement_timestamp()-interval '1 day'
         WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
    )
    .bind(clients.world.as_slice())
    .bind(house)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn rent_steps(
    steps: &mut Steps,
    scope: &SeamClients<'_>,
    winner: &mut DevClientSession,
    lot: &Lot,
) {
    // The rent worker passes once a minute.
    let paid = steps
        .check("rent-collected-from-bank", 110, async {
            let before = a10::bank_gold(winner).await?;
            rent_is_due(scope, &lot.house).await?;
            let after = until(winner, 95, "rent collection", async |winner| {
                let now = a10::bank_gold(winner).await?;
                Ok((now != before).then_some(now))
            })
            .await?;
            let row = lot_row(winner, scope.world, &lot.house).await?;
            require(
                before.checked_sub(lot.rent) == Some(after) && row.owned,
                (before, lot.rent, after, row),
            )
        })
        .await;
    if paid.is_none() {
        steps.blocked(
            &["unpaid-rent-keeps-house-and-warns"],
            "rent-collected-from-bank",
        );
        return;
    }
    steps
        .check("unpaid-rent-keeps-house-and-warns", 150, async {
            let world = full_e2ef7::qualification_world(scope)?;
            full_row_a12::at_locker(winner, world, None).await?;
            let bank = a10::bank_gold(winner).await?;
            require(bank < lot.rent, (bank, lot.rent))?;
            let letters = a10::inbox_letters(winner).await?;
            rent_is_due(scope, &lot.house).await?;
            let now = until(winner, 95, "rent warning letter", async |winner| {
                let now = a10::inbox_letters(winner).await?;
                Ok((now != letters).then_some(now))
            })
            .await?;
            let after = a10::bank_gold(winner).await?;
            let row = lot_row(winner, scope.world, &lot.house).await?;
            require(
                now == letters + 1 && after == bank && row.owned,
                (letters, now, bank, after, row),
            )?;
            let amount = format!("monthly rent of {} gold", lot.rent);
            let texts = a10::letter_texts(winner).await?;
            require(
                texts.iter().any(|(text, writable)| {
                    text.starts_with("Warning!")
                        && text.contains(&amount)
                        && text.contains(&lot.name)
                        && !writable
                }),
                texts,
            )
        })
        .await;
}

const AFTER_TRANSFER_SETUP: &[&str] = &[
    "transfer-accepted-and-paid",
    "transfer-completes",
    "new-owner-after-relog",
];
const HIRELING_STEPS: &[&str] = &[
    "skill-without-hireling-costs-nothing",
    "hire-from-store",
    "buy-banker-skill",
    "summon-in-own-house",
    "hireling-answers-as-banker",
    "dismiss-hireling",
    "hireling-after-relog",
];

async fn transfer_journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let prepared = steps
        .check("transfer-characters", 110, async {
            let accounts = vec![
                required("NODE_BOOT_G01_ACCOUNT")?,
                clients.accounts[1].clone(),
            ];
            let characters = vec![
                full_row_g01::fixture_character(clients, &accounts[0]).await?,
                clients.characters[1],
            ];
            let scope = SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            character_prep::declare_seeded(
                ROW,
                "settled G01 house, level 100 knight buyer with bank gold",
                "start at ownership; the auction journey plays the purchase from the city",
            );
            full_row_g01::prepare_owned_house(&scope).await?;
            full_row_g07::assign_fixture_scope(&scope).await?;
            character_prep::prepare_build(&scope, 1, 100, "knight").await?;
            let rent = full_row_g01::authored_house()?["rent_gold"]
                .as_u64()
                .ok_or("missing authored rent")?;
            full_row_e06::deposit_bank_gold(&scope, 1, ROW, i64::try_from(rent + PRICE)?).await?;
            let entrance = entrance()?;
            let start = character_prep::placement_start(
                full_e2ef7::qualification_world(clients)?,
                entrance,
                |at| at == entrance,
            )
            .ok_or("no authored walkable start near this house")?;
            character_prep::place_released_character(
                &scope,
                1,
                ROW,
                start,
                "walk to the house entrance",
            )
            .await?;
            let buyer = full_row_g26::character_name(&scope, 1).await?;
            Ok((accounts, characters, rent, buyer))
        })
        .await;
    let Some((accounts, characters, rent, buyer_name)) = prepared else {
        steps.blocked(AFTER_TRANSFER_SETUP, "transfer-characters");
        steps.blocked(HIRELING_STEPS, "transfer-characters");
        return;
    };
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let pair = steps
        .check("transfer-admission", 30, async {
            let mut seller = connect_character(&scope, 0xa4, 0).await?;
            let buyer =
                full_e2ef4::keep_alive(&mut seller, connect_character(&scope, 0xa5, 1)).await?;
            Ok((seller, buyer))
        })
        .await;
    let Some((mut seller, mut buyer)) = pair else {
        steps.blocked(AFTER_TRANSFER_SETUP, "transfer-admission");
        steps.blocked(HIRELING_STEPS, "transfer-admission");
        return;
    };
    let accepted = steps
        .check("transfer-accepted-and-paid", 25, async {
            let page = a10::sale_catalogue(&mut seller).await?;
            let mut offer = a10::sale_action(3, a10::sale_row(&page)?.revision);
            offer.due_at_unix_ms = page.now_unix_ms + 2 * 86_400_000;
            offer.price = PRICE;
            offer.recipient = buyer_name.clone();
            a10::sale_request(&mut seller, offer).await?;
            let page = a10::sale_catalogue(&mut buyer).await?;
            let before = a10::bank_gold(&mut buyer).await?;
            let reply = a10::sale_request(
                &mut buyer,
                a10::sale_action(5, a10::sale_row(&page)?.revision),
            )
            .await?;
            let after = a10::bank_gold(&mut buyer).await?;
            require(
                a10::sale_row(&reply)?.transfer_state == ACCEPTED_OFFER
                    && before.checked_sub(PRICE + rent) == Some(after),
                (before, after, reply),
            )
        })
        .await;
    let mut completed = None;
    if accepted.is_some() {
        completed = steps
            .check(
                "transfer-completes",
                100,
                complete_transfer(&scope, &mut seller, &mut buyer),
            )
            .await;
        // The shared calendar must not stay ahead, whatever the step above did.
        steps
            .check("restore-house-calendar", 10, set_house_calendar(clients, 0))
            .await;
    } else {
        steps.blocked(&AFTER_TRANSFER_SETUP[1..], "transfer-accepted-and-paid");
    }
    steps
        .check("seller-logout", 12, logout(&mut seller, clients))
        .await;
    if completed.is_none() {
        if accepted.is_some() {
            steps.blocked(&["new-owner-after-relog"], "transfer-completes");
        }
        steps.blocked(HIRELING_STEPS, "transfer-completes");
        steps
            .check("buyer-logout", 12, logout(&mut buyer, clients))
            .await;
        return;
    }
    let owner = steps
        .check("new-owner-after-relog", 25, async {
            logout(&mut buyer, clients).await?;
            buyer = connect_character(&scope, 0xa6, 1).await?;
            let owns = owns_house(&mut buyer, clients.world).await?;
            require(owns, "the new owner lost the house at login")
        })
        .await;
    if owner.is_none() {
        steps.blocked(HIRELING_STEPS, "new-owner-after-relog");
        return;
    }
    hireling_steps(steps, &scope, &mut buyer).await;
    steps
        .check("buyer-logout", 12, logout(&mut buyer, clients))
        .await;
}

pub(super) fn entrance() -> TestResult<TilePos> {
    let house = full_row_g01::authored_house()?;
    let coordinate = |name: &str| {
        house["entrance"][name]
            .as_u64()
            .ok_or("missing authored entrance")
    };
    Ok(TilePos {
        x: u16::try_from(coordinate("x")?)?,
        y: u16::try_from(coordinate("y")?)?,
        floor: -i8::try_from(coordinate("z")?)?,
    })
}

async fn owns_house(client: &mut DevClientSession, world: [u8; 16]) -> TestResult<bool> {
    let row = a10::auction_row(client, world, |row| row.house == HOUSE).await?;
    Ok(row.owned && row.state == OWNED)
}

/// House dates read this offset only in the disposable qualification database.
async fn set_house_calendar(clients: &SeamClients<'_>, offset_ms: i64) -> TestResult {
    let moved = sqlx::query(
        "UPDATE qualification_market_clock.house_offset SET offset_ms=$1 WHERE singleton",
    )
    .bind(offset_ms)
    .execute(&mut database(clients).await?)
    .await?;
    require(moved.rows_affected() == 1, moved.rows_affected())
}

async fn complete_transfer(
    clients: &SeamClients<'_>,
    seller: &mut DevClientSession,
    buyer: &mut DevClientSession,
) -> TestResult {
    let before = a10::bank_gold(seller).await?;
    require(
        !owns_house(buyer, clients.world).await?,
        "the buyer owns the house early",
    )?;
    set_house_calendar(clients, 3 * 86_400_000).await?;
    full_e2ef4::keep_alive(
        seller,
        until(buyer, 80, "house transfer completion", async |buyer| {
            Ok(owns_house(buyer, clients.world).await?.then_some(()))
        }),
    )
    .await?;
    let kept = owns_house(seller, clients.world).await?;
    let after = a10::bank_gold(seller).await?;
    // The price goes to the seller. The first rent does not.
    require(!kept && after == before + PRICE, (kept, before, after))
}

async fn management_reply(
    client: &mut DevClientSession,
    request: management::Request,
) -> TestResult<management::Reply> {
    let bytes = a10::accepted(
        client,
        management::CAPABILITY_HIRELING_MANAGEMENT_V1,
        management::COMMAND_TYPE_HIRELING_MANAGEMENT,
        &request.encode(),
    )
    .await?;
    management::Reply::decode_wire(&bytes).ok_or_else(|| "hireling reply decode".into())
}

async fn hirelings(client: &mut DevClientSession) -> TestResult<Vec<management::Entry>> {
    match management_reply(client, management::Request::List).await? {
        management::Reply::State(entries) => Ok(entries),
        other => Err(format!("hireling list: {other:?}").into()),
    }
}

async fn hire(client: &mut DevClientSession) -> TestResult<management::Entry> {
    let known = hirelings(client).await?;
    require(known.is_empty(), &known)?;
    let page = quotes(client, "houses.hirelings").await?;
    let price = page
        .offers
        .iter()
        .find(|offer| offer.offer_key == HIRELING)
        .ok_or("hireling offer absent")?
        .price;
    let payload = store::encode_hireling_purchase_request(
        &store::StorePurchaseRequest {
            purchase_request_id: crate::node::operator_files::uuid_v7()?,
            offer_key: HIRELING.into(),
            catalog_revision: page.catalog_revision,
            price,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        },
        &store::StoreHirelingCustomization {
            hireling_id: None,
            name: Some(HIRELING_NAME.into()),
            sex: Some(1),
        },
    )
    .map_err(|error| format!("hire input: {error:?}"))?;
    let bytes = a10::accepted(
        client,
        store::CAPABILITY_STORE_V1,
        store::COMMAND_TYPE_STORE_PURCHASE,
        &payload,
    )
    .await?;
    let bought =
        store::decode_purchase_result(&bytes).map_err(|error| format!("hire reply: {error:?}"))?;
    let funds = quotes(client, "houses.hirelings").await?.total_coins;
    let listed = hirelings(client).await?;
    require(
        bought.code == store::StorePurchaseCode::Accepted
            && page.total_coins.checked_sub(price) == Some(funds),
        (&bought, page.total_coins, funds),
    )?;
    match listed.as_slice() {
        [entry] if entry.name == HIRELING_NAME && entry.sex == 1 && entry.position.is_none() => {
            Ok(entry.clone())
        }
        other => Err(format!("wrong hireling after hiring: {other:?}").into()),
    }
}

async fn buy_banker(client: &mut DevClientSession) -> TestResult<store::StorePurchaseCode> {
    let page = quotes(client, "houses.hirelings").await?;
    let price = page
        .offers
        .iter()
        .find(|offer| offer.offer_key == BANKER)
        .ok_or("banker offer absent")?
        .price;
    let bought = full_row_a12::buy(client, BANKER, page.catalog_revision, price).await?;
    let funds = quotes(client, "houses.hirelings").await?.total_coins;
    let cost = if bought.code == store::StorePurchaseCode::Accepted {
        price
    } else {
        0
    };
    require(
        page.total_coins.checked_sub(cost) == Some(funds),
        (&bought, page.total_coins, funds),
    )?;
    Ok(bought.code)
}

async fn hireling_steps(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    owner: &mut DevClientSession,
) {
    steps
        .check("skill-without-hireling-costs-nothing", 15, async {
            let code = buy_banker(owner).await?;
            require(code == store::StorePurchaseCode::OfferUnavailable, code)
        })
        .await;
    let Some(entry) = steps.check("hire-from-store", 20, hire(owner)).await else {
        steps.blocked(&HIRELING_STEPS[2..], "hire-from-store");
        return;
    };
    let skilled = steps
        .check("buy-banker-skill", 15, async {
            let code = buy_banker(owner).await?;
            let listed = hirelings(owner).await?;
            require(
                code == store::StorePurchaseCode::Accepted
                    && listed.iter().all(|entry| entry.skills & 1 == 1),
                (code, listed),
            )
        })
        .await;
    let summoned = steps
        .check("summon-in-own-house", 60, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let mut db = database(clients).await?;
            let house = owned_house(clients, world, owner).await?;
            let (x, y, floor) = house.summon_tile(&mut db, owner, world).await?;
            let bytes = a10::accepted(
                owner,
                hireling::CAPABILITY_HIRELING_V1,
                hireling::COMMAND_TYPE_HIRELING,
                &hireling::Request::Summon { x, y, floor }.encode(),
            )
            .await?;
            if hireling::decode_reply(&bytes) != Some(true) {
                let stored: Option<Vec<u8>> = sqlx::query_scalar(
                    "SELECT response FROM game_house_hireling_receipts
                     WHERE character_id=encode($1,'hex')::uuid ORDER BY command_id DESC LIMIT 1",
                )
                .bind(clients.characters[0].as_slice())
                .fetch_optional(&mut db)
                .await?;
                return Err(format!(
                    "summon at {:?} refused: {bytes:?}, stored refusal {stored:?}",
                    (x, y, floor)
                )
                .into());
            }
            let listed = hirelings(owner).await?;
            let [active] = listed.as_slice() else {
                return Err(format!("hireling list after summon: {listed:?}").into());
            };
            require(
                active.hireling == entry.hireling && active.position == Some((x, y, floor)),
                active,
            )?;
            // Waits until the client shows this NPC on that tile with its name and outfit.
            Ok((lifecycle::projected_npc(owner, active).await?, house))
        })
        .await;
    let Some((npc, house)) = summoned else {
        steps.blocked(&HIRELING_STEPS[4..], "summon-in-own-house");
        return;
    };
    if skilled.is_some() {
        steps
            .check("hireling-answers-as-banker", 25, hireling_bank(owner, npc))
            .await;
    } else {
        steps.blocked(&["hireling-answers-as-banker"], "buy-banker-skill");
    }
    steps
        .check("dismiss-hireling", 20, dismiss(owner, npc))
        .await;
    steps
        .check("hireling-after-relog", 30, async {
            house.exit(&mut database(clients).await?, owner).await?;
            logout(owner, clients).await?;
            *owner = connect_character(clients, 0xa7, 1).await?;
            let listed = hirelings(owner).await?;
            require(
                matches!(listed.as_slice(), [found]
                    if found.hireling == entry.hireling && found.position.is_none()),
                listed,
            )
        })
        .await;
}

async fn hireling_bank(owner: &mut DevClientSession, npc: EntityRef) -> TestResult {
    let bank = a10::bank_gold(owner).await?;
    full_row_e12::talk(owner, npc, "hi").await?;
    for (text, expected) in [
        (
            "bank",
            "What can I do for you and your bank business?".to_owned(),
        ),
        ("balance", format!("Your account balance is {bank} gold.")),
    ] {
        let (_, reply) = full_row_e12::talk(owner, npc, text).await?;
        require(
            matches!(reply.lines.as_slice(), [line] if *line == expected),
            (text, reply.lines),
        )?;
    }
    Ok(())
}

async fn dismiss(owner: &mut DevClientSession, npc: EntityRef) -> TestResult {
    // The second dismissal finds nobody and changes nothing.
    for _ in 0..2 {
        let bytes = a10::accepted(
            owner,
            hireling::CAPABILITY_HIRELING_V1,
            hireling::COMMAND_TYPE_HIRELING,
            &hireling::Request::Dismiss.encode(),
        )
        .await?;
        require(hireling::decode_reply(&bytes) == Some(false), bytes)?;
    }
    let listed = hirelings(owner).await?;
    let projected = management_reply(owner, management::Request::Projection).await?;
    require(
        listed.iter().all(|entry| entry.position.is_none())
            && projected == management::Reply::Projection(Vec::new()),
        (listed, projected),
    )?;
    character_prep::await_state(owner, "the dismissed hireling to vanish", |owner, _| {
        let shown = owner
            .session_mut()
            .visible_appearances()
            .iter()
            .any(|seen| seen.entity.entity == npc && seen.entity.kind == EntityKind::Npc);
        (!shown).then_some(())
    })
    .await
}
