//! What the pointer shows over the map and over a text field, in the whole client.
use super::super::shown_text as tooltip;
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        input::ChatComposer,
    },
    play::{PlayLink, feature_0007_chat::protocol::bevy_chat_fixture},
};
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_client_ui::world_interaction::menu::Menu;
use oteryn_renderer::TileCoord;
use oteryn_session::{ChatRoomSet, EntityKind, EntityRef, ItemEntry};
use std::time::{Duration, Instant};

const RAT: [i32; 2] = [102, 99];
const WOLF: [i32; 2] = [98, 101];
const EMPTY: [i32; 2] = [102, 101];

/// Finds a mark in the client.
type Find = fn(&mut App) -> Option<Entity>;

fn at([x, y]: [i32; 2]) -> TileCoord {
    TileCoord::new(x, y)
}

fn two_creatures(owner: &mut HostOwner) -> TestResult {
    let named = |id: u8, name: &str, place| {
        let entity = EntityRef {
            identity: [id; 16],
            generation: 1,
        };
        actor(EntityKind::Creature, entity, name, place)
    };
    show_actors(owner, vec![named(5, "Rat", RAT), named(6, "Wolf", WOLF)])
}

/// OTClient's `uigamemap.lua` shows the name of the creature under the resting pointer.
#[test]
fn the_tooltip_names_the_creature_of_the_hovered_tile_after_the_delay() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| two_creatures(owner))?;
            let delay = {
                let owner = client.app.world().non_send::<HostOwner>();
                Duration::from_millis(owner.settings.preferences.tooltip_delay_ms.into())
            };
            assert!(!delay.is_zero(), "the tooltip waits by default");
            for (place, name) in [(RAT, "Rat"), (WOLF, "Wolf")] {
                client.hover_tile(at(EMPTY))?;
                client.wait("no tooltip over the empty tile", |app| {
                    tooltip(app).is_none()
                })?;
                let start = Instant::now();
                client.hover_tile(at(place))?;
                let mut seen = None;
                client.wait("the tooltip", |app| {
                    seen = tooltip(app);
                    seen.is_some()
                })?;
                assert!(start.elapsed() >= delay, "{name}: the tooltip came early");
                assert_eq!(seen.as_deref(), Some(name));
            }
        }
        Ok(())
    })
}

/// The lit thing or the crosshair, while it shows.
fn mark<M: Component>(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Node), With<M>>()
        .iter(world)
        .find_map(|(entity, node)| (node.display != Display::None).then_some(entity))
}

/// Clicks the option, which is on the same page the second time.
fn turn_over_the_marks(client: &mut Client, path: &[&str]) -> TestResult {
    client.open_options(path)?;
    client.option_click("interface.highlight_mouse_target")?;
    client.option_click("interface.crosshair")?;
    client.close_options()
}

/// OTClient's `mapview.cpp` lights the thing under the pointer and draws a crosshair on its tile;
/// both options are on by default. The cursor keeps its arrow.
#[test]
fn the_hovered_thing_lights_up_and_its_tile_has_a_crosshair_while_the_options_are_on() -> TestResult
{
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| two_creatures(owner))?;
            // OTClient has the options on from the start.
            for place in [RAT, WOLF] {
                let point = client.hover_tile(at(place))?;
                let side = {
                    let owner = client.app.world().non_send::<HostOwner>();
                    let play = owner.play.as_ref().ok_or("play")?;
                    play.view.scene().view().tile_px() as f32
                };
                let marks: [(&str, Find); 2] = [
                    ("the lit creature", mark::<marks::TargetHighlight>),
                    ("the crosshair", mark::<marks::TileCrosshair>),
                ];
                for (what, find) in marks {
                    let (_, shown) = client.shown(what, find)?;
                    assert!(
                        (shown.center() - point).abs().max_element() <= 2.
                            && (shown.size() - side).abs().max_element() <= 1.,
                        "{size:?}, {what}: {shown:?} is not the tile of {side} pixels at {point}"
                    );
                }
                assert_eq!(cursor(&mut client.app)?, SystemCursorIcon::Default);
            }
            client.hover_tile(at(EMPTY))?;
            client.wait("only the crosshair on a bare tile", |app| {
                mark::<marks::TileCrosshair>(app).is_some()
                    && mark::<marks::TargetHighlight>(app).is_none()
            })?;

            turn_over_the_marks(&mut client, &["options.advanced", "options.page.Interface"])?;
            client.hover_tile(at(RAT))?;
            for _ in 0..3 {
                client.app.update();
                assert!(
                    mark::<marks::TileCrosshair>(&mut client.app).is_none()
                        && mark::<marks::TargetHighlight>(&mut client.app).is_none(),
                    "{size:?}: still marked"
                );
            }
        }
        Ok(())
    })
}

/// The crosshair list of OTClient's interface options also has a full and an animated picture.
#[test]
fn the_player_chooses_the_picture_of_the_crosshair() -> TestResult {
    fn crosshair(app: &mut App) -> Option<Handle<Image>> {
        let entity = mark::<marks::TileCrosshair>(app)?;
        let image = app.world().get::<ImageNode>(entity)?;
        Some(image.image.clone())
    }
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| two_creatures(owner))?;
            client.hover_tile(at(EMPTY))?;
            let corners = crosshair(&mut client.app).ok_or("crosshair")?;
            client.open_options(&["options.advanced", "options.page.Interface"])?;
            client.option_click("interface.crosshair_style")?;
            client.option_click("interface.crosshair_style.1")?;
            client.close_options()?;
            client.hover_tile(at(EMPTY))?;
            client.wait("the full frame", |app| {
                crosshair(app).is_some_and(|shown| shown != corners)
            })?;
        }
        Ok(())
    })
}

fn chat_field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(
            Entity,
            &ComputedNode,
            &InheritedVisibility,
            &bevy::text::TextReadWriteMode,
        ), With<ChatComposer>>()
        .iter(world)
        .find_map(|(entity, node, visible, mode)| {
            // The chat lines are read-only fields.
            (*mode == bevy::text::TextReadWriteMode::Editable
                && visible.get()
                && node.size().cmpgt(Vec2::ZERO).all())
            .then_some(entity)
        })
}

/// OTClient's `uitextedit.cpp` (`onHoverChange`) always sets the system's text cursor. Its own
/// text cursor shows only while no other cursor, as the crosshair, was pushed before.
#[test]
fn the_text_cursor_shows_over_a_field_while_a_rune_waits_for_its_target() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (system_cursor, over_field) in [
                (true, SystemCursorIcon::Text),
                (false, SystemCursorIcon::Crosshair),
            ] {
                let rune = ItemEntry {
                    appearance_id: 3160,
                    handle: 12.try_into()?,
                    item_definition_ref: 3160.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                };
                let mut client = Client::new(size, |owner, outbox| {
                    owner.settings.preferences.system_cursor = system_cursor;
                    bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                    PlayLink::bevy_items_fixture(
                        outbox,
                        Some(oteryn_session::CharacterInventory {
                            entries: vec![rune],
                            ..default()
                        }),
                        None,
                        false,
                        false,
                    );
                    Ok(())
                })?;
                client.reach("the chat field", chat_field)?;
                client.wait("the text cursor", |app| {
                    cursor(app).is_ok_and(|icon| icon == SystemCursorIcon::Text)
                })?;
                {
                    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
                    let play = owner.play.as_mut().ok_or("play")?;
                    let menu =
                        Menu::new(Target::Item(rune.handle), true, false).with_targeting(true);
                    assert!(
                        play.view
                            .world_context_choose(&play.link, &menu, Action::UseRune)
                    );
                }
                client.hover_tile(at(EMPTY))?;
                client.wait("the crosshair over the map", |app| {
                    cursor(app).is_ok_and(|icon| icon == SystemCursorIcon::Crosshair)
                })?;

                client.reach("the chat field", chat_field)?;
                client.app.update();
                assert!(client.link()?.use_with_armed(), "the rune still waits");
                assert_eq!(
                    cursor(&mut client.app)?,
                    over_field,
                    "{size:?}, system cursor: {system_cursor}"
                );
                client.hover_tile(at(EMPTY))?;
                client.app.update();
                assert_eq!(cursor(&mut client.app)?, SystemCursorIcon::Crosshair);
            }
        }
        Ok(())
    })
}
