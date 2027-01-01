//! Every order of the battle list, chosen in the menu of the list while creatures move, over the wire.
use super::super::battle::RowCaption;
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    EntityDisplayName, SessionError,
    test_support::wire::{entity_names, world_spatial, world_spatial_entities as spatial},
};

const CAPABILITIES: [u32; 4] = [
    spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    spatial::CAPABILITY_NATIVE_CREATURE_ICONS_V1,
    spatial::CAPABILITY_CREATURE_HEALTH_HIDDEN_V1,
];

/// The entry of the menu, the list at first, and the list after the Bear has walked away and
/// the Amazon is wounded.
type Order = (&'static str, [&'static str; 4], [&'static str; 4]);

/// The player "Ally" stands beside the player and has full health. `game_battle/battle.lua`
/// has these eight orders; its age is the order of appearance, which a step does not change.
const ORDERS: [Order; 8] = [
    (
        "Sort Descending by Display Time",
        ["Bear", "Amazon", "Cyclops", "Ally"],
        ["Bear", "Amazon", "Cyclops", "Ally"],
    ),
    (
        "Sort Ascending by Distance",
        ["Ally", "Bear", "Cyclops", "Amazon"],
        ["Ally", "Cyclops", "Amazon", "Bear"],
    ),
    (
        "Sort Descending by Distance",
        ["Amazon", "Cyclops", "Bear", "Ally"],
        ["Bear", "Amazon", "Cyclops", "Ally"],
    ),
    (
        "Sort Ascending by Name",
        ["Ally", "Amazon", "Bear", "Cyclops"],
        ["Ally", "Amazon", "Bear", "Cyclops"],
    ),
    (
        "Sort Descending by Name",
        ["Cyclops", "Bear", "Amazon", "Ally"],
        ["Cyclops", "Bear", "Amazon", "Ally"],
    ),
    (
        "Sort Ascending by % Hit Points",
        ["Cyclops", "Bear", "Amazon", "Ally"],
        ["Amazon", "Cyclops", "Bear", "Ally"],
    ),
    (
        "Sort Descending by % Hit Points",
        ["Ally", "Amazon", "Bear", "Cyclops"],
        ["Ally", "Bear", "Cyclops", "Amazon"],
    ),
    (
        "Sort Ascending by Display Time",
        ["Ally", "Cyclops", "Amazon", "Bear"],
        ["Ally", "Cyclops", "Amazon", "Bear"],
    ),
];

const fn id(byte: u8) -> [u8; 16] {
    let mut id = [byte; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn monster(number: u8, name: &str, [x, y]: [i32; 2], health_percent: u8) -> WorldSpatialEntity {
    WorldSpatialEntity {
        entity: EntityRef {
            identity: id(number),
            generation: 3,
        },
        display_name: EntityDisplayName::new(name).ok(),
        position: ActorPosition { x, y, floor: 7 },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent,
        },
        ..row(7)
    }
}

/// The world as the server changes it, from one revision to the next.
struct Scenery {
    live: Live,
    revision: u64,
}

impl Scenery {
    fn change(
        &mut self,
        enter: Vec<WorldSpatialEntity>,
        update: Vec<WorldSpatialEntity>,
    ) -> TestResult {
        let changed: Vec<_> = enter.iter().chain(&update).copied().collect();
        let delta = spatial::encode_world_spatial_entities_delta_with_fields(
            &spatial::WorldSpatialEntitiesDelta {
                content_generation: [17; 32],
                actor_position: ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
                enter,
                update,
                leave: Vec::new(),
            },
            spatial::EntityFields::selected(&CAPABILITIES),
            &spatial::EntityLights::new(),
        )
        .map_err(SessionError::WorldSpatial)?;
        self.live.server.push(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            self.revision,
            spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &delta,
        )?;
        self.revision += 1;
        self.live.client.wait("the change", |app| {
            Live::play(app).is_some_and(|play| {
                let actors = play.link.battle_panel().visible_actors;
                changed.iter().all(|wanted| {
                    actors.iter().any(|actor| {
                        (actor.entity, actor.position, actor.detail)
                            == (wanted.entity, wanted.position, wanted.detail)
                    })
                })
            })
        })
    }
}

/// The names on the battle list from top to bottom.
fn listed(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut rows: Vec<_> = world
        .query_filtered::<(&Text, &bevy::ui::UiGlobalTransform), With<RowCaption>>()
        .iter(world)
        .map(|(text, place)| (place.translation.y, text.0.clone()))
        .collect();
    rows.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    rows.into_iter().map(|(_, name)| name).collect()
}

fn shows(live: &mut Live, what: &str, expected: &[&str]) -> TestResult {
    let mut seen = Vec::new();
    live.client
        .wait("the order", |app| {
            seen = listed(app);
            seen == expected
        })
        .map_err(|error| format!("{what}: {error}; shown {seen:?}, expected {expected:?}").into())
}

fn command_button(app: &mut App, wanted: impl Fn(&Command) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.command).then_some(entity))
}

fn choose(live: &mut Live, wanted: &str) -> TestResult {
    let client = &mut live.client;
    client.click("the list menu", |app| {
        command_button(app, |command| matches!(command, Command::BattleMenu))
    })?;
    client.choose(wanted)
}

#[test]
fn every_battle_order_holds_after_a_creature_walks_and_another_is_wounded() -> TestResult {
    scenario(|| {
        // The numbers are not in the order of any list.
        let cyclops = monster(8, "Cyclops", [103, 100], 40);
        let amazon = monster(9, "Amazon", [105, 100], 90);
        let bear = monster(7, "Bear", [100, 102], 60);
        let walked = monster(7, "Bear", [94, 100], 60);
        let wounded = monster(9, "Amazon", [105, 100], 20);
        let mut world = Scenery {
            live: Live::new(SIZES[1], &CAPABILITIES, &[])?,
            revision: 1,
        };
        for entity in [cyclops, amazon, bear] {
            world.change(vec![entity], Vec::new())?;
        }
        shows(
            &mut world.live,
            "the order of a new list",
            &["Ally", "Cyclops", "Amazon", "Bear"],
        )?;
        for (order, first, then) in ORDERS {
            choose(&mut world.live, order)?;
            shows(&mut world.live, order, &first)?;
            world.change(Vec::new(), vec![walked, wounded])?;
            // The list follows in the frame after the change.
            world.live.client.app.update();
            shows(&mut world.live, order, &then)?;
            world.change(Vec::new(), vec![bear, amazon])?;
        }
        Ok(())
    })
}
