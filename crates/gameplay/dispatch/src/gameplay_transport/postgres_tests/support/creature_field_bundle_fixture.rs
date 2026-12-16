//! Shared bundle setup for creature fields and tile-conditioned creature ticks.
use super::fixture::debug;
use super::{Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ExactActorRef, MovementLocalPosition};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

fn at(x: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y: 0, floor: 7 }
}

pub(super) fn bundle_creature_dependencies(
    original: Dependencies,
    active: &crate::content::ActiveGeneration,
    pin: &crate::content::NativeEntryContentPin,
    second_tile_pz: bool,
    tile_heal: Option<&oteryn_gameplay_encounter_rules::self_heal::tile_tick::TileHealRule>,
) -> TestResult<(Dependencies, [ExactActorRef; 2])> {
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let coin_key = "oteryn:item.tibia.i3031";
    let item_index = native.item_index().ok_or("native Item index")?;
    let coin_revision = item_index
        .revision(coin_key)
        .ok_or("native coin revision")?;
    let coin_reference = item_index
        .definition_ref("Item", coin_key, coin_revision)
        .ok_or("native coin reference")?;
    let (bytes, mut bundle_pin) = crate::map::boot::tests::bundle();
    let mut data = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    data.manifest.palette[0].key = "oteryn:terrain.tibia.i100".into();
    data.manifest.palette[4].key = coin_key.into();
    data.manifest.palette[4].id = coin_reference.get() - 1;
    // Existing bundle fixture, with one loose coin on each independently flagged tile.
    // The second creature's tile is a protection zone only when the case asks for one.
    for (index, flags) in [(1, 0), (2, u32::from(second_tile_pz))] {
        data.sectors[0].tiles[index].flags = flags;
        data.sectors[0].tiles[index]
            .items
            .push(oteryn_world_bundle::sector::Item {
                palette: 4,
                depth: 0,
                attrs: Default::default(),
            });
    }
    if let Some(rule) = tile_heal {
        let mut rune = data.manifest.palette[0].clone();
        rune.key = format!("oteryn:terrain.tibia.i{}", rule.item_id);
        rune.id = 3;
        let index = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(rune);
        for tile in &mut data.sectors[0].tiles[1..=2] {
            tile.items.truncate(1);
        }
        data.sectors[0].tiles[1].items[0].palette = index;
    }
    let bytes = oteryn_world_bundle::writer::write(&data.manifest, &data.sectors, &data.spawns)
        .map_err(debug)?;
    bundle_pin.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &bundle_pin).map_err(debug)?;
    let world = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: bundle_pin,
            start: crate::map::overlay::TilePos {
                x: 1,
                y: 0,
                floor: -7,
            },
        },
        original.admitted.world_id,
        original.admitted.channel_id,
        |key| match key {
            "item:box" => Some(crate::map::facts::ItemDefinition {
                reference: std::num::NonZeroU32::new(1)?,
                solid: Some(true),
                pickupable: false,
                blocks_projectile: true,
                door: false,
            }),
            "oteryn:item.tibia.i3031" => {
                let index = native.item_index()?;
                let revision = index.revision(key)?;
                let policy = native.item_policy(key, revision)?;
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.record().semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: index.definition_ref("Item", key, revision)?,
                    solid: Some(false),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    blocks_projectile: false,
                    door: false,
                })
            }
            _ => None,
        },
    )
    .map_err(debug)?;
    let entry = pin.qualified_room();
    let room = entry
        .bundle_view(
            world
                .movement_cells(entry.movement_cells())
                .map_err(debug)?,
            world.frame_binding_digest(original.admitted.world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 1,
                y: 0,
                floor: 7,
            },
        )
        .ok_or("bundle combat view")?;
    let channel_pin = ChannelContentPin::from_activation(
        original.admitted.world_id,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (1, 0, 7),
    );
    let mut deps = Dependencies::with_content_and_capacity(channel_pin, room, original.spells, 8)?;
    deps.combat_room = Some(deps.room.clone());
    let runtime = deps.runtime.get_mut();
    native.install_companion_policies(runtime).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    use oteryn_world_bundle::spawn::{Creature, Direction, Period, Point, Source, Table};
    let source = Table {
        creatures: vec![Creature {
            key: tile_heal
                .map_or("oteryn:creature.rat", |rule| &rule.creature)
                .into(),
            period: Period::All,
        }],
        sources: vec![Source {
            key: "oteryn:spawn/bundle-field-zones".into(),
            floor: -7,
            x: 2,
            y: 0,
            points: [2, 3]
                .into_iter()
                .map(|x| Point {
                    weight: None,
                    creature: 0,
                    x,
                    y: 0,
                    direction: Direction::West,
                    respawn_ms: 60_000,
                    boss_policy: None,
                })
                .collect(),
        }],
    };
    let facts = crate::map::boot::table_activation_spawns(&source, |key| {
        let policy = runtime.companion_policy(key).ok()?;
        Some((
            u64::try_from(policy.maximum_health).ok()?,
            policy.blocked_by_nearby_players,
        ))
    })
    .ok_or("native source spawn policies")?;
    runtime
        .begin_activation_spawn_sources(facts)
        .map_err(debug)?;
    assert_eq!(
        runtime
            .realize_activation_spawn_window(0)
            .map_err(debug)?
            .realized,
        2
    );
    let actors: [ExactActorRef; 2] = runtime
        .visible_entities()
        .creatures
        .into_iter()
        .map(|visible| visible.actor)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "two source-spawned creatures")?;
    for (ordinal, actor) in actors.iter().enumerate() {
        assert_eq!(
            runtime
                .read_actor_position(*actor)
                .map_err(debug)?
                .position(),
            at(i32::try_from(ordinal + 2)?)
        );
    }
    Ok((deps, actors))
}
