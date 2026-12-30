//! The places of the bottom, left and right bars, measured in the original at 100%.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, one_to_one, scenario},
        game_ui::GameRegions,
    },
    play::{BarAction, BarDock},
};

/// The bars of each side in the order they stand in.
const SIDES: [(BarDock, [usize; 3]); 3] = [
    (BarDock::Bottom, [0, 3, 4]),
    (BarDock::Left, [1, 5, 6]),
    (BarDock::Right, [2, 7, 8]),
];

fn all_bars(size: [u32; 2]) -> TestResult<Client> {
    Client::new(size, |owner, _| {
        one_to_one(owner, size);
        for row in &mut owner.settings.preferences.bar_layout.rows {
            row.enabled = true;
        }
        owner.settings.preferences.bar_actions.0.insert(
            0,
            BarAction::Text {
                text: "utevo".into(),
                send_automatically: true,
            },
        );
        Ok(())
    })
}

fn control(client: &mut Client, wanted: ActionControl) -> TestResult<Rect> {
    let (_, place) = client.shown("a control of the bars", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &ActionControl)>()
            .iter(world)
            .find_map(|(entity, control)| (*control == wanted).then_some(entity))
    })?;
    Ok(place)
}

fn row(client: &mut Client, bar: usize) -> TestResult<Rect> {
    let (_, place) = client.shown("a bar", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &BarRow)>()
            .iter(world)
            .find_map(|(entity, row)| (row.0 == bar).then_some(entity))
    })?;
    Ok(place)
}

/// Slots stand 36 pixels apart both ways, the arrows at both ends and one lock along all bars.
#[test]
fn three_bars_of_each_side_stand_two_pixels_apart_with_one_lock() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = all_bars(size)?;
            let (_, map) = client.shown("the map", |app| {
                Some(app.world().resource::<GameRegions>().world)
            })?;
            for (dock, bars) in SIDES {
                let bottom = dock == BarDock::Bottom;
                // Along the bar and across it.
                let axes = |point: Vec2| {
                    if bottom {
                        (point.x, point.y)
                    } else {
                        (point.y, point.x)
                    }
                };
                let lock = control(&mut client, ActionControl::Lock(dock))?;
                let mut across = Vec::new();
                for bar in bars {
                    let place = row(&mut client, bar)?;
                    let first = control(&mut client, ActionControl::Slot(bar * ROW_SLOTS))?;
                    let second = control(&mut client, ActionControl::Slot(bar * ROW_SLOTS + 1))?;
                    assert_eq!(first.size(), Vec2::splat(34.));
                    let (start, side) = axes(first.min);
                    assert_eq!(axes(second.min).0 - start, 36.);
                    // Arrows of 17 pixels and a gap of 2 come before the first slot.
                    assert_eq!(start - axes(place.min).0, 19.);
                    for control_of in [ActionControl::Scroll, ActionControl::Jump] {
                        let before = control(&mut client, control_of(bar, -1))?;
                        let after = control(&mut client, control_of(bar, 1))?;
                        assert_eq!(before.size(), Vec2::splat(17.));
                        assert_eq!(axes(before.min).0, axes(place.min).0);
                        assert_eq!(axes(after.max).0, axes(place.max).0);
                    }
                    assert_eq!(axes(lock.min).0, axes(place.max).0);
                    across.push(side);
                }
                assert_eq!(across, [across[0], across[0] + 36., across[0] + 72.]);
                let (long, thick) = axes(lock.size());
                assert_eq!((long, thick), (if bottom { 12. } else { 16. }, 106.));
                assert_eq!(axes(lock.min).1, across[0]);
            }
            // The map has the room between the side bars, with a line and two pixels on each side.
            let left = row(&mut client, 6)?;
            let right = row(&mut client, 2)?;
            assert_eq!(map.min.x - left.max.x, 3.);
            assert_eq!(right.min.x - map.max.x, 3.);
        }
        Ok(())
    })
}

/// A side without bars leaves the map its room.
#[test]
fn the_map_shrinks_between_the_side_bars() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let world = |app: &mut App| Some(app.world().resource::<GameRegions>().world);
            let plain = |size| {
                Client::new(size, |owner, _| {
                    one_to_one(owner, size);
                    Ok(())
                })
            };
            let (_, wide) = plain(size)?.shown("the map", world)?;
            let (_, narrow) = all_bars(size)?.shown("the map", world)?;
            // Three columns, two gaps and the edge on each side.
            assert_eq!(wide.width() - narrow.width(), 2. * 109.);
            assert_eq!(wide.center().x, narrow.center().x);
        }
        Ok(())
    })
}

/// The dotted picture is on a slot without an action only.
#[test]
fn an_empty_slot_shows_the_dotted_picture_until_it_has_an_action() -> TestResult {
    // A new bar has the first four spells of the server on its first four slots.
    const FREE: usize = 4;
    scenario(|| {
        let mut client = all_bars(SIZES[0])?;
        let blank = |app: &mut App, slot: usize| {
            let world = app.world_mut();
            world
                .query::<(&docks::SlotBlank, &InheritedVisibility)>()
                .iter(world)
                .find_map(|(blank, shown)| (blank.0 == slot).then(|| shown.get()))
        };
        client.wait("the pictures of the slots", |app| {
            blank(app, 0) == Some(false) && blank(app, FREE) == Some(true)
        })?;
        client
            .link()?
            .bar_gesture(BarGesture::Swap { from: 0, to: FREE });
        client.wait("the action on the free slot", |app| {
            blank(app, 0) == Some(true) && blank(app, FREE) == Some(false)
        })
    })
}

#[test]
fn cooldowns_start_three_pixels_from_the_edges() -> TestResult {
    let (mut app, _) = fixture()?;
    let world = app.world_mut();
    let node = world
        .query_filtered::<&Node, With<CooldownLine>>()
        .single(world)?;
    assert_eq!((node.padding.left, node.padding.top), (px(3.), px(3.)));
    Ok(())
}

#[test]
fn each_side_has_one_lock_and_no_configuration_row() -> TestResult {
    let (mut app, _) = fixture()?;
    let mut locks = app
        .world_mut()
        .query::<(&ActionControl, &Node, &Children)>();
    let mut found = Vec::new();
    for (control, node, children) in locks.iter(app.world()) {
        if let ActionControl::Lock(dock) = control {
            found.push(*dock);
            // The other axis follows the bars of the side.
            let size = if *dock == crate::play::BarDock::Bottom {
                (px(12.), Val::Auto)
            } else {
                (Val::Auto, px(16.))
            };
            assert_eq!((node.width, node.height), size);
            assert!(
                children
                    .iter()
                    .any(|child| app.world().get::<art::ArtIcon>(child).is_some())
            );
        }
    }
    assert_eq!(found.len(), 3);
    assert!(docks::DOCKS.iter().all(|dock| found.contains(dock)));
    // The removed "1 on / Locked" row left no text captions behind.
    let captions: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    assert!(
        !captions
            .iter()
            .any(|text| text == "Locked" || text.ends_with(" on"))
    );
    Ok(())
}

/// The choices stand beside the framed object, 20 pixels apart.
#[test]
fn the_object_window_has_the_picture_left_and_the_choices_right() -> TestResult {
    use crate::bevy_shell::click_harness::player_keys::button_captioned;
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            one_to_one(owner, SIZES[0]);
            owner.settings.preferences.bar_actions.0.insert(
                0,
                BarAction::ToggleContainer {
                    definition: 43.try_into()?,
                },
            );
            Ok(())
        })?;
        client.player_right_click("slot 1", |app| slot(app, 0).ok())?;
        client.click("Edit Object", |app| button_captioned(app, "Edit Object"))?;
        let mut place = |caption: &'static str| -> TestResult<Rect> {
            Ok(client
                .shown(caption, |app| button_captioned(app, caption))?
                .1)
        };
        let select = place("Select Object")?;
        let first = place("Use on yourself")?;
        let second = place("Use on target")?;
        assert_eq!(select.size(), Vec2::new(86., 20.));
        assert_eq!(first.min.x - select.max.x, 5.);
        assert_eq!(first.min.y, select.min.y - 91.);
        assert_eq!(second.min.y - first.min.y, 20.);
        assert_eq!(place("Ok")?.size(), Vec2::new(43., 20.));
        Ok(())
    })
}
