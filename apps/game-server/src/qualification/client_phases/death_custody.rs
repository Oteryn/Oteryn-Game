//! Shared live inventory and NPC checks for the death journeys.
use super::{TestResult, full_e2ef3};
use oteryn_dev_client::{CharacterInventory, DevClientSession};
use oteryn_protocol_oteryn::item_view as items;
use std::{num::NonZeroU32, time::Duration};

// Handles are admission-local. Compare exact definitions/counts/subtypes and slots.
pub(super) fn custody(inventory: &CharacterInventory) -> Vec<(u8, u32, u32, u32)> {
    let item = |slot, entry: &items::ItemEntry| {
        (
            slot,
            entry.item_definition_ref.get(),
            entry.count.get(),
            entry.sub_type,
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

pub(super) async fn wait_inventory(
    client: &mut DevClientSession,
    matches: impl Fn(&CharacterInventory) -> bool,
    blocker: &str,
) -> TestResult<CharacterInventory> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(view) = client.inventory().filter(|view| matches(view)) {
            return Ok(view.clone());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{blocker}; observed={:?}", client.inventory()).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

pub(super) async fn buy_amulet(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    definition: NonZeroU32,
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;
    let greeting = npc_shop::talk(
        client.session_mut(),
        &wire::NpcTalkIntent {
            npc_actor: npc,
            text: "hi".into(),
        },
    )
    .await?;
    if greeting != wire::NpcIntentDisposition::Ok {
        return Err(format!("Amulet of Loss greeting refused: {greeting:?}").into());
    }
    // trade opens its own domain; do not wait for a conversation on this command.
    let disposition = npc_shop::talk(
        client.session_mut(),
        &wire::NpcTalkIntent {
            npc_actor: npc,
            text: "trade".into(),
        },
    )
    .await?;
    if disposition != wire::NpcIntentDisposition::Ok {
        return Err(
            format!("Amulet of Loss prerequisite blocked: trade refused {disposition:?}").into(),
        );
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let window = full_e2ef3::decode_purchase_window(client.selected_capabilities(), &delta.payload)
        .map_err(|error| format!("amulet shop window: {error:?}"))?;
    let (_, revision) = window
        .open
        .filter(|(actor, _)| *actor == npc)
        .ok_or("Amulet of Loss shop did not open for approached NPC")?;
    let (offer_index, offer) = window.offers.iter().enumerate().find(|(_, offer)| offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == definition.get())
        .ok_or("Amulet of Loss prerequisite blocked: Eremo's real trade window has no oteryn:item.tibia.i3057 buy offer")?;
    let disposition = npc_shop::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision: revision,
            offer_index: u32::try_from(offer_index)?,
            side: offer.side,
            quantity: 1,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if disposition != wire::NpcIntentDisposition::Ok {
        return Err(format!(
            "Amulet of Loss prerequisite blocked: actual purchase price={} server={disposition:?}",
            offer.unit_price
        )
        .into());
    }
    Ok(())
}
