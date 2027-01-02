//! Arrange NPC proximity and travel between native sites. The voting route
//! starts empty. The recipe route also tests players holding old intermediates.
use super::classic_quest_native_fixtures::{use_object, use_tool, walkable};
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::m39_bone_journey_fixtures::carried;
use super::quest_collect_owed_fixtures::{move_item, track};
use super::quest_world_callbacks_fixtures::callback;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    dark_trails,
    world_callbacks::{NativeSelector, Position, embedded_callbacks},
};

use super::l6_paradox_native_fixtures::at;
use crate::gameplay_transport::{
    connection::UseCommand,
    item_move::{LoopMoveResult, LoopTarget},
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::{
    item_view::WorldTilePosition,
    world_object::{UseIntent, UseTarget},
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial_entities::EntityRef};
use std::time::Instant;

#[test]
fn oramond_votes_and_pollen_slice() -> TestResult {
    journey(false)
}

#[test]
fn oramond_carried_recipes() -> TestResult {
    journey(true)
}

fn journey(recipes: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let case = if recipes {
        "oramond-recipes"
    } else {
        "oramond-votes"
    };
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        case,
        256 << 20,
        move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    if recipes {
                        "oramond_recipes"
                    } else {
                        "oramond_votes"
                    },
                    true,
                    false,
                )
                .await?;
                let result = scenario(&h, recipes).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {case} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

async fn scenario(h: &Harness, recipes: bool) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;

    let roots = (1..=5)
        .map(|i| callback(&format!("oramond/native-roots-{i}")))
        .collect::<TestResult<Vec<_>>>()?;
    let first = roots[0].selector.position.ok_or("first root")?;
    let start = Position {
        y: first.y + 1,
        ..first
    };
    let sites = |prefix: &str| -> TestResult<Vec<&'static NativeSelector>> {
        Ok(embedded_callbacks()?
            .iter()
            .filter(|row| row.key.starts_with(prefix))
            .filter_map(|row| row.selector.native.as_ref())
            .filter(|site| site.position.y / 256 == start.y / 256)
            .collect())
    };
    let flowers = sites("oteryn:quest-callback/dark-trails/pollen-")?;
    let repairs = sites("oteryn:quest-callback/oramond/sewer-repair-")?;

    let detector = callback("oramond/survey-detector")?;
    let area = detector.effects.survey.as_ref().ok_or("survey")?.areas[1];
    let mut min = tile(start);
    let mut max = min;
    for pos in roots
        .iter()
        .filter_map(|r| r.selector.position)
        .chain(flowers.iter().chain(&repairs).map(|site| site.position))
        .chain([area.min, area.max])
        .chain(recipes.then_some(SHALLOW_WATER))
        .chain(
            embedded_callbacks()?
                .iter()
                .filter(|row| {
                    recipes
                        && row.key.starts_with("oteryn:quest-callback/oramond/")
                        && !row.key.contains("sewer-repair")
                })
                .filter_map(|row| row.selector.native.as_ref().map(|site| site.position)),
        )
    {
        min.floor = min.floor.min(pos.floor);
        max.floor = max.floor.max(pos.floor);
        min.x = min.x.min(pos.x - 1);
        min.y = min.y.min(pos.y - 1);
        max.x = max.x.max(pos.x + 1);
        max.y = max.y.max(pos.y + 1);
    }
    let map = super::source_world_crop::compile_regions(
        min,
        max,
        tile(start),
        generation.native_gameplay().ok_or("native")?,
        |d| d.x == start.x && d.y == start.y && d.floor == start.floor,
    )?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let ingredients = [
        ("oteryn:item.tibia.i21761", 1),
        ("oteryn:item.tibia.i21816", 2),
        ("oteryn:item.tibia.i21819", 16),
        ("oteryn:item.tibia.i3455", 1),
        // Existing items from before the incomplete chains were disabled.
        ("oteryn:item.tibia.i21769", 1),
        ("oteryn:item.tibia.i21767", 1),
        ("oteryn:item.tibia.i21857", 1),
        ("oteryn:item.tibia.i21820", 1),
    ];
    super::item_look_fixtures::seed_main_backpack(h, if recipes { &ingredients } else { &[] })
        .await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("classic quest capabilities")?;
    let o = &mut owner;
    let a = &mut admitted;

    if recipes {
        let gauge = callback("oramond/indicator-gauge")?
            .selector
            .native
            .ok_or("indicator box")?;
        approach(o, a, gauge.position).await?;
        assert_eq!(
            use_object(o, a, gauge.position, gauge.ordinal).await?,
            UseDisposition::Committed
        );
        let found = instance(h, 21757).await?;
        assert_eq!(
            use_object(o, a, gauge.position, gauge.ordinal).await?,
            UseDisposition::Rejected
        );
        assert_eq!(instance(h, 21757).await?, found);
        assert_eq!(carried(h, 21757).await?, 1);
        let valve = sites("oteryn:quest-callback/oramond/copper-valve-")?
            .into_iter()
            .find(|s| approach_cell(o, s.position).is_some())
            .ok_or("copper valve")?;
        approach(o, a, valve.position).await?;
        assert_eq!(
            use_object(o, a, valve.position, valve.ordinal).await?,
            UseDisposition::Committed
        );
        let detached = instance(h, 21758).await?;
        assert_ne!(
            use_object(o, a, valve.position, valve.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(instance(h, 21758).await?, detached);
        assert_eq!(carried(h, 21758).await?, 1);
        let mushroom = sites("oteryn:quest-callback/oramond/crimson-crest-")?
            .into_iter()
            .find(|site| approach_cell(o, site.position).is_some())
            .ok_or("crimson crest")?;
        approach(o, a, mushroom.position).await?;
        assert_eq!(
            use_object(o, a, mushroom.position, mushroom.ordinal).await?,
            UseDisposition::Committed
        );
        let harvested = instance(h, 21768).await?;
        assert_ne!(
            use_object(o, a, mushroom.position, mushroom.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(instance(h, 21768).await?, harvested);
        assert_eq!(carried(h, 21768).await?, 1);
        // The removed callbacks cannot serve as the test's source of targets.
        // Use the same native apparatus, winch and loom, including a retry.
        for prefix in ["distillate-", "silk-loom-", "silk-winch-"] {
            assert!(!embedded_callbacks()?.iter().any(|row| {
                row.key
                    .strip_prefix("oteryn:quest-callback/oramond/")
                    .is_some_and(|k| k.starts_with(prefix))
            }));
        }
        for (material, quantity, floor, locations) in [
            (21768, 1, -12, [(33585, 31903, 2), (33593, 31902, 1)]),
            (21819, 16, -5, [(33608, 31972, 2), (33608, 31977, 2)]),
            (21820, 1, -5, [(33606, 31970, 2), (33606, 31972, 2)]),
        ] {
            let (pos, ordinal) = locations
                .into_iter()
                .map(|(x, y, ordinal)| (Position { x, y, floor }, ordinal))
                .find(|(pos, _)| approach_cell(o, *pos).is_some())
                .ok_or("workstation")?;
            approach(o, a, pos).await?;
            let original = instance(h, material).await?;
            if material == 21768 {
                assert_ne!(
                    use_tool(o, a, 21757, pos, ordinal, 0).await?,
                    UseDisposition::Committed
                );
                assert_eq!(instance(h, 21757).await?, found);
            } else if material == 21820 {
                assert_ne!(
                    use_tool(o, a, 21819, pos, ordinal, 0).await?,
                    UseDisposition::Committed
                );
                assert_eq!(carried(h, 21819).await?, 16);
            }
            for _ in 0..2 {
                assert_eq!(
                    use_tool(o, a, material, pos, ordinal, 0).await?,
                    UseDisposition::NothingToUse
                );
                assert_eq!(instance(h, material).await?, original);
                assert_eq!(carried(h, material.into()).await?, quantity);
            }
        }
        assert_eq!(instance(h, 21768).await?, harvested);
        assert_eq!(carried(h, 21769).await?, 1);
        assert_eq!(carried(h, 21820).await?, 1);
        assert_eq!(carried(h, 21873).await?, 0);
        // Fandom Oramond Quest/Spoiler, Feeding the Worms and Fill the Irrigation Funnels.
        let fungus = sites("oteryn:quest-callback/oramond/edible-fungus-")?
            .into_iter()
            .find(|site| approach_cell(o, site.position).is_some())
            .ok_or("fungus")?;
        let hoe = instance(h, 3455).await?;
        approach(o, a, fungus.position).await?;
        assert_ne!(
            use_object(o, a, fungus.position, fungus.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            use_tool(o, a, 3455, fungus.position, fungus.ordinal, 0).await?,
            UseDisposition::Committed
        );
        assert_ne!(
            use_tool(o, a, 3455, fungus.position, fungus.ordinal, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(instance(h, 3455).await?, hoe);
        assert_eq!(carried(h, 21837).await?, 1);
        let water = sites("oteryn:quest-callback/oramond/water-distiller-")?
            .into_iter()
            .find(|site| approach_cell(o, site.position).is_some())
            .ok_or("distiller")?;
        approach(o, a, water.position).await?;
        assert_eq!(
            use_object(o, a, water.position, water.ordinal).await?,
            UseDisposition::Committed
        );
        let distilled = instance(h, 21838).await?;
        assert_ne!(
            use_object(o, a, water.position, water.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(instance(h, 21838).await?, distilled);
        assert_eq!(carried(h, 21838).await?, 1);
        let mut picked = 0;
        for flower in sites("oteryn:quest-callback/oramond/moss-floret-")? {
            if approach_cell(o, flower.position).is_none() {
                continue;
            }
            approach(o, a, flower.position).await?;
            assert_eq!(
                use_object(o, a, flower.position, flower.ordinal).await?,
                UseDisposition::Committed
            );
            picked += 1;
            assert_ne!(
                use_object(o, a, flower.position, flower.ordinal).await?,
                UseDisposition::Committed
            );
            assert_eq!(carried(h, 21853).await?, picked);
            if picked == 3 {
                break;
            }
        }
        assert_eq!(picked, 3);
        // Fandom Oramond Quest/Spoiler, Dr. Merlay's Misery.
        relocate(o, a, start).await?;
        let [doctor, maro, alaistar, azalea, fyodor, emily, captain] = install(
            o,
            a,
            [
                "oteryn:npc.dr_merlay",
                "oteryn:npc.maro",
                "oteryn:npc.alaistar",
                "oteryn:npc.azalea",
                "oteryn:npc.fyodor",
                "oteryn:npc.emily",
                "oteryn:npc.terrence",
            ],
        )
        .await?;
        say(o, a, doctor, 220, &["hi", "help", "yes", "bye"]).await?;
        assert_eq!(carried(h, 21141).await?, 1);
        talk(o, a, alaistar, 224, "hi").await?;
        talk(o, a, alaistar, 225, "letter").await?;
        talk(o, a, alaistar, 226, "bye").await?;
        assert_eq!(carried(h, 21154).await?, 0);
        say(o, a, maro, 230, &["hi", "message", "yes", "bye"]).await?;
        say(o, a, alaistar, 240, &["hi", "letter", "yes", "bye"]).await?;
        say(o, a, azalea, 250, &["hi", "letter", "yes"]).await?;
        talk(o, a, azalea, 253, "lost").await?;
        talk(o, a, azalea, 254, "bye").await?;
        assert_eq!(carried(h, 21154).await?, 1);
        assert_eq!(carried(h, 21213).await?, 1);
        say(o, a, fyodor, 260, &["hi", "letter", "yes", "bye"]).await?;
        say(o, a, emily, 270, &["hi", "letter", "yes", "bye"]).await?;
        assert_eq!(carried(h, 21141).await?, 0);
        carried_recipes(o, a, h).await?;
        let letters = "oteryn:quest-progress/oramond/merlay/letters";
        assert_eq!(track(h, letters).await?, 6);
        say(o, a, alaistar, 309, &["hi", "lost", "lost", "bye"]).await?;
        assert_eq!(carried(h, 21154).await?, 1);
        assert_eq!(track(h, letters).await?, 6);
        let receipts: Vec<i32> = sqlx::query_scalar(
            "SELECT cardinality(track_keys) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind("oteryn:quest-npc/oramond_quest/alaistar/merlay-lost")
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(receipts, [0], "one replacement without mission progress");
        say(o, a, azalea, 313, &["hi", "lost", "lost", "bye"]).await?;
        assert_eq!(carried(h, 21213).await?, 1);
        say(o, a, doctor, 317, &["hi", "cool gloothy mixture", "bye"]).await?;
        let station = callback("oramond/particle-accelerator")?
            .selector
            .native
            .ok_or("accelerator")?;
        approach(o, a, station.position).await?;
        assert_ne!(
            use_tool(o, a, 21757, station.position, station.ordinal, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(carried(h, 21216).await?, 1);
        assert_eq!(
            use_tool(o, a, 21216, station.position, station.ordinal, 0).await?,
            UseDisposition::Committed
        );
        let pill = instance(h, 21142).await?;
        assert_eq!(carried(h, 21216).await?, 0);
        assert_ne!(
            use_tool(o, a, 21142, station.position, station.ordinal, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(instance(h, 21142).await?, pill);
        assert_eq!(carried(h, 21142).await?, 1);
        relocate(o, a, start).await?;
        say(o, a, doctor, 320, &["hi", "yes"]).await?;
        assert_eq!(carried(h, 21142).await?, 0);
        let votes = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points";
        assert_eq!(track(h, votes).await?, 1);
        talk(o, a, doctor, 322, "yes").await?;
        assert_eq!(track(h, votes).await?, 1);
        talk(o, a, doctor, 323, "bye").await?;
        return sabotage(o, a, h, start, captain).await;
    }
    let [chavis, doubleday, jacob, barnabas] = install(
        o,
        a,
        [
            "oteryn:npc.chavis",
            "oteryn:npc.doubleday",
            "oteryn:npc.jacob",
            "oteryn:npc.barnabas_dee",
        ],
    )
    .await?;
    let oramond =
        |suffix: &str| format!("oteryn:quest-progress/quest/u10_50/oramond_quest/{suffix}");
    say(o, a, chavis, 120, &["hi", "food", "bye"]).await?;
    let count = oramond("to_take_roots/count");
    for (i, root) in (1_i64..).zip(roots) {
        let native = root.selector.native.ok_or("native plant")?;
        approach(o, a, native.position).await?;
        assert_eq!(
            use_object(o, a, native.position, native.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(track(h, &count).await?, i);
        assert_eq!(carried(h, 21291).await?, i);
    }
    relocate(o, a, start).await?;
    say(o, a, chavis, 130, &["hi", "food", "yes"]).await?;
    let votes = oramond("voting_points");
    assert_eq!(track(h, &votes).await?, 1);
    assert_eq!(track(h, &count).await?, 0);
    assert_eq!(carried(h, 21291).await?, 0);
    assert_eq!(track(h, &oramond("to_take_roots/door")).await?, 1);
    // Chavis still answers, but the finished delivery neither pays nor takes again.
    talk(o, a, chavis, 133, "yes").await?;
    assert_eq!(track(h, &votes).await?, 1);

    talk(o, a, chavis, 134, "bye").await?;
    // Fandom Oramond Quest/Spoiler, Probing and Exchanging Votes with Doubleday.
    say(o, a, doubleday, 140, &["hi", "probe", "yes"]).await?;
    let mission = oramond("probing/mission");
    assert_eq!(track(h, &mission).await?, 1);
    assert_eq!(
        talk(o, a, doubleday, 143, "detector").await?,
        ["You must wait until the detector is ready again."]
    );
    talk(o, a, doubleday, 144, "bye").await?;
    assert_eq!(carried(h, 21192).await?, 1);
    assert_eq!(carried(h, 21208).await?, 1);
    survey(o, a, h).await?;
    assert_eq!(track(h, &mission).await?, 2);
    assert_eq!(carried(h, 21301).await?, 1);
    relocate(o, a, start).await?;
    say(o, a, doubleday, 160, &["hi", "probe"]).await?;
    assert_eq!(track(h, &mission).await?, 3);
    assert_eq!(carried(h, 21192).await?, 0);
    assert_eq!(carried(h, 21301).await?, 0);
    talk_expecting(
        o,
        a,
        doubleday,
        161,
        "probe",
        oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(track(h, &mission).await?, 3);
    say(o, a, doubleday, 162, &["exchange", "2", "yes"]).await?;
    assert_eq!(track(h, &votes).await?, 1);
    say(o, a, doubleday, 165, &["exchange", "1", "yes"]).await?;
    assert_eq!(track(h, &mission).await?, -1);
    assert_eq!(track(h, &votes).await?, 2);
    say(o, a, doubleday, 168, &["yes", "bye"]).await?;
    assert_eq!(track(h, &votes).await?, 2);

    // Reporting allows another probe immediately, even during replacement cooldown.
    say(o, a, doubleday, 170, &["hi", "probe", "yes", "bye"]).await?;
    let replacement = instance(h, 21208).await?;
    // This probe stands for one handed out before the plan named its fragile item.
    sqlx::raw_sql(
        "ALTER TABLE game_quest_npc_item_sources DISABLE TRIGGER game_quest_npc_item_immutable;
         UPDATE game_quest_npc_item_sources SET plan=plan-'fragile_item' WHERE plan ? 'fragile_item';
         ALTER TABLE game_quest_npc_item_sources ENABLE TRIGGER game_quest_npc_item_immutable;",
    )
    .execute(&h.pool)
    .await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let fence = a.item_fence.ok_or("fence")?;
    let wrong = drop_target(o, a).await?;
    assert_eq!(
        move_item(o, actor, fence, 174, replacement, wrong).await,
        LoopMoveResult::Committed
    );
    let retired: bool = sqlx::query_scalar(
        "SELECT lifecycle=2 AND quantity=0 FROM game_item_instances
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(replacement.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(retired);
    assert_eq!(track(h, &mission).await?, 1);
    assert_eq!(carried(h, 21301).await?, 0);
    assert_eq!(track(h, &votes).await?, 2);

    let sewer = oramond("the_ancient_sewers/mission");
    say(o, a, jacob, 180, &["hi", "mission", "yes", "bye"]).await?;
    assert_eq!(track(h, &sewer).await?, 1);
    assert_eq!(track(h, &oramond("the_ancient_sewers/door")).await?, 1);
    let bank = oramond("the_ancient_sewers/repairs");
    let mut usable = repairs
        .into_iter()
        .filter(|site| approach_cell(o, site.position).is_some())
        .collect::<Vec<_>>();
    let extra = usable.pop().ok_or("surplus repair")?;
    gather(o, a, h, usable, &sewer, 1, 20).await?;
    approach(o, a, extra.position).await?;
    assert_eq!(
        use_object(o, a, extra.position, extra.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(track(h, &sewer).await?, 21);
    assert_eq!(track(h, &bank).await?, 21);
    assert!(matches!(
        use_object(o, a, extra.position, extra.ordinal).await?,
        UseDisposition::NothingToUse | UseDisposition::Rejected
    ));
    assert_eq!(track(h, &bank).await?, 21);
    relocate(o, a, start).await?;
    say(o, a, jacob, 190, &["hi", "mission", "ok", "bye"]).await?;
    assert_eq!(track(h, &sewer).await?, 22);
    assert_eq!(track(h, &votes).await?, 3);

    assert_eq!(track(h, &bank).await?, 1);
    say(
        o,
        a,
        jacob,
        194,
        &["hi", "abandoned sewers", "mission", "yes", "bye"],
    )
    .await?;
    assert_eq!(track(h, &sewer).await?, 1);
    assert_eq!(track(h, &bank).await?, 1);
    assert_eq!(track(h, &votes).await?, 3);

    say(o, a, barnabas, 200, &["hi", "mission", "bye"]).await?;
    let powder = oramond("the_powder_of_the_stars/mission");
    assert_eq!(track(h, &powder).await?, 1);
    let pollen = format!("{}blue_pollen", dark_trails::TRACK_PREFIX);
    gather(o, a, h, flowers, &pollen, 0, 15).await?;
    for flower in embedded_callbacks()?.iter().filter(|row| {
        row.key
            .starts_with("oteryn:quest-callback/dark-trails/pollen-")
    }) {
        assert_eq!(flower.effects.reset_after_ms, Some(120_000));
    }
    assert_eq!(carried(h, 21089).await?, 15);
    relocate(o, a, start).await?;
    // The Dark Trails séance is separate from the standalone vote.
    say(o, a, barnabas, 210, &["hi", "mission", "yes"]).await?;
    assert_eq!(track(h, &votes).await?, 4);
    assert_eq!(track(h, &powder).await?, -1);
    assert_eq!(track(h, &pollen).await?, 0);
    // Fandom requires personal harvests, not possession of the item.
    assert_eq!(carried(h, 21089).await?, 15);
    talk(o, a, barnabas, 213, "yes").await?;
    assert_eq!(track(h, &votes).await?, 4);
    Ok(())
}

async fn gather(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    sites: Vec<&NativeSelector>,
    key: &str,
    initial: i64,
    required: i64,
) -> TestResult {
    let mut used = 0;
    for site in sites {
        let Some(near) = approach_cell(o, site.position) else {
            continue;
        };
        relocate(o, a, near).await?;
        assert_eq!(
            use_object(o, a, site.position, site.ordinal).await?,
            UseDisposition::Committed
        );
        used += 1;
        assert_eq!(track(h, key).await?, initial + used);
        if used == required {
            assert!(matches!(
                use_object(o, a, site.position, site.ordinal).await?,
                UseDisposition::NothingToUse | UseDisposition::Rejected
            ));
            assert_eq!(track(h, key).await?, initial + used);
            break;
        }
    }

    assert_eq!(used, required);
    Ok(())
}

async fn say(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    npc: EntityRef,
    first: u64,
    words: &[&str],
) -> TestResult {
    for (command, word) in (first..).zip(words) {
        talk(o, a, npc, command, word).await?;
    }
    Ok(())
}

async fn relocate(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    super::l6_native_signs_fixtures::relocate(
        o,
        a.runtime_actor.ok_or("actor")?,
        a.game_session_id,
        pos,
    )
    .await
}

async fn approach(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    pos: Position,
) -> TestResult {
    let near = approach_cell(o, pos).ok_or_else(|| format!("no approach to {pos:?}"))?;
    relocate(o, a, near).await
}

fn approach_cell(o: &ComposedFreshAdmission<'_, '_, '_>, pos: Position) -> Option<Position> {
    [
        Position {
            x: pos.x - 1,
            ..pos
        },
        Position {
            x: pos.x + 1,
            ..pos
        },
        Position {
            y: pos.y - 1,
            ..pos
        },
        Position {
            y: pos.y + 1,
            ..pos
        },
    ]
    .into_iter()
    .find(|&cell| walkable(o, cell))
}

async fn instance(h: &Harness, item: u16) -> TestResult<[u8; 16]> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE lifecycle=1 AND definition_production_key=$1 LIMIT 1",
    )
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?;
    bytes.try_into().map_err(|_| "item uuid".into())
}

async fn drop_target(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult<LoopTarget> {
    let pos = at(o, a).await?;
    Ok(LoopTarget::Ground(WorldTilePosition {
        x: pos.x.into(),
        y: pos.y.into(),
        floor: pos.floor.into(),
    }))
}
// content/quests/world-callbacks/oramond-survey.json:5,78. The detector
// chooses a random target. Use its actual detection radius to find a floor tile.

async fn survey(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let detector = callback("oramond/survey-detector")?;
    let tool = detector.effects.survey.as_ref().ok_or("survey")?;
    let area = tool.areas[1];

    let site = |target: Option<i64>| {
        (0..area.size())
            .map(|i| area.position(i))
            .find(|&pos| target.is_none_or(|t| tool.detects(t, pos)) && walkable(o, pos))
            .ok_or("survey floor")
    };
    relocate(o, a, site(None)?).await?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let use_item = async |source, command_id| -> TestResult<UseDisposition> {
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        let command = UseCommand {
            game_session_id: a.game_session_id,
            command_id,
            item_fence: a.item_fence,
        };
        Ok(o.use_carried_quest_item(
            actor,
            command,
            &intent,
            Some(ItemKey::Instance(source)),
            None,
            None,
            false,
        )
        .await
        .map_err(debug)?
        .ok_or("survey use")?
        .disposition)
    };
    let probe = instance(h, 21208).await?;
    assert_eq!(use_item(probe, 150).await?, UseDisposition::Rejected);
    assert_eq!(
        use_item(instance(h, 21192).await?, 151).await?,
        UseDisposition::Committed
    );
    let target = track(h, &tool.target_track).await?;
    assert!(target > 0);
    relocate(o, a, site(Some(target))?).await?;
    assert_eq!(
        move_item(
            o,
            actor,
            a.item_fence.ok_or("fence")?,
            152,
            probe,
            drop_target(o, a).await?
        )
        .await,
        LoopMoveResult::Committed
    );
    let deployed = h
        .root
        .read_item_loop_ground_for_scope(a.item_fence.ok_or("fence")?.runtime_scope)
        .await?;
    assert!(
        deployed
            .iter()
            .any(|entry| entry.item.item_instance_id == probe
                && entry.item.definition.production_key == "oteryn:item.tibia.i21210")
    );
    assert_eq!(use_item(probe, 153).await?, UseDisposition::Committed);

    assert_eq!(track(h, &tool.target_track).await?, 0);
    assert_eq!(carried(h, 21192).await?, 1);
    assert_eq!(carried(h, 21208).await?, 0);
    Ok(())
}

// A disabled recipe must leave even pre-existing intermediates untouched.
// The live mixture recipe uses the actual ingredients from the letter route.
async fn carried_recipes(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::{item_view::ItemHandle, world_object::MapUseTarget};
    let actor = a.runtime_actor.ok_or("actor")?;
    let combine = async |command_id, source, target, expected| -> TestResult {
        let intent = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(2).ok_or("source")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(ItemHandle::new(3).ok_or("target")?)),
            use_with_position: None,
        };
        let command = UseCommand {
            game_session_id: a.game_session_id,
            command_id,
            item_fence: a.item_fence,
        };
        let result = o
            .use_craft(
                actor,
                command,
                intent.clone(),
                Some(ItemKey::Instance(source)),
                Some(ItemKey::Instance(target)),
            )
            .await
            .ok_or("craft")?;
        assert_eq!(result.disposition, expected, "command {command_id}");
        if expected == UseDisposition::Committed {
            let replay = o
                .use_craft(actor, command, intent, None, None)
                .await
                .ok_or("craft replay")?;
            assert_eq!(replay.disposition, expected);
        }
        Ok(())
    };
    let flowers: Vec<[u8; 16]> = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i21853'
         ORDER BY item_instance_id",
    )
    .fetch_all(&h.pool)
    .await?
    .into_iter()
    .map(|v| v.try_into().map_err(|_| "floret uuid"))
    .collect::<Result<_, _>>()?;
    assert_eq!(flowers.len(), 3);
    let distillate = instance(h, 21769).await?;
    combine(279, flowers[0], distillate, UseDisposition::NothingToUse).await?;
    assert_eq!(carried(h, 21853).await?, 3);
    let interwoven = instance(h, 21857).await?;
    let converter = instance(h, 21767).await?;
    let mut command = 280;
    for (source, target) in [
        (flowers[0], flowers[1]),
        (flowers[2], interwoven),
        (id(71), distillate),
        (distillate, id(71)),
        (id(72), converter),
        (converter, id(72)),
    ] {
        for _ in 0..2 {
            combine(command, source, target, UseDisposition::NothingToUse).await?;
            command += 1;
        }
    }
    for (item, count) in [
        (21853, 3),
        (21857, 1),
        (21856, 0),
        (21769, 1),
        (21761, 1),
        (21767, 1),
        (21816, 2),
        (21814, 0),
    ] {
        assert_eq!(carried(h, item).await?, count, "item {item}");
    }
    assert_eq!(instance(h, 21857).await?, interwoven);
    assert_eq!(instance(h, 21769).await?, distillate);
    assert_eq!(instance(h, 21767).await?, converter);

    let potion = instance(h, 21154).await?;
    let bloom = instance(h, 21213).await?;
    combine(307, bloom, potion, UseDisposition::NothingToUse).await?;
    combine(308, potion, bloom, UseDisposition::Committed).await?;
    assert_eq!(carried(h, 21154).await?, 0);
    assert_eq!(carried(h, 21213).await?, 0);
    assert_eq!(carried(h, 21216).await?, 1);
    Ok(())
}

// Fandom Oramond Quest/Spoiler#Sabotage and Mootant Armor Rack (Destroyed).
async fn sabotage(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    start: Position,
    captain: EntityRef,
) -> TestResult {
    let nozzle = callback("oramond/cowcoa-nozzle")?
        .selector
        .native
        .ok_or("nozzle")?;
    let rack = embedded_callbacks()?
        .iter()
        .filter(|row| {
            row.key
                .starts_with("oteryn:quest-callback/oramond/armor-rack-")
        })
        .filter_map(|row| row.selector.native.as_ref())
        .find(|site| approach_cell(o, site.position).is_some())
        .ok_or("armor rack")?;
    let counter = "oteryn:quest-progress/oramond/sabotage/racks";
    for hit in 1..=10 {
        approach(o, a, nozzle.position).await?;
        assert_eq!(
            use_object(o, a, nozzle.position, nozzle.ordinal).await?,
            UseDisposition::Committed
        );
        let cup = instance(h, 21187).await?;
        let duration:i64=sqlx::query_scalar("SELECT t.expires_at_unix_ms-r.occurred_at
            FROM game_spell_item_temporal_schedules t JOIN game_reward_claim_mint_receipts r USING(item_instance_id)
            WHERE t.item_instance_id=encode($1,'hex')::uuid")
            .bind(cup.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(duration, 180_000);
        assert_ne!(
            use_object(o, a, nozzle.position, nozzle.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(carried(h, 21187).await?, 1);
        approach(o, a, rack.position).await?;
        assert_eq!(
            use_tool(o, a, 21187, rack.position, rack.ordinal, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(carried(h, 21187).await?, 0);
        assert_eq!(track(h, counter).await?, hit);
        if hit < 10 {
            o.clock_origin -= std::time::Duration::from_secs(181);
            let map = o.bundle_map().ok_or("rack map")?;
            assert!(map.facts.expire_movement_items(o.owner_now().get()) >= 1);
        }
    }
    approach(o, a, nozzle.position).await?;
    assert_ne!(
        use_object(o, a, nozzle.position, nozzle.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 21187).await?, 0);
    relocate(o, a, start).await?;
    say(o, a, captain, 400, &["hi", "sabotage"]).await?;
    let votes = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points";
    assert_eq!(track(h, votes).await?, 2);
    assert_eq!(track(h, counter).await?, 0);
    // A repeat report with no new progress gets no reply or credit.
    assert!(talk(o, a, captain, 402, "sabotage").await?.is_empty());
    assert_eq!(track(h, counter).await?, 0);
    assert_eq!(track(h, votes).await?, 2);
    talk(o, a, captain, 403, "bye").await?;
    supplies(o, a, h, start, captain, votes).await
}

// Oramond Quest/Spoiler#Rathleton_Turnip_Party, 131.186|124.226|7.
// The live shallow water (6641) lies over rock soil at ordinal one.
const SHALLOW_WATER: Position = Position {
    x: 33722,
    y: 31970,
    floor: -7,
};
async fn supplies(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    start: Position,
    captain: EntityRef,
    votes: &str,
) -> TestResult {
    let source = embedded_callbacks()?
        .iter()
        .filter(|row| {
            row.key
                .starts_with("oteryn:quest-callback/oramond/supply-crate-")
        })
        .filter_map(|row| row.selector.native.as_ref())
        .find(|site| approach_cell(o, site.position).is_some())
        .ok_or("supply pile")?;
    let counter = "oteryn:quest-progress/oramond/turnip-party/dumped";
    approach(o, a, source.position).await?;
    assert_eq!(
        use_object(o, a, source.position, source.ordinal).await?,
        UseDisposition::Committed
    );
    assert_ne!(
        use_object(o, a, source.position, source.ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 21155).await?, 1);
    let first = instance(h, 21155).await?;
    let ground = drop_target(o, a).await?;
    assert_eq!(
        move_item(
            o,
            a.runtime_actor.ok_or("actor")?,
            a.item_fence.ok_or("fence")?,
            410,
            first,
            ground
        )
        .await,
        LoopMoveResult::Committed
    );
    assert_eq!(carried(h, 21155).await?, 0);
    for dumped in 1..=10 {
        approach(o, a, source.position).await?;
        assert_eq!(
            use_object(o, a, source.position, source.ordinal).await?,
            UseDisposition::Committed
        );
        if dumped == 1 {
            assert_ne!(
                use_tool(o, a, 21155, source.position, source.ordinal, 0).await?,
                UseDisposition::Committed
            );
            assert_eq!(carried(h, 21155).await?, 1);
        }
        approach(o, a, SHALLOW_WATER).await?;
        assert_eq!(
            use_tool(o, a, 21155, SHALLOW_WATER, 1, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(track(h, counter).await?, dumped);
        assert_eq!(carried(h, 21155).await?, 0);
    }
    approach(o, a, source.position).await?;
    assert_ne!(
        use_object(o, a, source.position, source.ordinal).await?,
        UseDisposition::Committed
    );
    relocate(o, a, start).await?;
    say(o, a, captain, 420, &["hi", "supplies"]).await?;
    assert_eq!(track(h, votes).await?, 3);
    assert_eq!(track(h, counter).await?, 0);
    // A repeat report with no new progress gets no reply or credit.
    assert!(talk(o, a, captain, 422, "supplies").await?.is_empty());
    assert_eq!(track(h, counter).await?, 0);
    assert_eq!(track(h, votes).await?, 3);
    Ok(())
}
