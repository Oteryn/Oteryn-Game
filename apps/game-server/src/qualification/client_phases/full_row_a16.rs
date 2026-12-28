//! A16: Store furniture, cosmetics, Prey Wildcards and an XP Boost, a full Store Inbox, a coin
//! gift to another player and a coin sell offer that a second player buys from.
use super::*;
use full_row_a12::{at_locker, buy, claim, coin_call, quotes, require, store_inbox};
use full_row_a14::{Steps, logout, until};
use full_row_e08::carried_count;
use full_row_s06 as s06;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{appearance, coin_market, coin_transfer, store};
use serde_json::Value;

const ROW: &str = "A16.full";

struct Offer {
    key: &'static str,
    category: &'static str,
    price: u64,
}

const CHAIR: Offer = Offer {
    key: "store:house:alchemistic-chair",
    category: "houses.furniture",
    price: 50,
};
const WILDCARDS: Offer = Offer {
    key: "store:prey-wildcards-5",
    category: "extras.useful-things",
    price: 50,
};
const BOOST: Offer = Offer {
    key: "store:xp-boost-1",
    category: "boosts",
    price: 30,
};
const LION: Offer = Offer {
    key: "store:mount:jade-lion",
    category: "cosmetics.mounts",
    price: 450,
};
const CHAMPION: Offer = Offer {
    key: "store:outfit:champion",
    category: "cosmetics.outfits",
    price: 570,
};
/// One light piece for each purchase, so space and not weight decides.
const CONVERTER: Offer = Offer {
    key: "store:gold-converter",
    category: "useful-things",
    price: 5,
};

/// The Store delivers furniture inside this decoration kit.
const KIT: u32 = 23398;
const CONVERTER_ITEM: u32 = 23722;
const LION_KEY: &str = "oteryn:content.mount.jade_lion";
const CHAMPION_KEY: &str = "oteryn:outfit.champion";
const BOTH_ADDONS: u8 = 3;
const INBOX_SLOTS: usize = 20;
const BOOST_PERCENT: i16 = 50;
const RAT: &str = "oteryn:creature.rat";

const GIFT: u64 = 25;
const SOLD: u64 = 50;
const TAKEN: u64 = 25;
const COIN_PRICE: u64 = 40;
/// 2.5 percent of 50 coins at 40 gold.
const SELL_FEE: u64 = 50;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut steps = Steps::new(ROW);
    if setup(&mut steps, clients).await.is_some() {
        goods(&mut steps, clients).await;
        full_inbox(&mut steps, clients).await;
        gift(&mut steps, clients).await;
        coin_sale(&mut steps, clients).await;
        boost(&mut steps, clients).await;
    } else {
        for names in [
            GOODS_STEPS,
            INBOX_STEPS,
            GIFT_STEPS,
            SALE_STEPS,
            BOOST_STEPS,
        ] {
            steps.blocked(names, "store-players");
        }
    }
    steps.finish("furniture-cosmetics-boost-gift-coin-sale", started);
}

/// Slot 1 owns the largest disposable wallet; slot 0 is the other player.
async fn setup(steps: &mut Steps, clients: &SeamClients<'_>) -> Option<()> {
    steps
        .check("store-players", 120, async {
            character_prep::declare_seeded(
                ROW,
                "level 100 knight as the Store buyer and bank gold for the coin sale",
                "a starter cannot carry the goods or pay another player for coins",
            );
            character_prep::prepare_build(clients, 1, 100, "knight").await?;
            full_row_e06::deposit_bank_gold(clients, 1, ROW, i64::try_from(SELL_FEE)?).await?;
            let payment = i64::try_from(TAKEN * COIN_PRICE)?;
            full_row_e06::deposit_bank_gold(clients, 0, ROW, payment).await?;
            for index in [0, 1] {
                character_prep::place_released_character(
                    clients,
                    index,
                    ROW,
                    TOWN,
                    "stay near the town depot",
                )
                .await?;
            }
            Ok(())
        })
        .await
}

async fn coins(client: &mut DevClientSession) -> TestResult<u64> {
    Ok(quotes(client, BOOST.category).await?.total_coins)
}

/// Buy once and require the exact debit.
async fn purchase(client: &mut DevClientSession, offer: &Offer) -> TestResult {
    let page = quotes(client, offer.category).await?;
    let bought = buy(client, offer.key, page.catalog_revision, offer.price).await?;
    let after = quotes(client, offer.category).await?.total_coins;
    require(
        bought.code == store::StorePurchaseCode::Accepted
            && bought.order_id.is_some()
            && bought.operation_id.is_some()
            && page.total_coins.checked_sub(offer.price) == Some(after),
        (offer.key, bought, page.total_coins, after),
    )
}

/// The same request must be refused before any coin moves.
async fn refused_purchase(client: &mut DevClientSession, offer: &Offer) -> TestResult {
    let page = quotes(client, offer.category).await?;
    let refused = buy(client, offer.key, page.catalog_revision, offer.price).await?;
    let after = quotes(client, offer.category).await?.total_coins;
    require(
        refused.code == store::StorePurchaseCode::OfferUnavailable
            && refused.order_id.is_none()
            && refused.operation_id.is_none()
            && page.total_coins == after,
        (offer.key, refused, page.total_coins, after),
    )
}

const GOODS_STEPS: &[&str] = &[
    "goods-admission",
    "unowned-look-refused",
    "buy-mount",
    "second-mount-costs-nothing",
    "buy-outfit-with-addons",
    "wear-outfit-addons-and-mount",
    "buy-and-claim-furniture",
    "buy-prey-wildcards",
    "goods-after-relog",
];

fn owns_mount(state: &appearance::Snapshot) -> bool {
    state.catalogue.mounts.iter().any(|mount| mount == LION_KEY)
}

fn owns_outfit(state: &appearance::Snapshot) -> bool {
    state
        .catalogue
        .outfits
        .iter()
        .any(|outfit| outfit.key == CHAMPION_KEY && outfit.permitted_addons == BOTH_ADDONS)
}

/// Fold the pushed appearance deltas until the bought look can be chosen.
async fn await_look(
    client: &mut DevClientSession,
    state: &mut appearance::Snapshot,
    owned: impl Fn(&appearance::Snapshot) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Appearance(delta) = event {
                s06::apply_appearance(state, delta.value);
            }
        }
        if owned(state) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("the bought look did not become selectable".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

fn bought_look() -> appearance::Selection {
    appearance::Selection {
        outfit_key: CHAMPION_KEY.into(),
        colours: [7, 8, 9, 10],
        addons: BOTH_ADDONS,
        mount_key: Some(LION_KEY.into()),
    }
}

async fn choose_look(
    client: &mut DevClientSession,
    state: &appearance::Snapshot,
) -> TestResult<(CommandStatus, appearance::ChangeResult)> {
    let request = appearance::Change {
        context: state.catalogue.context,
        expected_root_revision: state.catalogue.root_revision,
        prior: state.catalogue.selected.clone(),
        selection: bought_look(),
        content_revision: s06::content_revision()?,
    };
    let (status, result, _) = s06::change(client, &request).await?;
    Ok((status, result))
}

async fn goods(steps: &mut Steps, clients: &SeamClients<'_>) {
    let admitted = steps
        .check("goods-admission", 20, async {
            let mut buyer = connect_world(clients, 0xa7).await?;
            let state = s06::snapshot(&mut buyer)?;
            Ok((buyer, state))
        })
        .await;
    let Some((mut buyer, mut state)) = admitted else {
        steps.blocked(&GOODS_STEPS[1..], "goods-admission");
        return;
    };
    // The cosmetics come first: the later steps drain the events that carry the look.
    steps
        .check("unowned-look-refused", 10, async {
            require(
                !owns_mount(&state) && !owns_outfit(&state),
                "the buyer already owns the look",
            )?;
            let answer = choose_look(&mut buyer, &state).await?;
            require(
                answer == (CommandStatus::Rejected, appearance::ChangeResult::Rejected),
                answer,
            )
        })
        .await;
    let mount = steps
        .check("buy-mount", 30, async {
            purchase(&mut buyer, &LION).await?;
            await_look(&mut buyer, &mut state, owns_mount).await
        })
        .await;
    if mount.is_some() {
        steps
            .check(
                "second-mount-costs-nothing",
                12,
                refused_purchase(&mut buyer, &LION),
            )
            .await;
    } else {
        steps.blocked(&["second-mount-costs-nothing"], "buy-mount");
    }
    let outfit = steps
        .check("buy-outfit-with-addons", 30, async {
            purchase(&mut buyer, &CHAMPION).await?;
            await_look(&mut buyer, &mut state, owns_outfit).await
        })
        .await;
    let worn = if mount.is_some() && outfit.is_some() {
        steps
            .check("wear-outfit-addons-and-mount", 15, async {
                let (status, result) = choose_look(&mut buyer, &state).await?;
                let appearance::ChangeResult::Committed(revision) = result else {
                    return Err(format!("the bought look was refused: {status:?}").into());
                };
                s06::wait_for_selection(&mut buyer, &mut state, revision, &bought_look()).await
            })
            .await
    } else {
        steps.blocked(
            &["wear-outfit-addons-and-mount"],
            "buy-mount-and-buy-outfit-with-addons",
        );
        None
    };
    let kits = steps
        .check("buy-and-claim-furniture", 25, claim_chair(&mut buyer))
        .await;
    let cards = steps
        .check("buy-prey-wildcards", 15, async {
            let before = full_row_p09::prey_state(&mut buyer).await?.wildcard_balance;
            purchase(&mut buyer, &WILDCARDS).await?;
            let after = full_row_p09::prey_state(&mut buyer).await?.wildcard_balance;
            require(before.checked_add(5) == Some(after), (before, after))?;
            Ok(after)
        })
        .await;
    let (Some(()), Some(kits), Some(cards)) = (worn, kits, cards) else {
        steps.blocked(&["goods-after-relog"], "an-earlier-purchase");
        steps
            .check("goods-logout", 12, logout(&mut buyer, clients))
            .await;
        return;
    };
    steps
        .check("goods-after-relog", 45, async {
            let wallet = coins(&mut buyer).await?;
            logout(&mut buyer, clients).await?;
            let mut fresh = connect_world(clients, 0xa8).await?;
            let state = s06::snapshot(&mut fresh)?;
            let worn = state
                .catalogue
                .selected
                .as_ref()
                .map(|look| &look.selection);
            require(
                owns_mount(&state) && owns_outfit(&state) && worn == Some(&bought_look()),
                (worn, &state.catalogue.mounts),
            )?;
            let kit = provisioning::item_reference(&provisioning::item_index()?, KIT)?;
            let kept = (
                carried_count(&fresh, kit),
                full_row_p09::prey_state(&mut fresh).await?.wildcard_balance,
                coins(&mut fresh).await?,
            );
            require(kept == (kits, cards, wallet), (kept, kits, cards, wallet))?;
            logout(&mut fresh, clients).await
        })
        .await;
}

/// The chair arrives as one kit in the Store Inbox and goes to the backpack when claimed.
async fn claim_chair(client: &mut DevClientSession) -> TestResult<u64> {
    let kit = provisioning::item_reference(&provisioning::item_index()?, KIT)?;
    let carried = carried_count(client, kit);
    let before = store_inbox(client).await?;
    purchase(client, &CHAIR).await?;
    let arrived: Vec<_> = store_inbox(client)
        .await?
        .into_iter()
        .filter(|entry| !before.contains(entry))
        .collect();
    let [entry] = arrived.as_slice() else {
        return Err(format!("one kit expected in the Store Inbox: {arrived:?}").into());
    };
    require(u32::from(entry.item_id) == KIT, entry)?;
    claim(client, entry).await?;
    character_prep::await_state(client, "the claimed kit in the backpack", |client, _| {
        let count = carried_count(client, kit);
        (count == carried + 1).then_some(count)
    })
    .await
}

const INBOX_STEPS: &[&str] = &[
    "inbox-admission",
    "fill-store-inbox",
    "full-inbox-refuses-purchase",
    "claimed-item-makes-room-for-one",
    "inbox-after-relog",
];

async fn full_inbox(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(mut buyer) = steps
        .check("inbox-admission", 20, connect_world(clients, 0xa9))
        .await
    else {
        steps.blocked(&INBOX_STEPS[1..], "inbox-admission");
        return;
    };
    let filled = steps
        .check("fill-store-inbox", 150, async {
            let page = quotes(&mut buyer, CONVERTER.category).await?;
            // Unclaimed goods of earlier rows and a hireling lamp take slots of the same
            // Inbox, so the refusal itself marks the end.
            for bought in 0..=INBOX_SLOTS {
                let revision = page.catalog_revision.clone();
                let answer = buy(&mut buyer, CONVERTER.key, revision, CONVERTER.price).await?;
                if answer.code == store::StorePurchaseCode::Accepted {
                    continue;
                }
                let paid = CONVERTER.price * u64::try_from(bought)?;
                let after = coins(&mut buyer).await?;
                return require(
                    bought > 0
                        && answer.code == store::StorePurchaseCode::OfferUnavailable
                        && page.total_coins.checked_sub(paid) == Some(after),
                    (bought, answer, page.total_coins, after),
                );
            }
            Err("the Store Inbox accepted more than its 20 slots".into())
        })
        .await;
    if filled.is_none() {
        steps.blocked(&INBOX_STEPS[2..], "fill-store-inbox");
        steps
            .check("inbox-logout", 12, logout(&mut buyer, clients))
            .await;
        return;
    }
    steps
        .check("full-inbox-refuses-purchase", 15, async {
            let before = store_inbox(&mut buyer).await?;
            refused_purchase(&mut buyer, &CONVERTER).await?;
            let after = store_inbox(&mut buyer).await?;
            require(before == after && after.len() <= INBOX_SLOTS, after)
        })
        .await;
    // Weight cannot explain this: the claimed piece is still carried.
    steps
        .check("claimed-item-makes-room-for-one", 25, async {
            let item = provisioning::item_reference(&provisioning::item_index()?, CONVERTER_ITEM)?;
            let carried = carried_count(&buyer, item);
            let entry = store_inbox(&mut buyer)
                .await?
                .into_iter()
                .find(|entry| u32::from(entry.item_id) == CONVERTER_ITEM)
                .ok_or("no unclaimed gold converter")?;
            claim(&mut buyer, &entry).await?;
            character_prep::await_state(&mut buyer, "the claimed converter", |client, _| {
                (carried_count(client, item) == carried + 1).then_some(())
            })
            .await?;
            purchase(&mut buyer, &CONVERTER).await?;
            refused_purchase(&mut buyer, &CONVERTER).await
        })
        .await;
    steps
        .check("inbox-after-relog", 40, async {
            let before = (store_inbox(&mut buyer).await?, coins(&mut buyer).await?);
            logout(&mut buyer, clients).await?;
            let mut fresh = connect_world(clients, 0xaa).await?;
            let after = (store_inbox(&mut fresh).await?, coins(&mut fresh).await?);
            require(before == after, (&before, &after))?;
            logout(&mut fresh, clients).await
        })
        .await;
}

async fn gift_call(
    client: &mut DevClientSession,
    request: coin_transfer::Request,
) -> TestResult<Value> {
    let payload =
        coin_transfer::encode(&request).map_err(|error| format!("coin gift input: {error:?}"))?;
    let bytes = full_row_a12::command(
        client,
        coin_transfer::CAPABILITY,
        coin_transfer::COMMAND,
        &payload,
    )
    .await?;
    let json = coin_transfer::decode_reply(&bytes)
        .map_err(|error| format!("coin gift reply: {error:?}"))?;
    Ok(serde_json::from_str(&json)?)
}

/// `Some` once Platform settled the operation, an error once it refused it.
fn settled(reply: Value) -> TestResult<Option<Value>> {
    require(reply["result"] == "ok", &reply)?;
    Ok((reply["pending"] == false).then_some(reply))
}

const GIFT_STEPS: &[&str] = &[
    "gift-admission",
    "gift-to-wrong-name-refused",
    "gift-to-own-character-refused",
    "gift-reviewed-and-sent",
    "used-gift-quote-refused",
    "gift-arrives-after-relog",
];

/// One login of the other player that only reads the wallet.
async fn friend_coins(clients: &SeamClients<'_>, tag: u8) -> TestResult<u64> {
    let mut friend = connect_character(clients, tag, 0).await?;
    let total = coins(&mut friend).await?;
    logout(&mut friend, clients).await?;
    Ok(total)
}

async fn gift(steps: &mut Steps, clients: &SeamClients<'_>) {
    let admitted = steps
        .check("gift-admission", 50, async {
            let friend = full_row_g26::character_name(clients, 0).await?;
            let own = full_row_g26::character_name(clients, 1).await?;
            let friend_before = friend_coins(clients, 0xab).await?;
            let giver = connect_world(clients, 0xac).await?;
            Ok((friend, own, friend_before, giver))
        })
        .await;
    let Some((friend, own, friend_before, mut giver)) = admitted else {
        steps.blocked(&GIFT_STEPS[1..], "gift-admission");
        return;
    };
    for (name, recipient, reason) in [
        (
            "gift-to-wrong-name-refused",
            "Nobody Answers Here".to_owned(),
            "recipient_not_found",
        ),
        ("gift-to-own-character-refused", own, "same_account"),
    ] {
        steps
            .check(name, 12, async {
                let before = coins(&mut giver).await?;
                let reply = gift_call(&mut giver, review(&recipient)).await?;
                let after = coins(&mut giver).await?;
                require(
                    reply["result"] == reason && reply["quote"].is_null() && before == after,
                    (reply, before, after),
                )
            })
            .await;
    }
    let sent = steps
        .check("gift-reviewed-and-sent", 45, async {
            let before = coins(&mut giver).await?;
            let reply = gift_call(&mut giver, review(&friend)).await?;
            require(
                reply["result"] == "ok"
                    && reply["recipient"] == friend.as_str()
                    && reply["amount"] == GIFT.to_string().as_str(),
                &reply,
            )?;
            let quote = reply["quote"].as_str().ok_or("gift quote absent")?;
            let confirm = coin_transfer::Request {
                action: 2,
                recipient: friend.clone(),
                amount: GIFT,
                quote: sqlx::types::Uuid::parse_str(quote)?.into_bytes(),
                operation: crate::node::operator_files::uuid_v7()?,
            };
            settled(gift_call(&mut giver, confirm.clone()).await?)?;
            let receipt = coin_transfer::Request {
                action: 3,
                operation: confirm.operation,
                ..coin_transfer::Request::default()
            };
            until(&mut giver, 30, "the gift", async |giver| {
                settled(gift_call(giver, receipt.clone()).await?)
            })
            .await?;
            let after = coins(&mut giver).await?;
            require(before.checked_sub(GIFT) == Some(after), (before, after))?;
            Ok(confirm)
        })
        .await;
    if let Some(confirm) = sent {
        steps
            .check("used-gift-quote-refused", 12, async {
                let before = coins(&mut giver).await?;
                let again = coin_transfer::Request {
                    operation: crate::node::operator_files::uuid_v7()?,
                    ..confirm
                };
                let reply = gift_call(&mut giver, again).await?;
                let after = coins(&mut giver).await?;
                require(
                    reply["result"] == "quote_changed_or_used" && before == after,
                    (reply, before, after),
                )
            })
            .await;
        steps
            .check("gift-arrives-after-relog", 60, async {
                let before = coins(&mut giver).await?;
                logout(&mut giver, clients).await?;
                let received = friend_coins(clients, 0xad).await?;
                require(friend_before + GIFT == received, (friend_before, received))?;
                let mut fresh = connect_world(clients, 0xae).await?;
                let after = coins(&mut fresh).await?;
                require(before == after, (before, after))?;
                logout(&mut fresh, clients).await
            })
            .await;
    } else {
        steps.blocked(&GIFT_STEPS[4..], "gift-reviewed-and-sent");
        steps
            .check("gift-logout", 12, logout(&mut giver, clients))
            .await;
    }
}

fn review(recipient: &str) -> coin_transfer::Request {
    coin_transfer::Request {
        action: 1,
        recipient: recipient.to_owned(),
        amount: GIFT,
        ..coin_transfer::Request::default()
    }
}

const SALE_STEPS: &[&str] = &[
    "open-coin-sell-offer",
    "other-player-buys-coins",
    "too-many-coins-refused",
    "buyer-keeps-coins-after-relog",
    "seller-paid-and-rest-cancelled",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wallet {
    free: u64,
    reserved: u64,
    gold: u64,
}

async fn wallet(client: &mut DevClientSession) -> TestResult<Wallet> {
    let reply = coin_call(
        client,
        coin_market::Request {
            action: 9,
            ..coin_market::Request::default()
        },
    )
    .await?;
    require(reply["result"] == "ok", &reply)?;
    let amount = |field: &str| -> TestResult<u64> {
        Ok(reply[field]
            .as_str()
            .ok_or("wallet amount absent")?
            .parse()?)
    };
    Ok(Wallet {
        free: amount("transferable")? + amount("non_transferable")?,
        reserved: amount("reserved")?,
        gold: npc_sweep::balances(client).await?.bank_gold,
    })
}

/// Send one coin market change and wait for its Platform receipt.
async fn coin_change(client: &mut DevClientSession, request: coin_market::Request) -> TestResult {
    let operation = request.operation;
    settled(coin_call(client, request).await?)?;
    until(client, 30, "the coin market change", async |client| {
        let detail = coin_market::Request {
            action: 8,
            offer: operation,
            ..coin_market::Request::default()
        };
        settled(coin_call(client, detail).await?)
    })
    .await?;
    Ok(())
}

/// The coins left in `offer`, read from the public (1) or the own (2) list.
async fn remaining(
    client: &mut DevClientSession,
    action: u8,
    offer: &str,
) -> TestResult<Option<u64>> {
    let list = coin_call(
        client,
        coin_market::Request {
            action,
            ..coin_market::Request::default()
        },
    )
    .await?;
    let rows = list["offers"].as_array().ok_or("coin offers absent")?;
    Ok(rows
        .iter()
        .find(|row| row["offer"] == offer)
        .filter(|row| row["side"] == "sell" && row["price"] == COIN_PRICE)
        .and_then(|row| row["remaining"].as_u64()))
}

async fn coin_sale(steps: &mut Steps, clients: &SeamClients<'_>) {
    let opened = steps
        .check("open-coin-sell-offer", 90, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let mut seller = connect_world(clients, 0xaf).await?;
            at_locker(&mut seller, world, None).await?;
            let before = wallet(&mut seller).await?;
            let operation = crate::node::operator_files::uuid_v7()?;
            coin_change(
                &mut seller,
                coin_market::Request {
                    action: 3,
                    amount: SOLD,
                    price: COIN_PRICE,
                    operation,
                    ..coin_market::Request::default()
                },
            )
            .await?;
            let offer = uuid_text(&operation);
            let left = remaining(&mut seller, 2, &offer).await?;
            let after = wallet(&mut seller).await?;
            require(
                left == Some(SOLD)
                    && before.free.checked_sub(SOLD) == Some(after.free)
                    && before.reserved + SOLD == after.reserved
                    && before.gold.checked_sub(SELL_FEE) == Some(after.gold),
                (left, before, after),
            )?;
            logout(&mut seller, clients).await?;
            Ok((world, operation, offer, after))
        })
        .await;
    let Some((world, operation, offer, listed)) = opened else {
        steps.blocked(&SALE_STEPS[1..], "open-coin-sell-offer");
        return;
    };
    let bought = steps
        .check("other-player-buys-coins", 90, async {
            let mut buyer = connect_character(clients, 0xb0, 0).await?;
            at_locker(&mut buyer, world, None).await?;
            let seen = remaining(&mut buyer, 1, &offer).await?;
            require(seen == Some(SOLD), seen)?;
            let before = wallet(&mut buyer).await?;
            coin_change(
                &mut buyer,
                coin_market::Request {
                    action: 5,
                    amount: TAKEN,
                    offer: operation,
                    operation: crate::node::operator_files::uuid_v7()?,
                    ..coin_market::Request::default()
                },
            )
            .await?;
            let after = wallet(&mut buyer).await?;
            let left = remaining(&mut buyer, 1, &offer).await?;
            require(
                left == Some(SOLD - TAKEN)
                    && before.free + TAKEN == after.free
                    && before.reserved == after.reserved
                    && before.gold.checked_sub(TAKEN * COIN_PRICE) == Some(after.gold),
                (left, before, after),
            )?;
            Ok((buyer, after))
        })
        .await;
    let sold = if bought.is_some() { TAKEN } else { 0 };
    if let Some((mut buyer, paid)) = bought {
        steps
            .check("too-many-coins-refused", 15, async {
                let reply = coin_call(
                    &mut buyer,
                    coin_market::Request {
                        action: 5,
                        amount: SOLD - TAKEN + 1,
                        offer: operation,
                        operation: crate::node::operator_files::uuid_v7()?,
                        ..coin_market::Request::default()
                    },
                )
                .await?;
                let after = wallet(&mut buyer).await?;
                require(
                    reply["result"] == "invalid_amount" && after == paid,
                    (reply, paid, after),
                )
            })
            .await;
        steps
            .check("buyer-keeps-coins-after-relog", 40, async {
                logout(&mut buyer, clients).await?;
                let kept = friend_coins(clients, 0xb1).await?;
                require(kept == paid.free, (kept, paid))
            })
            .await;
    } else {
        steps.blocked(&SALE_STEPS[2..4], "other-player-buys-coins");
    }
    // Runs after a failed purchase too, so no offer of this row stays open.
    steps
        .check("seller-paid-and-rest-cancelled", 90, async {
            let mut seller = connect_world(clients, 0xb2).await?;
            at_locker(&mut seller, world, None).await?;
            let paid = wallet(&mut seller).await?;
            let left = remaining(&mut seller, 2, &offer).await?;
            coin_change(
                &mut seller,
                coin_market::Request {
                    action: 6,
                    offer: operation,
                    operation: crate::node::operator_files::uuid_v7()?,
                    ..coin_market::Request::default()
                },
            )
            .await?;
            let rest = SOLD - sold;
            let after = wallet(&mut seller).await?;
            let closed = remaining(&mut seller, 1, &offer).await?;
            require(
                left == Some(rest)
                    && paid.free == listed.free
                    && paid.gold == listed.gold + sold * COIN_PRICE
                    && after.free == paid.free + rest
                    && paid.reserved.checked_sub(rest) == Some(after.reserved)
                    && after.gold == paid.gold
                    && closed.is_none(),
                (left, listed, paid, after, closed),
            )?;
            logout(&mut seller, clients).await
        })
        .await;
}

const BOOST_STEPS: &[&str] = &[
    "kill-without-boost",
    "buy-xp-boost",
    "second-xp-boost-refused",
    "kill-with-boost",
    "boost-runs-after-relog",
];

/// What the server's own rule awards for one kill.
fn award(raw: u64, boost: i16, (level, stamina): (u32, i32), premium: bool) -> Option<u64> {
    oteryn_gameplay_characters::hunting_experience::hunting_experience(
        i64::try_from(raw).ok()?,
        0,
        boost,
        stamina,
        premium,
        level,
    )
    .ok()
    .and_then(|value| u64::try_from(value).ok())
}

async fn kill_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<full_row_p05::KillSample> {
    let rat = full_row_p05::spawn_beside(client, world, RAT, ROW).await?;
    full_row_p05::hunt_target(client, RAT, rat).await
}

/// The Store hides every XP Boost while one runs.
async fn boost_on_sale(client: &mut DevClientSession) -> TestResult<bool> {
    let page = quotes(client, BOOST.category).await?;
    Ok(page
        .offers
        .iter()
        .any(|offer| offer.offer_key.starts_with("store:xp-boost-")))
}

async fn boost(steps: &mut Steps, clients: &SeamClients<'_>) {
    let baseline = steps
        .check("kill-without-boost", 150, async {
            character_prep::declare_seeded(
                ROW,
                "two rats spawned beside the buyer",
                "the same creature must die once without and once with the boost",
            );
            character_prep::place_released_character(
                clients,
                1,
                ROW,
                TOWN,
                "a combat tile lies near the town start",
            )
            .await?;
            let world = full_e2ef7::qualification_world(clients)?;
            let mut hunter = connect_world(clients, 0xb3).await?;
            require(
                boost_on_sale(&mut hunter).await?,
                "a boost already runs or none is left today",
            )?;
            let stats = full_row_p09::xp_stats(&mut hunter).await?;
            let kill = kill_rat(&mut hunter, world).await?;
            // The premium stamina bonus is the only other multiplier this buyer may have.
            let premium = [false, true]
                .into_iter()
                .find(|premium| award(kill.raw_xp, 0, stats, *premium) == Some(kill.gained_xp))
                .ok_or_else(|| format!("another bonus is active: {stats:?} {kill:?}"))?;
            Ok((hunter, world, premium, kill.raw_xp))
        })
        .await;
    let Some((mut hunter, world, premium, raw)) = baseline else {
        steps.blocked(&BOOST_STEPS[1..], "kill-without-boost");
        return;
    };
    let bought = steps
        .check("buy-xp-boost", 15, async {
            purchase(&mut hunter, &BOOST).await?;
            require(
                !boost_on_sale(&mut hunter).await?,
                "a second boost is on sale while one runs",
            )
        })
        .await;
    if bought.is_none() {
        steps.blocked(&BOOST_STEPS[2..], "buy-xp-boost");
        steps
            .check(
                "boost-logout",
                75,
                full_row_p05::logout_after_combat(&mut hunter),
            )
            .await;
        return;
    }
    steps
        .check(
            "second-xp-boost-refused",
            12,
            refused_purchase(&mut hunter, &BOOST),
        )
        .await;
    steps
        .check("kill-with-boost", 120, async {
            let stats = full_row_p09::xp_stats(&mut hunter).await?;
            let kill = kill_rat(&mut hunter, world).await?;
            let expected = award(raw, BOOST_PERCENT, stats, premium);
            require(
                kill.raw_xp == raw && expected == Some(kill.gained_xp),
                (stats, kill, expected),
            )
        })
        .await;
    steps
        .check("boost-runs-after-relog", 110, async {
            let before = coins(&mut hunter).await?;
            full_row_p05::logout_after_combat(&mut hunter).await?;
            let mut fresh = connect_world(clients, 0xb4).await?;
            let hidden = !boost_on_sale(&mut fresh).await?;
            let after = coins(&mut fresh).await?;
            require(hidden && before == after, (hidden, before, after))?;
            logout(&mut fresh, clients).await
        })
        .await;
}
