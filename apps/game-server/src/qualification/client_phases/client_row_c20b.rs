//! C20b client inventory capture for the separate session replay.
//!
//! A fresh admission supplies the exact inventory snapshot bytes consumed by
//! `crates/session/src/snapshot_state.rs::SnapshotState::install_domains`; subsequent inventory
//! deltas are consumed by `crates/session/src/domain_dispatch.rs::Session::apply_state_delta`,
//! and `crates/session/src/session_access.rs::Session::inventory` exposes the resulting state.

use super::*;
use oteryn_dev_client::CharacterInventory;
use oteryn_protocol_oteryn::item_view as items;

mod journey {
    use super::*;

    pub(super) async fn run_and_capture(clients: &SeamClients<'_>) -> TestResult {
        let mut client = super::super::connect_character(clients, 0xcb, 0).await?;
        let inventory = client
            .inventory()
            .ok_or("C20b fresh admission did not install inventory")?;
        if inventory.main_backpack.is_some() || !inventory.entries.is_empty() {
            return Err("C20b final server-observed inventory retained backpack custody".into());
        }
        let inventory = inventory.clone();
        let (_, revision, payload) = client
            .session_mut()
            .raw_inventory_snapshot()
            .ok_or("C20b fresh admission omitted the inventory snapshot")?;
        capture(revision, payload, &inventory)
    }

    fn capture(
        revision: u64,
        payload: &[u8],
        inventory: &CharacterInventory,
    ) -> TestResult {
        let directory =
            std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20b capture directory disappeared")?;
        let directory = std::path::Path::new(&directory);
        let expected = format!(
            "revision={revision}\nbackpack={}\nentries={}\nequipment={}\n",
            usize::from(inventory.main_backpack.is_some()),
            inventory.entries.len(),
            inventory.equipment.len()
        );
        for (name, bytes) in [
            ("c20b-inventory.bin", payload),
            ("c20b-expected.txt", expected.as_bytes()),
        ] {
            let path = directory.join(name);
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            std::io::Write::write_all(&mut file, bytes)?;
        }
        Ok(())
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        evidence(
            "SEAM_EVIDENCE e2e_all scenario=C20b.client status=FAIL seconds=0.000 evidence=capture-directory-required",
        );
        return;
    }
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(480), journey::run_and_capture(clients))
            .await
            .map_err(|_| "C20b client capture timed out".into())
            .and_then(|result| result);
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C20b.client status={} seconds={:.3} evidence=fresh-inventory-snapshot",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
    if let Err(error) = result {
        evidence(&format!("C20b client capture error={error}"));
    }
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
