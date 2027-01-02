//! G26: house sale offers and the gold they hold (cmd 6129, cap 49).
//! A house owner offers the house to another character, who sees the terms, also after a relog.
//! Only the owner can offer or cancel and only the recipient can accept, with enough bank gold.
//! Cancelling before and after acceptance and refusing a pending offer all leave the owner with
//! the house and the recipient with all gold. A10 plays a refusal after acceptance, and A14 plays
//! the completed sale.
use super::*;
use full_row_a10 as a10;
use full_row_a12::require;
use full_row_a14::{Steps, logout};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::house_sale as sale;
use sqlx::Connection;

const ROW: &str = "G26.full";
const PRICE: u64 = 200;
const OFFERED: u8 = 1;
const ACCEPTED_OFFER: u8 = 2;
const OFFER: u8 = 3;
const CANCEL: u8 = 4;
const ACCEPT: u8 = 5;
const REFUSE: u8 = 6;
/// The actions that a pending offer shows to each side, one bit per action.
const RECIPIENT_ACTIONS: u8 = (1 << ACCEPT) | (1 << REFUSE);
const OWNER_ACTIONS: u8 = 1 << CANCEL;
const SALE_STEPS: &[&str] = &[
    "only-the-owner-can-offer",
    "recipient-sees-offer",
    "unaffordable-offer-not-accepted",
    "only-the-owner-can-cancel",
    "owner-cannot-accept-for-recipient",
    "cancelled-offer-is-gone",
    "new-offer-seen-after-relog",
    "accepting-holds-price-and-rent",
    "cancelled-sale-returns-gold",
    "refused-offer-moves-no-gold",
    "owner-keeps-house-after-relog",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut steps = Steps::new(ROW);
    journey(&mut steps, clients).await;
    steps.finish("house-sale-offer-cancel-accept-refuse", started);
}

pub(super) async fn character_name(clients: &SeamClients<'_>, index: usize) -> TestResult<String> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(name)
}

struct Parties {
    accounts: [String; 2],
    characters: [[u8; 16]; 2],
    owner: String,
    recipient: String,
    rent: u64,
}

async fn prepare(clients: &SeamClients<'_>) -> TestResult<Parties> {
    let buyer = character_prep::dedicated_character(clients, "NODE_BOOT_E05_BUYER_ACCOUNT").await?;
    let (buyer_accounts, buyer_characters) = buyer.replace_slot(clients, 1)?;
    let accounts = [
        required("NODE_BOOT_G01_ACCOUNT")?,
        buyer_accounts[1].clone(),
    ];
    let characters = [
        full_row_g01::fixture_character(clients, &accounts[0]).await?,
        buyer_characters[1],
    ];
    let scope = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "settled G01 house, level 100 knight recipient with bank gold",
        "start at ownership; A14 plays the auction that wins a house",
    );
    full_row_g01::prepare_owned_house(&scope).await?;
    full_row_g07::assign_fixture_scope(&scope).await?;
    character_prep::prepare_build(&scope, 1, 100, "knight").await?;
    let rent = full_row_g01::authored_house()?["rent_gold"]
        .as_u64()
        .ok_or("missing authored rent")?;
    full_row_e06::deposit_bank_gold(&scope, 1, ROW, i64::try_from(rent + PRICE)?).await?;
    // House sales are played from the World channel, so neither side may log in inside the house.
    let entrance = full_row_a14::entrance()?;
    let start = character_prep::placement_start(
        full_e2ef7::qualification_world(clients)?,
        entrance,
        |at| at == entrance,
    )
    .ok_or("no authored walkable start near this house")?;
    for index in [0, 1] {
        character_prep::place_released_character(&scope, index, ROW, start, "stand outside")
            .await?;
    }
    let owner = character_name(&scope, 0).await?;
    let recipient = character_name(&scope, 1).await?;
    Ok(Parties {
        accounts,
        characters,
        owner,
        recipient,
        rent,
    })
}

/// The owner offers the house for `price`, two days ahead. Returns the owner's view of it.
async fn offer(
    owner: &mut DevClientSession,
    recipient: &str,
    price: u64,
) -> TestResult<sale::HouseSaleRow> {
    let page = a10::sale_catalogue(owner).await?;
    let row = a10::sale_row(&page)?;
    require(row.transfer_state == 0, row)?;
    let mut request = a10::sale_action(OFFER, row.revision);
    request.due_at_unix_ms = page.now_unix_ms + 2 * 86_400_000;
    request.price = price;
    request.recipient = recipient.to_owned();
    let due = request.due_at_unix_ms;
    let reply = a10::sale_request(owner, request).await?;
    let row = a10::sale_row(&reply)?.clone();
    require(
        row.transfer_state == OFFERED
            && row.recipient == recipient
            && row.price == price
            && row.due_at_unix_ms == due
            && row.allowed == OWNER_ACTIONS,
        &row,
    )?;
    Ok(row)
}

/// The recipient's view must carry the terms that the owner offered.
async fn incoming(
    recipient: &mut DevClientSession,
    offered: &sale::HouseSaleRow,
) -> TestResult<u64> {
    let page = a10::sale_catalogue(recipient).await?;
    let expected = sale::HouseSaleRow {
        allowed: RECIPIENT_ACTIONS,
        ..offered.clone()
    };
    let row = a10::sale_row(&page)?;
    require(*row == expected, (row, &expected))?;
    Ok(row.revision)
}

/// The server must refuse the request.
async fn refused(actor: &mut DevClientSession, request: &sale::HouseSaleRequest) -> TestResult {
    let payload =
        sale::encode_request(request).map_err(|error| format!("sale encode: {error:?}"))?;
    let reply =
        character_prep::command_unless_busy(actor, sale::CAPABILITY, sale::COMMAND, &payload)
            .await?;
    require(reply.status == CommandStatus::Rejected, (request, reply))
}

/// The owner must see the house as `before` shows it.
async fn unchanged(owner: &mut DevClientSession, before: &sale::HouseSaleRow) -> TestResult {
    let page = a10::sale_catalogue(owner).await?;
    let row = a10::sale_row(&page)?;
    require(row == before, (row, before))
}

/// The owner cancels. Neither side sees an offer any more.
async fn cancel(owner: &mut DevClientSession, recipient: &mut DevClientSession) -> TestResult {
    let page = a10::sale_catalogue(owner).await?;
    let revision = a10::sale_row(&page)?.revision;
    let reply = a10::sale_request(owner, a10::sale_action(CANCEL, revision)).await?;
    require(a10::sale_row(&reply)?.transfer_state == 0, &reply)?;
    let page = a10::sale_catalogue(recipient).await?;
    require(a10::sale_row(&page).is_err(), &page)
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(parties) = steps.check("sale-characters", 110, prepare(clients)).await else {
        steps.blocked(SALE_STEPS, "sale-characters");
        return;
    };
    let scope = SeamClients {
        accounts: &parties.accounts,
        characters: &parties.characters,
        ..*clients
    };
    let pair = steps
        .check("sale-admission", 30, async {
            let mut owner = connect_character(&scope, 0xd6, 0).await?;
            let recipient =
                full_e2ef4::keep_alive(&mut owner, connect_character(&scope, 0xd7, 1)).await?;
            Ok((owner, recipient))
        })
        .await;
    let Some((mut owner, mut recipient)) = pair else {
        steps.blocked(SALE_STEPS, "sale-admission");
        return;
    };
    sale_steps(steps, &scope, &parties, &mut owner, &mut recipient).await;
    // Later rows use this house, so no offer may stay open after a failed step.
    steps
        .check("close-open-offer", 12, async {
            let page = a10::sale_catalogue(&mut owner).await?;
            if a10::sale_row(&page)?.transfer_state == 0 {
                return Ok(());
            }
            cancel(&mut owner, &mut recipient).await
        })
        .await;
    steps
        .check("owner-keeps-house-after-relog", 25, async {
            logout(&mut owner, clients).await?;
            owner = connect_character(&scope, 0xd9, 0).await?;
            let page = a10::sale_catalogue(&mut owner).await?;
            let row = a10::sale_row(&page)?;
            require(row.owner == parties.owner && row.transfer_state == 0, row)
        })
        .await;
    steps
        .check("recipient-logout", 12, logout(&mut recipient, clients))
        .await;
    steps
        .check("owner-logout", 12, logout(&mut owner, clients))
        .await;
}

async fn sale_steps(
    steps: &mut Steps,
    scope: &SeamClients<'_>,
    parties: &Parties,
    owner: &mut DevClientSession,
    recipient: &mut DevClientSession,
) {
    steps
        .check("only-the-owner-can-offer", 15, async {
            let page = a10::sale_catalogue(owner).await?;
            let row = a10::sale_row(&page)?;
            require(row.owner == parties.owner && row.transfer_state == 0, row)?;
            let mut request = a10::sale_action(OFFER, row.revision);
            request.due_at_unix_ms = page.now_unix_ms + 2 * 86_400_000;
            request.price = PRICE;
            request.recipient = parties.owner.clone();
            refused(recipient, &request).await?;
            unchanged(owner, row).await
        })
        .await;
    let costly = steps
        .check("recipient-sees-offer", 15, async {
            // One gold more than the recipient owns, even before the first rent.
            let price = a10::bank_gold(recipient).await? + 1;
            let offered = offer(owner, &parties.recipient, price).await?;
            incoming(recipient, &offered).await?;
            Ok(offered)
        })
        .await;
    if let Some(costly) = costly {
        steps
            .check("unaffordable-offer-not-accepted", 15, async {
                let before = a10::bank_gold(recipient).await?;
                refused(recipient, &a10::sale_action(ACCEPT, costly.revision)).await?;
                let after = a10::bank_gold(recipient).await?;
                require(before == after, (before, after))?;
                unchanged(owner, &costly).await
            })
            .await;
        steps
            .check("only-the-owner-can-cancel", 15, async {
                refused(recipient, &a10::sale_action(CANCEL, costly.revision)).await?;
                unchanged(owner, &costly).await
            })
            .await;
        steps
            .check("owner-cannot-accept-for-recipient", 15, async {
                refused(owner, &a10::sale_action(ACCEPT, costly.revision)).await?;
                unchanged(owner, &costly).await
            })
            .await;
        steps
            .check("cancelled-offer-is-gone", 15, async {
                cancel(owner, recipient).await?;
                let page = a10::sale_catalogue(owner).await?;
                let row = a10::sale_row(&page)?;
                // Neither the old terms nor the current state of the house can be accepted.
                for revision in [costly.revision, row.revision] {
                    refused(recipient, &a10::sale_action(ACCEPT, revision)).await?;
                }
                unchanged(owner, row).await
            })
            .await;
    } else {
        steps.blocked(&SALE_STEPS[2..6], "recipient-sees-offer");
    }
    let held = steps
        .check("new-offer-seen-after-relog", 30, async {
            let offered = offer(owner, &parties.recipient, PRICE).await?;
            full_e2ef4::keep_alive(owner, async {
                logout(recipient, scope).await?;
                *recipient = connect_character(scope, 0xd8, 1).await?;
                incoming(recipient, &offered).await
            })
            .await
        })
        .await;
    let accepted = if let Some(revision) = held {
        steps
            .check("accepting-holds-price-and-rent", 15, async {
                let before = a10::bank_gold(recipient).await?;
                let reply =
                    a10::sale_request(recipient, a10::sale_action(ACCEPT, revision)).await?;
                let after = a10::bank_gold(recipient).await?;
                require(
                    a10::sale_row(&reply)?.transfer_state == ACCEPTED_OFFER
                        && before.checked_sub(PRICE + parties.rent) == Some(after),
                    (before, after, reply),
                )?;
                Ok(before)
            })
            .await
    } else {
        steps.blocked(
            &["accepting-holds-price-and-rent"],
            "new-offer-seen-after-relog",
        );
        None
    };
    if let Some(gold) = accepted {
        let returned = steps
            .check("cancelled-sale-returns-gold", 15, async {
                cancel(owner, recipient).await?;
                let after = a10::bank_gold(recipient).await?;
                require(after == gold, (gold, after))
            })
            .await;
        if returned.is_some() {
            steps
                .check("refused-offer-moves-no-gold", 15, async {
                    let offered = offer(owner, &parties.recipient, PRICE).await?;
                    let revision = incoming(recipient, &offered).await?;
                    let reply =
                        a10::sale_request(recipient, a10::sale_action(REFUSE, revision)).await?;
                    require(a10::sale_row(&reply).is_err(), &reply)?;
                    let after = a10::bank_gold(recipient).await?;
                    require(after == gold, (gold, after))?;
                    let page = a10::sale_catalogue(owner).await?;
                    let row = a10::sale_row(&page)?;
                    require(row.owner == parties.owner && row.transfer_state == 0, row)
                })
                .await;
        } else {
            steps.blocked(
                &["refused-offer-moves-no-gold"],
                "cancelled-sale-returns-gold",
            );
        }
    } else {
        steps.blocked(
            &["cancelled-sale-returns-gold", "refused-offer-moves-no-gold"],
            "accepting-holds-price-and-rent",
        );
    }
}
