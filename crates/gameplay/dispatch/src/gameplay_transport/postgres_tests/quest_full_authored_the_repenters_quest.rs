//! Hellgate slice. Arrange an empty backpack, progression context, both NPCs
//! beside the shore and travel to the mine and wild magic spawns. Only commands change quest state.
use super::classic_quest_native_fixtures::{self as native, walkable};
use super::classic_quests_fixtures::{talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::carried;
use super::quest_collect_owed_fixtures::{receipts, track};
use super::quest_world_callbacks_fixtures::callback;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};

use crate::foundation::{ChannelContentPin, MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_object::UseDisposition,
    world_spatial_entities::EntityRef,
};

#[test]
fn ashari_refill_and_mine_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "repenters",
        256 << 20,
        || {
            run(async move |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "repenters", true, false).await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED ashari_refill_and_mine_slice duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

fn scene(
    content: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<(Position, crate::map::boot::BundleWorld)> {
    let spring = callback("authored-repenters-fill-vial")?
        .selector
        .position
        .ok_or("spring")?;
    // Roots block the adjacent tiles. Use the same west shore as quest_routes.
    let start = Position {
        x: spring.x - 2,
        y: spring.y - 1,
        ..spring
    };
    let end = callback("authored-repenters-mushroom-01")?
        .selector
        .position
        .ok_or("mine")?;
    let map = super::source_world_crop::compile_regions(
        tile(Position {
            x: start.x.min(end.x),
            y: start.y.min(end.y).min(31561),
            floor: -14,
        }),
        tile(Position {
            x: start.x.max(end.x).max(32641),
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
    let (start, map) = scene(generation.native_gameplay().ok_or("native")?)?;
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
        10, // player, two NPCs, six magic actors and the cave spawn
    )?;
    {
        let mut runtime = deps.runtime.lock().await;
        generation
            .native_gameplay()
            .ok_or("native")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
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

    Box::pin(repenters(&mut owner, &mut admitted, h)).await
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

async fn repenters(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::rottin_rewards_fixtures::experience;
    let home = at(o, a).await?;
    let [npc, larfion] = super::classic_quests_fixtures::install_with_offsets(
        o,
        a,
        ["oteryn:npc.ashari", "oteryn:npc.larfion_the_shaman"],
        Some([(0, -1), (-1, 0)]),
    )
    .await?;
    let start = experience(h).await?;
    let garden = "oteryn:quest-progress/chosen/repenters/watering/stage";
    let mine = "oteryn:quest-progress/chosen/repenters/mushrooms/stage";
    let count = "oteryn:quest-progress/chosen/repenters/mushrooms/sterilised";
    say(o, a, npc, 99, &["hi", "tasks", "watering"]).await?;
    assert_eq!(track(h, garden).await?, 1);
    assert_eq!(carried(h, 18991).await?, 1);
    talk_expecting(o, a, npc, 102, "watering", NpcIntentDisposition::Rejected).await?;
    assert_eq!(track(h, garden).await?, 1);
    assert_eq!(experience(h).await?, start);
    // region-z12-x127-y123.b3 at 32611,31618 is edged by water (101)
    // or blocked roots (5642/5652). The shore is two cells away.
    // Backdate the first USE only. Reward receipts validate SET_NOW against
    // transaction_timestamp() independently of the fixture clock (migration 1303).
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let vial_clock = h.root.scoped_test_quest_clock(now - 900)?;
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

    let refill = callback("authored-repenters-refill-vial")?;
    assert_eq!(refill.selector, water);
    let filled = "oteryn:quest-progress/chosen/repenters/watering/filled-at";
    let first = track(h, filled).await?;
    assert_eq!(first, now - 900);
    let pos = refill.selector.position.ok_or("refill")?;
    let ordinal = refill.selector.ordinal.ok_or("water")?.try_into()?;
    let cooldown = crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
    h.root.advance_test_quest_clock(899)?;
    o.clock_origin -= cooldown;
    assert_eq!(
        native::use_tool(o, a, 18992, pos, ordinal, 0).await?,
        UseDisposition::Rejected
    );
    assert_eq!(track(h, filled).await?, first);
    h.root.advance_test_quest_clock(1)?;
    talk_expecting(o, a, npc, 103, "watering", NpcIntentDisposition::Rejected).await?;
    assert_eq!(experience(h).await?, start);
    assert_eq!(carried(h, 18992).await?, 1);
    o.clock_origin -= cooldown;
    assert_eq!(
        native::use_tool(o, a, 18992, pos, ordinal, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(track(h, filled).await?, first + 900);
    assert_eq!(track(h, garden).await?, 2);
    assert_eq!(carried(h, 18992).await?, 1);
    drop(vial_clock);
    say(o, a, npc, 104, &["watering"]).await?;
    assert_eq!(carried(h, 18992).await?, 0);
    assert_eq!(track(h, garden).await?, 3);
    assert_eq!(experience(h).await?, start + 2000);
    say(o, a, npc, 105, &["mushrooms", "bye"]).await?;
    assert_eq!(track(h, mine).await?, 1);
    assert_eq!(carried(h, 19124).await?, 1);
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

    let magic = "oteryn:quest-progress/chosen/repenters/magic/stage";
    say(o, a, npc, 113, &["magic", "bye"]).await?;
    assert_eq!(track(h, magic).await?, 1);
    assert_eq!(carried(h, 19108).await?, 1);
    let spawns: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/spawns/spawns-44000-45999.json"
    )))?;
    // Water after fury must discard the partial collection.
    for (kind, occurrence, stage) in [
        ("fury", 0, 2),
        ("water", 0, 1),
        ("fury", 1, 2),
        ("nature", 0, 3),
        ("fire", 0, 4),
        ("water", 1, 5),
    ] {
        let creature = format!("oteryn:creature.wild_{kind}_magic");
        let point = spawns["records"]
            .as_array()
            .ok_or("spawn records")?
            .iter()
            .filter_map(|r| r["declaration"]["points"].as_array())
            .flatten()
            .filter(|p| p["creature"] == creature)
            .nth(occurrence)
            .ok_or("magic spawn")?;
        let mut pos: Position = serde_json::from_value(point["cell"].clone())?;
        pos.floor = -pos.floor;
        approach(o, a, pos).await?;
        o.clock_origin -= cooldown;
        use_on_creature(o, a, &creature, pos).await?;
        assert_eq!(track(h, magic).await?, stage);
        assert_eq!(carried(h, 19108).await?, i64::from(stage != 5));
        assert_eq!(carried(h, 19109).await?, i64::from(stage == 5));
    }
    relocate(o, a, home).await?;
    say(o, a, larfion, 120, &["hi", "something", "yes"]).await?;
    assert_eq!(carried(h, 19109).await?, 1);
    assert_eq!(experience(h).await?, start + 4100);
    say(o, a, larfion, 123, &["yes"]).await?;
    assert_eq!(track(h, magic).await?, 6);
    assert_eq!(carried(h, 19109).await?, 0);
    assert_eq!(experience(h).await?, start + 6400);
    assert_eq!(
        receipts(h, "oteryn:quest-reward/chosen/repenters/magic/report", None).await?,
        1
    );
    say(o, a, larfion, 124, &["bye"]).await?;
    say(o, a, npc, 125, &["hi"]).await?;
    // Exercise replay through TALK. A future database transaction cannot be
    // simulated by the Rust clock, so evaluate restart against the saved reports.
    let rows: Vec<(String, i64)> =
        serde_json::from_value(super::quest_collect_owed_fixtures::tracks(h).await?)?;
    let saved = rows
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
    let catalogue = o.quest_catalogue.clone().ok_or("quest catalogue")?;
    for (command, task) in [(126, "watering"), (127, "mushrooms"), (128, "magic")] {
        let prefix = format!("oteryn:quest-progress/chosen/repenters/{task}");
        let reported = *saved
            .get(&format!("{prefix}/last-report"))
            .ok_or("report time")?;
        assert!(reported >= now);
        let _clock = h.root.scoped_test_quest_clock(reported + 71_999)?;
        talk_expecting(o, a, npc, command, task, NpcIntentDisposition::Rejected).await?;
        let key = format!("oteryn:quest-reward/chosen/repenters/{task}/restart");
        let restart = catalogue.transition(&key).ok_or("restart")?;
        assert!(
            catalogue
                .evaluate(restart, &saved, reported + 71_999)
                .is_err()
        );
        let changes = catalogue
            .evaluate(restart, &saved, reported + 72_000)
            .map_err(debug)?;
        assert!(
            changes
                .iter()
                .any(|c| c.track == format!("{prefix}/stage") && c.after == 1)
        );
        if task == "mushrooms" {
            assert!(changes.iter().any(|c| c.track == count && c.after == 0));
        }
    }
    assert_eq!(carried(h, 18991).await?, 0);
    assert_eq!(carried(h, 19108).await?, 0);
    assert_eq!(carried(h, 19124).await?, 1);
    assert_eq!(experience(h).await?, start + 6400);
    let fire = "oteryn:quest-progress/chosen/repenters/fire/stage";
    talk_expecting(o, a, npc, 129, "bonus", NpcIntentDisposition::Rejected).await?;
    assert_eq!(experience(h).await?, start + 6400);
    say(o, a, npc, 130, &["fire"]).await?;
    assert_eq!(track(h, fire).await?, 1);
    talk_expecting(o, a, npc, 131, "fire", NpcIntentDisposition::Rejected).await?;
    assert_eq!(carried(h, 19107).await?, 1);
    say(o, a, npc, 132, &["bye"]).await?;
    // Fandom locates the cave at 127.128,123.76,14. Use its retained spawn.
    let cave: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/spawns/spawns-48000-49999.json"
    )))?;
    let point = cave["records"]
        .as_array()
        .ok_or("spawn records")?
        .iter()
        .find(|r| r["declaration"]["identity"]["key"] == "oteryn:spawn.x32644_y31559_z14")
        .map(|r| &r["declaration"]["points"][0])
        .ok_or("cave spawn")?;
    let species = point["creature"].as_str().ok_or("species")?;
    assert_eq!(species, "oteryn:creature.furious_fire_elemental");
    let mut spot: Position = serde_json::from_value(point["cell"].clone())?;
    spot.floor = -spot.floor;
    approach(o, a, spot).await?;
    o.runtime
        .lock()
        .await
        .use_classic_creature_deaths()
        .map_err(debug)?;
    super::questpc6_native_goals_fixtures::prepare(o, a).await?;
    let mut stage = 1;
    for serial in 1..=150 {
        let target = super::questpc6_native_goals_fixtures::capture_origin(
            o,
            a,
            species,
            super::quest_world_callbacks_fixtures::local(spot),
            serial,
            true,
        )
        .await?;
        super::creature_death_fixtures::drain_deaths(o, a, &[]).await?;
        o.runtime
            .lock()
            .await
            .remove_test_actor(target)
            .map_err(debug)?;
        assert_eq!(use_urn(o, a, spot).await?, UseDisposition::Committed);
        let after = track(h, fire).await?;
        assert!(after == stage || after == stage + 1);
        stage = after;
        assert_eq!(carried(h, 19107).await?, i64::from(stage < 6));
        assert_eq!(carried(h, 19149).await?, i64::from(stage == 6));
        if stage == 6 {
            break;
        }
    }
    assert_eq!(stage, 6);
    let xp = experience(h).await?;
    relocate(o, a, home).await?;
    say(o, a, npc, 133, &["hi", "fire"]).await?;
    assert_eq!(track(h, fire).await?, 7);
    assert_eq!(carried(h, 19149).await?, 0);
    talk_expecting(o, a, npc, 135, "fire", NpcIntentDisposition::Rejected).await?;
    assert_eq!(experience(h).await?, xp + 2200);
    say(o, a, npc, 136, &["bonus"]).await?;
    assert_eq!(experience(h).await?, xp + 4200);
    assert!(sqlx::query_scalar::<_,bool>("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key='oteryn:quest.authored.the_repenters_quest'").fetch_one(&h.pool).await?);
    talk_expecting(o, a, npc, 137, "bonus", NpcIntentDisposition::Rejected).await?;
    assert_eq!(experience(h).await?, xp + 4200);
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/repenter'").fetch_one(&h.pool).await?,1);
    Ok(())
}

async fn use_on_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    creature: &str,
    pos: Position,
) -> TestResult {
    let item = "oteryn:item.tibia.i19108";
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", item, "definition-r1"))
        .ok_or("native item definition")?;
    let target = {
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let actor = runtime
            .admit_encounter_actor(
                creature,
                health,
                MovementLocalPosition {
                    x: pos.x.into(),
                    y: pos.y.into(),
                    floor: -i16::from(pos.floor),
                },
            )
            .map_err(debug)?;
        runtime
            .install_creature_policy(actor, creature)
            .map_err(debug)?;
        runtime
            .visible_entities()
            .creatures
            .iter()
            .find(|visible| visible.actor == actor)
            .map(|visible| EntityRef {
                identity: actor.placement_identity(),
                generation: visible.generation,
            })
            .ok_or("visible creature")?
    };
    let request = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, result, _) =
        super::rust_lottery_fixtures::exchange(owner, *admitted, command, &request, None, None)
            .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    Ok(())
}

async fn use_urn(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    spot: Position,
) -> TestResult<UseDisposition> {
    use super::item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands};
    use oteryn_protocol_oteryn::world_object::MapUseTarget;
    use std::num::NonZeroU64;
    super::explorer_society_journey_fixtures::allow_next_action(owner)?;
    let urn = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i19107", "definition-r1"))
        .ok_or("urn")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::MIN)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let cell = super::quest_world_callbacks_fixtures::local(spot);
    let (next, result, _) = exchange_with_operands(
        owner,
        *session,
        session.continuity.next_command_id,
        &payload,
        ExchangeOperands {
            current_source: Some(urn),
            selected_target: Some(SelectedTarget::OnMap(cell.x, cell.y, cell.floor, 8136)),
            ..Default::default()
        },
    )
    .await?;
    *session = next;
    Ok(result)
}
