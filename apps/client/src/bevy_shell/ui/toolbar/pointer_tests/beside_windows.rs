//! Playing on beside the open windows, as OTClient lets the player do: only the market and the
//! stash call `lock()` there. The loop runs over every entry of the toolbar's table.
use super::{
    batch26_every_button::{changed, layers, window_of, windows},
    *,
};
use crate::{
    bevy_shell::{click_harness::player_keys::PlayerKey, ui::toolbar::grid::entries},
    input::StepDir,
    play::MovementKeys,
};
use bevy::{input_focus::InputFocus, text::EditableText};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_renderer::TileCoord;
use oteryn_session::ActorPosition;

const PARTS: usize = 4;

/// The windows that take the whole input: OTClient's two, the question of the channel change
/// and the help lens, whose next click explains a control.
const LOCKS: [&str; 4] = [
    "shell.market",
    "stash",
    "shell.change_channel",
    "tibia.lens_help",
];

fn game(buttons: &[&str]) -> TestResult<Client> {
    let client = Client::new(SIZES[1], |owner, outbox| {
        owner.settings.preferences.toolbar_order =
            Some(buttons.iter().map(|id| (*id).to_owned()).collect());
        owner.settings.preferences.controls.movement = MovementKeys::ArrowsAndWasd;
        outbox.bevy_report_selected(true);
        outbox.bevy_analyser_initialize();
        outbox.bevy_prey_initialize(true);
        outbox.bevy_target_walk_selected();
        Ok(())
    })?;
    // The letters walk until the player writes.
    client.link()?.chat_set_mode(ComposerMode::Auto);
    Ok(client)
}

/// Opens the window of the button.
fn open(client: &mut Client, id: &'static str) -> TestResult {
    let before = windows(&mut client.app);
    client.click(id, |app| find(app, id))?;
    client.wait("its window to open", |app| {
        window_of(id).is_none_or(|window| changed(app, &before).contains(&window))
    })?;
    // The player leaves a search field that the window focuses by itself.
    client.app.update();
    client.app.world_mut().resource_mut::<InputFocus>().clear();
    Ok(())
}

/// Presses W; the steps that leave within a few frames.
fn walk(client: &mut Client) -> TestResult<Vec<StepDir>> {
    client.drain();
    client.player_key(PlayerKey::W)?;
    let mut steps = Vec::new();
    for _ in 0..5 {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            steps.extend(client.outbox.fixture_step_command(command));
        }
    }
    Ok(steps)
}

fn walks_beside(id: &'static str) -> TestResult {
    let mut client = game(&[id])?;
    open(&mut client, id)?;
    let steps = walk(&mut client)?;
    let wanted: &[StepDir] = if LOCKS.contains(&id) {
        &[]
    } else {
        &[StepDir::North]
    };
    if steps != wanted {
        return Err(format!("the walk key sent {steps:?}, not {wanted:?}").into());
    }
    Ok(())
}

fn part(part: usize) -> TestResult {
    scenario(move || {
        let ids = entries().map(|(_, id, _)| id).chain(["Store"]);
        let faults: Vec<String> = ids
            .skip(part)
            .step_by(PARTS)
            .filter_map(|id| {
                let fault = walks_beside(id).err()?;
                Some(format!("{id}: {fault}"))
            })
            .collect();
        if faults.is_empty() {
            Ok(())
        } else {
            Err(faults.join("\n").into())
        }
    })
}

#[test]
fn the_player_walks_beside_every_open_window_part_1_of_4() -> TestResult {
    part(0)
}

#[test]
fn the_player_walks_beside_every_open_window_part_2_of_4() -> TestResult {
    part(1)
}

#[test]
fn the_player_walks_beside_every_open_window_part_3_of_4() -> TestResult {
    part(2)
}

#[test]
fn the_player_walks_beside_every_open_window_part_4_of_4() -> TestResult {
    part(3)
}

/// The options work the same way; only the question to forget the sign-in locks there.
#[test]
fn the_player_walks_beside_the_open_options() -> TestResult {
    scenario(|| {
        let mut client = game(&[])?;
        client.click("Options", |app| find(app, "Options"))?;
        client.app.update();
        client.app.world_mut().resource_mut::<InputFocus>().clear();
        assert_eq!(walk(&mut client)?, [StepDir::North]);
        Ok(())
    })
}

/// A click on the map that the window leaves free walks there; the window stays open.
#[test]
fn a_click_on_the_free_map_walks_beside_the_forge() -> TestResult {
    scenario(|| {
        let mut client = game(&["forge"])?;
        open(&mut client, "forge")?;
        client.drain();
        let mut clicked = None;
        for (x, y) in (94..=106).flat_map(|x| (95..=105).map(move |y| (x, y))) {
            if (x, y) == (100, 100) {
                continue;
            }
            let point = client.tile_pixel(TileCoord::new(x, y))?;
            // An error means that something covers the tile; nothing was pressed then.
            if client.click_world(point).is_ok() {
                clicked = Some(ActorPosition { x, y, floor: 7 });
                break;
            }
        }
        let clicked = clicked.ok_or("the forge covers the whole map")?;
        let goal = client.command("walk", |command| match command {
            PlayCommand::TargetWalk(goal) => Some(goal),
            _ => None,
        })?;
        assert_eq!(goal, clicked);
        assert_eq!(layers(&mut client.app), ["forge"]);
        Ok(())
    })
}

/// Escape closes the front window alone, then the next one, and does not reach the game.
#[test]
fn escape_closes_the_front_window_first() -> TestResult {
    scenario(|| {
        let mut client = game(&["forge", "bug"])?;
        let before = windows(&mut client.app);
        open(&mut client, "forge")?;
        open(&mut client, "bug")?;
        client.drain();
        client.player_key(PlayerKey::ESCAPE)?;
        client.wait("the report to close", |app| {
            changed(app, &before) == ["forge"]
        })?;
        client.player_key(PlayerKey::ESCAPE)?;
        client.wait("the forge to close", |app| changed(app, &before).is_empty())?;
        Ok(())
    })
}

/// The letters of a text field in a window are text and no steps.
#[test]
fn a_text_field_in_a_window_keeps_the_typed_letters() -> TestResult {
    scenario(|| {
        let mut client = game(&["Store"])?;
        client.click("Store", |app| find(app, "Store"))?;
        let field = |app: &mut App| {
            let world = app.world_mut();
            let fields: Vec<_> = world
                .query_filtered::<(Entity, &ComputedNode, &InheritedVisibility), With<EditableText>>()
                .iter(world)
                .filter(|(_, node, visible)| {
                    visible.get() && node.size().cmpgt(Vec2::ZERO).all()
                })
                .map(|(entity, ..)| entity)
                .collect();
            fields.into_iter().find(|field| {
                let mut next = Some(*field);
                while let Some(entity) = next {
                    if world.get::<WindowLayer>(entity).is_some() {
                        return true;
                    }
                    next = world.get::<ChildOf>(entity).map(ChildOf::parent);
                }
                false
            })
        };
        client.click("the search of the Store", field)?;
        client.wait("the focus", |app| {
            let found = field(app);
            found.is_some() && app.world().resource::<InputFocus>().get() == found
        })?;
        assert!(walk(&mut client)?.is_empty(), "typing walked");
        let search = field(&mut client.app).ok_or("the search is gone")?;
        let text = client
            .app
            .world()
            .get::<EditableText>(search)
            .ok_or("the text")?
            .value()
            .to_string();
        assert_eq!(text, "w");
        Ok(())
    })
}
