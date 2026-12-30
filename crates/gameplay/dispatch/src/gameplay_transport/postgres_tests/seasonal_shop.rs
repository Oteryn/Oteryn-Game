use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::seed_main_backpack;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::npc_trade_command::NpcTradeStep;
use oteryn_protocol_oteryn::npc_service::{
    NpcConversationState, NpcIntentDisposition, NpcTalkIntent, NpcTradeIntent, NpcTradeSide,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

const MERCHANT: &str = "oteryn:npc.maria";
const EGG: &str = "oteryn:item.tibia.i6541";

#[test]
fn seasonal_shop_gates_egg_purchase() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("seasonal-shop", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "seasonal_shop", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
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
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;

        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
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
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: MERCHANT.into(),
                            placements: vec![NpcPlacement {
                                floor: -i8::try_from(spot.floor)?,
                                x: u16::try_from(spot.x + 1)?,
                                y: u16::try_from(spot.y)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let entities = runtime.visible_entities();
            let placed = entities
                .npcs
                .iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some(MERCHANT))
                .ok_or("Maria was not placed")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        seed_main_backpack(&h, &[("oteryn:item.tibia.i3035", 4)]).await?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        let fence = item_fence_of(current).ok_or("item fence")?;
        let command = |command_id| UseCommand {
            game_session_id: session,
            command_id,
            item_fence: Some(fence),
        };
        let talk = |command_id, text: &str| {
            owner.npc_talk(
                deps.actor,
                command(command_id),
                NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            )
        };
        let greeting = talk(1, "hi").await;
        assert_eq!(greeting.disposition, NpcIntentDisposition::Ok, "Maria: hi");
        let conversation = greeting.conversation.ok_or("Maria did not greet")?;
        assert_eq!(conversation.open, Some((npc, NpcConversationState::Open)));
        let trade = talk(2, "trade").await;
        assert_eq!(trade.disposition, NpcIntentDisposition::Ok, "Maria: trade");
        let window = trade.window.ok_or("Maria did not show a trade window")?;
        let (seller, _) = window.open.ok_or("Maria's window is closed")?;
        assert_eq!(seller, npc);
        let item_ref = active
            .native_gameplay()
            .and_then(|native| native.item_index())
            .and_then(|index| index.definition_ref("Item", EGG, "definition-r1"))
            .ok_or("egg definition")?;
        assert!(
            !window
                .offers
                .iter()
                .any(|offer| offer.side == NpcTradeSide::Buy
                    && offer.item_definition_ref == item_ref.get())
        );
        deps.runtime
            .lock()
            .await
            .install_seasonal_events(&[oteryn_gameplay_world_change::seasonal::SPRING.into()]);
        let window = talk(3, "trade").await.window.ok_or("seasonal quote")?;
        let (_, catalogue_revision) = window.open.ok_or("seasonal window")?;
        let (offer_index, offer) = window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.side == NpcTradeSide::Buy && offer.item_definition_ref == item_ref.get()
            })
            .ok_or("seasonal offer missing")?;

        assert_eq!(offer.unit_price, 2);
        let offer_index = u32::try_from(offer_index)?;
        let purchase = |id| {
            owner.npc_trade(
                deps.actor,
                command(id),
                NpcTradeIntent {
                    npc_actor: npc,
                    catalogue_revision,
                    offer_index,
                    side: offer.side,
                    quantity: 1,
                    expected_unit_price: offer.unit_price,
                },
            )
        };
        assert!(matches!(purchase(4).await, NpcTradeStep::Refused(_)));
        let pin = owner.runtime.lock().await.content_pin().clone();
        let (month, day) = (4u8, 16u8);
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,$6,$3,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,make_timestamptz(2026,$7,$8,10,0,0,'Europe/Berlin'),to_char(make_date(2026,$7,$8),'YYYY-MM'))")
        .bind(world.as_bytes().as_slice())
        .bind([1u8;32].as_slice())
        .bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice())
        .bind("seasonal-shop")
        .bind(i32::from(month)).bind(i32::from(day))
        .execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement) VALUES(encode($1,'hex')::uuid,1,false,'')")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
        for event in
            oteryn_gameplay_world_change::seasonal::at_save(world.as_bytes(), 1, 2026, month, day)
        {
            sqlx::query("INSERT INTO game_world_seasonal_occurrences(world_id,reset_epoch,event_key,occurrence_id) VALUES(encode($1,'hex')::uuid,1,$2,$3)")
            .bind(world.as_bytes().as_slice()).bind(event.key).bind(event.id.as_slice())
            .execute(&h.pool).await?;
        }
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
            .bind(world.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        assert!(matches!(purchase(5).await, NpcTradeStep::Traded));
        assert!(matches!(purchase(5).await, NpcTradeStep::Traded));
        let quantity: i64 = sqlx::query_scalar(
            "SELECT quantity::bigint FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.parent_item_instance_id = encode($1,'hex')::uuid
             AND i.definition_production_key = $2 AND i.lifecycle = 1 LIMIT 1",
        )
        .bind(id(70).as_slice())
        .bind(EGG)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(quantity, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
