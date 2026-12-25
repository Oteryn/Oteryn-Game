use super::*;
use crate::gameplay_transport::actor_spell::tests::runtime_with_player;
use crate::map::boot::{self, BundleCollisionIndexExt};
use crate::map::view::MapFacts;
use oteryn_gameplay_content::content::creature_policy::{
    CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureExactRatio, CreatureFlags,
};
use std::num::NonZeroU32;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

const HERE: TilePos = TilePos {
    x: 6,
    y: 0,
    floor: -7,
};
const KEEPER: &str = "oteryn:creature.the_keeper";

/// A map whose tile [`HERE`] shows `first` and which also knows `second`.
fn booted(first: u16, second: u16, actor: ExactActorRef) -> Result<boot::BundleWorld, BoxError> {
    let first = format!("oteryn:item.tibia.i{first}");
    let second = format!("oteryn:item.tibia.i{second}");
    let (bytes, pins) = boot::tests::bundle_with_item_ids((&first, 0), (&second, 1));
    let base = crate::map::load(&bytes, &pins).map_err(|error| format!("{error:?}"))?;
    boot::boot(
        &bytes,
        &boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: HERE,
        },
        actor.world_id(),
        actor.channel_id().ok_or("channel")?,
        |candidate| {
            Some(crate::map::facts::ItemDefinition {
                reference: NonZeroU32::new(if candidate == first {
                    1
                } else if candidate == second {
                    2
                } else {
                    return None;
                })?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(|error| format!("{error:?}").into())
}

fn at_here() -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(HERE.x),
        y: i32::from(HERE.y),
        floor: -i16::from(HERE.floor),
    }
}

fn shown(map: &BundleMap) -> Result<u16, BoxError> {
    Ok(map
        .facts
        .base_entry(HERE, 1, 0)
        .ok_or("base object")?
        .appearance_id)
}

fn creature(
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    health: i64,
) -> Result<ExactActorRef, BoxError> {
    let digest = runtime.content_pin().server_artifact_digest();
    runtime.install_companion_policies(CompiledCreaturePolicies::from_active_artifact(
        digest,
        vec![CompiledCreaturePolicy {
            definition_key: key.into(),
            definition_revision: "fixture:1".into(),
            display_name: "The Keeper".into(),
            maximum_health: health,
            forge_difficulty: None,
            base_speed: 220,
            outfit_look_type: 21,
            object_look_type: None,
            summonable: false,
            convinceable: false,
            mana_cost: None,
            is_familiar: false,
            condition_immunities: vec![],
            defense: Some(0),
            armor: Some(0),
            mitigation: Some(CreatureExactRatio {
                numerator: 0,
                denominator: 1,
            }),
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
        }],
    )?)?;
    let actor = runtime
        .admit_pinned_monster_lab_creature(at_here(), key, health)
        .map_err(|error| format!("{error:?}"))?;
    runtime.install_creature_policy(actor, key)?;
    Ok(actor)
}

fn row(creature: &str, harm_radius: u8) -> Result<CreatureStep, BoxError> {
    // Crystal wrath_of_the_emperor/movements_keeper.lua:20-22.
    Ok(serde_json::from_value(serde_json::json!({
        "key": "oteryn:creature-step/wrath/crystal-field",
        "creature": creature, "appearance": 11378,
        "outcomes": [{"weight": 1, "radius": harm_radius,
            "harm": {"element": "physical", "minimum": 6000, "maximum": 8000, "effect": 51},
            "becomes": {"appearance": 11379, "minimum_ms": 10000, "maximum_ms": 30000}}],
        "sources": ["fixture"]
    }))?)
}

fn health(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Result<i64, BoxError> {
    Ok(i64::try_from(
        runtime.live_creature_health(actor).ok_or("creature")?,
    )?)
}

/// Runs `check` with a runtime, one player and the map of [`booted`].
macro_rules! with_map {
    ($seed:expr, $first:expr, $second:expr, |$map:ident, $runtime:ident| $check:block) => {{
        let ($runtime, player, _) = runtime_with_player($seed);
        let world = booted($first, $second, player)?;
        let room = crate::content::qualify_native_entry_room(player.world_id())
            .map_err(|error| format!("{error:?}"))?;
        let cells = world
            .movement_cells(room.movement_cells())
            .map_err(|error| format!("{error:?}"))?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(collision) =
            cells.index()
        else {
            return Err("bundle collision".into());
        };
        let $map = collision.map();
        $check
    }};
}

#[test]
fn the_crystal_field_hits_its_creature_once_and_grows_back() -> Result<(), BoxError> {
    with_map!(0x74, 11378, 11379, |map, runtime| {
        let mut runtime = runtime;
        let keeper = creature(&mut runtime, KEEPER, 30_000)?;
        let mut states = ChannelSpellStates::default();
        let mut enter = |runtime: &mut ChannelRuntimeV1, rows: &[CreatureStep], now| {
            let entries = tile_entries(map, at_here())
                .map(|tile| tile.entries)
                .unwrap_or_default();
            creature_entered(
                &mut states,
                runtime,
                map,
                rows,
                (keeper, at_here()),
                &entries,
                now,
            );
        };
        enter(&mut runtime, &[row("oteryn:creature.rat", 0)?], 1_000_000);
        assert_eq!(shown(map)?, 11378, "another creature changes nothing");
        assert_eq!(health(&runtime, keeper)?, 30_000);
        let rows = [row(KEEPER, 0)?];
        enter(&mut runtime, &rows, 1_000_001);
        let first = health(&runtime, keeper)?;
        assert!((22_000..=24_000).contains(&first), "{first}");
        assert_eq!(shown(map)?, 11379);
        enter(&mut runtime, &rows, 1_000_002);
        assert_eq!(
            health(&runtime, keeper)?,
            first,
            "the burnt field is harmless"
        );
        let due = map
            .facts
            .next_movement_decay_time()
            .ok_or("no way back")?;
        assert!((11_000_001..=31_000_001).contains(&due), "{due}");
        map.facts.expire_movement_items(due);
        assert_eq!(shown(map)?, 11378);
        Ok(())
    })
}

/// Crystal dangerous_depth/movements_gnome_avalanche.lua:7-12: the first creature of every tile.
#[test]
fn an_area_hit_reaches_its_own_creature_too() -> Result<(), BoxError> {
    with_map!(0x75, 11378, 11379, |map, runtime| {
        let mut runtime = runtime;
        let keeper = creature(&mut runtime, KEEPER, 30_000)?;
        let mut states = ChannelSpellStates::default();
        let entries = tile_entries(map, at_here()).ok_or("tile")?.entries;
        creature_entered(
            &mut states,
            &mut runtime,
            map,
            &[row(KEEPER, 6)?],
            (keeper, at_here()),
            &entries,
            1_000_000,
        );
        assert!((22_000..=24_000).contains(&health(&runtime, keeper)?));
        Ok(())
    })
}

/// Crystal wrath_of_the_emperor/globalevents_crate.lua:18-45: every ten seconds.
#[test]
fn a_toggle_turns_every_interval_and_creates_a_missing_object() -> Result<(), BoxError> {
    let toggle = |x: u16| -> Result<TimedToggle, BoxError> {
        Ok(serde_json::from_value(serde_json::json!({
            "key": "oteryn:timed-toggle/wrath/trapdoors", "first": 11257, "second": 11258,
            "interval_ms": 10000, "positions": [{"x": x, "y": 0, "floor": -7}],
            "sources": ["fixture"]
        }))?)
    };
    with_map!(0x76, 11257, 11258, |map, _runtime| {
        let placed = [toggle(HERE.x)?];
        let mut cycle = Toggles::new(&placed, 5);
        cycle.tick(map, 5);
        assert_eq!(shown(map)?, 11258);
        cycle.tick(map, 10_000_004);
        assert_eq!(shown(map)?, 11258);
        assert_eq!(cycle.next_due(), Some(10_000_005));
        cycle.tick(map, 10_000_005);
        assert_eq!(shown(map)?, 11257);

        let empty = TilePos { x: 5, ..HERE };
        let missing = [toggle(empty.x)?];
        let mut cycle = Toggles::new(&missing, 0);
        for (now, appearance) in [(0, 11257), (10_000_000, 11258), (20_000_000, 11257)] {
            cycle.tick(map, now);
            let made = map.facts.movement_items(empty);
            assert_eq!(made.len(), 1);
            assert_eq!(made[0].facts.appearance_id, appearance);
        }
        Ok(())
    })
}
