use super::*;
pub(super) async fn player_trade(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<()> {
    use oteryn_dev_client::{client_runtime::player_trade, client_ui::player_trade as ui};
    if !client.selected_capabilities().contains(&60) {
        evidence(
            "mechanic=player_trade skipped=capability_60_not_selected source=crates/gameplay/dispatch-combat/src/gameplay_transport/world_required_capabilities.rs:26",
        );
        return Ok(());
    }
    let mut panel = ui::PlayerTradePanel {
        selected: true,
        ..Default::default()
    };
    let command = ui::request(&mut panel, ui::Intent::Cancel).ok_or("player trade request")?;
    let reply = player_trade::send(client.session_mut(), &command).await?;
    ui::apply_result(&mut panel, &reply);
    if panel.pending || panel.state.is_none() {
        return Err("player trade reducer did not load state".into());
    }
    evidence(
        "mechanic=player_trade cancel=decoded skipped=fixture_phase_has_no_second_client source=apps/game-server/src/qualification/client_phases/dev_client.rs:177",
    );
    Ok(())
}

pub(super) async fn pair(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<()> {
    let Some(item) = client
        .inventory()
        .and_then(|inventory| inventory.entries.first())
        .copied()
    else {
        evidence(
            "mechanic=player_trade skipped=no_carried_offer_item_in_platform_created_character source=crates/gameplay/dispatch-items/src/gameplay_transport/item_ref_admission.rs:305",
        );
        return Ok(());
    };
    let mut partner = client_world::connect_character(clients, 0x74, 0).await?;
    let Some(counter) = partner
        .inventory()
        .and_then(|inventory| inventory.entries.first())
        .copied()
    else {
        let (result, logout, attempts, busy_timed_out) =
            client_world::fixture_logout_retrying_busy(&mut partner).await?;
        if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!("trade partner logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}").into());
        }
        evidence(
            "mechanic=player_trade skipped=second_platform_created_character_has_no_carried_offer_item source=crates/gameplay/dispatch-items/src/gameplay_transport/item_ref_admission.rs:305",
        );
        return Ok(());
    };
    // The partner is logged out whatever the exchange returns.
    let exchanged = exchange(client, &mut partner, item, counter).await;
    let (result, logout, attempts, busy_timed_out) =
        client_world::fixture_logout_retrying_busy(&mut partner).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("trade partner logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}; exchange={exchanged:?}").into());
    }
    exchanged
}

async fn exchange(
    client: &mut oteryn_dev_client::DevClientSession,
    partner: &mut oteryn_dev_client::DevClientSession,
    item: oteryn_protocol_oteryn::item_view::ItemEntry,
    counter: oteryn_protocol_oteryn::item_view::ItemEntry,
) -> TestResult<()> {
    use oteryn_dev_client::{
        client_runtime::player_trade as runtime, client_ui::player_trade as ui,
    };
    let own = client
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entity| &entity.entity.identity == entities.own_identity())
        })
        .map(|entity| entity.entity)
        .ok_or("trade own actor")?;
    let other = partner
        .world_entities()
        .and_then(|entities| {
            entities
                .iter()
                .find(|entity| &entity.entity.identity == entities.own_identity())
        })
        .map(|entity| entity.entity)
        .ok_or("trade partner actor")?;
    let before = client.inventory().cloned().ok_or("trade own inventory")?;
    let counter_before = partner
        .inventory()
        .cloned()
        .ok_or("trade counter inventory")?;
    let mut panel = ui::PlayerTradePanel {
        selected: true,
        ..Default::default()
    };
    let mut other_panel = ui::PlayerTradePanel {
        selected: true,
        ..Default::default()
    };
    let command = ui::request(
        &mut panel,
        ui::Intent::Offer {
            partner: other,
            item: item.handle.get(),
        },
    )
    .ok_or("trade offer")?;
    let reply = runtime::send(client.session_mut(), &command).await?;
    if reply.result != ui::player_trade::ResultCode::Offered {
        return Err(format!("trade offer: {:?} reply={reply:?}", reply.result).into());
    }
    ui::apply_result(&mut panel, &reply);
    // Each peer consumes the other writer's unsolicited state before sending its next command.
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        partner.session_mut().read_gated_delta(26, 1),
    )
    .await??;
    let command = ui::request(
        &mut other_panel,
        ui::Intent::Offer {
            partner: own,
            item: counter.handle.get(),
        },
    )
    .ok_or("trade counter offer")?;
    let reply = runtime::send(partner.session_mut(), &command).await?;
    if reply.result != ui::player_trade::ResultCode::Offered {
        return Err(format!("trade counter: {:?} reply={reply:?}", reply.result).into());
    }
    ui::apply_result(&mut other_panel, &reply);
    let delta = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client.session_mut().read_gated_delta(26, 1),
    )
    .await??;
    panel.state = Some(
        decode_trade_update(&delta.payload, client.selected_capabilities())
            .map_err(|error| format!("trade update: {error:?}"))?,
    );
    let command = ui::request(&mut panel, ui::Intent::Accept).ok_or("trade accept")?;
    let reply = runtime::send(client.session_mut(), &command).await?;
    if reply.result != ui::player_trade::ResultCode::Accepted {
        return Err(format!("trade accept: {:?} reply={reply:?}", reply.result).into());
    }
    ui::apply_result(&mut panel, &reply);
    let delta = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        partner.session_mut().read_gated_delta(26, 1),
    )
    .await??;
    other_panel.state = Some(
        decode_trade_update(&delta.payload, partner.selected_capabilities())
            .map_err(|error| format!("trade counter update: {error:?}"))?,
    );
    let command =
        ui::request(&mut other_panel, ui::Intent::Accept).ok_or("trade counter accept")?;
    let reply = runtime::send(partner.session_mut(), &command).await?;
    if reply.result != ui::player_trade::ResultCode::Completed {
        return Err(format!("trade complete: {:?} reply={reply:?}", reply.result).into());
    }
    ui::apply_result(&mut other_panel, &reply);
    // The initiator receives the completion state and both receive inventory deltas.
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client.session_mut().read_gated_delta(26, 1),
    )
    .await??;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.inventory() == Some(&before) || partner.inventory() == Some(&counter_before) {
        if tokio::time::Instant::now() >= deadline {
            let unchanged = [
                ("own", client.inventory(), &before),
                ("partner", partner.inventory(), &counter_before),
            ]
            .into_iter()
            .filter(|(_, now, was)| *now == Some(*was))
            .map(|(side, _, was)| format!("{side}={was:?}"))
            .collect::<Vec<_>>()
            .join("; ");
            return Err(format!(
                "completed trade did not change both inventories; unchanged: {unchanged}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        partner.service_liveness(Duration::from_millis(20)).await?;
    }
    // Exact units per definition: both offers can name the same one, so presence proves nothing.
    let units = |inventory: &oteryn_dev_client::CharacterInventory,
                 of: &oteryn_protocol_oteryn::item_view::ItemEntry|
     -> u64 {
        inventory
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == of.item_definition_ref)
            .map(|entry| u64::from(entry.count.get()))
            .sum()
    };
    let after = client.inventory().ok_or("trade own inventory after")?;
    let counter_after = partner.inventory().ok_or("trade counter inventory after")?;
    for (side, was, is, given, taken) in [
        ("own", &before, after, &item, &counter),
        ("partner", &counter_before, counter_after, &counter, &item),
    ] {
        for of in [given, taken] {
            let mut expected = units(was, of);
            if of.item_definition_ref == given.item_definition_ref {
                expected = expected.saturating_sub(u64::from(given.count.get()));
            }
            if of.item_definition_ref == taken.item_definition_ref {
                expected += u64::from(taken.count.get());
            }
            if units(is, of) != expected {
                return Err(format!(
                    "completed trade {side} units of {} are {}, expected {expected}",
                    of.item_definition_ref,
                    units(is, of)
                )
                .into());
            }
        }
    }
    evidence(
        "mechanic=player_trade completion=committed both_inventories=changed exchanged_definitions=present",
    );
    Ok(())
}

pub(super) fn decode_trade_update(
    payload: &[u8],
    selected: &[u32],
) -> Result<
    oteryn_protocol_oteryn::player_trade::State,
    oteryn_protocol_oteryn::bestiary::CyclopediaWireError,
> {
    use oteryn_protocol_oteryn::{player_trade as wire, trade_details};
    wire::decode_state_negotiated(
        payload,
        selected.contains(&trade_details::CAPABILITY_TRADE_DETAILS_V1),
        selected.contains(&wire::CAPABILITY_PLAYER_TRADE_ARTWORK_V1),
    )
}
