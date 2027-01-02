//! The options window shows bars 1 to 3 of a side, over the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::{BarAction, BarDock},
};

/// The bar a node belongs to and the dock that bar sits on.
fn place_of(world: &World, slot: Entity) -> Option<(usize, BarDock)> {
    let mut bar = None;
    let mut current = slot;
    while let Some(parent) = world.get::<ChildOf>(current) {
        current = parent.parent();
        if let Some(row) = world.get::<BarRow>(current) {
            bar = Some(row.0);
        }
        if let Some(anchor) = world.get::<DockAnchor>(current) {
            return bar.map(|bar| (bar, anchor.0));
        }
    }
    None
}

/// The bars the player sees.
fn shown_bars(app: &mut App) -> Vec<usize> {
    let world = app.world_mut();
    let mut bars: Vec<usize> = world
        .query::<(&BarRow, &Node)>()
        .iter(world)
        .filter(|(_, node)| node.display != Display::None)
        .map(|(row, _)| row.0)
        .collect();
    bars.sort_unstable();
    bars
}

#[test]
fn ticked_bars_of_each_side_show_on_their_dock_with_their_own_slots() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // The first bottom bar shows from the start.
            for (dock, ticks, bars) in [
                (
                    BarDock::Bottom,
                    &["action_bars.bottom_2", "action_bars.bottom_3"][..],
                    [0, 3, 4],
                ),
                (
                    BarDock::Left,
                    &[
                        "action_bars.left_1",
                        "action_bars.left_2",
                        "action_bars.left_3",
                    ][..],
                    [1, 5, 6],
                ),
                (
                    BarDock::Right,
                    &[
                        "action_bars.right_1",
                        "action_bars.right_2",
                        "action_bars.right_3",
                    ][..],
                    [2, 7, 8],
                ),
            ] {
                let mut client = Client::new(size, |owner, _| {
                    // The first slot of every bar holds a text of its own.
                    for bar in 0..9 {
                        owner.settings.preferences.bar_actions.0.insert(
                            bar * ROW_SLOTS,
                            BarAction::Text {
                                text: format!("bar{bar}"),
                                send_automatically: true,
                            },
                        );
                    }
                    owner.open_graphics();
                    Ok(())
                })?;
                assert_eq!(shown_bars(&mut client.app), [0]);
                for tick in ticks {
                    client.click_option(tick)?;
                }
                client.click_option("options.ok")?;
                let mut expected = bars.to_vec();
                if !expected.contains(&0) {
                    expected.insert(0, 0);
                }
                client.wait("the ticked bars", |app| shown_bars(app) == expected)?;
                for bar in bars {
                    let (entity, _) = client
                        .shown(&format!("the first slot of bar {bar}"), |app| {
                            slot(app, bar * ROW_SLOTS).ok()
                        })?;
                    let world = client.app.world_mut();
                    assert_eq!(place_of(world, entity), Some((bar, dock)));
                    let caption = world
                        .query::<(&ChildOf, &SlotCaption, &Text)>()
                        .iter(world)
                        .find(|(parent, _, _)| parent.parent() == entity)
                        .map(|(_, _, text)| text.0.clone())
                        .ok_or("slot caption")?;
                    assert!(
                        caption.lines().any(|line| line == format!("bar{bar}")),
                        "bar {bar} shows {caption:?}"
                    );
                }
            }
        }
        Ok(())
    })
}
