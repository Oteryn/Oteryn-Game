//! I14 client replay capture. The native session consumer is
//! `crates/session/src/domain_dispatch.rs::Session::apply_state_delta`; it decodes a Character
//! Inventory payload with `decode_character_inventory_with_equip_drop`, then replaces the store
//! returned by `crates/session/src/session_access.rs::Session::inventory`.
use super::*;
use oteryn_dev_client::SessionEvent;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if let Err(error) = verdict::observe(capture(clients)).await {
        evidence(&format!("SEAM_EVIDENCE e2e_all scenario=I14.client status=FAIL evidence={error}"));
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let index = provisioning::item_index()?;
    let meat = provisioning::item_reference(&index, 3577)?;
    super::character_prep::declare_seeded("I14.client", "item-3577", "carried_food");
    let mut client =
        super::character_prep::connect_world_with_items(clients, 0xb4, &[(3577, 1)]).await?;
    let before = client.inventory().ok_or("I14 client inventory absent")?.clone();
    let handle = before
        .entries
        .iter()
        .find(|entry| entry.item_definition_ref == meat)
        .map(|entry| entry.handle)
        .ok_or("I14 granted meat absent")?;
    client.take_events();
    let reply = client.use_item(handle).await?;
    if reply.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("I14 replay action reply={:?}", reply.disposition).into());
    }
    let delta = super::character_prep::await_state(
        &mut client,
        "I14 inventory delta of the committed food use",
        |_, events| {
            events.into_iter().find_map(|event| match event {
                SessionEvent::Inventory(delta) => Some(delta),
                _ => None,
            })
        },
    )
    .await?;
    let after = client.inventory().ok_or("I14 inventory absent after use")?;
    let visible = |inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory| {
        inventory
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == meat)
            .map(|entry| u64::from(entry.count.get()))
            .sum::<u64>()
    };
    let expected = format!(
        "{} {} {} {}\n",
        delta.server_sequence,
        delta.base_revision,
        delta.new_revision,
        visible(after)
    );
    if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let path = Path::new(&path);
        let writes = [
            (
                "i14-inventory-before.bin",
                oteryn_protocol_oteryn::item_view::encode_character_inventory_with_equip_drop(
                    &before, true,
                )
                    .map_err(|error| format!("I14 before codec: {error:?}"))?,
            ),
            (
                "i14-inventory-after.bin",
                oteryn_protocol_oteryn::item_view::encode_character_inventory_with_equip_drop(
                    &delta.value,
                    true,
                )
                    .map_err(|error| format!("I14 after codec: {error:?}"))?,
            ),
            ("i14-expected.txt", expected.into_bytes()),
        ];
        for (name, bytes) in writes {
            if let Err(error) = std::fs::write(path.join(name), bytes) {
                evidence(&format!("I14_CAPTURE_WRITE_ERROR file={name} error={error}"));
            }
        }
    }
    let summary = format!(
        "SEAM_EVIDENCE e2e_all scenario=I14.client status=PASS evidence=inventory-before-{}-after-{}",
        visible(&before),
        visible(after)
    );
    super::full_row_p05::logout_after_combat(&mut client).await?;
    evidence(&summary);
    Ok(())
}
