//! Fresh Premium character, starter backpack and nearby NPCs. Travel between
//! native plants, repairs and the ritual is arranged. No quest state or items are supplied.
use super::classic_quest_native_fixtures::{expect_step, use_object, walkable};
use super::classic_quests_fixtures::{install_with_offsets, talk};
use super::fixture::{Harness, debug, id, run};
use super::m39_bone_journey_fixtures::carried;
use super::quest_collect_owed_fixtures::{receipts, track};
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
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial_entities::EntityRef};
use std::time::Instant;

#[test]
fn dark_trails_entry_to_sewer_repairs() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "dark-trails-entry",
        256 << 20,
        || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "quest_routes", true, false).await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED dark-trails-entry duration={:?} success={}",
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

async fn scenario(h: &Harness) -> TestResult {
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
    let ritual = callback("authored-dark-trails-ritual-site-33418")?
        .selector
        .native
        .ok_or("ritual tile")?
        .position;
    let mut min = tile(start);
    let mut max = min;
    for pos in roots
        .iter()
        .filter_map(|r| r.selector.position)
        .chain(flowers.iter().chain(&repairs).map(|site| site.position))
        .chain([ritual])
    {
        min.floor = min.floor.min(pos.floor);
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
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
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

    let book = dark_trails::load()?;
    let npc = |key: &str| {
        book.rules
            .iter()
            .find(|r| r.key == key)
            .map(|r| r.npc.as_str())
            .ok_or("Dark Trails NPC")
    };
    let [ezebeth, beggar, chavis, king, jacob, historian] = install_with_offsets(
        o,
        a,
        [
            npc("ezebeth-invite")?,
            npc("beggar-want")?,
            "oteryn:npc.chavis",
            "oteryn:npc.the_beggar_king",
            npc("jacob-investigate")?,
            npc("barazbaz-ritual")?,
        ],
        Some([(-2, 1), (-1, 1), (0, 1), (1, 1), (2, 1), (0, 2)]),
    )
    .await?;
    let mission = |number: u8| format!("{}mission{number:02}", dark_trails::TRACK_PREFIX);
    let oramond =
        |suffix: &str| format!("oteryn:quest-progress/quest/u10_50/oramond_quest/{suffix}");
    say(
        o,
        a,
        ezebeth,
        100,
        &["hi", "mission", "assistance", "strange"],
    )
    .await?;
    assert_eq!(track(h, &mission(1)).await?, 1);
    say(o, a, beggar, 110, &["hi", "want", "yes"]).await?;
    assert_eq!(track(h, &mission(1)).await?, 2);
    assert_eq!(track(h, &mission(2)).await?, 1);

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
    // The dialogue rule (quest-batch3-b-oramond.json) owns "food" then "yes"; exactly
    // one delivery route records the single hand-in.
    let mut delivered = 0;
    for key in [
        "oteryn:quest-npc/oramond_quest/chavis/food-handin-first",
        "oteryn:quest-npc/oramond_quest/chavis/food-handin-repeat",
        "oteryn:quest-reward/oramond/native-roots-report-food",
    ] {
        delivered += receipts(h, key, None).await?;
    }
    assert_eq!(delivered, 1);

    say(
        o,
        a,
        king,
        140,
        &[
            "hi",
            "mission",
            "yes",
            "something",
            "traces",
            "abandoned sewers",
        ],
    )
    .await?;
    assert_eq!(track(h, &mission(2)).await?, 2);
    say(o, a, jacob, 150, &["hi", "mission", "yes"]).await?;
    assert_eq!(track(h, &oramond("the_ancient_sewers/mission")).await?, 1);
    assert_eq!(
        talk(o, a, jacob, 153, "abandoned sewers").await?,
        book.replies["source-only:jacob:62"].lines
    );
    assert_eq!(
        receipts(
            h,
            "oteryn:quest-reward/dark-trails-jacob-sewers-permission",
            None
        )
        .await?,
        0
    );
    // Access remains closed before repairs.
    assert_eq!(track(h, &mission(3)).await?, 0);
    assert_eq!(track(h, &mission(4)).await?, 0);
    talk(o, a, jacob, 154, "bye").await?;
    let sewer = oramond("the_ancient_sewers/mission");
    let pollen = format!("{}blue_pollen", dark_trails::TRACK_PREFIX);
    // Fandom permits gathering the pollen ahead of the séance. Check both
    // personal harvest credit and physical custody before the sewer report.
    for (sites, required, key, initial) in [(flowers, 15, &pollen, 0), (repairs, 20, &sewer, 1)] {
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
                break;
            }
        }
        assert_eq!(used, required, "{key}");
    }
    assert_eq!(carried(h, 21089).await?, 15);
    relocate(o, a, start).await?;
    say(o, a, jacob, 160, &["hi", "mission", "ok"]).await?;
    assert_eq!(track(h, &sewer).await?, 22);
    assert_eq!(track(h, &votes).await?, 2);
    talk(o, a, jacob, 163, "abandoned sewers").await?;
    assert_eq!(track(h, &mission(4)).await?, 1);
    assert_eq!(track(h, &sewer).await?, -1);
    talk(o, a, jacob, 164, "bye").await?;
    relocate(
        o,
        a,
        Position {
            x: ritual.x + 1,
            ..ritual
        },
    )
    .await?;
    expect_step(o, a, StepDirection::West, StepDisposition::Moved).await?;
    assert_eq!(track(h, &mission(5)).await?, 1);
    relocate(o, a, start).await?;
    say(o, a, jacob, 170, &["hi", "abandoned sewers", "report"]).await?;
    assert_eq!(track(h, &mission(6)).await?, 1);
    talk(o, a, historian, 180, "hi").await?;
    assert_eq!(
        talk(o, a, historian, 181, "abandoned sewers").await?,
        book.replies["barazbaz-ritual"].lines
    );
    assert_eq!(track(h, &mission(7)).await?, 1);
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
