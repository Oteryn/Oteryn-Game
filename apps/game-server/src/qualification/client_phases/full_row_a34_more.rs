//! A34 part 1. Races that need an offer, an auction, a guild, a team, a house
//! or a boss room first.
use super::*;
use full_row_a10 as a10;
use full_row_g01::HOUSE;
use oteryn_dev_client::client_runtime::house::{self as client_house, Action};
use oteryn_protocol_oteryn::{
    depot,
    guild::{self, GuildIntent, GuildQuery, GuildQueryResult},
    guild_bank::{self as bank, GuildBankAction, GuildBankIntent},
    house::{self as house_wire, HouseDisposition},
    market, server_modal as modal,
    team_finder::{self as leader, LeaderListing, TeamTarget},
    team_finder_members as members,
};

// Infernoid spiritual soul core, a stackable ware of the market catalogue (A12).
const WARE: u32 = 53155;
const PRICE: u64 = 400;
const FUNDS: i64 = 10_000;

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    Box::pin(market_races(steps, clients)).await;
    Box::pin(three(steps, clients)).await;
    steps
        .check("equal-bids", 200, Box::pin(equal_bids(clients)))
        .await;
    steps
        .check("guild-bank", 200, Box::pin(guild_bank(clients)))
        .await;
    steps.check("bed", 260, Box::pin(bed_race(clients))).await;
    steps
        .check("boss-lever", 200, Box::pin(boss_lever(clients)))
        .await;
}

/// Three dedicated characters in the slots 0, 1 and 2.
pub(super) async fn trio(
    clients: &SeamClients<'_>,
    accounts: [&'static str; 3],
) -> TestResult<(Vec<String>, Vec<[u8; 16]>)> {
    let (mut ids, mut characters) =
        prep::dedicated_slots(clients, &[(0, accounts[0]), (1, accounts[1])]).await?;
    ids.truncate(2);
    characters.truncate(2);
    let third = prep::dedicated_character(
        &SeamClients {
            accounts: &ids,
            characters: &characters,
            ..*clients
        },
        accounts[2],
    )
    .await?;
    ids.push(String::new());
    characters.push([0; 16]);
    third.replace_slot(
        &SeamClients {
            accounts: &ids,
            characters: &characters,
            ..*clients
        },
        2,
    )
}

/// Three sessions; while one acts the two others are kept alive by hand.
pub(super) struct Trio {
    pub(super) a: Client,
    pub(super) b: Client,
    pub(super) c: Client,
}

impl Trio {
    pub(super) async fn login(clients: &SeamClients<'_>, at: [TilePos; 3]) -> TestResult<Self> {
        let mut a = login(clients, 0, at[0]).await?;
        let mut b = keep_alive(&mut a, login(clients, 1, at[1])).await?;
        let c = keep_alive(&mut a, keep_alive(&mut b, login(clients, 2, at[2]))).await?;
        Ok(Self { a, b, c })
    }

    pub(super) async fn rest(&mut self, time: Duration) -> TestResult {
        let (a, b, c) = tokio::join!(
            self.a.service_liveness(time),
            self.b.service_liveness(time),
            self.c.service_liveness(time)
        );
        a?;
        b?;
        c?;
        Ok(())
    }

    pub(super) async fn leave(mut self) -> TestResult {
        let (a, b, c) = tokio::join!(
            full_row_p05::logout_after_combat(&mut self.a),
            full_row_p05::logout_after_combat(&mut self.b),
            full_row_p05::logout_after_combat(&mut self.c)
        );
        a?;
        b?;
        c
    }
}

fn order(action: u8) -> market::MarketRequest {
    market::MarketRequest {
        action,
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    }
}

async fn gold(c: &mut Client) -> TestResult<u64> {
    Ok(npc_sweep::balances(c).await?.bank_gold)
}

async fn posted(c: &mut Client) -> TestResult<u32> {
    Ok(full_row_a12::inbox(
        &full_row_a12::search(c, WARE).await?,
        WARE,
    ))
}

/// Put the whole carried ware into the depot, where the market sells from.
async fn store_ware(c: &mut Client) -> TestResult {
    let browse = depot::DepotIntent {
        town: None,
        box_number: 1,
        page: 0,
        action: depot::DepotAction::Browse,
    };
    let opened = full_row_e08::depot_intent(c, browse).await?;
    require(
        opened.outcome == depot::DepotOutcome::Opened,
        ("depot expected Opened", &opened),
    )?;
    let town = opened.town.ok_or("expected a depot town, none")?;
    let stack = handle(c, WARE)?;
    let moved = full_row_e08::depot_intent(
        c,
        depot::DepotIntent {
            town: Some(town),
            action: depot::DepotAction::Deposit(stack),
            ..browse
        },
    )
    .await?;
    require(
        moved.outcome == depot::DepotOutcome::Moved,
        ("ware deposit expected Moved", moved),
    )
}

/// Offer one ware and return the offer id.
async fn sell_one(c: &mut Client, definition: u32) -> TestResult<[u8; 16]> {
    let reply = full_row_e06::command(
        c,
        market::MarketRequest {
            definition,
            amount: 1,
            price: PRICE,
            ..order(6)
        },
    )
    .await?;
    require(
        (reply.action, reply.code) == (6, 1) && reply.offer != [0; 16],
        ("sell offer expected accepted", &reply),
    )?;
    Ok(reply.offer)
}

async fn market_races(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "a seller with 2 soul cores, two buyers, 10000 bank gold and Premium each",
        "the last piece of an offer for two buyers",
    );
    let ready = steps
        .check("market-players", 300, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let (accounts, characters) = trio(
                clients,
                [
                    "NODE_BOOT_E05_SELLER_ACCOUNT",
                    "NODE_BOOT_E05_BUYER_ACCOUNT",
                    "NODE_BOOT_P06_ACCOUNT",
                ],
            )
            .await?;
            let scope = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            kit(scope, 0, &[(WARE, 2)]).await?;
            for slot in 0..3 {
                wait_character_released(scope, slot).await?;
                full_row_e06::deposit_bank_gold(scope, slot, ROW, FUNDS).await?;
            }
            let mut lockers = full_row_a18::reachable(world, TOWN)
                .into_iter()
                .filter(|&p| open(world, p) && near_locker(world, p));
            let mut next = || lockers.next().ok_or("expected three open tiles at lockers");
            let at = [next()?, next()?, next()?];
            let mut all = Trio::login(scope, at).await?;
            store_ware(&mut all.a).await?;
            let definition =
                provisioning::item_reference(&provisioning::item_index()?, WARE)?.get();
            Ok((all, definition))
        })
        .await;
    let Some((mut all, definition)) = ready else {
        steps.blocked(&["market-two-buyers", "market-cancel"], "market-players");
        return;
    };
    steps
        .check("market-two-buyers", 60, two_buyers(&mut all, definition))
        .await;
    steps
        .check("market-cancel", 60, cancel_or_sell(&mut all, definition))
        .await;
    steps.check("market-out", 80, all.leave()).await;
}

/// game.cpp:10664: the offer is gone for the second buyer, who keeps his gold.
async fn two_buyers(all: &mut Trio, definition: u32) -> TestResult {
    let offer = sell_one(&mut all.a, definition).await?;
    let before = (
        gold(&mut all.a).await?,
        gold(&mut all.b).await?,
        gold(&mut all.c).await?,
    );
    let mail = (posted(&mut all.b).await?, posted(&mut all.c).await?);
    let buy = market::MarketRequest {
        offer,
        amount: 1,
        ..order(8)
    };
    let (b, c) = tokio::join!(
        full_row_e06::command(&mut all.b, buy),
        full_row_e06::command(&mut all.c, buy)
    );
    let (b, c) = (b?, c?);
    let won = (b.code == 1, c.code == 1);
    require(
        won.0 != won.1,
        ("last piece expected exactly one buyer", &b, &c),
    )?;
    all.rest(Duration::from_millis(500)).await?;
    let (pay_b, pay_c) = if won.0 { (PRICE, 0) } else { (0, PRICE) };
    let after = (
        gold(&mut all.a).await?,
        gold(&mut all.b).await?,
        gold(&mut all.c).await?,
    );
    require(
        after == (before.0 + PRICE, before.1 - pay_b, before.2 - pay_c),
        ("one sale expected one payment of 400", before, after, won),
    )?;
    let now = (posted(&mut all.b).await?, posted(&mut all.c).await?);
    require(
        now == (mail.0 + u32::from(won.0), mail.1 + u32::from(won.1)),
        ("one ware expected in the winner's inbox", mail, now, won),
    )
}

/// game.cpp:10580 and 10664: either the cancel or the sale finds the offer.
async fn cancel_or_sell(all: &mut Trio, definition: u32) -> TestResult {
    let offer = sell_one(&mut all.a, definition).await?;
    let before = (gold(&mut all.a).await?, gold(&mut all.b).await?);
    let mail = (posted(&mut all.a).await?, posted(&mut all.b).await?);
    let (cancel, buy) = tokio::join!(
        full_row_e06::command(&mut all.a, market::MarketRequest { offer, ..order(7) }),
        full_row_e06::command(
            &mut all.b,
            market::MarketRequest {
                offer,
                amount: 1,
                ..order(8)
            }
        )
    );
    let (cancel, buy) = (cancel?, buy?);
    let sold = buy.code == 1;
    require(
        sold != (cancel.code == 1),
        ("expected either the cancel or the sale", &cancel, &buy),
    )?;
    all.rest(Duration::from_millis(500)).await?;
    let paid = if sold { PRICE } else { 0 };
    let after = (gold(&mut all.a).await?, gold(&mut all.b).await?);
    let now = (posted(&mut all.a).await?, posted(&mut all.b).await?);
    require(
        after == (before.0 + paid, before.1 - paid)
            && now == (mail.0 + u32::from(!sold), mail.1 + u32::from(sold)),
        (
            "ware and 400 gold expected once",
            sold,
            before,
            after,
            mail,
            now,
        ),
    )?;
    let own = full_row_e06::command(&mut all.a, order(3)).await?;
    require(
        own.rows.iter().all(|r| r.offer != offer),
        ("closed offer expected gone from the own list", own),
    )
}

/// The push, the two party invitations and the last team place.
async fn three(steps: &mut Steps, clients: &SeamClients<'_>) {
    prep::declare_seeded(
        ROW,
        "three level 100 knights in the town",
        "one target for two other players",
    );
    let ready = steps
        .check("trio-players", 260, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let (accounts, characters) = trio(
                clients,
                [
                    "NODE_BOOT_P01_ACCOUNT",
                    "NODE_BOOT_P02_ACCOUNT",
                    "NODE_BOOT_P07_ACCOUNT",
                ],
            )
            .await?;
            let scope = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            for slot in 0..3 {
                prep::prepare_build(scope, slot, 100, "knight").await?;
            }
            let temple = prep::home_temple(scope, 0, world).await?;
            let centre = full_row_a18::reachable(world, temple)
                .into_iter()
                .find(|&p| {
                    let free = |q| open(world, q) && full_row_a18::protected(world, q);
                    free(p)
                        && full_row_a19::around(p).count() == 8
                        && full_row_a19::around(p).all(free)
                })
                .ok_or("expected an open protected 3x3 square near the temple")?;
            let side =
                |dy| town_actions::offset(centre, 0, dy).ok_or("expected a tile beside the square");
            let all = Trio::login(scope, [side(-1)?, centre, side(1)?]).await?;
            Ok((all, centre))
        })
        .await;
    let Some((mut all, centre)) = ready else {
        steps.blocked(
            &["push-two-ways", "two-party-leaders", "last-team-place"],
            "trio-players",
        );
        return;
    };
    steps
        .check("push-two-ways", 40, push_two_ways(&mut all, centre))
        .await;
    steps
        .check("two-party-leaders", 40, two_leaders(&mut all))
        .await;
    steps
        .check("last-team-place", 60, last_place(&mut all))
        .await;
    steps.check("trio-out", 80, all.leave()).await;
}

/// game.cpp:1640-1700: after the first push the other goal is two tiles away
/// ("Destination is out of reach.", push answer 6).
async fn push_two_ways(all: &mut Trio, centre: TilePos) -> TestResult {
    const OUT_OF_REACH: u8 = 6;
    let victim = own_actor(&all.b)?;
    let (west, east) = (beside(centre, -1)?, beside(centre, 1)?);
    let (a, c) = tokio::join!(
        full_row_a19::push(&mut all.a, victim, west),
        full_row_a19::push(&mut all.c, victim, east)
    );
    let (a, c) = (a?, c?);
    let to = match (a, c) {
        (full_row_a19::MOVED, OUT_OF_REACH) => west,
        (OUT_OF_REACH, full_row_a19::MOVED) => east,
        answers => {
            return Err(format!(
                "two pushes expected one moved (1) and one out of reach (6), saw {answers:?}"
            )
            .into());
        }
    };
    all.rest(SETTLE).await?;
    let seen = (
        full_row_a18::position_of(&all.a, victim),
        here(&all.b)?,
        full_row_a18::position_of(&all.c, victim),
    );
    require(
        seen == (Some(to), to, Some(to)),
        ("three views expected the pushed player at", to, seen),
    )
}

/// game.cpp:9386 refuses a second join ("You are already in a party.").
async fn two_leaders(all: &mut Trio) -> TestResult {
    let victim = own_actor(&all.b)?;
    let (a, c) = tokio::join!(
        full_row_a07::party_command(
            &mut all.a,
            Some(PartyIntent::Invite(victim)),
            PartyDisposition::Ok
        ),
        full_row_a07::party_command(
            &mut all.c,
            Some(PartyIntent::Invite(victim)),
            PartyDisposition::Ok
        )
    );
    a?;
    c?;
    let invited = full_row_a07::party_command(&mut all.b, None, PartyDisposition::Ok)
        .await?
        .invitations;
    let [first, second] = invited.as_slice() else {
        return Err(format!("expected two invitations, saw {invited:?}").into());
    };
    let (kept, lost) = (first.clone(), second.clone());
    full_row_a07::party_command(
        &mut all.b,
        Some(PartyIntent::Accept(kept.handle)),
        PartyDisposition::Ok,
    )
    .await?;
    let refused = full_row_a07::party_command(
        &mut all.b,
        Some(PartyIntent::Accept(lost.handle)),
        PartyDisposition::AlreadyInParty,
    )
    .await;
    let names = (own_name(&all.a)?, own_name(&all.b)?, own_name(&all.c)?);
    let view = full_row_a07::party_command(&mut all.b, None, PartyDisposition::Ok).await?;
    full_row_a07::party_command(&mut all.b, Some(PartyIntent::Leave), PartyDisposition::Ok).await?;
    for c in [&mut all.a, &mut all.c] {
        // The other leader's party has only an open invitation left.
        full_row_g15::party(c, Some(PartyIntent::Leave)).await?;
    }
    refused?;
    require(
        view.members.len() == 2
            && view.members.iter().any(|m| m.name == kept.name)
            && view.members.iter().any(|m| m.name == names.1)
            && view.members.iter().all(|m| m.name != lost.name),
        (
            "party of the first invitation expected",
            kept.name,
            view.members,
            names,
        ),
    )
}

async fn team(
    c: &mut Client,
    query: members::TeamFinderQuery,
) -> TestResult<members::TeamFinderResult> {
    let payload = members::encode_query(query).map_err(|e| format!("team query: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
        members::COMMAND_TYPE_TEAM_FINDER_QUERY,
        &payload,
    )
    .await?;
    members::decode_result(&reply.payload)
        .map_err(|e| format!("team reply {:?}: {e:?}", reply.status).into())
}

async fn request_place(c: &mut Client, listing: LeaderListing) -> TestResult<u64> {
    let members::TeamFinderResult::Browse { listings, .. } =
        team(c, members::TeamFinderQuery::Browse { after: None }).await?
    else {
        return Err("expected the team list, saw applicants".into());
    };
    let found = listings
        .iter()
        .find(|l| l.listing.min_level == listing.min_level && l.listing.slots == listing.slots)
        .ok_or_else(|| format!("expected the new team in the list, saw {listings:?}"))?
        .leader_handle;
    let payload = members::encode_member_action(members::MemberAction::Request { leader: found })
        .map_err(|e| format!("team request: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
        members::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
        &payload,
    )
    .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("place request expected Accepted", reply.status),
    )?;
    Ok(found)
}

async fn cancel_request(c: &mut Client, leader: u64) -> TestResult {
    let payload = members::encode_member_action(members::MemberAction::Cancel { leader })
        .map_err(|e| format!("team cancel: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
        members::COMMAND_TYPE_TEAM_FINDER_MEMBER_ACTION,
        &payload,
    )
    .await?;
    require(
        reply.status == CommandStatus::Accepted,
        ("request cancel expected Accepted", reply.status),
    )
}

async fn applicants(c: &mut Client) -> TestResult<Vec<members::Applicant>> {
    match team(c, members::TeamFinderQuery::Applicants { after: None }).await? {
        members::TeamFinderResult::Applicants { members, .. } => Ok(members),
        other => Err(format!("expected applicants, saw {other:?}").into()),
    }
}

/// Two players ask for the one free place together; the leader accepts both.
async fn last_place(all: &mut Trio) -> TestResult {
    let listing = LeaderListing {
        min_level: 7,
        max_level: 4_001,
        vocation_mask: 0x3f,
        slots: 2,
        free_slots: 1,
        party_members_join: false,
        timestamp: 1,
        target: TeamTarget::Boss(1),
    };
    let payload = leader::encode_upsert(listing).map_err(|e| format!("team listing: {e:?}"))?;
    let made = prep::command_unless_busy(
        &mut all.a,
        leader::CAPABILITY_TEAM_FINDER_LEADER_V1,
        leader::COMMAND_TYPE_TEAM_FINDER_LEADER_UPSERT,
        &payload,
    )
    .await?;
    require(
        made.status == CommandStatus::Accepted,
        ("team listing expected Accepted", made.status),
    )?;
    let (b, c) = tokio::join!(
        request_place(&mut all.b, listing),
        request_place(&mut all.c, listing)
    );
    let (b, c) = (b?, c?);
    let waiting = applicants(&mut all.a).await?;
    require(
        waiting.len() == 2
            && waiting
                .iter()
                .all(|m| m.status == members::MemberStatus::Pending),
        ("expected two pending requests", &waiting),
    )?;
    let mut answers = Vec::new();
    for one in &waiting {
        let payload =
            members::encode_leader_action(members::LeaderAction::Accept { member: one.handle })
                .map_err(|e| format!("team accept: {e:?}"))?;
        answers.push(
            prep::command_unless_busy(
                &mut all.a,
                members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
                members::COMMAND_TYPE_TEAM_FINDER_LEADER_ACTION,
                &payload,
            )
            .await?
            .status,
        );
    }
    let after = applicants(&mut all.a).await?;
    cancel_request(&mut all.b, b).await?;
    cancel_request(&mut all.c, c).await?;
    for one in [&mut all.b, &mut all.c, &mut all.a] {
        full_row_g15::party(one, Some(PartyIntent::Leave)).await?;
    }
    let gone = prep::command_unless_busy(
        &mut all.a,
        leader::CAPABILITY_TEAM_FINDER_LEADER_V1,
        leader::COMMAND_TYPE_TEAM_FINDER_LEADER_REMOVE,
        &[],
    )
    .await?;
    let taken = after
        .iter()
        .filter(|m| m.status == members::MemberStatus::Accepted)
        .count();
    require(
        answers.first() == Some(&CommandStatus::Accepted)
            && answers.get(1) != Some(&CommandStatus::Accepted)
            && taken == 1
            && gone.status == CommandStatus::Accepted,
        ("one place expected one member", answers, after, gone.status),
    )
}

/// game.cpp:12435-12510: the first bidder leads and pays; an equal bid only
/// raises the public price to that amount, and its bidder pays nothing.
async fn equal_bids(clients: &SeamClients<'_>) -> TestResult {
    prep::declare_seeded(
        ROW,
        "two level 100 knights, Premium and bank gold for one bid",
        "two equal bids for a vacant house",
    );
    let (accounts, characters) = prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_E04_FIRST_ACCOUNT"),
            (1, "NODE_BOOT_E04_SECOND_ACCOUNT"),
        ],
    )
    .await?;
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    for slot in [0, 1] {
        prep::prepare_build(scope, slot, 100, "knight").await?;
        full_row_e06::deposit_bank_gold(scope, slot, ROW, 2_000_000).await?;
    }
    let world = full_e2ef7::qualification_world(clients)?;
    let at = square(world, prep::home_temple(scope, 0, world).await?, true)?;
    let mut p = pair(scope, beside(at, -1)?, beside(at, 1)?).await?;
    let result = async {
        let lot = a10::auction_row(&mut p.a, scope.world, |r| {
            r.kind == 1 && r.state == 1 && r.rent > 0 && r.rent < 500_000 && r.house != HOUSE
        })
        .await?;
        let amount = lot.rent.max(lot.price).max(10_000);
        let before = (gold(&mut p.a).await?, gold(&mut p.b).await?);
        let (a, b) = tokio::join!(
            bid(&mut p.a, scope.world, &lot, amount),
            bid(&mut p.b, scope.world, &lot, amount)
        );
        let (a, b) = (a?, b?);
        p.rest(SETTLE).await?;
        let rows = (
            a10::auction_row(&mut p.a, scope.world, |r| r.house == lot.house).await?,
            a10::auction_row(&mut p.b, scope.world, |r| r.house == lot.house).await?,
        );
        let after = (gold(&mut p.a).await?, gold(&mut p.b).await?);
        let leads = (
            rows.0.maximum == Some(amount),
            rows.1.maximum == Some(amount),
        );
        let held = amount + lot.rent;
        let pay = (
            if leads.0 { held } else { 0 },
            if leads.1 { held } else { 0 },
        );
        require(
            a == HouseDisposition::Ok as u64
                && b == HouseDisposition::Ok as u64
                && leads.0 != leads.1
                && rows.0.state == 2
                && rows.1.state == 2
                && rows.0.price == amount
                && rows.1.price == amount
                && after == (before.0 - pay.0, before.1 - pay.1),
            (
                "equal bids expected one leader, public price of the bid, one payment",
                amount,
                lot.rent,
                (a, b),
                rows,
                before,
                after,
            ),
        )
    }
    .await;
    let out = p.leave().await;
    result.and(out)
}

/// A bid against the seen revision. The wire refuses an outdated revision
/// (Conflict), so the player's window reads the row and bids once more.
async fn bid(
    c: &mut Client,
    world: [u8; 16],
    lot: &client_house::Row,
    amount: u64,
) -> TestResult<u64> {
    let mut revision = lot.revision;
    for attempt in 0..3 {
        let command = client_house::mutation(world, &lot.house, revision, &Action::Bid(amount))?;
        let bytes = a10::accepted(c, command.capability, command.kind, &command.payload).await?;
        let (answer, _) = client_house::result(&bytes)?;
        if answer != HouseDisposition::Conflict as u64 || attempt == 2 {
            return Ok(answer);
        }
        revision = a10::auction_row(c, world, |r| r.house == lot.house)
            .await?
            .revision;
    }
    Err("no bid was sent".into())
}

pub(super) async fn guild_do(
    c: &mut Client,
    intent: &GuildIntent,
) -> TestResult<guild::GuildIntentResult> {
    let payload = guild::encode_guild_intent(intent).map_err(|e| format!("intent: {e:?}"))?;
    let reply = prep::command_unless_busy(
        c,
        intent.required_capability(),
        guild::COMMAND_TYPE_GUILD_INTENT,
        &payload,
    )
    .await?;
    guild::decode_guild_intent_result(&reply.payload)
        .map_err(|e| format!("{intent:?} gave {:?} {e:?}", reply.status).into())
}

pub(super) async fn guild_ok(c: &mut Client, intent: &GuildIntent) -> TestResult {
    let result = guild_do(c, intent).await?;
    require(
        result.code == 1,
        ("guild change expected code 1", intent, result),
    )
}

pub(super) async fn own_guild(c: &mut Client) -> TestResult<Option<guild::GuildSummary>> {
    let payload =
        guild::encode_guild_query(&GuildQuery::Own).map_err(|e| format!("query: {e:?}"))?;
    let bytes = a10::accepted(
        c,
        guild::CAPABILITY_GUILD_V1,
        guild::COMMAND_TYPE_GUILD_QUERY,
        &payload,
    )
    .await?;
    match guild::decode_guild_query_result(&bytes).map_err(|e| format!("own guild: {e:?}"))? {
        GuildQueryResult::Own(summary) => Ok(summary),
        other => Err(format!("expected the own guild, saw {other:?}").into()),
    }
}

pub(super) async fn bank_do(
    c: &mut Client,
    guild: [u8; 16],
    action: GuildBankAction,
) -> TestResult<bank::GuildBankReply> {
    let payload = bank::encode_guild_bank_intent(&GuildBankIntent { guild, action })
        .map_err(|e| format!("guild bank intent: {e:?}"))?;
    let bytes = a10::accepted(
        c,
        bank::CAPABILITY_GUILD_BANK_V1,
        bank::COMMAND_TYPE_GUILD_BANK_INTENT,
        &payload,
    )
    .await?;
    bank::decode_guild_bank_reply(&bytes).map_err(|e| format!("guild bank: {e:?}").into())
}

/// Leader of slot 0 and a member of slot 1, both Premium; returns the guild.
pub(super) async fn found_guild(p: &mut Pair, name: &str) -> TestResult<[u8; 16]> {
    let made = guild_do(
        &mut p.a,
        &GuildIntent::Found {
            name: name.to_owned(),
        },
    )
    .await?;
    require(made.code == 1, ("guild founding expected code 1", &made))?;
    let guild = made.guild;
    let member = own_name(&p.b)?;
    guild_ok(
        &mut p.a,
        &GuildIntent::Invite {
            guild,
            name: member,
        },
    )
    .await?;
    guild_ok(&mut p.b, &GuildIntent::Join { guild }).await?;
    Ok(guild)
}

/// The leader and a vice leader both withdraw the whole balance
/// (data/npclib/npc_system/bank_system.lua guild withdraw: one booking each).
async fn guild_bank(clients: &SeamClients<'_>) -> TestResult {
    prep::declare_seeded(
        ROW,
        "a druid and a paladin of level 100, Premium and 10000 bank gold",
        "a guild whose whole balance two officers withdraw",
    );
    let (accounts, characters) = prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_C19B_DRUID_ACCOUNT"),
            (1, "NODE_BOOT_C19B_PALADIN_ACCOUNT"),
        ],
    )
    .await?;
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    for (slot, profile) in [(0, "sweep-druid"), (1, "sweep-paladin")] {
        prep::prepare_build(scope, slot, 100, profile).await?;
        full_row_e06::deposit_bank_gold(scope, slot, ROW, FUNDS).await?;
    }
    let world = full_e2ef7::qualification_world(clients)?;
    let at = square(world, prep::home_temple(scope, 0, world).await?, true)?;
    let mut p = pair(scope, beside(at, -1)?, beside(at, 1)?).await?;
    let name = "Race Bankers";
    let result = async {
        for c in [&p.a, &p.b] {
            prep::grant_premium(c).await?;
        }
        p.rest(Duration::from_millis(500)).await?;
        let guild = found_guild(&mut p, name).await?;
        let result = withdraw_race(&mut p, guild, characters[1]).await;
        let gone = bank_do(&mut p.a, guild, GuildBankAction::Disband(name.to_owned())).await?;
        result?;
        require(gone.code == 1, ("disband expected code 1", gone))
    }
    .await;
    let out = p.leave().await;
    result.and(out)
}

async fn withdraw_race(p: &mut Pair, guild: [u8; 16], member: [u8; 16]) -> TestResult {
    const INSUFFICIENT: u8 = 4;
    let own = own_guild(&mut p.a)
        .await?
        .ok_or("expected the founded guild")?;
    guild_ok(
        &mut p.a,
        &GuildIntent::SetRank {
            guild,
            character: member,
            level: 2,
            expected_revision: own.revision,
        },
    )
    .await?;
    let put = bank_do(&mut p.a, guild, GuildBankAction::Deposit(1_000)).await?;
    require(
        put.code == 1 && put.guild_balance == 1_000,
        ("deposit expected a guild balance of 1000", put),
    )?;
    let before = (gold(&mut p.a).await?, gold(&mut p.b).await?);
    let (a, b) = tokio::join!(
        bank_do(&mut p.a, guild, GuildBankAction::Withdraw(1_000)),
        bank_do(&mut p.b, guild, GuildBankAction::Withdraw(1_000))
    );
    let (a, b) = (a?, b?);
    let after = (gold(&mut p.a).await?, gold(&mut p.b).await?);
    let expected = match (a.code, b.code) {
        (1, INSUFFICIENT) => (before.0 + 1_000, before.1),
        (INSUFFICIENT, 1) => (before.0, before.1 + 1_000),
        codes => {
            return Err(format!(
                "two withdrawals expected codes 1 and 4, saw {codes:?}, gold {before:?} {after:?}"
            )
            .into());
        }
    };
    require(
        after == expected && a.guild_balance == 0 && b.guild_balance == 0,
        ("guild gold expected once", expected, after, a, b),
    )
}

pub(super) async fn guest_list(
    c: &mut Client,
    world: [u8; 16],
    guests: Vec<[u8; 16]>,
) -> TestResult {
    let house = full_row_g01::authored_house()?;
    let town = house["town"]["key"]
        .as_str()
        .ok_or("expected an authored house town")?;
    let query = house_wire::encode_house_acl_read_query(
        world,
        town,
        &house_wire::HouseAclRead {
            house: HOUSE.into(),
            selector: house_wire::HouseAclSelector::Guest,
        },
    )
    .map_err(|e| format!("guest query: {e:?}"))?;
    let read = a10::accepted(
        c,
        house_wire::CAPABILITY_HOUSE_V1,
        house_wire::COMMAND_TYPE_HOUSE_QUERY,
        &query,
    )
    .await?;
    let before =
        house_wire::decode_house_acl_snapshot(&read).map_err(|e| format!("guest list: {e:?}"))?;
    let change = client_house::mutation(world, HOUSE, before.revision, &Action::Guests(guests))?;
    let bytes = a10::accepted(c, change.capability, change.kind, &change.payload).await?;
    let (answer, _) = client_house::result(&bytes)?;
    require(
        answer == HouseDisposition::Ok as u64,
        ("guest list change expected Ok", answer),
    )
}

// Crystal data/items/items.xml bedpart="pillow".
fn pillow(id: u16) -> bool {
    matches!(id, 694..=726 | 732 | 734 | 51214 | 51216 | 51218) && id.is_multiple_of(2)
}

/// The free pillows of this house in view, the nearest first.
fn pillows(c: &mut Client, w: &BundleWorld) -> TestResult<Vec<Object>> {
    let at = here(c)?;
    let house = w.facts().house_id(at).ok_or("expected the guest inside")?;
    let mut found = Vec::new();
    for t in c
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
    {
        let p = tile(t.position)?;
        if p.floor != at.floor || w.facts().house_id(p) != Some(house) {
            continue;
        }
        for i in t.items {
            if let MapOrigin::BaseOrdinal { ordinal, .. } = i.origin
                && pillow(i.appearance_id)
            {
                found.push(Object {
                    at: p,
                    ordinal,
                    appearance: i.appearance_id,
                });
            }
        }
    }
    found.sort_by_key(|o| o.at.x.abs_diff(at.x) + o.at.y.abs_diff(at.y));
    Ok(found)
}

async fn to_pillow(
    c: &mut Client,
    w: &BundleWorld,
    bed: Object,
    taken: Option<TilePos>,
) -> TestResult {
    let from = here(c)?;
    let house = w.facts().house_id(from);
    let path = route_avoiding(
        w,
        from,
        |p| Some(p) != taken && p != bed.at && within(p, bed.at, 1),
        |p| Some(p) != taken && w.facts().house_id(p) == house,
    )
    .ok_or_else(|| format!("expected a way to the pillow {bed:?} besides {taken:?}"))?;
    walk(c, w, &path).await
}

/// Use the pillow and return the "Choose a Skill" dialog answer, not yet sent.
async fn choose(c: &mut Client, w: &BundleWorld, bed: Object) -> TestResult<modal::Answer> {
    let (revision, _) = pose(c, bed)?;
    use_thing(c, full_row_m08::target(w, bed, revision)?).await?;
    let bytes = a10::accepted(
        c,
        modal::CAPABILITY_SERVER_MODAL_V1,
        modal::COMMAND_TYPE_SERVER_MODAL_QUERY,
        &[],
    )
    .await?;
    let Ok(modal::Reply::Dialog(dialog)) = modal::Reply::decode(&bytes) else {
        return Err(format!("expected \"Choose a Skill\", saw {bytes:?}").into());
    };
    let choice_id = dialog
        .choices
        .iter()
        .find(|(_, label)| label == "Magic Level and Shielding")
        .map(|(id, _)| *id);
    require(
        dialog.title == "Choose a Skill" && choice_id.is_some(),
        ("expected \"Choose a Skill\"", &dialog),
    )?;
    Ok(modal::Answer {
        dialog_id: dialog.id,
        button_id: 1,
        choice_id,
    })
}

async fn lie_down(c: &mut Client, answer: modal::Answer) -> TestResult<bool> {
    let reply = prep::command_unless_busy(
        c,
        modal::CAPABILITY_SERVER_MODAL_V1,
        modal::COMMAND_TYPE_SERVER_MODAL_ANSWER,
        &answer.encode()?,
    )
    .await?;
    let sleeps = modal::Reply::decode(&reply.payload);
    Ok(reply.status == CommandStatus::Accepted
        && sleeps == Ok(modal::Reply::AnsweredAndLoggedOut(answer)))
}

/// bed.cpp:162-175: an occupied bed gives a guest only a puff (effect 3).
async fn bed_race(clients: &SeamClients<'_>) -> TestResult {
    prep::declare_seeded(
        ROW,
        "Upper Swamp Lane 4 ownership; both guest accounts are provisioned with Premium",
        "two invited guests lie down in one bed",
    );
    let w = full_e2ef7::qualification_world(clients)?;
    let (accounts, characters) = trio(
        clients,
        [
            "NODE_BOOT_C19B_PALADIN_ACCOUNT",
            "NODE_BOOT_G23_ACCOUNT",
            "NODE_BOOT_P22D_ACCOUNT",
        ],
    )
    .await?;
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    full_row_g01::prepare_owned_house(scope).await?;
    full_row_g07::assign_fixture_scope(scope).await?;
    let mut owner = connect_character(scope, 0x3a, 0).await?;
    let invited = guest_list(&mut owner, scope.world, characters[1..].to_vec()).await;
    harness_support::seed_logout(&mut owner).await?;
    invited?;
    let entry = TilePos {
        x: 32360,
        y: 32252,
        floor: -7,
    };
    let mut guests = Vec::new();
    for slot in [1, 2] {
        let enter = async {
            let mut c = login(scope, slot, entry).await?;
            full_row_g07::enter_house(&mut c, scope).await?;
            Ok(c)
        };
        let c = match guests.first_mut() {
            Some(first) => keep_alive(first, enter).await?,
            None => {
                let mut c = enter.await?;
                let bed = *pillows(&mut c, w)?
                    .first()
                    .ok_or("expected a pillow in the house, none in view")?;
                // Free the entrance for the second guest.
                to_pillow(&mut c, w, bed, None).await?;
                c
            }
        };
        guests.push(c);
    }
    let [b, c] = guests.as_mut_slice() else {
        return Err("expected two guests in the house".into());
    };
    let near = here(b)?;
    let bed = *pillows(b, w)?
        .first()
        .ok_or("expected a pillow beside the first guest")?;
    keep_alive(b, to_pillow(c, w, bed, Some(near))).await?;
    let first = keep_alive(c, choose(b, w, bed)).await?;
    let second = keep_alive(b, choose(c, w, bed)).await?;
    let at = (
        b.world_spatial().actor_position,
        c.world_spatial().actor_position,
    );
    let mut seen = (Seen::start(b), Seen::start(c));
    let (slept_b, slept_c) = tokio::join!(lie_down(b, first), lie_down(c, second));
    let (slept_b, slept_c) = (slept_b?, slept_c?);
    require(
        slept_b != slept_c,
        ("one bed expected one sleeper", slept_b, slept_c),
    )?;
    let (awake, seen, at) = if slept_b {
        (c, &mut seen.1, at.1)
    } else {
        (b, &mut seen.0, at.0)
    };
    let puff = seen
        .require(awake, Duration::from_secs(1), &[Cue::EffectAt(at, 3)])
        .await;
    let shown = pose(awake, bed)?.1;
    let out = harness_support::seed_logout(awake).await;
    require(
        shown != bed.appearance,
        ("expected an occupied pillow", bed, shown),
    )?;
    puff?;
    out
}

/// boss_lever.lua:148: either player on a pad may pull; both enter together once.
async fn boss_lever(clients: &SeamClients<'_>) -> TestResult {
    prep::declare_seeded(
        ROW,
        "two level 1000 knights on the Faceless Bane pads",
        "the lever needs level 250",
    );
    let pad = |x| TilePos {
        x,
        y: 32562,
        floor: -13,
    };
    let (accounts, characters) = prep::dedicated_slots(
        clients,
        &[(0, "NODE_BOOT_W02_ACCOUNT"), (1, "NODE_BOOT_W09_ACCOUNT")],
    )
    .await?;
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    for slot in [0, 1] {
        let mut c = client_row_w10::provision_boss_knight(scope, slot).await?;
        harness_support::seed_logout(&mut c).await?;
    }
    let world = full_row_w02::lever_world(clients)?;
    let mut p = pair(scope, pad(33638), pad(33639)).await?;
    let placement =
        crate::map::view::placement_key(pad(33637), 2).ok_or("expected the lever placement")?;
    let mut key = world.base().digest().to_vec();
    key.extend_from_slice(&placement.to_be_bytes());
    let target = |revision| WorldObjectTarget {
        placement: key.clone(),
        expected_revision: revision,
    };
    let revisions = (
        prep::published_revision(&mut p.a, &key)?,
        prep::published_revision(&mut p.b, &key)?,
    );
    let (a, b) = tokio::join!(
        use_thing(&mut p.a, target(revisions.0)),
        use_thing(&mut p.b, target(revisions.1))
    );
    let (a, b) = (a?, b?);
    let committed = [a.disposition, b.disposition]
        .iter()
        .filter(|d| **d == UseDisposition::Committed)
        .count();
    p.rest(Duration::from_secs(1)).await?;
    let places = (here(&p.a)?, here(&p.b)?);
    let arrival = TilePos {
        x: 33617,
        y: 32567,
        floor: -13,
    };
    let bosses =
        p.a.world_entities()
            .into_iter()
            .flat_map(|v| v.iter())
            .filter(|e| {
                e.display_name
                    .and_then(|n| n.as_str().ok().map(|n| n == "Faceless Bane"))
                    .unwrap_or(false)
            })
            .count();
    // A fighter stays in the room until the boss dies, so the sessions just end.
    require(
        committed == 1
            && within(places.0, arrival, 2)
            && within(places.1, arrival, 2)
            && bosses == 1,
        (
            "one pull expected both players in the room with one boss",
            a.disposition,
            b.disposition,
            places,
            bosses,
        ),
    )
}
