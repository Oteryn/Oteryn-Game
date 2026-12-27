//! Production quest catalogue and dispatch on one fresh character per route.
//! Travel between remote interactions is arranged with the native relocation helper.
use super::classic_quest_native_fixtures::{self as native, p, walkable};
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_collect_owed_fixtures::{move_item, receipts, track};
use super::quest_world_callbacks_fixtures::{self as world, callback};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMoveResult, LoopTarget},
    item_view::ItemKey,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::{
    item_view::WorldTilePosition,
    world_object::{UseDisposition, UseIntent, UseTarget},
    world_spatial::{StepDirection, StepDisposition},
    world_spatial_entities::EntityRef,
};

#[derive(Clone, Copy)]
pub(super) enum Route {
    Illuminator,
    Krailos,
    Marlin,
    Oramond,
    Repenters,
}

pub(super) fn play(route: Route) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "quest-routes",
        256 << 20,
        move || {
            run(async move |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "quest_routes", true, false).await?;
                let result = scenario(&h, route).await;
                h.cleanup().await?;
                result?;
                eprintln!("QUEST_ROUTE_POSTGRES assertions completed");
                Ok(())
            })
        },
    )
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

// Source cells from authored-world-callbacks.json:706,9043 and
// world-callbacks/oramond-native-roots.json:5. The depot action has no
// position selector (world-callbacks.json:11093), so place it beside the flask.
fn scene(
    route: Route,
    content: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<(Position, crate::map::boot::BundleWorld)> {
    let (start, end) = match route {
        Route::Repenters => (
            p(32609, 31617, 12),
            callback("authored-repenters-mushroom-01")?
                .selector
                .position
                .ok_or("mine")?,
        ),
        Route::Oramond => (
            p(33534, 31909, 7),
            callback("oramond/survey-detector")?
                .effects
                .survey
                .as_ref()
                .ok_or("survey")?
                .areas[1]
                .max,
        ),
        _ => {
            let flask = callback("authored-krailos-floating-green-flask")?
                .selector
                .native
                .ok_or("flask")?;
            let start = Position {
                x: flask.position.x - 1,
                ..flask.position
            };
            let trigger = Position {
                x: start.x + 2,
                ..start
            };
            let map = world::world_with_objects(
                &callback("krailos-depot-entrance")?,
                trigger,
                &[(flask.position, flask.appearance)],
                &[],
            )?;
            return Ok((start, map));
        }
    };
    let map = super::source_world_crop::compile_regions(
        tile(Position {
            x: start.x.min(end.x),
            y: start.y.min(end.y),
            floor: end.floor,
        }),
        tile(Position {
            x: start.x.max(end.x),
            y: start.y.max(end.y),
            floor: start.floor,
        }),
        tile(start),
        content,
        |d| d.x == start.x && d.y == start.y && d.floor == start.floor,
    )?;
    Ok((start, map))
}

// Same activation and current-session fences as quest_collect_owed.rs:211-335.
async fn scenario(h: &Harness, route: Route) -> TestResult {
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
    let (start, map) = scene(route, generation.native_gameplay().ok_or("native")?)?;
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
    // Extra marlin for a fresh replay (quest-batch3-a-marlin_trophy.json:30,107),
    // shell for repeated drops and pickups (qmech-m01c-illuminator.json:1).
    let items: &[(&str, i64)] = match route {
        Route::Marlin => &[("oteryn:item.tibia.i901", 1), ("oteryn:item.tibia.i901", 1)],
        Route::Illuminator => &[("oteryn:item.tibia.i51656", 1)],
        _ => &[],
    };
    super::item_look_fixtures::seed_main_backpack(h, items).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    assert_eq!(at(&owner, &admitted).await?, start);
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
    match route {
        Route::Marlin => Box::pin(marlin(o, a, h)).await,
        Route::Illuminator => {
            super::qengine_outfit_stories_fixtures::earn_level(o, a, &authority, 200).await?;
            Box::pin(illuminator(o, a, h)).await
        }
        Route::Krailos => Box::pin(krailos(o, a, h)).await,
        Route::Oramond => Box::pin(oramond(o, a, h)).await,
        Route::Repenters => Box::pin(repenters(o, a, h)).await,
    }
}

async fn carried(h: &Harness, item: u16) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$3")
        .bind(id(41).as_slice()).bind(id(42).as_slice())
        .bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?)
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
    let near = [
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
    .ok_or_else(|| format!("no approach to {pos:?}"))?;
    relocate(o, a, near).await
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

// content/dialogues/quest-rules/quest-batch3-a-marlin_trophy.json:18-127.
// Leave a second fish in the bag so the replay tests the once-only guard.
async fn marlin(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [npc] = install(o, a, ["oteryn:npc.pemaret"]).await?;
    let progress = "oteryn:quest-progress/quest/u7_8/marlin_trophy";
    let key = "oteryn:quest-npc/marlin_trophy_quest/pemaret/deliver";
    say(o, a, npc, 100, &["hi", "yes"]).await?;
    assert_eq!(carried(h, 901).await?, 2);
    assert_eq!(carried(h, 902).await?, 0);
    assert_eq!(receipts(h, key, None).await?, 0);
    for command in [110, 120] {
        say(o, a, npc, command, &["marlin", "yes"]).await?;
        assert_eq!(carried(h, 901).await?, 1);
        assert_eq!(carried(h, 902).await?, 1);
        assert_eq!(track(h, progress).await?, 1);
        assert_eq!(receipts(h, key, None).await?, 1);
    }
    Ok(())
}

// content/quests/authored-bindings/qmech-m01c-illuminator.json:1.
// Prepare only the prior completed save, using the production definition hash.
async fn illuminator(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    let actor = a.runtime_actor.ok_or("actor")?;
    let fence = a.item_fence.ok_or("fence")?;
    let shell = instance(h, 51656).await?;
    let key = "oteryn:quest-collection/m01c-illuminator-shell";
    let progress = "oteryn:quest-progress/m01c-illuminator-route";
    for command in [101, 103, 105] {
        assert_eq!(
            move_item(
                o,
                actor,
                fence,
                command - 1,
                shell,
                drop_target(o, a).await?
            )
            .await,
            LoopMoveResult::Committed
        );
        assert_eq!(carried(h, 51656).await?, 0);
        if command == 103 {
            // Prior save only, as in support/qengine_outfit_stories_fixtures.rs:679-701.
            let parent = "oteryn:quest.between_the_lines_quest";
            let hash = o
                .quest_catalogue
                .as_ref()
                .and_then(|c| c.definition_hash(parent))
                .ok_or("parent definition")?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,completed_character_revision,committed_character_revision)
                SELECT character_id,$2,'content-1',$3,character_revision,character_revision,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).bind(parent).bind(hash.as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            o.refresh_quest_session(a.game_session_id, false).await;
        }
        assert_eq!(
            move_item(o, actor, fence, command, shell, LoopTarget::MainBackpack).await,
            LoopMoveResult::Committed
        );
        assert_eq!(carried(h, 51656).await?, 1);
        let expected = i64::from(command != 101);
        assert_eq!(track(h, progress).await?, expected);
        assert_eq!(receipts(h, key, None).await?, expected);
    }
    assert_eq!(receipts(h, key, Some(103)).await?, 1);
    let completed: bool = sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
         WHERE quest_key='oteryn:quest.illuminator_outfits_quest'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(!completed);
    Ok(())
}

// content/quests/authored-world-callbacks.json:706-757 and world-callbacks.json:11093-11120.
async fn krailos(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let cb = callback("authored-krailos-floating-green-flask")?;
    let flask = cb.selector.native.ok_or("flask")?;
    let used = "oteryn:quest-progress/krailos/floating-green-flask/used-at";
    let start = at(o, a).await?;
    relocate(
        o,
        a,
        Position {
            x: start.x + 5,
            ..start
        },
    )
    .await?;
    assert_eq!(
        native::use_object(o, a, flask.position, flask.ordinal).await?,
        UseDisposition::TooFar
    );
    assert_eq!(carried(h, 22649).await?, 0);
    assert_eq!(receipts(h, &cb.key, None).await?, 0);
    relocate(o, a, start).await?;
    assert_eq!(
        native::use_object(o, a, flask.position, flask.ordinal).await?,
        UseDisposition::Committed
    );
    let timestamp = track(h, used).await?;
    assert!(timestamp > 0);
    assert_eq!(
        native::use_object(o, a, flask.position, flask.ordinal).await?,
        UseDisposition::Rejected
    );
    assert_eq!(track(h, used).await?, timestamp);
    assert_eq!(carried(h, 22649).await?, 1);
    assert_eq!(receipts(h, &cb.key, None).await?, 1);
    let depot = callback("krailos-depot-entrance")?;
    relocate(
        o,
        a,
        Position {
            x: start.x + 3,
            ..start
        },
    )
    .await?;
    native::expect_step(o, a, StepDirection::West, StepDisposition::Moved).await?;
    assert_eq!(at(o, a).await?, depot.teleport.ok_or("depot")?);
    Ok(())
}

// content/quests/chosen-reward-callbacks.json:3298,3376,3612,3668.
// The garden report takes the filled vial. The mine requires five different
// sites from authored-world-callbacks.json:9159-9949 and retains the fire bug.
async fn repenters(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::rottin_rewards_fixtures::experience;
    let home = at(o, a).await?;
    let [npc] = super::classic_quests_fixtures::install_above(o, a, ["oteryn:npc.ashari"]).await?;
    let start = experience(h).await?;
    let garden = "oteryn:quest-progress/chosen/repenters/watering/stage";
    let mine = "oteryn:quest-progress/chosen/repenters/mushrooms/stage";
    let count = "oteryn:quest-progress/chosen/repenters/mushrooms/sterilised";
    say(o, a, npc, 100, &["hi", "watering"]).await?;
    assert_eq!(track(h, garden).await?, 1);
    assert_eq!(carried(h, 18991).await?, 1);
    talk_expecting(o, a, npc, 102, "watering", NpcIntentDisposition::Rejected).await?;
    assert_eq!(track(h, garden).await?, 1);
    assert_eq!(experience(h).await?, start);
    // region-z12-x127-y123.b3 at 32611,31618 is edged by water (101)
    // or blocked roots (5642/5652). The shore is two cells away.
    let water = callback("authored-repenters-fill-vial")?.selector;
    assert_eq!(
        native::use_tool(
            o,
            a,
            18991,
            water.position.ok_or("shore")?,
            water.ordinal.ok_or("water")?.try_into()?,
            0
        )
        .await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, 18991).await?, 0);
    assert_eq!(carried(h, 18992).await?, 1);
    assert_eq!(track(h, garden).await?, 2);
    say(o, a, npc, 103, &["watering"]).await?;
    assert_eq!(carried(h, 18992).await?, 0);
    assert_eq!(track(h, garden).await?, 3);
    assert_eq!(experience(h).await?, start + 2000);
    say(o, a, npc, 104, &["mushrooms", "bye"]).await?;
    assert_eq!(track(h, mine).await?, 1);
    assert_eq!(carried(h, 19124).await?, 1);
    // The source cooldown also applies to a fresh command at the same site
    // (gameplay_transport/quest_callbacks.rs:3340-3349, map_door.rs:42-44).
    let cooldown = crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
    for index in 1..=5 {
        let site = callback(&format!("authored-repenters-mushroom-{index:02}"))?;
        let pos = site.selector.position.ok_or("mushroom")?;
        let ordinal = u8::try_from(site.selector.ordinal.ok_or("mushroom ordinal")?)?;
        approach(o, a, pos).await?;
        o.clock_origin -= cooldown;
        assert_eq!(
            native::use_tool(o, a, 19124, pos, ordinal, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(track(h, &site.storage[0].track).await?, 1);
        if index == 1 {
            o.clock_origin -= cooldown;
            assert_eq!(
                native::use_tool(o, a, 19124, pos, ordinal, 0).await?,
                UseDisposition::Rejected
            );
        }
        assert_eq!(track(h, count).await?, index);
    }
    relocate(o, a, home).await?;
    say(o, a, npc, 110, &["hi", "mushrooms"]).await?;
    talk_expecting(o, a, npc, 112, "mushrooms", NpcIntentDisposition::Rejected).await?;
    assert_eq!(track(h, mine).await?, 2);
    assert_eq!(track(h, count).await?, 5);
    assert_eq!(carried(h, 19124).await?, 1);
    assert_eq!(experience(h).await?, start + 4100);
    for task in ["watering", "mushrooms"] {
        assert_eq!(
            receipts(
                h,
                &format!("oteryn:quest-reward/chosen/repenters/{task}/report"),
                None
            )
            .await?,
            1
        );
    }
    Ok(())
}

// content/quests/npc-callbacks/oramond-native-roots.json:135,446 and
// content/quests/world-callbacks/oramond-native-roots.json:5 onward.
async fn oramond(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let home = at(o, a).await?;
    let [chavis, doubleday] = install(o, a, ["oteryn:npc.chavis", "oteryn:npc.doubleday"]).await?;
    let count = "oteryn:quest-progress/quest/u10_50/oramond_quest/to_take_roots/count";
    let votes = "oteryn:quest-progress/quest/u10_50/oramond_quest/voting_points";
    let report = "oteryn:quest-reward/oramond/native-roots-report";
    say(o, a, chavis, 100, &["hi", "marked roots"]).await?;
    talk_expecting(
        o,
        a,
        chavis,
        102,
        "marked bundle",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    talk(o, a, chavis, 103, "bye").await?;
    assert_eq!(
        track(h, "oteryn:quest-progress/oramond/native-roots/epoch").await?,
        1
    );
    assert_eq!(receipts(h, report, None).await?, 0);
    for index in 1..=5 {
        let root = callback(&format!("oramond/native-roots-{index}"))?
            .selector
            .native
            .ok_or("marked plant")?;
        approach(o, a, root.position).await?;
        assert_eq!(
            native::use_object(o, a, root.position, root.ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(track(h, count).await?, index);
        assert_eq!(carried(h, 21291).await?, index);
    }
    relocate(o, a, home).await?;
    say(o, a, chavis, 110, &["hi", "marked bundle"]).await?;
    talk_expecting(
        o,
        a,
        chavis,
        112,
        "marked bundle",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    talk(o, a, chavis, 113, "bye").await?;
    assert_eq!(receipts(h, report, None).await?, 1);
    assert_eq!(carried(h, 21291).await?, 0);
    assert_eq!(track(h, count).await?, 0);
    assert_eq!(track(h, votes).await?, 1);
    assert_eq!(
        track(
            h,
            "oteryn:quest-progress/quest/u10_50/oramond_quest/to_take_roots/door"
        )
        .await?,
        1
    );
    // content/dialogues/quest-rules/quest-batch3-b-oramond.json:500-620,798-824.
    say(
        o,
        a,
        doubleday,
        120,
        &["hi", "experiment", "yes", "probe", "yes", "bye"],
    )
    .await?;
    assert_eq!(carried(h, 21192).await?, 1);
    assert_eq!(carried(h, 21208).await?, 1);
    survey(o, a, h).await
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
    let mission = "oteryn:quest-progress/quest/u10_50/oramond_quest/probing/mission";
    assert_eq!(track(h, mission).await?, 1);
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
    assert_eq!(use_item(probe, 130).await?, UseDisposition::Rejected);
    assert_eq!(
        use_item(instance(h, 21192).await?, 131).await?,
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
            132,
            probe,
            drop_target(o, a).await?
        )
        .await,
        LoopMoveResult::Committed
    );
    assert_eq!(use_item(probe, 133).await?, UseDisposition::Committed);
    assert_eq!(track(h, mission).await?, 2);
    assert_eq!(track(h, &tool.target_track).await?, 0);
    assert_eq!(carried(h, 21192).await?, 1);
    assert_eq!(
        receipts(h, "oteryn:quest-callback/oramond/survey-probe", None).await?,
        1
    );
    Ok(())
}
