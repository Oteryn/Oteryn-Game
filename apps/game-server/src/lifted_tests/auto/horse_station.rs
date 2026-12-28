//! The two Horse Station herds on the committed paddocks: one stable herd while the horses are
//! home, and none of it while they are out.
use crate::bestiary_postgres_harness::{TestResult, debug, id};
use crate::durability::world_event::creature_cycle::{HORSE_STATION, Projection};
use crate::foundation::{ChannelId, ChannelRuntimeV1, NodeId, WorldId};
use crate::map::overlay::TilePos;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_world_bundle_compiler::{compile, compile::KeyResolver, source};
use std::collections::BTreeMap;

#[test]
fn one_stable_herd_stands_in_the_paddocks_and_leaves_with_the_escape() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| exercise().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Horse Station thread failed")?
        .map_err(Into::into)
}

/// The horses of each stable cohort that stand in its paddock.
fn herds(owner: &ChannelRuntimeV1) -> TestResult<BTreeMap<(usize, String), usize>> {
    let mut herds = BTreeMap::new();
    for creature in owner.visible_entities().creatures {
        let at = creature.position;
        let Some(paddock) = HORSE_STATION.stable.iter().position(|cohort| {
            (i32::from(cohort.from[0])..=i32::from(cohort.to[0])).contains(&at.x)
                && (i32::from(cohort.from[1])..=i32::from(cohort.to[1])).contains(&at.y)
                && u16::try_from(at.floor) == Ok(cohort.from[2])
        }) else {
            continue;
        };
        let snapshot = owner.companion_snapshot(creature.actor).map_err(debug)?;
        let key = snapshot.state.policy.definition_key.as_str().to_owned();
        *herds.entry((paddock, key)).or_insert(0) += 1;
    }
    Ok(herds)
}

fn exercise() -> TestResult {
    let world = WorldId::decode(&id(71))?;
    let channel = ChannelId::decode(&id(72))?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let gameplay = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let map = paddocks(world)?(channel)?;
    let cells = map.movement_cells(pin.qualified_room().movement_cells())?;
    let start = map.start();
    let mut owner = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        NodeId::decode(&id(74))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
        ),
    )
    .map_err(debug)?;
    gameplay
        .install_companion_policies(&mut owner)
        .map_err(debug)?;
    let project = |owner: &mut ChannelRuntimeV1, cycle_generation, wave| {
        oteryn_gameplay_world::creature_cycle::project(
            owner,
            &cells,
            HORSE_STATION,
            Projection {
                cycle_generation,
                wave,
            },
        )
        .map_err(debug)
    };

    let expected: BTreeMap<_, _> = HORSE_STATION
        .stable
        .iter()
        .enumerate()
        .flat_map(|(paddock, cohort)| {
            cohort
                .creatures
                .iter()
                .map(move |&(key, count)| ((paddock, key.to_owned()), usize::from(count)))
        })
        .collect();
    // Every supervision tick projects again: the herd stays one herd.
    for _ in 0..3 {
        project(&mut owner, 0, None)?;
        assert_eq!(herds(&owner)?, expected);
        assert!(
            owner.spawn_point_creatures().is_empty(),
            "the herd has no respawn homes"
        );
    }
    project(&mut owner, 1, Some(0))?;
    assert!(
        herds(&owner)?.is_empty(),
        "an escaped herd leaves its paddocks empty"
    );
    project(&mut owner, 2, None)?;
    assert_eq!(herds(&owner)?, expected, "the herd is home again");
    Ok(())
}

fn paddocks(
    world: WorldId,
) -> TestResult<impl Fn(ChannelId) -> TestResult<crate::map::boot::BundleWorld>> {
    use oteryn_world_bundle::bundle::{BuildClass, Family, Identity};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let project = source::project_regions(&root, &[(126, 125), (128, 125)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity: Identity {
                project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
                world_schema_version: "world-schema-1".into(),
                content_revision: "horse-station".into(),
                ..Identity::default()
            },
            world: source::world_extent(&root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: Vec::new(),
            families: &project.families,
        },
        &registry,
    )?;
    let pins = crate::map::boot::BootPins {
        map_revision: format!(
            "sha256:{}",
            compiled
                .digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ),
        bundle: crate::map::BundlePins {
            digest: compiled.digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "horse-station".into(),
            production: false,
        },
        // Retained STEP survey anchor, just north of the Palomino paddock.
        start: TilePos {
            x: 32442,
            y: 32229,
            floor: -7,
        },
    };
    Ok(move |channel| {
        let checked = crate::map::boot::check(compiled.bytes.clone(), pins.clone())?;
        Ok(checked.boot(world, channel, |key| {
            let compile::Resolution::Resolved(Family::Item, id) = registry.resolve(key) else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: std::num::NonZeroU32::new(id.checked_add(1)?)?,
                solid: registry.solid_stated(key).then(|| registry.solid(key)),
                blocks_projectile: registry.solid(key),
                pickupable: false,
                door: false,
            })
        })?)
    })
}
