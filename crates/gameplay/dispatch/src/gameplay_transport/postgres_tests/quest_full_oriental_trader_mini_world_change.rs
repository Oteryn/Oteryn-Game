//! The reset owner selects the ship. Yasir awards Si, Ariki! on opening his
//! shop, before the optional sale chosen by the four-stage Oteryn recipe.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{
    NpcDataCatalogue, native_gameplay::test_support::activated_with_loot_tables,
    npc_catalogue_preproduction_limits,
};
use crate::durability::world_event::changes;
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::npc_trade_command::NpcTradeStep;
use oteryn_protocol_oteryn::npc_service::{
    NpcIntentDisposition, NpcTalkIntent, NpcTradeIntent, NpcTradeSide,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use serde_json::Value;
use std::{sync::Arc, time::Instant};

const QUEST: &str = "oteryn:quest.oriental_trader_mini_world_change";
const AWARD: &str = "oteryn:achievement/si_ariki";

#[test]
fn yasir_ship_to_staff_sale() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        QUEST,
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn awards(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
        (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1),
        (SELECT count(*) FROM game_account_achievement_grant_requests WHERE achievement_key=$1)",
    )
    .bind(AWARD)
    .fetch_one(&h.pool)
    .await?)
}

async fn inventory(h: &Harness, product: &str) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT
        coalesce(sum(quantity) FILTER (WHERE definition_production_key=$1),0)::bigint,
        coalesce(sum(quantity) FILTER (WHERE definition_production_key='oteryn:item.tibia.i3031'),0)::bigint,
        (SELECT count(*) FROM game_npc_trades)
        FROM game_item_instances WHERE lifecycle=1")
        .bind(product).fetch_one(&h.pool).await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content"));
        let read = |path: &str| -> TestResult<Value> {
            Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
        };
        let quests = read("quests/definitions/quests-00100-00199.json")?;
        let definition = &quests["records"]
            .as_array()
            .ok_or("quests")?
            .iter()
            .find(|r| r["definition"]["identity"]["key"] == QUEST)
            .ok_or(QUEST)?["definition"];
        let recipe = &definition["oteryn_recipe"]["payload"]["recipe"];
        let collect = &recipe["stages"][2];
        assert_eq!(collect["key"], "s3");
        let staff = &collect["target_items"][0];
        assert_eq!(staff["name"], "Broken Shamanic Staff");
        let product = staff["item"]["key"].as_str().ok_or("staff key")?;
        let quantity = collect["count"].as_i64().ok_or("staff count")?;
        let selection = read("encounters/world-changes/daily-selection.json")?;
        let yasir = selection["trader_npc"].as_str().ok_or("trader")?;
        let h = Harness::create_with_admission_seed(admin, "oriental_journey", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let epoch = (1..1000)
            .find(|e| changes::roll(world, *e, 0).is_ok_and(|d| d.oriental_trader.is_some()))
            .ok_or("trader day")?;
        super::world_journey_day::publish(&h, world, epoch).await?;
        let day = h
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("published day")?;
        let town = day.oriental_trader.ok_or("ship")?;
        let (x, y, z) = town.yasir_position();
        let layers = read("encounters/world-changes/layers.json")?;
        let ship = layers["layers"]
            .as_array()
            .ok_or("layers")?
            .iter()
            .find(|layer| layer["key"] == town.layer())
            .ok_or("ship layer")?;
        assert!(
            ship["tiles"]
                .as_array()
                .ok_or("deck")?
                .iter()
                .any(|tile| tile["position"] == serde_json::json!([x, y, z]))
        );
        // s1: travel to the selected deck, with the product bought elsewhere.
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("native content")?;
        let index = active
            .native_gameplay()
            .ok_or("gameplay")?
            .item_index()
            .ok_or("items")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (i32::from(x) - 1, i32::from(y), i16::from(z)),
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
            root,
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let book = NpcTalkBook::from_model(&model);
        let offers = book.get(yasir).ok_or("Yasir dialogue")?.offers();
        let (slot, (quote, _)) = oteryn_gameplay_npc::npc_command::projected(offers, index)
            .enumerate()
            .find(|(_, (shown, source))| {
                shown.side == NpcTradeSide::Sell && source.item.key == product
            })
            .ok_or("staff offer")?;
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
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: yasir.into(),
                            placements: vec![NpcPlacement {
                                x,
                                y,
                                floor: -z,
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
                .find(|n| runtime.npc_key(n.actor) == Some(yasir))
                .ok_or("Yasir on deck")?;
            EntityRef {
                identity: placed.actor.placement_identity(),
                generation: placed.generation,
            }
        };
        super::item_look_fixtures::seed_main_backpack(&h, &[(product, quantity)]).await?;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let command = |command_id| UseCommand {
            game_session_id: session,
            command_id,
            item_fence: Some(fence),
        };
        let board = h
            .root
            .world_board_announcements(owner.character, owner.holder, fence, epoch)
            .await
            .map_err(debug)?;
        let notice = read("encounters/world-changes/world-board.json")?;
        assert!(
            board
                .iter()
                .any(|line| notice["oriental_trader"] == line.as_ref())
        );
        let talk = |text: &str| NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        };
        let sell = NpcTradeIntent {
            npc_actor: npc,
            catalogue_revision: revision,
            offer_index: slot.try_into()?,
            side: quote.side,
            quantity: quantity.try_into()?,
            expected_unit_price: quote.unit_price,
        };
        // The same valid offer must fail before a conversation opens.
        assert!(matches!(
            owner.npc_trade(deps.actor, command(1), sell).await,
            NpcTradeStep::Refused(_)
        ));
        assert_eq!(inventory(&h, product).await?, (quantity, 0, 0));
        // s2: a greeting alone does not earn the achievement.
        let hi = owner.npc_talk(deps.actor, command(2), talk("hi")).await;
        assert_eq!(hi.disposition, NpcIntentDisposition::Ok);
        let greeting = hi.conversation.ok_or("greeting")?;
        assert_eq!(greeting.open.map(|v| v.0), Some(npc));
        assert_eq!(greeting.lines, ["Greetings, Fixture Hero."]);
        assert_eq!(awards(&h).await?, (0, 0));
        let open = owner.npc_talk(deps.actor, command(3), talk("ariki")).await;
        assert_eq!(open.disposition, NpcIntentDisposition::Ok);
        let window = open.window.ok_or("trade window")?;
        assert_eq!(window.open, Some((npc, revision)));
        assert_eq!(window.offers.get(slot), Some(&quote));
        assert_eq!(awards(&h).await?, (1, 1));
        let source: String = sqlx::query_scalar(
            "SELECT source_kind FROM game_account_achievements WHERE achievement_key=$1",
        )
        .bind(AWARD)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(source, "oteryn:npc-trade-open");
        // s3/s4: the prepared staff is still carried, then sold exactly once.
        assert_eq!(inventory(&h, product).await?, (quantity, 0, 0));
        assert!(matches!(
            owner.npc_trade(deps.actor, command(4), sell).await,
            NpcTradeStep::Traded
        ));
        let paid = quantity * i64::from(quote.unit_price);
        assert_eq!(inventory(&h, product).await?, (0, paid, 1));
        let reopen = owner.npc_talk(deps.actor, command(5), talk("trade")).await;
        assert_eq!(reopen.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            reopen.window.ok_or("reopened shop")?.open,
            Some((npc, revision))
        );
        assert!(matches!(
            owner.npc_trade(deps.actor, command(6), sell).await,
            NpcTradeStep::Refused(_)
        ));
        assert_eq!(inventory(&h, product).await?, (0, paid, 1));
        assert_eq!(awards(&h).await?, (1, 1));
        // The script-only world change currently has no native quest-state binding.
        let completed:bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)").bind(QUEST).fetch_one(&h.pool).await?;
        eprintln!(
            "{QUEST} ship={} gold={paid} Si, Ariki! grants=1 quest_state_completed={completed}",
            town.layer()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
