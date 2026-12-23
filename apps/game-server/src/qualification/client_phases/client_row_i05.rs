//! I05 native-client replay capture.
//!
//! The real consumer is `crates/session/src/domain_dispatch.rs`,
//! `Session::apply_delta`'s `STATE_DOMAIN_CHARACTER_INVENTORY` arm. It decodes
//! the domain-9 payload, replaces `Session::inventory`, and exposes that state
//! through `crates/session/src/session_access.rs::Session::inventory` (and thus
//! `tools/dev-client/src/lib.rs::DevClientSession::inventory`).
use super::*;
use oteryn_protocol_oteryn::item_view as items;

const ACTIVE_ENERGY_RING: u32 = 3088;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::observe(capture(clients)).await;
    evidence(&format!(
        "e2e_all scenario=I05.client status={}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        result
            .as_ref()
            .err()
            .map_or(String::new(), |error| format!(" evidence={error}"))
    ));
}

/// Admit the row character wearing the active Energy Ring, granting and equipping one
/// when no earlier row left it on.
pub(super) async fn wear_energy_ring(
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let index = provisioning::item_index()?;
    let ring = provisioning::item_reference(&index, 3051)?;
    let active = provisioning::item_reference(&index, ACTIVE_ENERGY_RING)?;
    let mut client = connect_world(clients, tag).await?;
    let worn = |client: &oteryn_dev_client::DevClientSession| {
        client.inventory().is_some_and(|view| {
            view.equipment.iter().any(|row| {
                row.slot == items::EquipmentSlot::Ring && row.item.item_definition_ref == active
            })
        })
    };
    if worn(&client) {
        return Ok(client);
    }
    super::character_prep::declare_seeded("I05.client", "item-3051", "energy_ring_lifecycle");
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    // The committed Energy Ring definition admits only Knight, Monk and Paladin.
    super::character_prep::prepare_build(clients, 1, 100, "knight").await?;
    let mut client =
        super::character_prep::connect_world_with_items(clients, tag, &[(3051, 1)]).await?;
    let handle = client
        .inventory()
        .and_then(|view| {
            view.entries
                .iter()
                .chain(view.main_backpack.iter())
                .find(|item| item.item_definition_ref == ring)
        })
        .map(|item| item.handle)
        .ok_or("granted Energy Ring 3051 absent")?;
    let moved = client
        .move_item(&items::ItemMoveIntent {
            source: handle,
            destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
        })
        .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("Energy Ring equip refused:{moved:?}").into());
    }
    // The move reply may arrive before the inventory delta that shows the ring.
    super::character_prep::await_state(&mut client, "Energy Ring 3088 worn", |client, _| {
        worn(client).then_some(())
    })
    .await?;
    client.take_events();
    Ok(client)
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let mut client = wear_energy_ring(clients, 0xb2).await?;
    let active = provisioning::item_reference(&provisioning::item_index()?, ACTIVE_ENERGY_RING)?;
    let handle = client
        .inventory()
        .and_then(|view| {
            view.equipment.iter().find(|row| {
                row.slot == items::EquipmentSlot::Ring && row.item.item_definition_ref == active
            })
        })
        .map(|row| row.item.handle)
        .ok_or("i05-active-ring-not-durable")?;

    client.take_events();
    let moved = client
        .move_item(&items::ItemMoveIntent {
            source: handle,
            destination: items::ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("i05-unequip-refused:{moved:?}").into());
    }
    client.take_events();
    let moved = client
        .move_item(&items::ItemMoveIntent {
            source: handle,
            destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
        })
        .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("i05-reequip-refused:{moved:?}").into());
    }
    let delta = super::character_prep::await_state(
        &mut client,
        "i05-reequip-inventory-delta",
        |_, events| {
            events.into_iter().find_map(|event| match event {
                oteryn_dev_client::SessionEvent::Inventory(delta)
                    if delta
                        .value
                        .equipment
                        .iter()
                        .any(|row| row.slot == items::EquipmentSlot::Ring) =>
                {
                    Some(delta)
                }
                _ => None,
            })
        },
    )
    .await?;
    let equipped = delta
        .value
        .equipment
        .iter()
        .find(|row| row.slot == items::EquipmentSlot::Ring)
        .ok_or("i05-ring-slot-empty-after-reequip")?;
    let payload = items::encode_character_inventory_with_equip_drop(&delta.value, true)
        .map_err(|error| format!("i05-capture-encode:{error:?}"))?;
    write_capture(
        "i05-inventory.bin",
        &payload,
        &format!(
            "{} {} {} {} {}\n",
            equipped.item.item_definition_ref,
            equipped.item.count,
            delta.base_revision,
            delta.new_revision,
            delta.server_sequence
        ),
    );
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err("i05-client-capture-logout-refused".into());
    }
    Ok(())
}

fn write_capture(name: &str, payload: &[u8], expected: &str) {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    let path = Path::new(&path);
    if let Err(error) = std::fs::write(path.join(name), payload) {
        evidence(&format!(
            "I05_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
        ));
    }
    if let Err(error) = std::fs::write(path.join("i05-expected.txt"), expected) {
        evidence(&format!(
            "I05_CLIENT_CAPTURE_WRITE_ERROR file=i05-expected.txt error={error}"
        ));
    }
}
