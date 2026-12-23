//! C20b client inventory capture for the separate session replay.
//!
//! A fresh admission supplies the exact inventory snapshot bytes consumed by
//! `crates/session/src/snapshot_state.rs::SnapshotState::install_domains`; subsequent inventory
//! deltas are consumed by `crates/session/src/domain_dispatch.rs::Session::apply_state_delta`,
//! and `crates/session/src/session_access.rs::Session::inventory` exposes the resulting state.

use super::*;
use oteryn_dev_client::CharacterInventory;
use oteryn_protocol_oteryn::item_view as items;

/// The plain bag that `player_death_items.rs::REPLACEMENT_BAG` leaves for a lost main backpack.
pub(super) fn replacement_bag() -> TestResult<std::num::NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, 2853)
}

pub(super) fn capture(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let inventory = client
        .inventory()
        .ok_or("C20b fresh admission did not install inventory")?;
    if inventory.main_backpack.map(|bag| bag.item_definition_ref) != Some(replacement_bag()?)
        || !inventory.entries.is_empty()
    {
        return Err("C20b final server-observed inventory is not one empty replacement bag".into());
    }
    if ![
        items::CAPABILITY_ITEM_EQUIP_DROP_V1,
        items::CAPABILITY_ITEM_APPEARANCE_V1,
    ]
    .iter()
    .all(|capability| client.selected_capabilities().contains(capability))
    {
        return Err("C20b fresh admission omitted equipment or appearance capability".into());
    }
    let equipment = inventory.equipment.len();
    let (_, revision, payload) = client
        .session_mut()
        .raw_inventory_snapshot()
        .ok_or("C20b fresh admission omitted the inventory snapshot")?;
    let expected = format!("revision={revision}\nbackpack=1\nentries=0\nequipment={equipment}\n");
    for (name, bytes) in [
        ("c20b-inventory.bin", payload),
        ("c20b-expected.txt", expected.as_bytes()),
    ] {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&directory).join(name))?;
        std::io::Write::write_all(&mut file, bytes)?;
    }
    Ok(())
}

pub(super) async fn run_packet(
    loss_verified: Option<bool>,
    journey: impl std::future::Future<Output = TestResult<bool>>,
) {
    let started = std::time::Instant::now();
    let loss_verified = match loss_verified {
        Some(verified) => verified,
        None => match journey.await {
            Ok(verified) => verified,
            Err(error) => {
                evidence(&format!("C20b dedicated item-loss journey failed: {error}"));
                false
            }
        },
    };
    let (status, detail) = if !loss_verified {
        ("FAIL", "item-loss-journey-required")
    } else if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        ("FAIL", "capture-directory-required")
    } else {
        ("PASS", "fresh-inventory-snapshot")
    };
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C20b.client status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

// Crystal 201189f8 data-global/npc/eremo.lua:227 lists this 50,000 gold offer.
pub(super) const AMULET_PRICE: u32 = 50_000;

pub(super) fn require_amulet_price(price: u32) -> TestResult {
    if price != AMULET_PRICE {
        return Err(format!(
            "Eremo advertised {price} gold for the Amulet of Loss, expected {AMULET_PRICE}"
        )
        .into());
    }
    Ok(())
}

#[test]
fn c20b_rejects_wrong_quote_even_if_the_debit_would_be_correct() {
    assert!(require_amulet_price(49_999).is_err());
    assert!(require_amulet_price(50_000).is_ok());
}

// Handles are admission-local. Compare definitions, quantities, subtypes, appearances, and slots.
pub(super) fn custody(inventory: &CharacterInventory) -> Vec<(u8, u32, u32, u32, u16)> {
    let item = |slot, entry: &items::ItemEntry| {
        (
            slot,
            entry.item_definition_ref.get(),
            entry.count.get(),
            entry.sub_type,
            entry.appearance_id,
        )
    };
    let mut result = Vec::new();
    if let Some(bag) = &inventory.main_backpack {
        result.push(item(0, bag));
    }
    result.extend(inventory.entries.iter().map(|entry| item(255, entry)));
    result.extend(
        inventory
            .equipment
            .iter()
            .map(|entry| item(entry.slot as u8, &entry.item)),
    );
    result.sort();
    result
}

#[test]
fn custody_ignores_only_admission_handles_and_entry_order() -> TestResult {
    use std::num::NonZeroU32;

    let first = items::ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::new(1).ok_or("handle")?,
        item_definition_ref: NonZeroU32::new(1).ok_or("definition")?,
        count: NonZeroU32::new(3).ok_or("count")?,
        sub_type: 0,
    };
    let second = items::ItemEntry {
        item_definition_ref: NonZeroU32::new(2).ok_or("other definition")?,
        ..first
    };
    let before = CharacterInventory {
        main_backpack: Some(first),
        entries: vec![first, second],
        ..Default::default()
    };
    let mut after = before.clone();
    after.entries.reverse();
    after.entries[0].handle = std::num::NonZeroU64::new(5).ok_or("new handle")?;
    assert_eq!(custody(&before), custody(&after));
    after.entries[0].count = NonZeroU32::new(2).ok_or("changed count")?;
    assert_ne!(custody(&before), custody(&after));
    after = before.clone();
    after.main_backpack = None;
    assert_ne!(custody(&before), custody(&after));
    after = before.clone();
    after.entries[0].sub_type = 1;
    assert_ne!(custody(&before), custody(&after));
    after = before.clone();
    after.entries[0].appearance_id = 2853;
    assert_ne!(custody(&before), custody(&after));
    after = before.clone();
    after.entries.remove(0);
    after.equipment.push(items::EquippedItem {
        slot: items::EquipmentSlot::Necklace,
        item: first,
    });
    assert_ne!(custody(&before), custody(&after));
    Ok(())
}
