//! W19d outfit/mount usable items, derived from the item-use owner
//! `crates/gameplay/durability/src/durability/consume_transform_cosmetics.rs`.
//!
//! 1. Without the items, USE of an addon doll and of an outfit piece is refused.
//! 2. With declared items and no Premium, the outfit pieces answer `PremiumRequired` and stay.
//! 3. With Premium, one USE takes all six afflicted pieces and unlocks their outfit.
//! 4. A second set of pieces stays: the character already has the outfit.
//! 5. USE of a mount item takes it and unlocks its mount.
//! 6. USE of an addon doll takes it and unlocks one drawn outfit with an addon.
//! 7. Log out and in again: the unlocks and the other items are still there.
use super::*;
use full_row_w19b::{await_carried, carried, changed, refused_without, report_items, use_item};
use oteryn_dev_client::DevClientSession;
use oteryn_gameplay_items::item_cosmetics;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::BTreeSet;

const ADDON_DOLL: u32 = 6579;
const OUTFIT_PIECE: u32 = 12551;
const MOUNT_ITEM: u32 = 50064;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_items(
        "W19d.full",
        "outfit-mount-and-doll-unlocked-and-kept",
        Duration::from_secs(150),
        journey(clients),
    )
    .await;
}

async fn unlocks(clients: &SeamClients<'_>) -> TestResult<BTreeSet<String>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT u.unlock_key FROM game_account_appearance_unlocks u
         JOIN game_character_roots r ON r.account_id=u.account_id
         WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut db)
    .await?;
    db.close().await?;
    Ok(keys.into_iter().collect())
}

fn rule(id: u32) -> TestResult<&'static item_cosmetics::Rule> {
    item_cosmetics::rule(&format!("oteryn:item.tibia.i{id}"))
        .ok_or_else(|| format!("step=content need=cosmetic-rule-{id}").into())
}

/// The grants of an item with one fixed result.
fn fixed_grants(id: u32) -> TestResult<BTreeSet<String>> {
    let [choice] = rule(id)?.choices.as_slice() else {
        return Err(format!("step=content need=one-choice-{id}").into());
    };
    Ok(choice.grants.iter().cloned().collect())
}

/// USE one item and require the exact spent items; returns the new unlocks.
async fn unlock_with(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    id: u32,
    spent: &[u32],
) -> TestResult<BTreeSet<String>> {
    let items = carried(client)?;
    let before = unlocks(clients).await?;
    use_item(client, id, None, UseDisposition::Committed).await?;
    let changes: Vec<_> = spent.iter().map(|&piece| (piece, -1)).collect();
    await_carried(client, &format!("unlock-{id}"), &changed(&items, &changes)?).await?;
    let after = unlocks(clients).await?;
    if !after.is_superset(&before) {
        return Err(format!("step=unlock-{id} observed=an-earlier-unlock-is-gone").into());
    }
    let new = after.difference(&before).cloned().collect();
    evidence(&format!("ITEM_UNLOCK item={id} new={new:?}"));
    Ok(new)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let pieces = rule(OUTFIT_PIECE)?.required_items.clone();
    let mut client = connect_world(clients, 0xd4).await?;
    refused_without(&mut client, ADDON_DOLL).await?;
    refused_without(&mut client, OUTFIT_PIECE).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);

    let mut granted: Vec<_> = pieces.iter().map(|&piece| (piece, 2)).collect();
    granted.extend([(ADDON_DOLL, 1), (MOUNT_ITEM, 1)]);
    character_prep::declare_seeded(
        "W19d.full",
        &format!("items {granted:?}, then Premium"),
        "No NPC sells these items; only high-level creatures drop them",
    );
    let mut client = character_prep::connect_world_with_items(clients, 0xd4, &granted).await?;
    let start = carried(&client)?;
    let premium = full_e2ef18::premium_active(&mut client).await?;
    if !premium {
        use_item(
            &mut client,
            OUTFIT_PIECE,
            None,
            UseDisposition::PremiumRequired,
        )
        .await?;
        client.service_liveness(Duration::from_millis(300)).await?;
        await_carried(&mut client, "no-premium", &start).await?;
    }
    evidence(&format!("W19D premium_before_grant={premium}"));
    if !premium {
        character_prep::grant_premium(&client).await?;
    }
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut client = connect_world(clients, 0xd4).await?;
    if !full_e2ef18::premium_active(&mut client).await? {
        return Err("step=premium observed=inactive-after-relog".into());
    }

    let outfit = fixed_grants(OUTFIT_PIECE)?;
    let new = unlock_with(&mut client, clients, OUTFIT_PIECE, &pieces).await?;
    if new != outfit {
        return Err(format!("step=outfit observed={new:?} need={outfit:?}").into());
    }
    let new = unlock_with(&mut client, clients, OUTFIT_PIECE, &[]).await?;
    if !new.is_empty() {
        return Err(format!("step=outfit-again observed={new:?}").into());
    }
    let mount = fixed_grants(MOUNT_ITEM)?;
    let new = unlock_with(&mut client, clients, MOUNT_ITEM, &[MOUNT_ITEM]).await?;
    if new != mount {
        return Err(format!("step=mount observed={new:?} need={mount:?}").into());
    }
    let new = unlock_with(&mut client, clients, ADDON_DOLL, &[ADDON_DOLL]).await?;
    // The drawn outfit can be a starter outfit whose base needs no new unlock.
    let drawn = !new.is_empty()
        && rule(ADDON_DOLL)?.choices.iter().any(|choice| {
            new.contains(&choice.owned) && new.iter().all(|key| choice.grants.contains(key))
        });
    if !drawn {
        return Err(format!("step=doll observed={new:?}").into());
    }

    let (items, keys) = (carried(&client)?, unlocks(clients).await?);
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xd4).await?;
    await_carried(&mut fresh, "relog", &items).await?;
    if unlocks(clients).await? != keys {
        return Err("step=relog observed=unlocks-changed".into());
    }
    harness_support::seed_logout(&mut fresh).await
}
