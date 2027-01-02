//! W19e rust remover, lottery ticket and anniversary box, derived from the item-use owners
//! `crates/gameplay/items/src/rust_lottery.rs` and `reward_bag/event_containers.rs`.
//!
//! 1. Without the items, USE of a lottery ticket and of a rust remover is refused.
//! 2. USE of a rust remover on a lottery ticket is no recipe and changes nothing.
//! 3. USE of a rust remover on a heavily rusted armor takes one remover and the rusted armor, and
//!    gives one of the four authored armors or, when the armor breaks, nothing.
//! 4. USE of a lottery ticket takes the ticket and gives the prize or nothing.
//! 5. USE of a jubilee box takes the box and gives one of each of its eight items.
//! 6. Log out and in again: the same items are carried.
//!
//! The PostgreSQL case `f_w19e_lottery` covers each draw; here the draw is the server's own.
use super::*;
use full_row_w19b::{
    await_carried, carried, changed, handle, refused_without, report_items, use_item,
};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::BTreeMap;

const LOTTERY_TICKET: u32 = 5957;
const LOTTERY_PRIZE: u32 = 5958;
const RUST_REMOVER: u32 = 9016;
const RUSTED_ARMOR: u32 = 8894;
/// `content/items/rust-lottery.json`, heavily rusted armor.
const CLEANED: [u32; 4] = [3358, 3377, 3359, 3357];
const JUBILEE_BOX: u32 = 39704;
const JUBILEE_ITEMS: [u32; 8] = [37530, 37531, 37532, 37533, 37461, 37463, 37467, 37468];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_items(
        "W19e.full",
        "remover-ticket-and-box-used-and-kept",
        Duration::from_secs(120),
        journey(clients),
    )
    .await;
}

/// Wait until the inventory changed from `before` and require one of the allowed results.
async fn await_one_of(
    client: &mut DevClientSession,
    step: &str,
    before: &BTreeMap<u32, u64>,
    allowed: &[Vec<(u32, i64)>],
) -> TestResult {
    let results = allowed
        .iter()
        .map(|changes| changed(before, changes))
        .collect::<TestResult<Vec<_>>>()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let now = carried(client)?;
        if let Some(drawn) = results.iter().position(|result| *result == now) {
            evidence(&format!(
                "ITEM_DRAW step={step} result={:?}",
                allowed[drawn]
            ));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step={step} observed={now:?} before={before:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    // The box needs eight free slots, so the row starts with an unused starter backpack.
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C19B_MONK_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut client = connect_world(clients, 0xd5).await?;
    refused_without(&mut client, LOTTERY_TICKET).await?;
    refused_without(&mut client, RUST_REMOVER).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);

    let granted = [
        (LOTTERY_TICKET, 2),
        (RUSTED_ARMOR, 1),
        (RUST_REMOVER, 2),
        (JUBILEE_BOX, 1),
    ];
    character_prep::declare_seeded(
        "W19e.full",
        &format!("items {granted:?}"),
        "No NPC sells these items; removers drop only from high-level creatures",
    );
    let mut client = character_prep::connect_world_with_items(clients, 0xd5, &granted).await?;
    let start = carried(&client)?;

    let ticket = handle(&client, LOTTERY_TICKET)?;
    use_item(
        &mut client,
        RUST_REMOVER,
        Some(ticket),
        UseDisposition::NothingToUse,
    )
    .await?;
    client.service_liveness(Duration::from_millis(300)).await?;
    await_carried(&mut client, "wrong-rust-target", &start).await?;

    let armor = handle(&client, RUSTED_ARMOR)?;
    use_item(
        &mut client,
        RUST_REMOVER,
        Some(armor),
        UseDisposition::Committed,
    )
    .await?;
    let broken = vec![(RUST_REMOVER, -1), (RUSTED_ARMOR, -1)];
    let mut allowed = vec![broken.clone()];
    allowed.extend(CLEANED.map(|id| [broken.as_slice(), &[(id, 1)]].concat()));
    await_one_of(&mut client, "rust", &start, &allowed).await?;

    let before = carried(&client)?;
    use_item(&mut client, LOTTERY_TICKET, None, UseDisposition::Committed).await?;
    let lost = vec![(LOTTERY_TICKET, -1)];
    let won = vec![(LOTTERY_TICKET, -1), (LOTTERY_PRIZE, 1)];
    await_one_of(&mut client, "lottery", &before, &[lost, won]).await?;

    let before = carried(&client)?;
    use_item(&mut client, JUBILEE_BOX, None, UseDisposition::Committed).await?;
    let mut opened = vec![(JUBILEE_BOX, -1)];
    opened.extend(JUBILEE_ITEMS.map(|id| (id, 1)));
    let after = changed(&before, &opened)?;
    await_carried(&mut client, "jubilee", &after).await?;

    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xd5).await?;
    await_carried(&mut fresh, "relog", &after).await?;
    harness_support::seed_logout(&mut fresh).await
}
