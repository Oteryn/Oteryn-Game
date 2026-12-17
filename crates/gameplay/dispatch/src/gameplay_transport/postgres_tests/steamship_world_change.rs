//! Coal custody, next-save activation and the paid sailing through live NPC dispatch.
use super::fixture::{Harness, debug, id, run};
use super::npc_paid_travel_fixtures::{line, talk, travel_world};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_world_change::owner::contribution_for_npc;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

const JUNKAR: &str = "oteryn:npc.junkar_thais";

#[test]
fn steamship_coal_debit_replay_next_save_and_paid_arrival_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Steamship PostgreSQL thread")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "steamship_world_change", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        ).map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let book = Arc::new(NpcTalkBook::from_model(&model));
        let entry = book.get(JUNKAR).ok_or("Junkar talk entry")?;
        let route = entry.travel_routes.iter().find(|route| route.route.key == "kazordoon")
            .ok_or("Kazordoon route")?;
        let arrival = &route.route.destination;
        let bundle = travel_world(world, &[(arrival.x.try_into()?, arrival.y.try_into()?, -i8::try_from(arrival.floor)?)])?;
        let cells = bundle.movement_cells(pin.qualified_room().movement_cells()).map_err(debug)?;
        let start = bundle.start();
        let deps = Dependencies::with_content_and_capacity(
            ChannelContentPin::from_activation(
                world, pin.activation_sequence(), pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(), bundle.frame_binding_digest(world),
                bundle.map_revision_digest(), (start.x.into(), start.y.into(), -i16::from(start.floor)),
            ),
            pin.qualified_room().clone(), crate::spell::cast::v1_spell_book().map_err(debug)?, 2,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.reset_epoch = 1;
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        let session = deps.admitted.game_session_id;
        owner.states.chat.install_npc_talk(Arc::clone(&book));
        owner.states.chat.admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
            let at = runtime.read_actor_position(deps.actor).map_err(debug)?.position();
            let placements = runtime.place_npcs(
                &NpcPlacementTable { npcs: vec![NpcPlacements {
                    key: JUNKAR.into(),
                    placements: vec![NpcPlacement {
                        x: (at.x + 1).try_into()?, y: at.y.try_into()?, floor: -i8::try_from(at.floor)?,
                        direction: MovementFacing::South,
                    }],
                }]}, |_| true, true,
            ).map_err(debug)?;
            let actor = placements.actors.first().ok_or("Junkar actor")?;
            EntityRef { identity: actor.placement_identity(), generation: actor.actor_local_generation() }
        };

        // The coal debit is an item action: it proves the Channel's recorded
        // active Content, as the other consume-transform fixtures record it,
        // before the reset history pins that Content.
        let native = active.native_gameplay().ok_or("native content")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
            .bind(native.source_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(bundle.frame_binding_digest(world).as_slice()).execute(&h.pool).await?;

        // Seed the committed epoch predecessor. Every debit and sailing below uses
        // the runtime role and the normal database guards.
        for epoch in 1_i64..=9 {
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'steamship-fixture-map',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,TIMESTAMPTZ '2030-02-20 06:00 Europe/Berlin'+$2*interval '1 day','2030-02')")
                .bind(world.as_bytes().as_slice()).bind(epoch).bind(pin.identity().server_artifact_digest().as_slice())
                .execute(&h.pool).await?;
        }
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
            .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
        let binding = contribution_for_npc(JUNKAR).ok_or("Steamship contribution binding")?;
        let goal = i64::from(binding.goal.get());
        // The backpack lists its newest stack first: two half-goal stacks fund
        // the ship and the single coal stays carried when Junkar is full.
        super::item_look_fixtures::seed_main_backpack(
            &h, &[(binding.item.as_str(), 1), (binding.item.as_str(), goal / 2), (binding.item.as_str(), goal / 2),
                ("oteryn:item.tibia.i3035", i64::try_from(route.route.price / 100)?)],
        ).await?;
        talk(&owner, &deps, npc, 1, "hi").await?;
        assert!(line(&talk(&owner, &deps, npc, 2, "kazordoon").await?).contains("don't sail"));
        for command in [3, 4, 5] {
            owner.clock_origin -= std::time::Duration::from_secs(1);
            let result = talk(&owner, &deps, npc, command, &binding.keyword).await?;
            assert_eq!(result.inventory_changed, command != 5, "{}", line(&result));
        }
        assert!(talk(&owner, &deps, npc, 4, &binding.keyword).await?.inventory_changed);
        let (tally, coal, receipts): (String, i64, i64) = sqlx::query_as(
            "SELECT (SELECT tally::text FROM game_world_change_tallies WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 AND resource='coal'), (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$2), (SELECT count(*) FROM game_world_change_contributions WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 AND resource='coal')",
        ).bind(world.as_bytes().as_slice()).bind(&binding.item).fetch_one(&h.pool).await?;
        assert_eq!((tally, coal, receipts), (goal.to_string(), 1, 2));
        assert!(line(&talk(&owner, &deps, npc, 6, "kazordoon").await?).contains("don't sail"));
        assert!(!h.root.world_change_active(world, "steamship").await?);

        advance(&h, world, 2).await?;
        owner.clock_origin -= std::time::Duration::from_secs(1);
        owner.reset_epoch = 2;
        assert!(h.root.world_change_active(world, "steamship").await?);
        assert!(line(&talk(&owner, &deps, npc, 7, "robson's isle").await?).contains("don't sail"));
        assert!(line(&talk(&owner, &deps, npc, 8, "kazordoon").await?).contains(&format!("{} gold", route.route.price)));
        let sailed = talk(&owner, &deps, npc, 9, "yes").await?;
        assert!(sailed.inventory_changed, "{}", line(&sailed));
        let at = deps.runtime.lock().await.read_actor_position(deps.actor).map_err(debug)?.position();
        assert_eq!((at.x, at.y, at.floor), (arrival.x, arrival.y, arrival.floor));
        for epoch in 3..=8 {
            advance(&h, world, epoch).await?;
            assert!(h.root.world_change_active(world, "steamship").await?);
        }
        advance(&h, world, 9).await?;
        assert!(!h.root.world_change_active(world, "steamship").await?);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn advance(h: &Harness, world: WorldId, epoch: u64) -> TestResult {
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=encode($1,'hex')::uuid")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&h.pool).await?;
    assert!(h.root.world_changes(world, epoch).await?.is_some());
    Ok(())
}
