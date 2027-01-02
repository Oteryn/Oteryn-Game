//! Options of the graphics and the game window, picked in the whole client, and what they draw.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::{ItemIcon, projection},
        owner::HostOwner,
    },
    play::{Outbox, PlayLink, SettingsState},
};
use bevy::prelude::*;
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_renderer::TileCoord;
use oteryn_session::{CharacterInventory, ItemEntry};
use std::path::Path;

/// The handle, the definition and the price of each carried item. `items.lua`,
/// `getColorForValue`: nothing below 50, then green, blue and yellow at the last three.
const ITEMS: [(u64, u32, &str); 4] = [
    (7, 42, "10"),
    (8, 43, "1000"),
    (9, 44, "10000"),
    (10, 45, "1000000"),
];

fn carry(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    // The battle list would share the sidebar's height with the container.
    owner
        .settings
        .preferences
        .visible_panels
        .retain(|panel| panel != "battle");
    let item = |handle: u64, definition: u32| -> TestResult<ItemEntry> {
        Ok(ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        })
    };
    let mut entries = Vec::new();
    for (handle, definition, _) in ITEMS {
        entries.push(item(handle, definition)?);
    }
    PlayLink::bevy_items_fixture(
        outbox,
        Some(CharacterInventory {
            main_backpack: Some(item(50, 60)?),
            entries: Vec::new(),
            equipment: Vec::new(),
        }),
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: 50.try_into()?,
                parent_handle: None,
                capacity: 8,
                entries,
                browse: None,
            }],
        }),
        false,
        true,
    );
    Ok(())
}

/// The colours of the marks on the icon of each item; nothing while an icon is missing.
fn marks(app: &mut App) -> Vec<Vec<BorderColor>> {
    let world = app.world_mut();
    let icons: Vec<_> = world
        .query::<(Entity, &ItemIcon)>()
        .iter(world)
        .map(|(entity, icon)| (entity, icon.0.handle.get()))
        .collect();
    ITEMS
        .iter()
        .filter_map(|(handle, ..)| {
            let (icon, _) = icons.iter().find(|(_, found)| found == handle)?;
            let parts = world.get::<Children>(*icon).into_iter().flatten();
            Some(
                parts
                    .filter(|part| {
                        world
                            .get::<Name>(**part)
                            .is_some_and(|name| name.as_str() == "Loot value border")
                    })
                    .filter_map(|part| world.get::<BorderColor>(*part).copied())
                    .collect(),
            )
        })
        .collect()
}

fn counts(app: &mut App) -> Vec<usize> {
    marks(app).iter().map(Vec::len).collect()
}

#[test]
fn each_loot_style_marks_the_valuable_items_in_the_colour_of_their_value() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], carry)?;
        for (_, definition, price) in ITEMS {
            assert!(client.link()?.analyser_item_price_for(
                oteryn_client_ui::analyser::Tool::Loot,
                &definition.to_string(),
                price,
            ));
        }
        client.open_options(&["options.advanced", "options.page.Interface"])?;
        client.close_options()?;
        for (style, marked) in [(0, 0), (1, 1), (2, 4), (0, 0)] {
            client.open_options(&[
                "game_window.loot_style",
                &format!("game_window.loot_style.{style}"),
            ])?;
            client.close_options()?;
            client
                .wait("the marks of the style", |app| {
                    counts(app) == [0, marked, marked, marked]
                })
                .map_err(|error| {
                    format!("style {style}: {error}; {:?}", counts(&mut client.app))
                })?;
            if style == 0 {
                continue;
            }
            let seen = marks(&mut client.app);
            let colours: Vec<_> = seen.iter().filter_map(|parts| parts.first()).collect();
            let [green, blue, yellow] = colours[..] else {
                return Err(format!("style {style}: {seen:?}").into());
            };
            assert!(
                green != blue && blue != yellow && green != yellow,
                "style {style}: {seen:?}"
            );
            for parts in &seen {
                assert!(
                    parts.iter().all(|part| Some(part) == parts.first()),
                    "style {style}: {seen:?}"
                );
            }
        }
        Ok(())
    })
}

/// `t_market.lua`, `setRarityItem`: an item of a list, which nobody carries, has the same marks.
#[test]
fn a_listed_item_gets_the_marks_of_its_value() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], carry)?;
        for (_, definition, price) in ITEMS {
            assert!(client.link()?.analyser_item_price_for(
                oteryn_client_ui::analyser::Tool::Loot,
                &definition.to_string(),
                price,
            ));
        }
        client.open_options(&[
            "options.advanced",
            "options.page.Interface",
            "game_window.loot_style",
            "game_window.loot_style.1",
        ])?;
        client.close_options()?;
        let listed = ITEMS.map(|(_, definition, _)| {
            client
                .app
                .world_mut()
                .spawn((
                    Node::default(),
                    ImageNode::default(),
                    projection::ItemArtwork {
                        key: (0, 1, 0),
                        show_count: false,
                    },
                    projection::ItemValue(definition),
                ))
                .id()
        });
        client.wait("the marks of the listed items", |app| {
            let world = app.world();
            let marks = listed.map(|item| {
                let parts = world.get::<Children>(item).into_iter().flatten();
                parts
                    .filter(|part| {
                        world
                            .get::<Name>(**part)
                            .is_some_and(|name| name.as_str() == "Loot value border")
                    })
                    .count()
            });
            marks == [0, 1, 1, 1]
        })
    })
}

/// The pixels on the screen between the middles of two neighbour tiles.
fn drawn_tile(client: &mut Client) -> TestResult<Vec2> {
    let [from, to] = [[101, 100], [102, 101]].map(|[x, y]| TileCoord { x, y });
    Ok(client.tile_pixel(to)? - client.tile_pixel(from)?)
}

#[test]
fn integral_scaling_draws_the_tiles_at_a_whole_multiple_of_their_size() -> TestResult {
    scenario(|| {
        const TILE: f32 = 32.;
        let mut client = Client::new([1920, 1080], |_, _| Ok(()))?;
        let free = drawn_tile(&mut client)?;
        assert!(free.x % TILE != 0., "the free scale is already {free}");

        client.open_options(&[
            "options.advanced",
            "options.page.Graphics",
            "graphics.integer_scaling",
        ])?;
        client.close_options()?;
        let whole = drawn_tile(&mut client)?;
        assert!(
            whole.x >= TILE && whole.x % TILE == 0. && whole.x == whole.y,
            "{free} became {whole}"
        );

        client.open_options(&["graphics.integer_scaling"])?;
        client.close_options()?;
        assert_eq!(drawn_tile(&mut client)?, free);
        Ok(())
    })
}

/// A client started on the settings file, with the graphics page open.
fn started(path: &Path) -> TestResult<Client> {
    let mut client = Client::new(SIZES[1], |owner, _| {
        owner.settings = SettingsState::new(Some(path.into()));
        Ok(())
    })?;
    client.open_options(&["options.advanced", "options.page.Graphics"])?;
    Ok(client)
}

/// Of the cameras that draw on the window. The pictures of the maps are never smoothed.
fn sampling(client: &mut Client) -> Vec<Msaa> {
    let world = client.app.world_mut();
    world
        .query_filtered::<(&Msaa, &bevy::camera::RenderTarget), With<Camera2d>>()
        .iter(world)
        .filter(|(_, target)| matches!(target, bevy::camera::RenderTarget::Window(_)))
        .map(|(msaa, _)| *msaa)
        .collect()
}

#[test]
fn the_picked_antialiasing_is_the_sample_count_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        for (choice, samples) in [(1, Msaa::Sample4), (0, Msaa::Off)] {
            let mut client = started(&path)?;
            let old = sampling(&mut client);
            assert!(
                !old.is_empty() && old.iter().all(|old| *old != samples),
                "{old:?} before the choice {choice}"
            );
            client.option_click("graphics.antialiasing")?;
            client.option_click(&format!("graphics.antialiasing.{choice}"))?;
            client.option_click("options.ok")?;
            client.wait("the settings saved", |app| {
                let owner = app.world().non_send::<HostOwner>();
                !owner.modal_active() && !owner.settings.preference_save_pending()
            })?;
            drop(client);

            let mut client = started(&path)?;
            let new = sampling(&mut client);
            assert!(
                !new.is_empty() && new.iter().all(|new| *new == samples),
                "{new:?} after the choice {choice}"
            );
        }
        Ok(())
    })
}
