//! A world change has no personal quest log. Completion is the funded sailing window.
use super::fixture::{Harness, debug, id, run};
use super::npc_paid_travel_fixtures::{dispatch_talk, line, talk, travel_world};
use super::world_contribution_fixtures::{junkar_route, save};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, WorldId};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks, world_contributions::ship_coal,
};
use oteryn_gameplay_world_change::owner::contribution_bindings;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::{Duration, Instant};

#[test]
fn steamship_world_change_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "steamship_world_change",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED steamship_world_change duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "steamship_world_change", true, false)
            .await?;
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

        let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
        let callback = reward_callbacks::load_for(loaded.catalogue())?
            .into_iter()
            .find(|row| ship_coal(row).is_some())
            .ok_or("Steamship donation")?;
        assert!(callback.repeatable && !callback.completes);
        let (change, binding) = contribution_bindings()
            .iter()
            .find(|(_, b)| b.npc == callback.npc)
            .ok_or("Junkar binding")?;
        let route = junkar_route("kazordoon")?;
        let arrival = &route.route.destination;
        let bundle = travel_world(
            world,
            &[(
                arrival.x.try_into()?,
                arrival.y.try_into()?,
                -i8::try_from(arrival.floor)?,
            )],
        )?;
        let cells = bundle
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let start = bundle.start();
        let deps = Dependencies::with_content_and_capacity(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                (start.x.into(), start.y.into(), -i16::from(start.floor)),
            ),
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            2,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.reset_epoch = 1;
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;

        owner.quest_catalogue = Some(std::sync::Arc::new(loaded.catalogue().clone()));
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        // Place the real dialogue beside the fixture actor. Arrival uses the catalogue tile.
        let [npc] =
            super::classic_quests_fixtures::install(&owner, &deps.admitted, [&binding.npc]).await?;
        let native = active.native_gameplay().ok_or("native content")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(world.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
            .bind(native.source_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(bundle.frame_binding_digest(world).as_slice()).execute(&h.pool).await?;

        save(&h, world, 1).await?;
        let goal = i64::from(binding.goal.get());
        let half = goal / 2;
        let fare = i64::try_from(route.route.price)?;
        let platinum = "oteryn:item.tibia.i3035";
        // Prepare externally obtained coal (one spare) and two fares. Newest stack first.
        super::item_look_fixtures::seed_main_backpack(
            &h,
            &[
                (&binding.item, 2),
                (&binding.item, goal - half - 1),
                (&binding.item, half),
                (platinum, 2 * fare / 100),
            ],
        )
        .await?;
        owner
            .refresh_quest_session(deps.admitted.game_session_id, true)
            .await;
        assert!(!h.root.world_change_active(world, change).await?);
        let greeting = talk(&owner, &deps, npc, 1, "hi").await?;
        let speaker = owner
            .states
            .chat
            .speaker_name(deps.admitted.game_session_id)
            .ok_or("admitted speaker")?;
        assert_eq!(line(&greeting), format!("Hi there, {speaker}!"));
        assert!(line(&talk(&owner, &deps, npc, 2, "passage").await?).contains("Kazordoon"));
        assert!(line(&talk(&owner, &deps, npc, 3, "kazordoon").await?).contains("don't sail"));

        for (command, remaining) in [(4, goal + 1 - half), (5, 2)] {
            owner.clock_origin -= Duration::from_secs(1);
            let result = talk(&owner, &deps, npc, command, &binding.keyword).await?;
            assert!(result.inventory_changed, "{}", line(&result));
            assert_eq!(quantity(&h, &binding.item).await?, remaining);
        }
        save(&h, world, 2).await?;
        owner.reset_epoch = 2;
        assert!(!h.root.world_change_active(world, change).await?);
        owner.clock_origin -= Duration::from_secs(1);
        let offer = talk(&owner, &deps, npc, 6, "donate coal").await?;
        assert!(
            line(&offer).contains("donate some for my cause?"),
            "{}",
            line(&offer)
        );
        assert_eq!(quantity(&h, &binding.item).await?, 2);
        let confirmed = talk(&owner, &deps, npc, 7, "yes").await?;
        assert!(confirmed.inventory_changed, "{}", line(&confirmed));
        assert_eq!(quantity(&h, &binding.item).await?, 1);
        assert!(
            !talk(&owner, &deps, npc, 8, &binding.keyword)
                .await?
                .inventory_changed
        );
        assert_eq!(quantity(&h, &binding.item).await?, 1);
        let tallies: Vec<String> = sqlx::query_scalar("SELECT tally::text FROM game_world_change_tallies WHERE world_id=encode($1,'hex')::uuid AND resource=$2 ORDER BY reset_epoch")
            .bind(world.as_bytes().as_slice()).bind(binding.resource.key()).fetch_all(&h.pool).await?;
        assert_eq!(tallies, [(goal - 1).to_string(), 1.to_string()]);
        assert!(line(&talk(&owner, &deps, npc, 9, "kazordoon").await?).contains("don't sail"));

        save(&h, world, 3).await?;
        owner.reset_epoch = 3;
        owner.clock_origin -= Duration::from_secs(1);
        assert!(h.root.world_change_active(world, change).await?);
        assert!(line(&talk(&owner, &deps, npc, 10, "robson's isle").await?).contains("don't sail"));
        assert!(
            line(&talk(&owner, &deps, npc, 11, "kazordoon").await?)
                .contains(&format!("{fare} gold"))
        );
        let sailed = talk(&owner, &deps, npc, 12, "yes").await?;
        assert!(sailed.inventory_changed, "{}", line(&sailed));
        let at = deps
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        assert_eq!(
            (at.x, at.y, at.floor),
            (arrival.x, arrival.y, arrival.floor)
        );

        // A second confirmation from the destination cannot buy another trip.
        owner.clock_origin -= Duration::from_secs(1);
        let again = dispatch_talk(&owner, &deps, npc, 13, "yes").await?;
        assert_eq!(again.disposition, NpcIntentDisposition::NotInRange);
        assert!(!again.inventory_changed);
        let fares: Vec<i64> = sqlx::query_scalar(
            "SELECT fare_gold_units FROM game_newhaven_travel_receipts WHERE arrived_at IS NOT NULL",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(fares, [fare]);
        assert_eq!(quantity(&h, platinum).await? * 100, fare);
        // Current server policy is seven saves. Fandom lists only one saved day.
        for epoch in 4..=10 {
            save(&h, world, epoch).await?;
            assert_eq!(h.root.world_change_active(world, change).await?, epoch < 10);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1").bind(key).fetch_one(&h.pool).await?)
}
