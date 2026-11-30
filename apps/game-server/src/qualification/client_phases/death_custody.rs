//! Shared live inventory and NPC checks for the death journeys.
use super::{TestResult, full_e2ef3};
use oteryn_dev_client::{CharacterInventory, DevClientSession};
use oteryn_protocol_oteryn::item_view as items;
use std::{num::NonZeroU32, time::Duration};

// Handles are admission-local. Compare exact definitions/counts/subtypes and slots.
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
    let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
        npc_actor: npc,
        text: "hi".into(),
    })
    .map_err(|error| format!("Amulet of Loss greeting encode: {error:?}"))?;
    let greeting = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
    let disposition = wire::decode_npc_intent_result(&greeting.payload);
    super::evidence(&format!(
        "Amulet of Loss greeting session={:?} npc={npc:?} reply={greeting:?} disposition={disposition:?}",
        client.join_snapshot().game_session_id,
    ));
    if greeting.status != oteryn_protocol_oteryn::CommandStatus::Accepted
        || disposition != Ok(wire::NpcIntentDisposition::Ok)
    {
        return Err(format!(
            "Amulet of Loss greeting refused: {greeting:?} disposition={disposition:?}"
        )
        .into());
    }
    let greeting_boundary = greeting.server_sequence;
    let reply = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    let conversation = wire::decode_npc_conversation(&reply.payload)
        .map_err(|error| format!("Amulet of Loss greeting conversation: {error:?}"))?;
    if reply.server_sequence <= greeting_boundary
        || conversation.open.map(|(actor, _)| actor) != Some(npc)
        || conversation.lines.is_empty()
    {
        return Err("Amulet of Loss greeting did not publish a fresh Eremo conversation".into());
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
    let mut offers = window.offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == definition.get()
    });
    let (offer_index, offer) = offers
        .next()
        .ok_or("Eremo did not publish an Amulet of Loss buy offer")?;
    if offers.next().is_some() {
        return Err("Eremo published duplicate Amulet of Loss buy offers".into());
    }
    require_amulet_price(offer.unit_price)?;
    let disposition = npc_shop::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision: revision,
            offer_index: u32::try_from(offer_index)?,
            side: offer.side,
            quantity: 1,
            expected_unit_price: 50_000,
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

// Crystal 201189f8 data-global/npc/eremo.lua:227 lists the 50,000 gold buy offer.
fn require_amulet_price(price: u32) -> TestResult {
    if price != 50_000 {
        return Err(format!(
            "Eremo advertised {price} gold for the Amulet of Loss, expected 50000"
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
