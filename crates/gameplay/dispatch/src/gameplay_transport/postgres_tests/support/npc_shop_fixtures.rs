#[path = "npc_shop/held_dialogue.rs"]
mod held_dialogue;

use super::antidup;
use tokio::io::AsyncWriteExt;
use super::fixture::{self, Harness, debug, id, run};

use super::item_look_fixtures::seed_main_backpack;

use super::{Dependencies, TestResult, prepare_current_session, reset};

use crate::content::native_gameplay::test_support::activated_with_loot_tables;

use crate::content::{
    NpcDataCatalogue, ProjectV2DefinitionRef, ProjectV2Family, ProjectV2ServiceOffer,
    ProjectV2ServiceOfferDirection, npc_catalogue_preproduction_limits,
};

use crate::foundation::{
    ChannelContentPin, MessageType, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
    decode_wire_envelope,
};

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    UseCommand, serve_admitted,
};

use crate::gameplay_transport::npc_shop::NpcShopStep;

use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};

use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};

use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};

use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
    NpcTradeSide, encode_npc_talk_intent,
};

use oteryn_protocol_oteryn::npc_shop::{
    CAPABILITY_NPC_SHOP_V1, COMMAND_TYPE_NPC_SHOP, NpcShopAction, NpcShopIntent, NpcShopResult,
    decode_npc_shop_result, encode_npc_shop_intent,
};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};

use std::sync::Arc;

const MEAT: &str = "oteryn:item.tibia.i3577";

const FISH: &str = "oteryn:item.tibia.i3578";

const TRADER: &str = "oteryn:npc.alice";

const RASHID: &str = "oteryn:npc.rashid";

const NPC_TRADE_WRITE_LOCK: &str = "LOCK TABLE game_npc_trades IN SHARE MODE";

/// One connection: when `greet` names two CommandIds, the real NPC_TALK "hi" and "trade" open
/// the conversation and its window first, as every connection starts without one; then the
/// command 97 under `command_id`. Answers that command's result.
async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    greet: Option<(u64, u64)>,
    command_id: u64,
    intent: &NpcShopIntent,
) -> TestResult<(CommandStatus, NpcShopResult)> {
    exchange_with_scope(owner, admitted, greet, command_id, intent, false).await
}

async fn exchange_with_scope(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    greet: Option<(u64, u64)>,
    command_id: u64,
    intent: &NpcShopIntent,
    include_equipped: bool,
) -> TestResult<(CommandStatus, NpcShopResult)> {
    let mut commands = Vec::new();
    if let Some((hi, trade)) = greet {
        for (talk_id, text) in [(hi, "hi"), (trade, "trade")] {
            let talk = NpcTalkIntent {
                npc_actor: intent.npc_actor,
                text: text.into(),
            };
            commands.push((
                talk_id,
                COMMAND_TYPE_NPC_TALK_INTENT,
                encode_npc_talk_intent(&talk).map_err(debug)?,
            ));
        }
    }
    commands.push((
        command_id,
        COMMAND_TYPE_NPC_SHOP,
        {
            let mut payload = encode_npc_shop_intent(intent).map_err(debug)?;
            if include_equipped {
                payload.extend([56, 1]);
            }
            payload
        },
    ));
    let before = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let ended = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        ended
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut reply = None;
        for (sent_id, command_type, payload) in &commands {
            write_frame(
                &mut client,
                &encode_client_command(
                    before.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id: *sent_id,
                        command_type: *command_type,
                        payload,
                    },
                )
                .map_err(debug)?,
            )
            .await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if delta.domain_id
                        == oteryn_protocol_oteryn::npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW
                    {
                        let window =
                            oteryn_protocol_oteryn::npc_service::decode_npc_trade_window_for(
                                delta.payload,
                                true,
                            )
                            .map_err(debug)?;
                        assert_eq!(window.details.len(), window.offers.len());
                        for detail in &window.details {
                            assert!(!detail.name.is_empty());
                            assert!(!detail.name.contains("Unknown"));
                            assert!(detail.maximum_quantity > 0);
                        }
                    }
                }
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, *sent_id);
                    if *command_type == COMMAND_TYPE_NPC_SHOP {
                        reply = Some((
                            result.status,
                            decode_npc_shop_result(result.payload).map_err(debug)?,
                        ));
                    } else {
                        assert_eq!(result.status, CommandStatus::Accepted, "talk {sent_id}");
                        if include_equipped {
                            let disposition =
                                oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(
                                    result.payload,
                                )
                                .map_err(debug)?;
                            assert_eq!(disposition, NpcIntentDisposition::Ok, "talk {sent_id}");
                        }
                    }
                    break;
                }
            }
        }
        let reply = reply.ok_or("shop result")?;
        client.shutdown().await?;
        Ok(reply)
    };
    let (ended, result): (_, TestResult<(CommandStatus, NpcShopResult)>) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        fixture::join_two(serving, driving),
    )
    .await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &ended
    {
        *admitted = *current;
    }
    result.map_err(|error| format!("shop command {command_id} ended {ended:?}: {error}").into())
}

/// Row counts of the trade record, its lines, the outbox and the live item instances.
async fn footprint(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_npc_trades),(SELECT count(*) FROM game_npc_trade_lines),\
         (SELECT count(*) FROM game_item_audit_outbox),\
         (SELECT count(*) FROM game_item_instances WHERE lifecycle=1)",
    )
    .fetch_one(&h.pool)
    .await?)
}

/// Live backpack entries as (key, quantity), lowest ordinal first.
async fn carried(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_item_container_entries e \
         JOIN game_item_instances i USING(item_instance_id) \
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
    )
    .bind(id(70).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

/// Exercise the durable quest gate independently of the closed shop window.
async fn assert_rashid_writer_refuses(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    intent: &NpcShopIntent,
) -> TestResult {
    use crate::content::npc_catalogue::quest_access;
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::npc_trade::{
        self, NpcTradeCause, NpcTradeCoins, NpcTradeError, NpcTradeRequest,
    };
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{
        item_ref_admission::generation_item_facts,
        npc_command::bank_coin_definitions,
        npc_trade_command::{derived, occurrence, unix_ms_now},
    };

    let book = owner.states.chat.npc_talk().ok_or("talk book")?;
    let offer_index = usize::try_from(intent.offer_index)?;
    let offer = book
        .get(RASHID)
        .and_then(|entry| entry.offers().get(offer_index))
        .ok_or("Rashid bandana offer")?;
    let count = offer.count.unwrap_or(1);
    quest_access::required(RASHID, &offer.item, offer.direction, offer.unit_price, count)?
        .ok_or("quest-gated bandana offer")?;
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let item = generation_item_facts(
        native,
        &TypedDefinitionRef {
            family: "Item".into(),
            production_key: offer.item.key.clone(),
            revision_ref: offer.item.revision.clone(),
        },
    )
    .map_err(debug)?;
    let backpack = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await?
        .ok_or("main backpack")?;
    let backpack = generation_item_facts(native, &backpack.backpack.definition).map_err(debug)?;
    let (gold, platinum, crystal) = {
        let runtime = owner.runtime.lock().await;
        bank_coin_definitions(owner, &runtime).ok_or("coin definitions")?
    };
    let command_id = 898;
    let id = |tag: &[u8]| derived(tag, session, command_id);
    let request = NpcTradeRequest {
        shopping_bag: None,
        include_equipped: false,
        fluid_subtype: None,
        full_charges: None,
        cause: NpcTradeCause {
            npc_key: RASHID.into(),
            catalogue_revision: intent.catalogue_revision,
            offer_index: intent.offer_index,
            side: npc_trade::NpcTradeSide::Sell,
            occurrence: occurrence(session, command_id, intent.npc_actor),
        },
        command: CommandRef::new(session, CommandId::new(command_id).map_err(debug)?),
        quantity: 1,
        unit_price: offer.unit_price,
        offer_count: count,
        item,
        transaction_id: id(b"oteryn:npc-trade-transaction:v1"),
        event_id: id(b"oteryn:npc-trade-event:v1"),
        occurred_at_unix_ms: unix_ms_now(),
        output_item_instance_ids: [
            id(b"oteryn:npc-trade-output-1:v1"),
            id(b"oteryn:npc-trade-output-2:v1"),
            id(b"oteryn:npc-trade-output-3:v1"),
        ],
        coins: NpcTradeCoins {
            gold,
            platinum,
            crystal,
        },
        backpack,
    };
    let outcome = owner
        .root
        .commit_npc_sell_all(owner.character, owner.holder, fence, request)
        .await;
    assert!(
        matches!(outcome, Err(NpcTradeError::RequirementNotMet)),
        "{outcome:?}"
    );
    Ok(())
}

pub(super) fn run_shop_scenario(wandering_rashid: bool) -> TestResult {
    scenario_for(if wandering_rashid {
        ShopScenario::Rashid
    } else {
        ShopScenario::Sell
    })
}

pub(super) enum ShopScenario {
    HeldTradeWindow,
    Seasonal,
    Sell,
    Rashid,
    Bulk,
    WeightLimit,
    SuspendedCapacity,
    MissingProfile,
    PackedBuy,
    PackedBuyMultiple,
    PackedBuyInsufficientFunds,
    PackedBuyInsufficientCapacity,
    PackedBuyLegacy,
    PackedBuyOptionsOnlyFunds,
    PackedBuyOptionsOnlyCapacity,
    PackedBuyCommitTimeout,
    PackedBuyMaximum,
    PackedBuyMaximumBank,
    PackedBuyMaximumChange,
    PackedBuyMaximumLostAck,
    PackedBuyHolderBusy,
    EquippedSale,
    EquippedSaleBusy,
    EquippedSaleLostAck,
    ReceiptQuery,
    /// A gold quote for an item-currency buy offer never reaches settlement.
    ItemCurrencyBuy,
    /// A gold quote for an item-currency sell offer never reaches settlement.
    ItemCurrencySell,
}

pub(super) fn scenario_for(case: ShopScenario) -> TestResult {
    scenario_with_cut(case, None)
}

pub(super) fn scenario_with_cut(case: ShopScenario, interrupt_commit: Option<bool>) -> TestResult {
    let wandering_rashid = matches!(case, ShopScenario::Rashid);
    let packed_refusal = match case {
        ShopScenario::PackedBuyInsufficientFunds => Some(NpcIntentDisposition::InsufficientFunds),
        ShopScenario::PackedBuyInsufficientCapacity => Some(NpcIntentDisposition::InsufficientCapacity),
        ShopScenario::PackedBuyLegacy
        | ShopScenario::PackedBuyOptionsOnlyFunds
        | ShopScenario::PackedBuyOptionsOnlyCapacity => Some(NpcIntentDisposition::Rejected),
        ShopScenario::PackedBuyHolderBusy => Some(NpcIntentDisposition::RateLimited),
        _ => None,
    };
    let legacy = matches!(case, ShopScenario::PackedBuyLegacy);
    let options_only = matches!(
        case,
        ShopScenario::PackedBuyOptionsOnlyFunds | ShopScenario::PackedBuyOptionsOnlyCapacity
    );
    let packed_maximum = matches!(
        case,
        ShopScenario::PackedBuyMaximum | ShopScenario::PackedBuyMaximumBank | ShopScenario::PackedBuyMaximumChange | ShopScenario::PackedBuyMaximumLostAck
    );
    let packed_multiple = packed_maximum || matches!(
        case,
        ShopScenario::PackedBuyMultiple
            | ShopScenario::PackedBuyInsufficientFunds
            | ShopScenario::PackedBuyInsufficientCapacity
    );
    let packed = matches!(case, ShopScenario::PackedBuy | ShopScenario::PackedBuyCommitTimeout)
        || packed_multiple || packed_refusal.is_some();
    let lost_equipped_ack = matches!(case, ShopScenario::EquippedSaleLostAck);
    let equipped = lost_equipped_ack || matches!(case, ShopScenario::EquippedSale | ShopScenario::EquippedSaleBusy);
    let busy_after_sale = matches!(case, ShopScenario::EquippedSaleBusy);
    let bulk = matches!(case, ShopScenario::Bulk) || packed;
    let suspended = matches!(case, ShopScenario::SuspendedCapacity);
    let weight_limit = suspended || matches!(case, ShopScenario::WeightLimit);
    let token_buy = matches!(case, ShopScenario::ItemCurrencyBuy);
    let token_sell = matches!(case, ShopScenario::ItemCurrencySell);
    const SILVER: &str = "oteryn:item.tibia.i22516";
    const GOLD_TOKEN: &str = "oteryn:item.tibia.i22721";
    const MAGIC_SHIELD_POTION: &str = "oteryn:item.tibia.i35563";
    const GOLD_COIN: &str = "oteryn:item.tibia.i3031";
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "npc_shop_wire", true, false).await?;
        let contender = antidup::prepare_session_contender(&h, interrupt_commit == Some(false)).await?;
        let recovery = if matches!(case, ShopScenario::PackedBuyMaximumLostAck) {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        if equipped {
            super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        }
        let active = controller.active().ok_or("active content")?;
        let entry = if wandering_rashid {
            let now = i64::try_from(crate::world_clock::now_utc_ms().ok_or("World clock")?)?;
            let destination = oteryn_gameplay_entities::rashid_schedule::destination_at(now).placement;
            (
                i32::from(destination.x),
                i32::from(destination.y),
                -i16::from(destination.floor),
            )
        } else {
            (2, 0, 7)
        };
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            entry,
        );
        // One player plus Alice and Rashid each occupy a carrier slot.
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            3,
        )?;
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        if matches!(case, ShopScenario::Seasonal) {
            use oteryn_protocol_oteryn::npc_service::NpcTradeIntent;
            let admitted = &deps.admitted;
            let session = admitted.game_session_id;
            deps.runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            seed_main_backpack(&h, &[]).await?;
            sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
                .execute(&h.pool)
                .await?;
            super::guild_bank_fixtures::bank_seed::balance(&h, id(40), id(41), 100_000, 180)
                .await?;
            let npcs = super::classic_quests_fixtures::install(
                &owner,
                admitted,
                ["oteryn:npc.stan", "oteryn:npc.valentina"],
            )
            .await?;
            let mut serial = 0;
            for (npc, count) in npcs.into_iter().zip([5, 8]) {
                let mut window = None;
                for word in ["hi", "trade"] {
                    serial += 1;
                    let fence = owner
                        .current_quest_fence(session)
                        .await
                        .map_err(|()| "fence")?
                        .ok_or("fence")?;
                    let outcome = owner
                        .npc_talk(
                            deps.actor,
                            UseCommand {
                                game_session_id: session,
                                command_id: serial,
                                item_fence: Some(fence.item_fence()),
                            },
                            NpcTalkIntent {
                                npc_actor: npc,
                                text: word.into(),
                            },
                        )
                        .await;
                    window = outcome.window;
                }
                let window = window.ok_or("seasonal trade window")?;
                let (_, revision) = window.open.ok_or("open seasonal shop")?;
                assert_eq!(window.offers.len(), count);
                if count == 8 {
                    let quoted = owner.npc_quote_window(session, &window).ok_or("Valentina quotes")?;
                    let index = active.native_gameplay().and_then(|native| native.item_index())
                        .ok_or("active item index")?;
                    let mut seasonal_caps = 0;
                    for (offer, detail) in quoted.offers.iter().zip(&quoted.details) {
                        let (item, _) = std::num::NonZeroU32::new(offer.item_definition_ref)
                            .and_then(|reference| index.definition_at(reference))
                            .ok_or("quoted item definition")?;
                        if oteryn_gameplay_economy::npc_trade::annual_single_purchase("oteryn:npc.valentina", item) {
                            seasonal_caps += 1;
                            assert_eq!(detail.packed.ok_or("packed Valentine offer")?.maximum_quantity, 1);
                        }
                    }
                    assert_eq!(seasonal_caps, 2);
                }
                for (index, offer) in window.offers.iter().enumerate() {
                    let fence = owner
                        .current_quest_fence(session)
                        .await
                        .map_err(|()| "fence")?
                        .ok_or("fence")?;
                    let command = |serial| UseCommand {
                        game_session_id: session,
                        command_id: serial,
                        item_fence: Some(fence.item_fence()),
                    };
                    let look = NpcShopIntent {
                        npc_actor: npc,
                        catalogue_revision: revision,
                        offer_index: u32::try_from(index)?,
                        side: offer.side,
                        action: NpcShopAction::Look,
                        expected_unit_price: offer.unit_price,
                    };
                    serial += 1;
                    let looked = owner
                        .npc_shop(deps.actor, command(serial), look)
                        .await
                        .result();
                    assert_eq!(looked.disposition, NpcIntentDisposition::Ok);
                    assert!(looked.look_text.starts_with("You see "));
                    serial += 1;
                    let buy = NpcTradeIntent {
                        npc_actor: npc,
                        catalogue_revision: revision,
                        offer_index: u32::try_from(index)?,
                        side: offer.side,
                        quantity: 1,
                        expected_unit_price: offer.unit_price,
                    };
                    assert!(matches!(
                        owner.npc_trade(deps.actor, command(serial), buy).await,
                        crate::gameplay_transport::npc_trade_command::NpcTradeStep::Traded
                    ));
                    let (item, _) = active
                        .native_gameplay()
                        .and_then(|native| native.item_index())
                        .and_then(|items| {
                            items.definition_at(std::num::NonZeroU32::new(offer.item_definition_ref)?)
                        })
                        .ok_or("seasonal offer item")?;
                    if matches!(item, "oteryn:item.tibia.i10202" | "oteryn:item.tibia.i21953") {
                        serial += 1;
                        let current = owner
                            .current_quest_fence(session)
                            .await
                            .map_err(|()| "fence")?
                            .ok_or("fence")?;
                        let retry = UseCommand {
                            item_fence: Some(current.item_fence()),
                            ..command(serial)
                        };
                        assert!(matches!(
                            owner.npc_trade(deps.actor, retry, buy).await,
                            crate::gameplay_transport::npc_trade_command::NpcTradeStep::Refused(refusal)
                                if refusal.disposition == NpcIntentDisposition::Rejected
                        ));
                    }
                }
                serial += 1;
                super::classic_quests_fixtures::talk(&mut owner, admitted, npc, serial, "bye")
                    .await?;
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, ShopScenario::MissingProfile) {
            use oteryn_protocol_oteryn::npc_service::{NpcOffer, NpcTradeWindow};
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let index = native.item_index().ok_or("item index")?;
            let (reference, key, revision) = (1..=u32::MAX)
                .filter_map(std::num::NonZeroU32::new)
                .map_while(|reference| {
                    let (key, revision) = index.definition_at(reference)?;
                    Some((reference, key, revision))
                })
                .find(|(_, key, revision)| native.item_policy(key, revision).is_none())
                .ok_or("fixture requires an indexed item without a native item policy")?;
            assert!(native.item_policy(key, revision).is_none());
            let window = NpcTradeWindow {
                open: Some((EntityRef { identity: [7; 16], generation: 1 }, 1)),
                offers: vec![NpcOffer {
                    item_definition_ref: reference.get(),
                    side: NpcTradeSide::Buy,
                    count: 1,
                    unit_price: 10,
                }],
                details: Vec::new(),
            };
            let quoted = owner.npc_quote_window(deps.admitted.game_session_id, &window)
                .ok_or("missing profile closed the quote window")?;
            assert_eq!(quoted.offers, window.offers);
            oteryn_protocol_oteryn::npc_service::encode_npc_trade_window_for(&quoted, true).map_err(debug)?;
            return Ok(());
        }
        // Rashid's captured source buys a bandana at 150 gold, after the quest.
        // Alice retains the synthetic four-gold meat offer for the generic case.
        let sold_item = if wandering_rashid {
            "oteryn:item.tibia.i5917"
        } else if packed_multiple || options_only {
            "oteryn:item.tibia.i3357"
        } else if equipped {
            "oteryn:item.tibia.i3447"
        } else {
            MEAT
        };
        let unit_price: u32 = if wandering_rashid { 150 } else { 4 };
        let total_gold = 8 * u64::from(unit_price);
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let offer = ProjectV2ServiceOffer {
            item: ProjectV2DefinitionRef {
                family: ProjectV2Family::Item,
                key: sold_item.to_owned(),
                revision: "definition-r1".to_owned(),
            },
            direction: ProjectV2ServiceOfferDirection::BuyFromPlayer,
            unit_price: u64::from(unit_price),
            currency: None,
            count: None,
            sub_type: None,
            parity_pending: false,
        };
        let offers = if weight_limit {
            let mut buy = offer.clone();
            buy.item.key = "oteryn:item.tibia.i3447".into();
            buy.direction = ProjectV2ServiceOfferDirection::SellToPlayer;
            buy.unit_price = 1;
            vec![buy]
        } else if bulk {
            let mut buy = offer.clone();
            buy.direction = ProjectV2ServiceOfferDirection::SellToPlayer;
            buy.unit_price = 1;
            let mut sell = offer.clone();
            sell.unit_price = 5000;
            vec![buy, sell]
        } else if token_buy || token_sell {
            // The gold offer stays at wire index zero; the item-currency offer is authored
            // after it and has no gold price the window could show.
            let mut tokens = offer.clone();
            let mut currency = offer.item.clone();
            if token_buy {
                tokens.item.key = MAGIC_SHIELD_POTION.into();
                tokens.direction = ProjectV2ServiceOfferDirection::SellToPlayer;
                tokens.unit_price = 1;
                currency.key = SILVER.into();
            } else {
                tokens.unit_price = 60;
                currency.key = GOLD_TOKEN.into();
            }
            tokens.currency = Some(currency);
            vec![offer.clone(), tokens]
        } else {
            vec![offer.clone()]
        };
        let book = NpcTalkBook::from_model(&model).with(
            TRADER,
            NpcTalkEntry::new("Alice", Some("Alice trades.")).with_offers(offers),
        );
        let rashid = if wandering_rashid {
            let entry = book.get(RASHID).ok_or("authored Rashid dialogue")?;
            let bandana = entry.offers().iter()
                .find(|row| row.item == offer.item && row.direction == offer.direction
                    && row.unit_price == offer.unit_price)
                .cloned()
                .ok_or("authored bandana offer")?;
            // Keep the authored replies and isolate the bandana at wire index zero.
            entry.clone().with_offers(vec![bandana])
        } else {
            NpcTalkEntry::new("Rashid", Some("Rashid trades.")).with_offers(vec![offer])
        };
        let book = book.with(RASHID, rashid);
        let revision = book.catalogue_revision();
        owner.states.chat.install_npc_talk(Arc::new(book));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let spot = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            runtime
                .place_npcs(
                    &{
                        let mut table = NpcPlacementTable {
                            npcs: vec![
                                NpcPlacements {
                                    key: if wandering_rashid { RASHID } else { TRADER }.into(),
                                    placements: vec![NpcPlacement {
                                        floor: -i8::try_from(spot.floor)?,
                                        x: u16::try_from(spot.x + 1)?,
                                        y: u16::try_from(spot.y)?,
                                        direction: MovementFacing::South,
                                    }],
                                },
                                NpcPlacements {
                                    key: if wandering_rashid { TRADER } else { RASHID }.into(),
                                    placements: vec![NpcPlacement {
                                        floor: -i8::try_from(spot.floor)?,
                                        x: u16::try_from(spot.x + 2)?,
                                        y: u16::try_from(spot.y)?,
                                        direction: MovementFacing::South,
                                    }],
                                },
                            ],
                        };
                        table.npcs.sort_by(|left, right| left.key.cmp(&right.key));
                        table
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let placed = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| {
                    runtime.npc_key(npc.actor)
                        == Some(if wandering_rashid { RASHID } else { TRADER })
                })
                .ok_or("shop actor absent")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        if bulk || weight_limit {
            // Exercise the weight boundary separately from the bulk side and quantity limits.
            // The bulk case buys 150 meat, so give that fixture room for the full purchase.
            let level =
                if matches!(case, ShopScenario::PackedBuyInsufficientCapacity | ShopScenario::PackedBuyOptionsOnlyCapacity) || weight_limit {
                    1_i64
                } else if packed_multiple {
                    1_000_i64
                } else {
                    200_i64
                };
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_progression_state SET level=$2 WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).bind(level).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        if weight_limit {
            // Level-one capacity is 580 oz. The backpack, four plate armors and
            // one meat weigh 511 oz, leaving room for 98 arrows but not 101.
            let plate = "oteryn:item.tibia.i3357";
            seed_main_backpack(
                &h,
                &[(plate, 1), (plate, 1), (plate, 1), (plate, 1), (MEAT, 1)],
            )
            .await?;
            // Bank settlement is available only in the activated type-2 audit tuple.
            sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
                .execute(&h.pool)
                .await?;
            super::guild_bank_fixtures::bank_seed::balance(&h, id(40), id(41), 1000, 180).await?;
        } else if packed_multiple || options_only || legacy {
            if matches!(case, ShopScenario::PackedBuyMaximumBank) {
                sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING")
                    .execute(&h.pool)
                    .await?;
                super::guild_bank_fixtures::bank_seed::balance(&h, id(40), id(41), 1000, 180).await?;
            }
            let mut entries = match case {
                ShopScenario::PackedBuyMaximumBank => Vec::new(),
                ShopScenario::PackedBuyMaximumChange => std::iter::repeat_n(("oteryn:item.tibia.i3031", 1), 19)
                    .chain([("oteryn:item.tibia.i3043", 1)])
                    .collect(),
                ShopScenario::PackedBuyLegacy | ShopScenario::PackedBuyOptionsOnlyFunds => Vec::new(),
                ShopScenario::PackedBuyInsufficientFunds => vec![("oteryn:item.tibia.i3031", 25)],
                _ => vec![("oteryn:item.tibia.i3031", 100)],
            };
            if matches!(case, ShopScenario::PackedBuyOptionsOnlyCapacity) {
                entries.extend(std::iter::repeat_n(("oteryn:item.tibia.i3357", 1), 4));
            }
            seed_main_backpack(&h, &entries).await?;
        } else if bulk {
            seed_main_backpack(
                &h,
                &[
                    ("oteryn:item.tibia.i3031", 100),
                    ("oteryn:item.tibia.i3031", 100),
                ],
            )
            .await?;
        } else if token_buy || token_sell {
            seed_main_backpack(
                &h,
                &[(MEAT, 3), (SILVER, 60), (GOLD_TOKEN, 100), (GOLD_COIN, 100)],
            )
            .await?;
        } else {
            seed_main_backpack(&h, &[(sold_item, 5), (FISH, 2), (sold_item, 3)]).await?;
        }
        if equipped {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(character_id) DO NOTHING")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',3,1,encode($1,'hex')::uuid)")
                .bind(id(220).as_slice()).bind(id(42).as_slice()).bind(sold_item).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,10,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(220).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        let fence = item_fence_of(current).ok_or("item fence")?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        let selected = [
            CAPABILITY_NPC_SERVICE_V1,
            4,
            6,
            CAPABILITY_NPC_SHOP_V1,
            oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1,
            oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
            oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1,
        ];
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            // Capabilities 3 and 81 are offered by the bundle World only.
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            if legacy {
                &selected[..selected.len() - 2]
            } else if options_only || !packed {
                &selected[..selected.len() - 1]
            } else {
                &selected
            },
        )
        .ok_or("npc shop selection")?;
        if matches!(case, ShopScenario::HeldTradeWindow) {
            held_dialogue::exercise(&owner, deps.actor, admitted, npc, revision).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if token_buy || token_sell {
            let (side, unit_price) = if token_buy {
                (NpcTradeSide::Buy, 1)
            } else {
                (NpcTradeSide::Sell, 60)
            };
            let before = footprint(&h).await?;
            let inventory = carried(&h).await?;
            // Submit the slot and numeric price a gold-only window would expose for the
            // item-currency offer: no gold or token moves, and the window re-projects.
            let (window, delta) = bulk_exchange(
                &owner,
                &mut admitted,
                npc,
                1,
                side,
                (2, Delivery::StaleQuote { offer_index: 1, unit_price }),
                NpcIntentDisposition::Stale,
            )
            .await?;
            assert!(delta.is_none());
            assert_eq!(footprint(&h).await?, before);
            assert_eq!(carried(&h).await?, inventory);
            assert_eq!(window.offers.len(), 1);
            // Only Alice's four-gold meat offer is shown.
            assert_eq!(window.offers[0].unit_price, 4);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, ShopScenario::ReceiptQuery) {
            let lease = crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            ).map_err(debug)?;
            owner.runtime.lock().await.bind_attacker_lease(deps.actor, session, lease)
                .map_err(debug)?;
            assert!(owner.command_controller_current(admitted).await);
            assert!(crate::gameplay_transport::battle_instinct_status::actor_is_current(
                &*owner.runtime.lock().await, admitted,
            ));
            let mut supported = admitted.continuity.selected_capabilities.as_slice().to_vec();
            supported.push(oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_RECEIPT_V1);
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &supported,
            ).ok_or("shop receipt selection")?;
        }
        if weight_limit {
            if suspended {
                super::suspended_capacity_fixture::suspend(&h.pool, &owner, admitted, false).await?;
            }
            let before = footprint(&h).await?;
            let inventory = carried(&h).await?;
            let (_, inventory_delta) = bulk_exchange(
                &owner,
                &mut admitted,
                npc,
                1,
                NpcTradeSide::Buy,
                (101, Delivery::Direct),
                NpcIntentDisposition::Rejected,
            )
            .await?;
            assert!(inventory_delta.is_none());
            assert_eq!(footprint(&h).await?, before);
            assert_eq!(carried(&h).await?, inventory);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT balance FROM game_account_bank_balances")
                    .fetch_one(&h.pool)
                    .await?,
                1000
            );
            if suspended {
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let (_, accepted) = bulk_exchange(
                &owner,
                &mut admitted,
                npc,
                4,
                NpcTradeSide::Buy,
                (98, Delivery::Direct),
                NpcIntentDisposition::Ok,
            )
            .await?;
            assert!(accepted.is_some());
            let after = carried(&h).await?;
            assert_eq!(after.last(), Some(&("oteryn:item.tibia.i3447".into(), 98)));
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT balance FROM game_account_bank_balances")
                    .fetch_one(&h.pool)
                    .await?,
                902
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return Ok(());
        }
        if bulk {
            let purchase = match case {
                ShopScenario::PackedBuyMultiple => (25, Delivery::PackedReplay),
                ShopScenario::PackedBuyMaximum
                | ShopScenario::PackedBuyMaximumBank
                | ShopScenario::PackedBuyMaximumChange => (0, Delivery::PackedMaximum),
                ShopScenario::PackedBuyMaximumLostAck => (0, Delivery::PackedMaximumLostAck),
                ShopScenario::PackedBuyCommitTimeout => (150, Delivery::PackedCommitTimeout),
                ShopScenario::PackedBuyHolderBusy => (1, Delivery::PackedHolderBusy),
                _ if packed_multiple => (25, Delivery::Packed),
                _ if options_only || legacy => (1, Delivery::Packed),
                _ if packed => (150, Delivery::Packed),
                _ => (150, Delivery::Direct),
            };
            if interrupt_commit == Some(true) {
                let before = antidup::totals(&h.pool).await?;
                antidup::interrupt(
                    &h.pool,
                    NPC_TRADE_WRITE_LOCK,
                    bulk_exchange(
                        &owner,
                        &mut admitted,
                        npc,
                        1,
                        NpcTradeSide::Buy,
                        purchase,
                        NpcIntentDisposition::Ok,
                    ),
                )
                .await?;
                relog_with_totals(&h, admitted, &before).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let expected = packed_refusal.unwrap_or(NpcIntentDisposition::Ok);
            let before = if packed_refusal.is_some() {
                Some((footprint(&h).await?, carried(&h).await?))
            } else {
                None
            };
            let buy = bulk_exchange(
                &owner,
                &mut admitted,
                npc,
                1,
                NpcTradeSide::Buy,
                purchase,
                expected,
            );
            let (window, bought) = if let Some(request) = &contender {
                antidup::with_competing_session(&h.pool, request, NPC_TRADE_WRITE_LOCK, buy).await?
            } else {
                buy.await?
            };
            if let Some(before) = before {
                assert!(bought.is_none());
                if legacy {
                    // Both a packed flag without its capability and an ordinary unaffordable
                    // buy answer with the staging REJECTED bytes.
                    let (_, inventory) = bulk_exchange(
                        &owner,
                        &mut admitted,
                        npc,
                        4,
                        NpcTradeSide::Buy,
                        (1, Delivery::Direct),
                        NpcIntentDisposition::Rejected,
                    )
                    .await?;
                    assert!(inventory.is_none());
                }
                assert_eq!((footprint(&h).await?, carried(&h).await?), before);
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            if packed_maximum {
                let recorded: (i64, i64, i64, i16) = sqlx::query_as(
                    "SELECT quantity, total_gold_units, bank_debit_gold_units, shopping_bag_count FROM game_npc_trades",
                ).fetch_one(&h.pool).await?;
                assert_eq!(
                    recorded,
                    (40, 80, if matches!(case, ShopScenario::PackedBuyMaximumBank) { 80 } else { 0 }, 2),
                );
                if matches!(case, ShopScenario::PackedBuyMaximumChange) {
                    let lines: i16 = sqlx::query_scalar("SELECT line_count FROM game_npc_trades")
                        .fetch_one(&h.pool).await?;
                    assert_eq!(lines, 62);
                }
                if !matches!(case, ShopScenario::PackedBuyMaximumLostAck) {
                    assert!(bought.is_some());
                }
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let bought = bought.ok_or("buy inventory")?;
            if packed_multiple {
                assert_eq!(
                    carried(&h).await?,
                    vec![
                        ("oteryn:item.tibia.i3031".to_owned(), 35),
                        ("oteryn:item.tibia.i21411".to_owned(), 1),
                        ("oteryn:item.tibia.i21411".to_owned(), 1),
                    ]
                );
                let children: Vec<(i64, i64)> = sqlx::query_as(
                    "SELECT count(*), max(n.placement_ordinal)::bigint FROM game_item_instances b
                      JOIN game_item_nested_entries n ON n.parent_item_instance_id=b.item_instance_id
                      JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id
                      WHERE b.minted_transaction_id=(SELECT transaction_id FROM game_npc_trades)
                        AND b.definition_production_key='oteryn:item.tibia.i21411'
                        AND i.definition_production_key=$1 GROUP BY b.item_instance_id ORDER BY count(*) DESC"
                ).bind(sold_item).fetch_all(&h.pool).await?;
                assert_eq!(children, vec![(20, 20), (5, 5)]);
                assert_eq!(
                    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_npc_trades")
                        .fetch_one(&h.pool)
                        .await?,
                    1
                );
                let receipt: (i16, i64, i64, i64, i64) = sqlx::query_as(
                    "SELECT shopping_bag_count, total_gold_units, burned_gold_units,
                            minted_gold_units, bank_debit_gold_units FROM game_npc_trades",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(receipt, (2, 65, 65, 0, 0));
            } else if packed {
                assert_eq!(
                    carried(&h).await?,
                    vec![
                        ("oteryn:item.tibia.i3031".to_owned(), 30),
                        ("oteryn:item.tibia.i21411".to_owned(), 1),
                    ]
                );
                let children: Vec<i64> = sqlx::query_scalar(
                    "SELECT i.quantity FROM game_npc_trades t JOIN game_item_nested_entries n
                      ON n.parent_item_instance_id=t.shopping_bag_item_id
                      JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id
                      WHERE i.definition_production_key=$1 ORDER BY i.quantity",
                )
                .bind(MEAT)
                .fetch_all(&h.pool)
                .await?;
                assert_eq!(children, vec![50, 100]);
                let total: i64 = sqlx::query_scalar("SELECT total_gold_units FROM game_npc_trades")
                    .fetch_one(&h.pool)
                    .await?;
                assert_eq!(total, 170);
            }
            if packed {
                if interrupt_commit == Some(false) {
                    let after = antidup::totals(&h.pool).await?;
                    relog_with_totals(&h, admitted, &after).await?;
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                return Ok(());
            }
            assert!(window.details.iter().all(|detail| detail.name == "meat"));
            let mut limits: Vec<_> = window
                .offers
                .iter()
                .zip(&window.details)
                .map(|(offer, detail)| (offer.side as u32, detail.maximum_quantity))
                .collect();
            limits.sort_unstable();
            assert_eq!(limits, vec![(1, 2000), (2, 201)]);
            let item_ref = active
                .native_gameplay()
                .and_then(|native| native.item_index())
                .and_then(|index| index.definition_ref("Item", MEAT, "definition-r1"))
                .ok_or("meat definition")?;
            let mut counts: Vec<_> = bought
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == item_ref)
                .map(|entry| entry.count.get())
                .collect();
            counts.sort_unstable();
            assert_eq!(counts, vec![50, 100]);
            let (_, sold) = bulk_exchange(
                &owner,
                &mut admitted,
                npc,
                4,
                NpcTradeSide::Sell,
                (125, Delivery::Direct),
                NpcIntentDisposition::Ok,
            )
            .await?;
            let sold = sold.ok_or("sale inventory")?;
            assert_eq!(
                sold.entries
                    .iter()
                    .filter(|entry| entry.item_definition_ref == item_ref)
                    .map(|entry| entry.count.get())
                    .sum::<u32>(),
                25
            );
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_npc_trades")
                    .fetch_one(&h.pool)
                    .await?,
                2
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }

        let intent = |action| NpcShopIntent {
            npc_actor: npc,
            catalogue_revision: revision,
            offer_index: 0,
            side: NpcTradeSide::Sell,
            action,
            expected_unit_price: unit_price,
        };
        let seeded = vec![
            (sold_item.to_owned(), 5),
            (FISH.to_owned(), 2),
            (sold_item.to_owned(), 3),
        ];
        assert_eq!(carried(&h).await?, seeded);
        let empty = footprint(&h).await?;

        if wandering_rashid {
            use oteryn_gameplay_quests::quest::{
                QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack,
                QuestTransition,
            };
            let quest = "oteryn:quest.the_travelling_trader_quest";
            let track = "oteryn:quest-progress/chosen/travelling-trader/stage";
            let stages = [
                ("oteryn:quest-transition/fixture/rashid-shop-pending", -1_i64, 12_i64, false),
                ("oteryn:quest-transition/fixture/rashid-shop-access", 12, 13, true),
            ];
            let catalogue = Arc::new(
                QuestStateCatalogue::new(
                    "content-1",
                    vec![QuestTrack {
                        key: track.into(),
                        quest: quest.into(),
                        initial: -1,
                        min: -1,
                        max: 13,
                    }],
                    stages.into_iter().map(|(key, from, to, completes)| QuestTransition {
                        world_change: None,
                        key: key.into(),
                        quest: quest.into(),
                        completes,
                        experience: None,
                        effects: vec![QuestEffect {
                            track: track.into(),
                            from: QuestComparison::Eq(from),
                            effect: QuestEffectKind::Set(to),
                        }],
                    }).collect(),
                )
                .map_err(debug)?,
            );
            owner.quest_catalogue = Some(Arc::clone(&catalogue));
            let definition = catalogue.definition_hash(quest).ok_or("quest definition")?;
            // The registered callbacks of this quest own its stage track, so the
            // sole writer refuses a fixture transition on it. Install both stages
            // as the saved state that a returning Character already has.
            for (index, (_, _, stage, completed)) in stages.into_iter().enumerate() {
                let command_id = 900 + 3 * u64::try_from(index)?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                let seeded_track = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,greatest(character_revision,2) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision")
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(track)
                    .bind(quest)
                    .bind(stage)
                    .execute(&mut *tx)
                    .await?;
                assert_eq!(seeded_track.rows_affected(), 1);
                let seeded_state = sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,completed_character_revision,committed_character_revision) SELECT character_id,$2,$3,$4,greatest(character_revision,2),CASE WHEN $5 THEN greatest(character_revision,2) END,greatest(character_revision,2) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,quest_key) DO UPDATE SET completed_character_revision=EXCLUDED.completed_character_revision,committed_character_revision=EXCLUDED.committed_character_revision")
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(quest)
                    .bind(catalogue.content_revision())
                    .bind(definition.as_slice())
                    .bind(completed)
                    .execute(&mut *tx)
                    .await?;
                assert_eq!(seeded_state.rows_affected(), 1);
                tx.commit().await?;
                owner.refresh_quest_session(session, true).await;
                for (id, text) in [(command_id + 1, "hi"), (command_id + 2, "trade")] {
                    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2)).ok_or("clock")?;
                    let outcome = owner.npc_talk(
                        deps.actor,
                        UseCommand { game_session_id: session, command_id: id, item_fence: Some(fence) },
                        NpcTalkIntent { npc_actor: npc, text: text.into() },
                    ).await;
                    assert_eq!(outcome.disposition, NpcIntentDisposition::Ok);
                    if text == "trade" {
                        let window = outcome.window.and_then(|window| window.open);
                        let lines = outcome.conversation.map(|reply| reply.lines).unwrap_or_default();
                        if completed {
                            assert_eq!(window, Some((npc, revision)));
                            assert_eq!(lines, ["Take all the time you need to decide what you want!"]);
                        } else {
                            assert_eq!(window, None, "stage 12 must not open Rashid's shop");
                            assert_eq!(lines, ["Sorry, but you do not belong to my exclusive customers. I have to make sure that I can trust in the quality of your wares."]);
                            let refused = owner.npc_shop(
                                deps.actor,
                                UseCommand { game_session_id: session, command_id: 899, item_fence: Some(fence) },
                                intent(NpcShopAction::SellAll),
                            ).await;
                            assert_eq!(refused.result().disposition, NpcIntentDisposition::Rejected);
                            assert_eq!(footprint(&h).await?, empty);
                            assert_eq!(carried(&h).await?, seeded);
                            assert_rashid_writer_refuses(
                                &owner, &admitted, &intent(NpcShopAction::SellAll),
                            ).await?;
                            assert_eq!(footprint(&h).await?, empty);
                            assert_eq!(carried(&h).await?, seeded);
                        }
                    }
                }
            }
        }

        // LOOK answers the server content description and writes nothing.
        let (status, looked) = exchange(
            &owner,
            &mut admitted,
            Some((1, 2)),
            3,
            &intent(NpcShopAction::Look),
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(looked.disposition, NpcIntentDisposition::Ok);
        assert!(
            looked.look_text.starts_with("You see "),
            "{}",
            looked.look_text
        );
        assert_eq!((looked.sold_units, looked.total_gold_units), (0, 0));
        assert_eq!(footprint(&h).await?, empty);
        assert_eq!(carried(&h).await?, seeded);

        // SELL_ALL sells both stacks, eight units in one durable trade.
        let sell_all = intent(NpcShopAction::SellAll);
        if interrupt_commit == Some(true) {
            let before = antidup::totals(&h.pool).await?;
            antidup::interrupt(
                &h.pool,
                NPC_TRADE_WRITE_LOCK,
                exchange(&owner, &mut admitted, Some((4, 5)), 6, &sell_all),
            ).await?;
            relog_with_totals(&h, admitted, &before).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let wall_ms = || -> TestResult<i64> {
            let elapsed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
            Ok(i64::try_from(elapsed.as_millis())?)
        };
        let wall_before = wall_ms()?;
        let sell = exchange(&owner, &mut admitted, Some((4, 5)), 6, &sell_all);
        let (status, sold) = if let Some(request) = &contender {
            antidup::with_competing_session(&h.pool, request, NPC_TRADE_WRITE_LOCK, sell).await?
        } else {
            sell.await?
        };
        let wall_after = wall_ms()?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            (sold.disposition, sold.sold_units, sold.total_gold_units),
            (NpcIntentDisposition::Ok, 8, total_gold)
        );
        assert_eq!(
            carried(&h).await?,
            vec![
                (FISH.to_owned(), 2),
                (
                    if wandering_rashid {
                        crate::domain::currency::Coin::Platinum
                    } else {
                        crate::domain::currency::Coin::Gold
                    }
                    .production_key()
                    .to_owned(),
                    if wandering_rashid { 12 } else { 32 }
                ),
            ]
        );
        let after = footprint(&h).await?;
        assert_eq!((after.0, after.1, after.2), (1, 3, 1));
        let (units, gold, flag): (i64, String, bool) = sqlx::query_as(
            "SELECT quantity::bigint,(quantity*unit_price)::text,sell_all FROM game_npc_trades",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!((units, gold, flag), (8, total_gold.to_string(), true));
        if interrupt_commit == Some(false) {
            let after = antidup::totals(&h.pool).await?;
            relog_with_totals(&h, admitted, &after).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if matches!(case, ShopScenario::ReceiptQuery) {
            use oteryn_protocol_oteryn::{command_receipt::ReceiptKey, npc_shop as wire};
            let key = ReceiptKey {
                original_session: oteryn_protocol_oteryn::GameSessionId::decode(session.as_bytes()).map_err(debug)?,
                original_command_id: std::num::NonZeroU64::new(6).ok_or("sale ordinal")?,
            };
            let request = wire::encode_receipt_query(key);
            let look = wire::encode_receipt_query(ReceiptKey {
                original_command_id: std::num::NonZeroU64::new(3).ok_or("look ordinal")?, ..key
            });
            let replies = super::server_modal_bed::receipt_exchange(
                &owner,
                admitted,
                COMMAND_TYPE_NPC_SHOP,
                &[&look, &request[..24], &request],
                Some(&h),
            )
            .await?;
            assert_eq!(
                replies,
                [
                    (CommandStatus::Accepted, vec![0]),
                    (CommandStatus::Rejected, Vec::new()),
                    (
                        CommandStatus::Accepted,
                        wire::ReceiptReply::Sold {
                            units: sold.sold_units,
                            gold: sold.total_gold_units,
                        }
                        .encode()
                    ),
                ]
            );
            assert_eq!(footprint(&h).await?, after);
            eprintln!("PG_MARKER npc-shop receipt recovered sold units and payment without a shop");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if wandering_rashid {
            let occurred_at: i64 = sqlx::query_scalar("SELECT occurred_at FROM game_npc_trades")
                .fetch_one(&h.pool)
                .await?;
            assert!(
                (wall_before..=wall_after).contains(&occurred_at),
                "Rashid's trade receipt timestamp {occurred_at} is outside wall time {wall_before}..={wall_after}",
            );
        }

        if equipped {
            let before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(220).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(before, 1);
            // The two earlier exchanges used all four talk intents in this session's window.
            tokio::time::sleep(std::time::Duration::from_micros(
                oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS,
            ))
            .await;
            let sale = exchange_with_scope(
                &owner, &mut admitted, Some((7, 8)), 9, &sell_all, true,
            );
            let included = if lost_equipped_ack {
                let (outcome, lost_ack) =
                    crate::durability::npc_trade::with_lost_npc_trade_ack(sale).await;
                assert!(lost_ack, "the real SELL_ALL write reached PostgreSQL COMMIT");
                let error = outcome.err().ok_or("SELL_ALL must leave its ordinal unanswered")?;
                assert!(error.to_string().contains("early eof"), "{error}");
                owner.root.await_ready().await?;
                let reference = crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(9).map_err(debug)?,
                );
                let (recovered, payload) = super::item_mutation_receipt::recover(&owner, admitted, reference).await?;
                admitted = recovered;
                decode_npc_shop_result(&payload).map_err(debug)?
            } else if busy_after_sale {
                use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, npc_trade_command::EQUIPMENT_SALE_RECEIPT};
                use tokio::sync::Notify;
                let barrier = Arc::new((Notify::new(), Notify::new()));
                let sale = EQUIPMENT_SALE_RECEIPT.scope(Arc::clone(&barrier), sale);
                let contention = async {
                    barrier.0.notified().await;
                    let held = h.root.issue_ready_semantic_pass().await?;
                    barrier.1.notify_one();
                    tokio::time::sleep(COMMAND_HOLDER_WINDOW).await;
                    held.run(|_, _| Box::pin(async { Ok(()) })).await
                };
                let (sale, contention) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    tokio::join!(sale, contention)
                }).await?;
                contention?;
                let (status, included) = sale?;
                assert_eq!(status, CommandStatus::Accepted);
                included
            } else {
                let (status, included) = sale.await?;
                assert_eq!(status, CommandStatus::Accepted);
                included
            };
            assert_eq!((included.disposition, included.sold_units, included.total_gold_units),
                (NpcIntentDisposition::Ok, 3, 12));
            let after: (i64, i64) = sqlx::query_as("SELECT i.quantity,s.revision::bigint
                FROM game_item_instances i CROSS JOIN game_character_equipment_state s
                WHERE i.item_instance_id=encode($1,'hex')::uuid AND s.character_id=encode($2,'hex')::uuid
                AND NOT EXISTS (SELECT 1 FROM game_character_equipment_slots e WHERE e.item_instance_id=i.item_instance_id)")
                .bind(id(220).as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(after, (0, 2));
            let (status, replayed) = exchange_with_scope(&owner, &mut admitted, None, 9, &sell_all, true).await?;
            assert_eq!(status, CommandStatus::DuplicateReplay);
            assert_eq!(replayed, included);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            return Ok(());
        }
        // The resend of command 6 replays the retained result; the durable receipt answers the
        // same command again with its first outcome and writes nothing.
        let (status, replayed) = exchange(&owner, &mut admitted, None, 6, &sell_all).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(replayed, sold);
        let again = owner
            .npc_shop(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 6,
                    item_fence: Some(fence),
                },
                sell_all,
            )
            .await;
        assert!(matches!(again, NpcShopStep::Sold { units: 8, gold } if gold == total_gold));
        assert_eq!(footprint(&h).await?, after);

        // A new sell-all finds no meat: refused, nothing written.
        let (status, nothing) = exchange(&owner, &mut admitted, Some((7, 8)), 9, &sell_all).await?;
        assert_ne!(nothing.disposition, NpcIntentDisposition::Ok, "{status:?}");
        assert_eq!(footprint(&h).await?, after);

        if wandering_rashid {
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // A visible Rashid outside today's server-owned Canary destination cannot trade. This
        // traverses the production command decoder and dispatcher, rather than calling the
        // schedule predicate directly, and leaves durable state untouched.
        let placed_rashid = owner.runtime.lock().await.visible_entities().npcs[1];
        let rashid_intent = NpcShopIntent {
            npc_actor: EntityRef {
                identity: placed_rashid.actor.placement_identity(),
                generation: placed_rashid.generation,
            },
            catalogue_revision: revision,
            offer_index: 0,
            side: NpcTradeSide::Sell,
            action: NpcShopAction::SellAll,
            expected_unit_price: 4,
        };
        let (_, unavailable) =
            exchange(&owner, &mut admitted, Some((10, 11)), 12, &rashid_intent).await?;
        assert_ne!(unavailable.disposition, NpcIntentDisposition::Ok);
        assert_eq!(footprint(&h).await?, after);
        if matches!(case, ShopScenario::Sell) {
            let mut receipt = vec![0];
            receipt.extend(session.as_bytes());
            receipt.extend(6_u64.to_be_bytes());
            assert_eq!(
                super::server_modal_bed::receipt_exchange(
                    &owner,
                    admitted,
                    COMMAND_TYPE_NPC_SHOP,
                    &[&receipt],
                    None,
                )
                .await?,
                [(CommandStatus::Rejected, vec![8, 6])],
                "without 745, the original NPC_SHOP rejected payload is byte-for-byte unchanged"
            );
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[derive(Clone, Copy)]
enum Delivery {
    Direct,
    Packed,
    PackedReplay,
    PackedCommitTimeout,
    PackedMaximum,
    PackedMaximumLostAck,
    PackedHolderBusy,
    /// Send this exact offer slot and gold price instead of the UI quote.
    StaleQuote { offer_index: u32, unit_price: u32 },
}

async fn bulk_exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    first: u64,
    side: NpcTradeSide,
    (quantity, delivery): (u32, Delivery),
    expected: NpcIntentDisposition,
) -> TestResult<(
    oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
    Option<oteryn_protocol_oteryn::item_view::CharacterInventory>,
)> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let before = *admitted;
    let packed_quotes = before.continuity.selected_capabilities
        .contains(oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let serve = serve_admitted(&mut server, before, owner, IDLE_LIVENESS);
        let ended = if matches!(delivery, Delivery::PackedMaximumLostAck) {
            let (ended, stalled) = crate::durability::npc_trade::with_stalled_trade_commit(
                crate::gameplay_transport::npc_trade_command::FAIL_PACKED_RECONCILIATION.scope((), serve),
            ).await;
            assert!(stalled, "the database must commit before the acknowledgement is withheld");
            ended
        } else if matches!(delivery, Delivery::PackedCommitTimeout) {
            let (ended, stalled) = crate::durability::npc_trade::with_stalled_trade_commit(serve).await;
            assert!(stalled, "the packed trade must reach PostgreSQL COMMIT");
            ended
        } else {
            serve.await
        };
        drop(server);
        ended
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut shown = None;
        for (command_id, text) in [(first, "hi"), (first + 1, "trade")] {
            if text == "trade" {
                shown = None;
            }
            let payload = wire::encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            write_frame(
                &mut client,
                &encode_client_command(
                    before.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                        payload: &payload,
                    },
                )
                .map_err(debug)?,
            )
            .await?;
            let mut result = false;
            while !result || text == "trade" && shown.is_none() {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(reply.command_id, command_id);
                    assert_eq!(
                        wire::decode_npc_intent_result(reply.payload).map_err(debug)?,
                        NpcIntentDisposition::Ok
                    );
                    result = true;
                } else if envelope.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if delta.domain_id == wire::STATE_DOMAIN_NPC_TRADE_WINDOW {
                        shown = Some(
                            wire::decode_npc_trade_window_selected(delta.payload, true, packed_quotes)
                                .map_err(debug)?,
                        );
                    }
                }
            }
        }
        let window = shown.ok_or("shop window")?;
        let packed = !matches!(delivery, Delivery::Direct | Delivery::StaleQuote { .. });
        let intent = if let Delivery::StaleQuote { offer_index, unit_price } = delivery {
            wire::NpcTradeIntent {
                npc_actor: npc,
                catalogue_revision: window.open.ok_or("shop closed")?.1,
                offer_index,
                side,
                quantity,
                expected_unit_price: unit_price,
            }
        } else {
            let (offer_index, offer) = window
                .offers
                .iter()
                .enumerate()
                .find(|(_, offer)| offer.side == side)
                .ok_or("side offer")?;
            assert!(!window.details[offer_index].name.is_empty());
            let mut shop = oteryn_dev_client::client_ui::npc_shop::LiveShop {
                selected: true,
                options_selected: before.continuity.selected_capabilities.contains(
                    oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
                ),
                ..Default::default()
            };
            oteryn_dev_client::client_ui::trade_details::apply_window(&mut shop, window.clone());
            let quote = shop
                .quotes()
                .into_iter()
                .find(|quote| quote.side == side)
                .ok_or("decoded UI quote")?;
            assert!(
                shop.quote_text(quote)
                    .contains(&window.details[offer_index].name)
            );
            assert_eq!(
                shop.maximum_amount(quote),
                window.details[offer_index].maximum_quantity
            );
            assert!(!shop.valid_amount(quote, shop.maximum_amount(quote) + 1));
            if packed && shop.options_selected {
                assert!(shop.set_options(oteryn_dev_client::client_ui::npc_shop::ShopOptions {
                    buy_in_backpacks: true,
                    ..Default::default()
                }));
            }
            if matches!(delivery, Delivery::PackedReplay) {
                assert_eq!(shop.maximum_amount(quote), 40);
                let total = shop.total(quote, quantity);
                assert!(total.starts_with("25 items; 65 gold"));
                assert!(total.contains("40 gold"));
            }
            let quantity = if matches!(delivery, Delivery::PackedMaximum | Delivery::PackedMaximumLostAck) {
                shop.maximum_amount(quote)
            } else {
                quantity
            };
            let intent = shop.trade(quote, quantity).ok_or("UI trade within authoritative bound")?;
            assert_eq!(intent.expected_unit_price, offer.unit_price);
            intent
        };
        let payload = wire::encode_npc_trade_intent_for(&intent, packed).map_err(debug)?;
        let busy_holder = if matches!(delivery, Delivery::PackedHolderBusy) {
            match owner.root.checkout_semantic_pass().checkout_outcome() {
                crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
                _ => return Err("could not hold the PostgreSQL pass before packed trade".into()),
            }
        } else {
            None
        };
        write_frame(
            &mut client,
            &encode_client_command(
                before.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: first + 2,
                    command_type: wire::COMMAND_TYPE_NPC_TRADE_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?,
        )
        .await?;
        if matches!(delivery, Delivery::PackedMaximumLostAck) {
            while let Ok(frame) = read_frame(&mut client).await {
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                assert_ne!(envelope.message_type(), MessageType::CommandResult);
            }
            return Ok((window, None, payload));
        }
        let mut result = false;
        let mut inventory = None;
        while !result || (expected == NpcIntentDisposition::Ok && inventory.is_none()) {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, first + 2);
                assert_eq!(
                    wire::decode_npc_intent_result(reply.payload).map_err(debug)?,
                    expected
                );
                if expected == NpcIntentDisposition::Rejected {
                    assert_eq!(reply.payload, &[0x08, 0x06]);
                } else if expected == NpcIntentDisposition::RateLimited {
                    assert_eq!(reply.status, CommandStatus::Rejected);
                }
                result = true;
            } else if envelope.message_type() == MessageType::StateDelta {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(debug)?;
                if delta.domain_id == 9 {
                    inventory = Some(
                        oteryn_protocol_oteryn::item_view::decode_character_inventory(
                            delta.payload,
                        )
                        .map_err(debug)?,
                    );
                }
            }
        }
        drop(busy_holder);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((window, inventory, payload))
    };
    let (ended, result) = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        fixture::join_two(serving, driving),
    )
    .await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = ended
    {
        *admitted = current;
    }
    let (window, inventory, payload) = result?;
    if matches!(delivery, Delivery::PackedMaximumLostAck) {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::connection::ControlLossResult;

        let reference = CommandRef::new(admitted.game_session_id, CommandId::new(first + 2).map_err(debug)?);
        super::maintain_ready(owner.root).await?;
        assert_eq!(
            owner.lose_control_for_cause(*admitted, std::time::Duration::ZERO, None).await,
            ControlLossResult::Recorded,
        );
        let (replacement, reply) = super::item_mutation_receipt::resume_replay_command(
            owner, *admitted, reference, wire::COMMAND_TYPE_NPC_TRADE_INTENT, &payload,
            admitted.continuity.server_sequence,
        ).await?;
        assert_eq!(wire::decode_npc_intent_result(&reply).map_err(debug)?, NpcIntentDisposition::Ok);
        *admitted = replacement;
    }
    if matches!(delivery, Delivery::PackedReplay) {
        owner.states.npc_conversations.forget(admitted.game_session_id);
        // The live loop already terminalized this ordinal. Recheck it at the
        // receipt owner so the replay proves that it works without an open shop.
        let actor = admitted.runtime_actor.ok_or("packed replay needs the admitted actor")?;
        let (intent, packed) = wire::decode_npc_trade_intent_for(&payload, true).map_err(debug)?;
        assert!(packed);
        let outcome = owner
            .npc_trade_with_delivery(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: first + 2,
                    item_fence: admitted.item_fence,
                },
                intent,
                packed,
            )
            .await;
        assert!(matches!(
            outcome,
            crate::gameplay_transport::npc_trade_command::NpcTradeStep::Traded
        ));
    }
    Ok((window, inventory))
}


async fn relog_with_totals(
    h: &Harness,
    admitted: AdmittedSession,
    expected: &serde_json::Value,
) -> TestResult {
    antidup::unchanged_after(&h.pool, expected, async {
        antidup::relogin(h, admitted).await?;
        Ok(())
    }).await
}
