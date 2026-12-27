//! Shadowthorn's shared phase is arranged with world-owner home credits.
//! The player's flask, bucket and both native map interactions go over USE.
use super::fixture::{Harness, debug, id};
use super::item_craft_fixtures::{exchange, exchange_carried};
use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::world_event::changes::counters::{
    CounterKind, Credit, CreditEvent, CreditOutcome,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world_change::phase;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::{num::NonZeroU64, time::Instant};

#[test]
fn shadowthorn_bucket_and_fire_dispatch() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            super::reset();
            let h = Harness::create_with_admission_seed(admin, "thornfire_dispatch", true, false)
                .await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED shadowthorn_bucket_and_fire_dispatch duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn payload(target: MapUseTarget) -> TestResult<Vec<u8>> {
    Ok(encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(target),
        use_with_position: None,
    })
    .map_err(debug)?)
}

async fn backpack(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as("SELECT definition_production_key,quantity FROM game_item_instances JOIN game_item_container_entries USING(item_instance_id) WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1 ORDER BY definition_production_key")
    .bind(id(41).as_slice()).fetch_all(&h.pool).await?)
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let index = native.item_index().ok_or("items")?;
    let reference = |key: &str| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("item definition")
    };
    let membership = phase::membership().ok_or("Shadowthorn")?;
    let &(bog, _) = membership
        .stations
        .iter()
        .find(|(_, i)| *i == phase::BOG)
        .ok_or("bog")?;
    let &(fire, flame) = membership
        .stations
        .iter()
        .filter(|(p, i)| p.2 == bog.2 && *i != phase::BOG)
        .min_by_key(|(p, _)| p.0.abs_diff(bog.0) + p.1.abs_diff(bog.1))
        .ok_or("fire")?;
    let crop = |(x, y, z): phase::Position| NativeCrop {
        bytes: include_bytes!("../../../../../../content/world/placements/region-z07-x129-y125.b3"),
        region: (z as u8, x / 256, y / 256),
        bounds: (x - 1, y - 1, x + 2, y + 2),
        start: (x, y),
        expected: vec![],
    };
    let map = native_scene(native, vec![crop(bog), crop(fire)], &[])?;
    let station = |(x, y, z): phase::Position, appearance| -> TestResult<Vec<u8>> {
        let pos = TilePos { x, y, floor: -z };
        let tile = map.base().tile(x, y, -z).ok_or("station tile")?;
        let ordinal = tile
            .ids()
            .iter()
            .enumerate()
            .find_map(|(n, &entry)| {
                let n = u8::try_from(n).ok()?;
                (map.facts().base_entry(pos, n, entry)?.appearance_id == appearance).then_some(n)
            })
            .ok_or("native station")?;
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(
            &crate::map::view::placement_key(pos, ordinal)
                .ok_or("station key")?
                .to_be_bytes(),
        );
        payload(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        }))
    };
    let water = station(bog, phase::BOG)?;
    let extinguish = station(fire, flame)?;
    let actor_cell = (i32::from(bog.0), i32::from(bog.1 + 1), i16::from(bog.2));
    let cells = map
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        actor_cell,
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        content_pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: actor_cell.0,
                y: actor_cell.1,
                floor: actor_cell.2,
            },
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    deps.bind_lease(fence).await?;
    let supported = [4, 6, 11, 15, 18];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &supported)
            .ok_or("craft offer selectable")?;
    // Other players' shared home kills, through the same credit owner as the save case.
    super::world_journey_day::publish(h, world, 1).await?;
    let day = h
        .root
        .world_changes(world, 1)
        .await?
        .ok_or("restored day")?;
    assert_eq!(day.thornfire_stage, phase::RESTORED);
    for (at, creature, _) in membership.homes(phase::RESTORED) {
        let ordinal = membership.home_ordinal(*at, creature).ok_or("home")?;
        let mut occurrence = world.as_bytes().to_vec();
        occurrence.extend_from_slice(admitted.channel_id.as_bytes());
        occurrence.extend_from_slice(&fence.scope_ownership_generation.get().to_be_bytes());
        occurrence.extend_from_slice(&u32::from(ordinal).to_be_bytes());
        occurrence.extend_from_slice(&1_u64.to_be_bytes());
        let event = CreditEvent {
            source_kind: 1,
            occurrence,
            credits: vec![(CounterKind::Thornfire, Credit::Kill(ordinal))],
            counter_generations: day.counter_generations,
            occurred_at_ms: 100,
            character: Some(fence.character_id),
        };
        assert!(matches!(
            h.root
                .credit_world_change_event(
                    &authority,
                    &h.node,
                    fence.runtime_scope,
                    fence.scope_ownership_generation,
                    1,
                    event
                )
                .await?,
            CreditOutcome::Applied { .. }
        ));
    }
    owner.reset_epoch = 2;
    super::world_journey_day::publish(h, world, owner.reset_epoch).await?;
    let burning = h.root.world_changes(world, 2).await?.ok_or("burning day")?;
    assert_eq!(burning.thornfire_stage, phase::BURNING);
    assert_eq!(
        burning.counter_progress[CounterKind::Thornfire.index()][1],
        0
    );

    let recipes: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../../content/craft/recipes.json"))?;
    let recipe = recipes["records"]
        .as_array()
        .ok_or("recipes")?
        .iter()
        .find(|r| r["identity"]["key"] == "oteryn:item-conversion.thornfire-prepared-bucket")
        .ok_or("bucket recipe")?;
    let operands = &recipe["recipe"]["operands"];
    let fluid = operands[0]["item_id"]["key"].as_str().ok_or("fluid")?;
    let bucket = operands[1]["item_id"]["key"].as_str().ok_or("bucket")?;
    let empty = format!("oteryn:item.tibia.i{}", phase::EMPTY_BUCKET);
    let filled = format!("oteryn:item.tibia.i{}", phase::FILLED_BUCKET);
    assert_eq!(operands[1]["output_item_id"]["key"], empty);
    super::item_look_fixtures::seed_main_backpack(h, &[(fluid, 1), (bucket, 1)]).await?;
    let inputs = backpack(h).await?;
    let (admitted, wrong, _) =
        exchange(&owner, admitted, 1, &water, Some(reference(bucket)?)).await?;
    assert!(
        matches!(
            wrong,
            UseDisposition::Rejected | UseDisposition::NothingToUse | UseDisposition::NotPossible
        ),
        "{wrong:?}"
    );
    assert_eq!(backpack(h).await?, inputs);
    let mix = payload(MapUseTarget::Item(NonZeroU64::MIN))?;
    let (admitted, mixed, _) = exchange_carried(
        &owner,
        admitted,
        2,
        &mix,
        Some(reference(fluid)?),
        Some(reference(bucket)?),
    )
    .await?;
    assert_eq!(mixed, UseDisposition::Committed);
    assert_eq!(backpack(h).await?, [(empty.clone(), 1)]);
    let (admitted, refilled, _) =
        exchange(&owner, admitted, 3, &water, Some(reference(&empty)?)).await?;
    assert_eq!(refilled, UseDisposition::Committed);
    assert_eq!(backpack(h).await?, [(filled.clone(), 1)]);
    let profile: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/items/thornfire-craft.json"
    ))?;
    let lifetime:i64=sqlx::query_scalar("SELECT duration_millis FROM game_spell_item_temporal_schedules WHERE definition_production_key=$1").bind(&filled).fetch_one(&h.pool).await?;
    assert_eq!(profile["decay_ms"], lifetime);
    let (x, y, z) = fire;
    let approach = (x - 1..=x + 1)
        .flat_map(|a| (y - 1..=y + 1).map(move |b| (a, b)))
        .find(|&(a, b)| {
            (a, b) != (x, y)
                && map.enterable(TilePos {
                    x: a,
                    y: b,
                    floor: -z,
                })
        })
        .ok_or("fire approach")?;
    super::explorer_society_journey_fixtures::relocate(
        &owner,
        &admitted,
        Position {
            x: approach.0,
            y: approach.1,
            floor: -z,
        },
    )
    .await?;
    let (admitted, used, _) =
        exchange(&owner, admitted, 4, &extinguish, Some(reference(&filled)?)).await?;
    assert_eq!(used, UseDisposition::Committed);
    assert_eq!(backpack(h).await?, [(empty.clone(), 1)]);
    let (_, repeat, _) =
        exchange(&owner, admitted, 5, &extinguish, Some(reference(&empty)?)).await?;
    assert!(
        matches!(
            repeat,
            UseDisposition::StaleState | UseDisposition::Rejected | UseDisposition::NothingToUse
        ),
        "{repeat:?}"
    );
    assert_eq!(backpack(h).await?, [(empty, 1)]);
    assert_eq!(
        h.root
            .world_changes(world, 2)
            .await?
            .ok_or("fire credit")?
            .counter_progress[CounterKind::Thornfire.index()][1],
        1
    );
    let progress:i64=sqlx::query_scalar("SELECT progress FROM game_character_achievement_progress WHERE character_id=encode($1,'hex')::uuid AND achievement_key=$2").bind(fence.character_id.as_bytes().as_slice()).bind("oteryn:achievement/firefighter").fetch_one(&h.pool).await?;
    assert_eq!(progress, 1);
    Ok(())
}
