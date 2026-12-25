//! A paid NPC purchase, USE of the newly issued Watch handle, and terminal logout.
use std::cell::Cell;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use super::autowalk_fixtures::{read, send};
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, join_two};
use super::item_look_fixtures::seed_main_backpack;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::watch_use_fixtures::use_watch_then_logout;
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::content::{
    NpcDataCatalogue, ProjectV2DefinitionRef, ProjectV2Family, ProjectV2ServiceOffer,
    ProjectV2ServiceOfferDirection, npc_catalogue_preproduction_limits,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, GameSessionState, MessageType, MovementFacing, NpcPlacement,
    NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::composed_admission::HolderCheckoutProbe;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_ref_admission::USE_INVENTORY_CHECKOUT_PROBE;
use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
use crate::gameplay_transport::npc_trade_command::TRADE_BACKPACK_CHECKOUT_PROBE;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1;
use oteryn_protocol_oteryn::npc_service::{self as wire, NpcIntentDisposition, NpcTradeSide};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    CommandStatus, decode_command_result, decode_state_delta, decode_wire_envelope,
};
use tokio::io::DuplexStream;

const TRADER: &str = "oteryn:npc.alice";
const WATCH: &str = "oteryn:item.tibia.i2906";
const GOLD: &str = "oteryn:item.tibia.i3031";

#[test]
fn npc_shop_buy_watch_use_and_one_logout_postgres() -> TestResult {
    scenario_thread::run_async(async |admin| {
        super::reset();
        let harness =
            Harness::create_with_admission_seed(admin, "npc_shop_watch", true, false).await?;
        let result = exercise(&harness).await;
        harness.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_EXECUTED npc_shop_buy_watch_use_and_one_logout_postgres");
        Ok(())
    })
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    // The logout training write needs the Character root's content revision.
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    super::tutorial_vitals_fixture::publish_native_activation(harness, &pin).await?;
    let active = controller.active().ok_or("NPC content activation")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (2, 0, 7),
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        2,
    )?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    deps.initialize(&owner).await;
    seed_main_backpack(harness, &[(GOLD, 100)]).await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)
         VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&harness.pool)
    .await?;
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
            key: WATCH.into(),
            revision: "definition-r1".into(),
        },
        direction: ProjectV2ServiceOfferDirection::SellToPlayer,
        unit_price: 4,
        currency: None,
        count: None,
        sub_type: None,
        parity_pending: false,
    };
    let book = NpcTalkBook::from_model(&model).with(
        TRADER,
        NpcTalkEntry::new("Alice", Some("Alice trades.")).with_offers(vec![offer]),
    );
    owner.states.chat.install_npc_talk(Arc::new(book));
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let (current, _) = store.current_session_at(session).await?;
    let npc = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        let position = runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: TRADER.into(),
                        placements: vec![NpcPlacement {
                            floor: -i8::try_from(position.floor)?,
                            x: u16::try_from(position.x + 1)?,
                            y: u16::try_from(position.y)?,
                            direction: MovementFacing::South,
                        }],
                    }],
                },
                |_| true,
                true,
            )
            .map_err(debug)?;
        let placed = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|npc| runtime.npc_key(npc.actor) == Some(TRADER))
            .ok_or("shop actor absent")?;
        EntityRef {
            identity: placed.actor.placement_identity(),
            generation: placed.generation,
        }
    };
    track(&owner, &deps)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            4,
            6,
            15,
            CAPABILITY_LOGOUT_V1,
            wire::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_V1,
            wire::CAPABILITY_TRADE_DETAILS_V1,
        ],
    )
    .ok_or("NPC trade, USE and logout capabilities")?;
    let watch = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", WATCH, "definition-r1"))
        .ok_or("Watch definition")?;

    let trade_probe = Arc::new(HolderCheckoutProbe::default());
    let use_probe = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        let command = admitted.continuity.next_command_id;
        let handle = buy_watch(harness, &mut client, command, npc, watch, &trade_probe).await?;
        use_watch_then_logout(harness, &mut client, command + 3, handle, &use_probe).await
    };
    let serving_owner = &owner;
    let serving = TRADE_BACKPACK_CHECKOUT_PROBE.scope(
        Cell::new(Some(Arc::clone(&trade_probe))),
        USE_INVENTORY_CHECKOUT_PROBE.scope(Cell::new(Some(Arc::clone(&use_probe))), async move {
            serve_admitted(&mut server, admitted, serving_owner, IDLE_LIVENESS).await
        }),
    );
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(30), join_two(serving, drive)).await?;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    assert_eq!(
        store.current_session(session).await?.session_state(),
        GameSessionState::Terminal
    );
    let carried: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
    )
    .bind(id(70).as_slice())
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(carried, [(GOLD.to_owned(), 96), (WATCH.to_owned(), 1)]);
    let trades: i64 = sqlx::query_scalar("SELECT count(*) FROM game_npc_trades")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(trades, 1);
    Ok(())
}

async fn buy_watch(
    harness: &Harness,
    client: &mut DuplexStream,
    first: u64,
    npc: EntityRef,
    watch: NonZeroU32,
    trade_probe: &HolderCheckoutProbe,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    loop {
        if decode_wire_envelope(&read(client).await?)?.message_type() == MessageType::SnapshotCommit
        {
            break;
        }
    }
    let mut window = None;
    for (command, text) in [(first, "hi"), (first + 1, "trade")] {
        send(
            client,
            command,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?,
        )
        .await?;
        let mut received = false;
        while !received || (text == "trade" && window.is_none()) {
            let frame = read(client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let reply = decode_command_result(envelope.payload())?;
                    assert_eq!(reply.command_id, command);
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    assert_eq!(
                        wire::decode_npc_intent_result(reply.payload).map_err(debug)?,
                        NpcIntentDisposition::Ok
                    );
                    received = true;
                }
                MessageType::StateDelta if text == "trade" => {
                    let delta = decode_state_delta(envelope.payload())?;
                    if delta.domain_id == wire::STATE_DOMAIN_NPC_TRADE_WINDOW {
                        window = Some(
                            wire::decode_npc_trade_window_for(delta.payload, true)
                                .map_err(debug)?,
                        );
                    }
                }
                _ => {}
            }
        }
    }
    let window = window.ok_or("shop window")?;
    let (_, catalogue_revision) = window.open.ok_or("open shop quote")?;
    let (index, quote) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == NpcTradeSide::Buy && offer.item_definition_ref == watch.get()
        })
        .ok_or("Watch buy offer")?;
    assert_eq!(quote.unit_price, 4);
    let command = first + 2;
    send(
        client,
        command,
        wire::COMMAND_TYPE_NPC_TRADE_INTENT,
        &wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision,
            offer_index: u32::try_from(index)?,
            side: NpcTradeSide::Buy,
            quantity: 1,
            expected_unit_price: quote.unit_price,
        })
        .map_err(debug)?,
    )
    .await?;
    trade_probe.contend_until_waiting(&harness.root).await?;
    let mut accepted = false;
    let mut watch_handle = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, command);
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert_eq!(
                    wire::decode_npc_intent_result(reply.payload).map_err(debug)?,
                    NpcIntentDisposition::Ok
                );
                accepted = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    watch_handle = decode_character_inventory(delta.payload)
                        .map_err(debug)?
                        .entries
                        .into_iter()
                        .find(|entry| entry.item_definition_ref == watch)
                        .map(|entry| entry.handle);
                }
            }
            _ => {}
        }
        if accepted && let Some(handle) = watch_handle {
            return Ok(handle);
        }
    }
}
