//! The start of exercise training from its window, over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        live_client_tests::{
            Live,
            batch17_script::{Answer, Played, fault},
            texts,
        },
        parts::Cell,
    },
};
use bevy::input_focus::InputFocus;
use oteryn_session::{
    ActorPosition,
    property_services::loop_training::{
        self as wire, CAPABILITY_TRAINING_V1, COMMAND_TYPE_EXERCISE_TRAINING, ExerciseIntent,
        TrainingResult,
    },
    test_support::wire::{
        DomainSnapshot, item_view,
        world_map::{
            CAPABILITY_WORLD_MAP_VIEW_V1, MapDefinition, MapItem, MapOrigin, MapTile,
            MapViewHeader, SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1, STATE_DOMAIN_WORLD_MAP_VIEW,
            WorldMapViewSnapshot, encode_world_map_snapshot,
        },
    },
};

/// The row that reads this in list `list` of the window.
fn row(app: &mut App, list: usize, part: &str) -> Option<Entity> {
    let world = app.world_mut();
    let cells: Vec<(Entity, Entity)> = world
        .query::<(Entity, &Cell)>()
        .iter(world)
        .map(|(entity, cell)| (entity, cell.list()))
        .collect();
    cells.into_iter().find_map(|(cell, at)| {
        let shown = world.get::<native::Rows>(at)?.list == list;
        (shown && texts(world, cell).contains(part)).then_some(cell)
    })
}

/// What the character carries and sees at the join: a training weapon and a dummy.
fn joined() -> TestResult<[Vec<u8>; 3]> {
    let item = |handle: u64, definition: u32| -> TestResult<_> {
        Ok(oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        })
    };
    let inventory = item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(item(299, 2854)?),
        entries: vec![item(300, 28552)?],
        ..item_view::CharacterInventory::default()
    })
    .map_err(fault)?;
    let container =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    // The map of the join, whose content and place are those of `Server::admit`.
    let map = encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [17; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            first_visible_floor: 7,
        },
        tiles: vec![MapTile {
            position: ActorPosition {
                x: 101,
                y: 100,
                floor: 7,
            },
            items: vec![MapItem {
                definition: MapDefinition::Item(28558.try_into()?),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::Handle(7.try_into()?),
                appearance_id: 0,
            }],
            more: false,
            ground_speed: 0,
        }],
    })
    .map_err(fault)?;
    Ok([inventory, container, map])
}

fn domains<'a>(inventory: &'a [u8], container: &'a [u8], map: &'a [u8]) -> [DomainSnapshot<'a>; 3] {
    [
        DomainSnapshot {
            domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            revision: 1,
            snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
            payload: inventory,
        },
        DomainSnapshot {
            domain_id: item_view::STATE_DOMAIN_OPEN_CONTAINER,
            revision: 1,
            snapshot_type: item_view::SNAPSHOT_TYPE_OPEN_CONTAINER_V1,
            payload: container,
        },
        DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
            revision: 1,
            snapshot_type: SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
            payload: map,
        },
    ]
}

fn start(played: &mut Played) -> TestResult<ExerciseIntent> {
    played.press("Start")?;
    let payload = played.sent(COMMAND_TYPE_EXERCISE_TRAINING)?;
    Ok(wire::decode_exercise_training(&payload).map_err(fault)?)
}

/// `loop_training/wire.rs` of the dispatch starts the training and refuses a second start while
/// it runs.
#[test]
fn a_start_names_weapon_and_dummy_and_a_refused_one_keeps_the_charges() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let [inventory, container, map] = joined()?;
            let mut running = false;
            let mut played = Played::new(
                size,
                &[
                    4,
                    6,
                    CAPABILITY_WORLD_MAP_VIEW_V1,
                    21,
                    CAPABILITY_TRAINING_V1,
                ],
                &domains(&inventory, &container, &map),
                move |kind, _| {
                    if kind != COMMAND_TYPE_EXERCISE_TRAINING {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    if std::mem::replace(&mut running, true) {
                        let refused = wire::encode_training_result(TrainingResult::REFUSED);
                        return Ok(Answer::reject(refused.map_err(fault)?));
                    }
                    let started = wire::encode_training_result(TrainingResult {
                        disposition: 1,
                        revision: 5,
                        pool_seconds: 0,
                        charges: 499,
                    });
                    Ok(Answer::accept(started.map_err(fault)?))
                },
            )?;
            played.client.wait("training in this session", |app| {
                Live::play(app).is_some_and(|play| play.link.training_panel().selected)
            })?;
            played
                .client
                .app
                .world_mut()
                .resource_mut::<InputFocus>()
                .clear();
            played.client.press_chord("CTRL+ALT+N")?;
            for (list, name, item) in [
                (1, "the exercise weapon", "Item 28552"),
                (2, "the exercise dummy", "Item 28558"),
            ] {
                played
                    .client
                    .option_press(name, |app| row(app, list, item))?;
            }

            let wanted = ExerciseIntent::Start {
                weapon: 300.try_into()?,
                dummy: 7.try_into()?,
            };
            assert_eq!(start(&mut played)?, wanted);
            played.reads("Exercise training is running")?;
            played.reads("Remaining charges: 499")?;

            assert_eq!(start(&mut played)?, wanted);
            played.reads("The server refused the training request")?;
            played.reads("Remaining charges: 499")?;
        }
        Ok(())
    })
}

#[test]
fn the_window_opens_with_the_level_and_the_way_of_each_skill() -> TestResult {
    use crate::bevy_shell::game_ui::parts::Progress;
    use oteryn_client_runtime::skill_progress::{
        COMMAND_TYPE_SKILL_PROGRESS_QUERY, SkillProgressSnapshot,
    };
    scenario(|| {
        for size in SIZES {
            let [inventory, container, map] = joined()?;
            let mut played = Played::new(
                size,
                &[
                    4,
                    6,
                    18,
                    21,
                    CAPABILITY_TRAINING_V1,
                    279,
                    wire::CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
                ],
                &domains(&inventory, &container, &map),
                move |kind, _| match kind {
                    wire::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS => {
                        let skills = wire::OfflineTrainingSkills {
                            levels: [12, 10, 11, 65, 13, 14],
                            pool_minutes: 720,
                        };
                        Ok(Answer::accept(skills.encode()))
                    }
                    COMMAND_TYPE_SKILL_PROGRESS_QUERY => {
                        let mut own = SkillProgressSnapshot::default();
                        own.skills[3].percent = 2_500;
                        Ok(Answer::accept(own.encode().ok_or("skills")?))
                    }
                    _ => Ok(Answer::reject(Vec::new())),
                },
            )?;
            played.client.wait("training in this session", |app| {
                Live::play(app).is_some_and(|play| play.link.training_panel().choice_selected)
            })?;
            played
                .client
                .app
                .world_mut()
                .resource_mut::<InputFocus>()
                .clear();
            played.client.press_chord("CTRL+ALT+N")?;
            // Nobody pressed "Compare skills".
            played.client.wait("the sword skill", |app| {
                let world = app.world_mut();
                world
                    .query::<&Progress>()
                    .iter(world)
                    .any(|bar| bar.text == "Sword 65" && bar.value == 25)
            })?;
            played.reads("While logged out, you can train one of these skills")?;
            // A button stands beside each skill, and no statue is asked for.
            let mut trains = 0;
            played.client.wait("six Train buttons", |app| {
                let world = app.world_mut();
                let words: Vec<_> = world
                    .query::<&Text>()
                    .iter(world)
                    .map(|text| text.0.clone())
                    .collect();
                assert!(!words.iter().any(|text| text.contains("statue nearby")));
                trains = words.iter().filter(|text| *text == "Train").count();
                trains == 6
            })?;
            played.client.option_press("Train beside Sword", |app| {
                let world = app.world_mut();
                let bar = world
                    .query::<(Entity, &Progress)>()
                    .iter(world)
                    .find_map(|(entity, bar)| bar.text.starts_with("Sword").then_some(entity))?;
                // The bar stands in its place, and that in the row of the skill.
                let row = world
                    .get::<ChildOf>(world.get::<ChildOf>(bar)?.parent())?
                    .parent();
                let mut children = world.get::<Children>(row)?.iter();
                children.find(|child| world.get::<bevy::ui_widgets::Button>(*child).is_some())
            })?;
            let chosen = played.sent(wire::COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE)?;
            let wanted = oteryn_client_ui::training::choose(wire::OfflineTrainingSkill::ALL[3]);
            assert_eq!(chosen, wanted.payload);
        }
        Ok(())
    })
}
