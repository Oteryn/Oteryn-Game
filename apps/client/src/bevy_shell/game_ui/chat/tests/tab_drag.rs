//! Channel tabs dragged along the bar, over the whole client.
use super::{
    super::*,
    batch9_channels::{console, local, ready, tab},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use commands::Tab;
use oteryn_client_ui::chat::ChannelTab;
use oteryn_session::test_support::wire::chat::{self, ChatRoomSet};

/// The left edges of Local Chat, Loot and the Server Log on the bar.
fn places(app: &mut App) -> Option<[f32; 3]> {
    let wanted = [
        local(),
        Tab::Channel(ChannelTab::Loot),
        Tab::Channel(ChannelTab::ServerLog),
    ];
    let mut places = [0.; 3];
    for (place, wanted) in places.iter_mut().zip(&wanted) {
        let entity = tab(app, wanted)?;
        *place = app
            .world()
            .get::<bevy::ui::UiGlobalTransform>(entity)?
            .translation
            .x;
    }
    Some(places)
}

fn drag(live: &mut Live, from: &Tab, onto: &Tab) -> TestResult {
    live.client.drag(
        ("the dragged tab", |app: &mut App| tab(app, from)),
        ("the tab under the pointer", |app: &mut App| tab(app, onto)),
    )
}

#[test]
fn a_dragged_tab_takes_the_place_it_was_dropped_on() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let capabilities = [6, chat::CAPABILITY_CHAT_V1];
            let mut live = console(size, &capabilities, ChatRoomSet::default())?;
            ready(&mut live)?;
            let [loot, log] = [ChannelTab::Loot, ChannelTab::ServerLog].map(Tab::Channel);
            live.client.wait("the loot before the log", |app| {
                places(app).is_some_and(|[first, loot, log]| first < loot && loot < log)
            })?;
            drag(&mut live, &log, &loot)?;
            live.client.wait("the log before the loot", |app| {
                places(app).is_some_and(|[first, loot, log]| first < log && log < loot)
            })?;
            // A drop on Local Chat puts the tab behind it.
            drag(&mut live, &loot, &local())?;
            live.client.wait("the loot before the log again", |app| {
                places(app).is_some_and(|[first, loot, log]| first < loot && loot < log)
            })?;
            // Local Chat itself stays where it is, and the drag selected no tab.
            drag(&mut live, &local(), &log)?;
            live.client.wait("the same bar", |app| {
                places(app).is_some_and(|[first, loot, log]| first < loot && loot < log)
                    && tab(app, &local())
                        .is_some_and(|tab| app.world().get::<bevy::ui::Checked>(tab).is_some())
            })?;
        }
        Ok(())
    })
}
