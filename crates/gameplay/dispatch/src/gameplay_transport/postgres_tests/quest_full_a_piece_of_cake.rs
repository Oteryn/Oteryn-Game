use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, FreshAdmissionStore, TestResult, prepare_current_session};
use crate::durability::raid_runner::cake::CAKE_BAKERS;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, source_deaths};
use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use std::time::Instant;

#[test]
fn biff_reports_world_totals_but_personal_hunt_stays_locked() -> TestResult {
    const NAME: &str = "biff_reports_world_totals_but_personal_hunt_stays_locked";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "cake_biff", true, false).await?;
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Prepare a Premium session next to the Thais baker on opening day.
// No ingredients, personal tracks, world counters or claims are seeded.
async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let room = pin.qualified_room();
    let start = room.entry_start();
    let x = u16::try_from(start.x)?;
    let y = u16::try_from(start.y)?;
    let terrain = crate::map::spell_tiles::tests::movement_arena::rectangle(
        (x, y),
        (x + 2, y + 2),
        -i8::try_from(start.floor)?,
    );
    let cells = terrain
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(room, &terrain, world, &cells)?;
    let mut deps = Dependencies::with_content_and_capacity(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        ),
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        3, // The player, Biff and the live Cake Golem share this room.
    )?;
    deps.combat_room = Some(room);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    let quests = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = quests.catalogue();
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.clone()));
    owner.movement_cells = (&cells).into();
    owner.reset_epoch = 1;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let character = admitted.item_fence.ok_or("item fence")?.character_id;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[CAPABILITY_NPC_SERVICE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
    )
    .ok_or("NPC wire capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_NPC_SERVICE_V1)
    );
    let &(baker, city) = CAKE_BAKERS
        .cities
        .iter()
        .find(|(_, city)| *city == "Thais")
        .ok_or("Thais baker")?;
    let [biff] = super::classic_quests_fixtures::install(&owner, &admitted, [baker]).await?;
    // Same calendar fixture as f_w05d_baker_refusals. Production creates
    // the annual progress record when the first counter is requested.
    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        VALUES(encode($1,'hex')::uuid,1,$2,'baker-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-02-21 09:00:00+00','2026-02')")
        .bind(world.as_bytes().as_slice()).bind([7_u8;32].as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_event_epochs
        (world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
        VALUES (encode($1,'hex')::uuid,1,true,'A Piece of Cake is active.',1,ARRAY['piece_of_cake'])")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;

    let actions: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/cake-actions.json"
    ))?;
    let goal = actions["goal"].as_u64().ok_or("world goal")?;
    let mass = format!(
        "So far, 0 of the {goal} Sweet and Sugary Substances have been delivered here in {city}."
    );
    let base = format!("So far, 0 of the {goal} Cake Golems have been lured to the machines.");
    // Crystal 201189f8 biff_the_baker.lua:63-89 and Fandom A Piece of Cake/Spoiler.
    super::qc_npc_programmes_fixtures::with_wire(&owner, &mut admitted, biff, async |wire| {
        wire.greet().await?;
        wire.line("mass", &mass).await?;
        wire.line("base", &base).await?;
        wire.line(
            "substance",
            "You don't have any Sweet and Sugary Substances on you. Go defeat some Cake Golems!",
        )
        .await?;
        wire.line("mass", &mass).await
    })
    .await?;
    let progress = h
        .root
        .cake_world_progress(world, owner.reset_epoch)
        .await?
        .ok_or("opening day")?;
    assert!(progress.phase_one_active());
    assert_eq!((progress.substances, progress.golems), (0, 0));

    // Slice boundary. Biff reports World progress but has no personal s1
    // transition. Check the actual kill predicate on the durable snapshot.
    let binding: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-death-bindings/qmech-m24-a_piece_of_cake.json"
    ))?;
    let rule = source_deaths::rule(
        binding["rules"][0]["transition"]
            .as_str()
            .ok_or("kill transition")?,
    )
    .ok_or("Cake Golem binding")?;
    assert_eq!(rule.quest, binding["quest"]);
    // Place one native encounter next to the hunter, without waiting for
    // the hourly raid. Settle the lethal swing through the real reward queue.
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted).await?;
    let target = {
        let mut runtime = owner.runtime.lock().await;
        let policy = runtime.companion_policy(&rule.creature).map_err(debug)?;
        let at = crate::foundation::MovementLocalPosition {
            x: start.x + 1,
            y: start.y,
            floor: start.floor,
        };
        let target = runtime
            .admit_encounter_actor(&rule.creature, policy.maximum_health, at)
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, &rule.creature)
            .map_err(debug)?;
        target
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        &owner,
        &admitted,
        target,
        admitted.continuity.next_command_id,
        &rule.creature,
    )
    .await?;
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .find(|corpse| corpse.identity == target.corpse_identity())
        .ok_or("Cake Golem corpse")?;
    let drops: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint
         FROM game_item_corpse_container_entries e JOIN game_item_instances i USING(item_instance_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 LIMIT 2",
    ).bind(corpse.item.item_instance_id.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(drops, [(CAKE_BAKERS.item.to_owned(), 1)]);
    let state = h
        .root
        .read_character_quest_state(&authority, character)
        .await
        .map_err(debug)?;
    assert!(catalogue.transition(&rule.transition).is_some());
    let tracks = state.read_tracks(catalogue).ok_or("quest read view")?;
    for effect in &rule.effects {
        assert_eq!(tracks.get(&effect.track), Some(&0), "{}", effect.track);
    }
    assert!(!rule.active(&tracks));
    eprintln!(
        "Biff wire checked, refused empty delivery, one Golem drop {drops:?}, {} inactive",
        rule.transition
    );
    Ok(())
}
