//! Each part driven by the player's pointer and keys, in a dialog over the running client.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult, player_keys::button_captioned, scenario,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    input_focus::{FocusCause, InputFocus},
    text::EditableText,
    time::TimeUpdateStrategy,
    ui::Checked,
    ui_widgets::Activate,
};
use std::{sync::Arc, time::Duration};

/// What the window heard; a word for each event its `ModalGuard` refused.
#[derive(Resource, Default)]
struct Log(Vec<String>);

fn heard<T: std::fmt::Debug + Send + Sync + 'static>(
    event: On<ValueChange<T>>,
    guard: ModalGuard,
    mut log: ResMut<Log>,
) {
    log.0.push(if guard.allows(event.source) {
        format!("{:?}", event.value)
    } else {
        "refused".into()
    });
}
fn activated(event: On<Activate>, guard: ModalGuard, mut log: ResMut<Log>) {
    if guard.allows(event.entity) {
        log.0.push("activated".into());
    }
}
fn opened(event: On<Opened>, mut log: ResMut<Log>) {
    log.0.push(format!("opened {}", event.index));
}
fn answered(event: On<Answer>, guard: ModalGuard, mut log: ResMut<Log>) {
    log.0.push(if guard.allows(event.owner) {
        format!("answer {}", event.yes)
    } else {
        "refused".into()
    });
}
fn fill(event: On<FillCell>, skins: Res<Skins>, mut commands: Commands) {
    commands.spawn((
        source::text(
            format!("row {}", event.index),
            source::font(skins.font.clone(), false),
        ),
        ChildOf(event.cell),
    ));
}

/// A dialog of the game, 400 by 300 px, with the parts that `build` puts into its column.
fn window<T>(
    client: &mut Client,
    build: impl FnOnce(&mut Commands, &Skins, Entity) -> T,
) -> (Entity, T) {
    let world = client.app.world_mut();
    world.init_resource::<Log>();
    let panel = world
        .spawn(Node {
            width: px(400.),
            height: px(300.),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Start,
            ..default()
        })
        .id();
    world
        .spawn((
            GameModal,
            GlobalZIndex(200),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .add_child(panel);
    let built = world
        .resource_scope(|world, skins: Mut<Skins>| build(&mut world.commands(), &skins, panel));
    world.flush();
    (panel, built)
}
fn log(client: &Client) -> Vec<String> {
    client.app.world().resource::<Log>().0.clone()
}
fn forget(client: &mut Client) {
    client.app.world_mut().resource_mut::<Log>().0.clear();
}
fn frames(client: &mut Client, count: usize) {
    for _ in 0..count {
        client.app.update();
    }
}
/// The time each frame takes for the client.
fn frame_time(client: &mut Client, milliseconds: u64) {
    client
        .app
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            milliseconds,
        )));
}
fn press_key(client: &mut Client, code: KeyCode, key: Key) -> TestResult {
    client.key(code, key.clone(), ButtonState::Pressed)?;
    client.key(code, key, ButtonState::Released)
}
fn cell(app: &mut App, list: Entity, index: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Cell)>()
        .iter(world)
        .find(|(_, cell)| cell.list() == list && cell.index() == Some(index))
        .map(|(entity, _)| entity)
}
fn has_text(app: &mut App, text: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Text, &InheritedVisibility)>()
        .iter(world)
        .any(|(found, visible)| found.0 == text && visible.get())
}
fn field_text(client: &Client, field: Entity) -> TestResult<String> {
    Ok(client
        .app
        .world()
        .get::<EditableText>(field)
        .ok_or("the field is gone")?
        .value()
        .to_string())
}

fn rows(commands: &mut Commands, parent: Entity, cells: Cells) -> Entity {
    let spec = ListSpec {
        cells,
        count: 5_000,
        selected: None,
        remember: None,
    };
    let list = list(commands, parent, spec);
    commands
        .entity(list)
        .observe(fill)
        .observe(opened)
        .observe(heard::<usize>);
    list
}

#[test]
fn a_long_list_draws_only_its_view_and_follows_click_arrows_and_wheel() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let (_, list) = window(&mut client, |commands, _, panel| {
                rows(commands, panel, Cells::Rows(20.))
            });
            client.click("row 3", |app| cell(app, list, 3))?;
            assert_eq!(log(&client), ["3"]);
            for _ in 0..40 {
                press_key(&mut client, KeyCode::ArrowDown, Key::ArrowDown)?;
            }
            press_key(&mut client, KeyCode::ArrowUp, Key::ArrowUp)?;
            assert_eq!(log(&client).last().map(String::as_str), Some("42"));
            let (shown, _) = client.shown("row 42", |app| cell(app, list, 42))?;
            let world = client.app.world_mut();
            let children = world.get::<Children>(shown).ok_or("row 42 is empty")?;
            assert_eq!(children.len(), 1);
            assert_eq!(
                world.get::<Text>(children[0]).map(|text| text.0.as_str()),
                Some("row 42")
            );
            let drawn = world.query::<&Cell>().iter(world).count();
            assert!(drawn < 20, "{drawn} cells for 15 visible rows");

            forget(&mut client);
            let first = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<&Cell>()
                    .iter(world)
                    .filter_map(Cell::index)
                    .min()
            };
            let before = first(&mut client.app);
            for _ in 0..5 {
                client.wheel_over("the list", |_| Some(list), -1.)?;
            }
            assert!(log(&client).is_empty(), "the wheel only scrolls");
            let top = first(&mut client.app).ok_or("no row")?;
            assert!(Some(top) > before, "the wheel left row {top} at the top");
            client.click("a scrolled row", |app| cell(app, list, top + 4))?;
            assert_eq!(log(&client), [(top + 4).to_string()]);
        }
        Ok(())
    })
}

/// A page of the server reaches the list in the frame in which the player closes its window.
#[test]
fn a_page_that_comes_while_the_window_closes_draws_nothing() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (panel, list) = window(&mut client, |commands, _, panel| {
            let list = rows(commands, panel, Cells::Rows(20.));
            commands.entity(list).observe(
                |event: On<FillCell>, skins: Res<Skins>, mut commands: Commands| {
                    picture(&mut commands, &skins, event.cell, &Picture::Unknown, 16.);
                },
            );
            list
        });
        client.shown("row 3", |app| cell(app, list, 3))?;
        client
            .app
            .world_mut()
            .get_mut::<List>(list)
            .ok_or("the list is gone")?
            .show(4_000, None);
        let mut frame = Schedule::default();
        frame.add_systems(
            (
                move |mut commands: Commands| commands.entity(panel).try_despawn(),
                super::list::project,
            )
                .chain_ignore_deferred(),
        );
        frame.run(client.app.world_mut());
        frames(&mut client, 2);
        assert!(!has_text(&mut client.app, "row 3"));
        assert_eq!(cell(&mut client.app, list, 3), None);
        Ok(())
    })
}

#[test]
fn a_new_search_result_replaces_the_rows_and_starts_inside_the_list() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, list) = window(&mut client, |commands, _, panel| {
            rows(commands, panel, Cells::Rows(20.))
        });
        client.click("row 3", |app| cell(app, list, 3))?;
        for _ in 0..30 {
            press_key(&mut client, KeyCode::ArrowDown, Key::ArrowDown)?;
        }
        client
            .app
            .world_mut()
            .get_mut::<List>(list)
            .ok_or("list")?
            .show(2, None);
        frames(&mut client, 3);
        assert!(cell(&mut client.app, list, 2).is_none());
        forget(&mut client);
        client.click("the last row", |app| cell(app, list, 1))?;
        press_key(&mut client, KeyCode::ArrowDown, Key::ArrowDown)?;
        assert_eq!(log(&client), ["1"], "the arrow stops at the last row");
        Ok(())
    })
}

#[test]
fn only_a_second_press_within_the_double_click_time_opens_a_row() -> TestResult {
    scenario(|| {
        for (step, wanted) in [(20, vec!["4", "opened 4"]), (150, vec!["4"])] {
            let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
            frame_time(&mut client, step);
            let (_, list) = window(&mut client, |commands, _, panel| {
                rows(commands, panel, Cells::Rows(20.))
            });
            client.click("row 4", |app| cell(app, list, 4))?;
            client.hold(ButtonState::Pressed)?;
            client.hold(ButtonState::Released)?;
            assert_eq!(log(&client), wanted, "frames of {step} ms");
        }
        Ok(())
    })
}

#[test]
fn the_arrows_move_through_a_grid_in_both_directions() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, list) = window(&mut client, |commands, _, panel| {
            rows(commands, panel, Cells::Tiles(Vec2::splat(36.)))
        });
        client.click("tile 1", |app| cell(app, list, 1))?;
        press_key(&mut client, KeyCode::ArrowRight, Key::ArrowRight)?;
        press_key(&mut client, KeyCode::ArrowDown, Key::ArrowDown)?;
        let heard = log(&client);
        assert_eq!(heard[..2], ["1", "2"]);
        let below: usize = heard.get(2).ok_or("no step down")?.parse()?;
        assert!(below > 3);
        let (_, upper) = client.shown("tile 2", |app| cell(app, list, 2))?;
        let (_, lower) = client.shown("the tile below", |app| cell(app, list, below))?;
        assert!((upper.min.x - lower.min.x).abs() < 1. && lower.min.y >= upper.max.y - 1.);
        press_key(&mut client, KeyCode::ArrowUp, Key::ArrowUp)?;
        press_key(&mut client, KeyCode::ArrowLeft, Key::ArrowLeft)?;
        assert_eq!(log(&client)[3..], ["2", "1"]);
        Ok(())
    })
}

#[test]
fn a_combo_box_answers_pointer_wheel_and_keys() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let (_, combo) = window(&mut client, |commands, skins, panel| {
                let options = ["First", "Second", "Third"].map(String::from).to_vec();
                let combo = combo(commands, skins, panel, options, 0, 120.);
                commands.entity(combo).observe(heard::<usize>);
                combo
            });
            let menus = |app: &mut App| {
                let world = app.world_mut();
                world.query::<&super::combo::Menu>().iter(world).count()
            };
            client.click("the combo box", |_| Some(combo))?;
            assert_eq!(menus(&mut client.app), 1);
            client.click("Third", |app| button_captioned(app, "Third"))?;
            assert_eq!(menus(&mut client.app), 0);
            assert_eq!(log(&client), ["2"]);
            frames(&mut client, 1);
            assert_eq!(button_captioned(&mut client.app, "Third"), Some(combo));

            // Escape and a press beside the menu keep the option.
            client.click("the combo box", |_| Some(combo))?;
            press_key(&mut client, KeyCode::Escape, Key::Escape)?;
            assert_eq!(menus(&mut client.app), 0);
            client.click("the combo box", |_| Some(combo))?;
            assert_eq!(menus(&mut client.app), 1);
            client.player_click_at(Vec2::splat(5.))?;
            assert_eq!(menus(&mut client.app), 0);
            assert_eq!(log(&client), ["2"]);

            client.wheel_over("the combo box", |_| Some(combo), -1.)?;
            client.wheel_over("the combo box", |_| Some(combo), 1.)?;
            assert_eq!(
                log(&client),
                ["2", "1"],
                "the wheel stops at the last option"
            );
            // With Ctrl the wheel zooms the window and leaves the option.
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
            client.wheel_over("the combo box", |_| Some(combo), 1.)?;
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
            assert_eq!(log(&client), ["2", "1"]);

            // The box has the focus since its menu closed.
            press_key(&mut client, KeyCode::Enter, Key::Enter)?;
            assert_eq!(menus(&mut client.app), 1);
            press_key(&mut client, KeyCode::ArrowUp, Key::ArrowUp)?;
            press_key(&mut client, KeyCode::Enter, Key::Enter)?;
            assert_eq!(menus(&mut client.app), 0);
            assert_eq!(log(&client), ["2", "1", "0"]);
        }
        Ok(())
    })
}

#[test]
fn a_click_opens_a_tab_once() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, bar) = window(&mut client, |commands, skins, panel| {
            let spec = TabsSpec {
                selected: 0,
                width: 90.,
                height: 24.,
                icon: 16.,
            };
            let entries = [(Picture::Unknown, "Tab one"), (Picture::None, "Tab two")];
            let bar = tabs(commands, skins, panel, &entries, spec);
            commands.entity(bar).observe(heard::<usize>);
            bar
        });
        for _ in 0..2 {
            client.click("Tab two", |app| button_captioned(app, "Tab two"))?;
        }
        assert_eq!(log(&client), ["1"]);
        let world = client.app.world();
        let checked: Vec<bool> = world
            .get::<Children>(bar)
            .ok_or("no tabs")?
            .iter()
            .map(|tab| world.get::<Checked>(tab).is_some())
            .collect();
        assert_eq!(checked, [false, true]);
        Ok(())
    })
}

/// A window that builds its page again for each change and keeps the field.
fn rebuild(event: On<ValueChange<String>>, parents: Query<&ChildOf>, mut commands: Commands) {
    let Ok(old) = parents.get(event.source).map(ChildOf::parent) else {
        return;
    };
    let Ok(panel) = parents.get(old).map(ChildOf::parent) else {
        return;
    };
    commands
        .spawn((Node::default(), ChildOf(panel)))
        .add_child(event.source);
    commands.entity(old).try_despawn();
}

const LETTERS: [(KeyCode, &str); 3] = [
    (KeyCode::KeyF, "f"),
    (KeyCode::KeyI, "i"),
    (KeyCode::KeyR, "r"),
];

#[test]
fn a_search_field_reports_each_letter_and_survives_the_rebuild() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, field) = window(&mut client, |commands, skins, panel| {
            let page = commands.spawn((Node::default(), ChildOf(panel))).id();
            let spec = SearchSpec {
                width: px(150.),
                ..default()
            };
            let field = search(commands, skins, page, spec);
            commands
                .entity(field)
                .observe(heard::<String>)
                .observe(rebuild);
            field
        });
        client.click("the search field", |_| Some(field))?;
        client.type_text(&LETTERS)?;
        assert_eq!(log(&client), ["\"f\"", "\"fi\"", "\"fir\""]);
        assert_eq!(field_text(&client, field)?, "fir");
        Ok(())
    })
}

#[test]
fn a_search_on_the_server_waits_until_the_typing_rests() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, field) = window(&mut client, |commands, skins, panel| {
            let spec = SearchSpec {
                width: px(150.),
                rest: Duration::from_millis(350),
                ..default()
            };
            let field = search(commands, skins, panel, spec);
            commands.entity(field).observe(heard::<String>);
            field
        });
        client.click("the search field", |_| Some(field))?;
        frame_time(&mut client, 100);
        client.type_text(&LETTERS)?;
        assert!(log(&client).is_empty());
        frames(&mut client, 5);
        assert_eq!(log(&client), ["\"fir\""]);
        Ok(())
    })
}

#[test]
fn a_search_typed_behind_an_open_menu_arrives_after_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, field) = window(&mut client, |commands, skins, panel| {
            let field = search(commands, skins, panel, SearchSpec::default());
            commands.entity(field).observe(heard::<String>);
            field
        });
        client.click("the search field", |_| Some(field))?;
        let menu = client
            .app
            .world_mut()
            .spawn((GameModal, GlobalZIndex(300), Node::default()))
            .id();
        client
            .app
            .world_mut()
            .entity_mut(field)
            .insert(EditableText::new("fir"));
        frames(&mut client, 3);
        assert!(log(&client).is_empty(), "the window refuses it now");
        client.app.world_mut().despawn(menu);
        frames(&mut client, 3);
        assert_eq!(log(&client), ["\"fir\""]);
        Ok(())
    })
}

/// `UISpinBox:onTextChange`: a deleted number means the smallest amount, never the old one.
#[test]
fn an_emptied_amount_field_means_the_minimum() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, root) = window(&mut client, |commands, skins, panel| {
            let spec = AmountSpec {
                min: 1,
                max: 1_000,
                value: 7,
                step: 1,
                total: Arc::new(price),
            };
            let root = amount(commands, skins, panel, spec);
            commands.entity(root).observe(heard::<u32>);
            root
        });
        let field = (client.app.world().get::<Amount>(root))
            .ok_or("amount")?
            .field();
        client.click("the number field", |_| Some(field))?;
        press_key(&mut client, KeyCode::Backspace, Key::Backspace)?;
        frames(&mut client, 3);
        assert_eq!(field_text(&client, field)?, "", "the player may pause here");
        assert_eq!(log(&client), ["1"]);
        assert!(has_text(&mut client.app, "3 gold"));
        Ok(())
    })
}

fn price(amount: u32) -> String {
    format!("{} gold", u64::from(amount) * 3)
}

#[test]
fn an_amount_follows_buttons_digits_and_slider() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let (_, root) = window(&mut client, |commands, skins, panel| {
                let spec = AmountSpec {
                    min: 1,
                    max: 1_000,
                    value: 1,
                    step: 1,
                    total: Arc::new(price),
                };
                let root = amount(commands, skins, panel, spec);
                commands.entity(root).observe(heard::<u32>);
                root
            });
            // The row holds the minus button, the slider, the plus button and the field.
            let part = |app: &mut App, place: usize| {
                let world = app.world();
                let row = *world.get::<Children>(root)?.first()?;
                world.get::<Children>(row)?.get(place).copied()
            };
            client.click("the plus button", |app| part(app, 2))?;
            assert_eq!(log(&client), ["2"]);
            frames(&mut client, 1);
            assert!(has_text(&mut client.app, "6 gold"));

            let field = part(&mut client.app, 3).ok_or("no field")?;
            client.click("the number field", |_| Some(field))?;
            client.type_text(&[(KeyCode::Digit5, "5"), (KeyCode::KeyX, "x")])?;
            assert_eq!(log(&client), ["2", "25"], "a letter is no digit");
            client.type_text(&[(KeyCode::Digit9, "9"), (KeyCode::Digit9, "9")])?;
            frames(&mut client, 2);
            assert_eq!(field_text(&client, field)?, "1000", "the largest amount");
            assert!(has_text(&mut client.app, "3000 gold"));

            forget(&mut client);
            client.click("the slider", |app| part(app, 1))?;
            let middle: u32 = log(&client).last().ok_or("no amount")?.parse()?;
            assert!((400..=600).contains(&middle), "{middle}");
            client.wheel_over("the slider", |app| part(app, 1), 1.)?;
            let value = |client: &Client| client.app.world().get::<Amount>(root).map(Amount::value);
            assert_eq!(value(&client), Some(middle + 1));
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
            client.wheel_over("the slider", |app| part(app, 1), 1.)?;
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
            assert_eq!(value(&client), Some(middle + 1), "Ctrl zooms the window");
            frames(&mut client, 2);
            assert_eq!(field_text(&client, field)?, (middle + 1).to_string());

            // Ctrl and Shift together take a thousand at once.
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
            client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Pressed)?;
            client.click("the plus button", |app| part(app, 2))?;
            client.key(KeyCode::ShiftLeft, Key::Shift, ButtonState::Released)?;
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
            assert_eq!(value(&client), Some(1000));

            // An offer of a single piece leaves nothing to change.
            client
                .app
                .world_mut()
                .get_mut::<Amount>(root)
                .ok_or("amount")?
                .limit(1, 1, 1, Arc::new(price));
            forget(&mut client);
            let (_, plus) = client.shown("the plus button", |app| part(app, 2))?;
            client.player_click_at(plus.center())?;
            assert!(log(&client).is_empty());
            assert_eq!(value(&client), Some(1));
        }
        Ok(())
    })
}

/// The window's button that asks; the panel gets the answer.
fn asks(event: On<Activate>, parents: Query<&ChildOf>, skins: Res<Skins>, mut commands: Commands) {
    if let Ok(panel) = parents.get(event.entity).map(ChildOf::parent) {
        ask(&mut commands, &skins, panel, "Buy", "Buy it?");
    }
}

#[test]
fn enter_is_yes_escape_is_no_and_the_opening_key_answers_nothing() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            let (panel, button) = window(&mut client, |commands, skins, panel| {
                let spec = Tile {
                    button: true,
                    ..default()
                };
                let button = tile(commands, skins, panel, spec);
                commands.entity(button).observe(asks);
                commands.entity(panel).observe(answered);
                button
            });
            let boxes = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<&super::question::Question>()
                    .iter(world)
                    .count()
            };
            client.click("the asking button", |_| Some(button))?;
            press_key(&mut client, KeyCode::Escape, Key::Escape)?;
            assert_eq!(log(&client), ["answer false"]);

            client
                .app
                .world_mut()
                .resource_mut::<InputFocus>()
                .set(button, FocusCause::Navigated);
            press_key(&mut client, KeyCode::Enter, Key::Enter)?;
            assert_eq!(boxes(&mut client.app), 1);
            assert_eq!(log(&client).len(), 1);
            press_key(&mut client, KeyCode::Enter, Key::Enter)?;
            assert_eq!(boxes(&mut client.app), 0);
            assert_eq!(log(&client)[1..], ["answer true"]);

            forget(&mut client);
            for word in ["Yes", "No"] {
                client.click("the asking button", |_| Some(button))?;
                client.click(word, |app| button_captioned(app, word))?;
            }
            assert_eq!(log(&client), ["answer true", "answer false"]);

            // The window closes under its question.
            client.click("the asking button", |_| Some(button))?;
            client.app.world_mut().entity_mut(panel).despawn();
            frames(&mut client, 2);
            assert_eq!(boxes(&mut client.app), 0);
        }
        Ok(())
    })
}

#[test]
fn a_check_box_turns_by_click_and_by_space() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, row) = window(&mut client, |commands, skins, panel| {
            let row = check_box(commands, skins, panel, "Anonymous", false);
            commands.entity(row).observe(heard::<bool>);
            row
        });
        client.click("the check box", |_| Some(row))?;
        assert!(client.app.world().get::<Checked>(row).is_some());
        press_key(&mut client, KeyCode::Space, Key::Space)?;
        assert!(client.app.world().get::<Checked>(row).is_none());
        assert_eq!(log(&client), ["true", "false"]);
        Ok(())
    })
}

#[test]
fn a_tile_answers_the_click_unless_it_is_disabled_and_shows_its_text() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            owner.settings.preferences.tooltips_enabled = true;
            owner.settings.preferences.tooltip_delay_ms = 500;
            Ok(())
        })?;
        frame_time(&mut client, 20);
        let (_, [free, shut]) = window(&mut client, |commands, skins, panel| {
            [false, true].map(|disabled| {
                let spec = Tile {
                    disabled,
                    count: 7,
                    hover: format!("hover {disabled}"),
                    button: true,
                    ..default()
                };
                let tile = tile(commands, skins, panel, spec);
                commands.entity(tile).observe(activated);
                tile
            })
        });
        client.click("the tile", |_| Some(free))?;
        assert_eq!(log(&client), ["activated"]);
        assert!(
            !has_text(&mut client.app, "hover false"),
            "before its delay"
        );
        frames(&mut client, 35);
        assert!(has_text(&mut client.app, "hover false"));

        let (_, place) = client.shown("the disabled tile", |_| Some(shut))?;
        client.player_click_at(place.center())?;
        assert_eq!(log(&client), ["activated"]);
        frames(&mut client, 35);
        assert!(!has_text(&mut client.app, "hover false"));
        assert!(has_text(&mut client.app, "hover true"));
        Ok(())
    })
}

#[test]
fn a_progress_bar_follows_its_value() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let (_, bar) = window(&mut client, |commands, skins, panel| {
            progress(commands, skins, panel, (1, 4), "1 / 4", Color::WHITE)
        });
        client.shown("the bar", |_| Some(bar))?;
        {
            let world = client.app.world_mut();
            let mut progress = world.get_mut::<Progress>(bar).ok_or("bar")?;
            progress.value = 3;
            progress.text = "3 / 4".into();
        }
        frames(&mut client, 3);
        assert!(has_text(&mut client.app, "3 / 4"));
        let world = client.app.world();
        let fill = world.get::<Children>(bar).ok_or("no fill")?[0];
        let width = |entity| world.get::<ComputedNode>(entity).map(|node| node.size().x);
        let share = width(fill).ok_or("fill")? / width(bar).ok_or("bar")?;
        assert!((share - 0.75).abs() < 0.02, "{share}");
        Ok(())
    })
}
