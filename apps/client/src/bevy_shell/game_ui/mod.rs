//! Shared in-game regions. Modules project the retained client owners into these anchors.
// Windows and shared parts live in packages of their own; their modules keep their paths here.
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::{cyclopedia, cyclopedia_navigation};
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::store_inbox;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::hotkeys;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::coin_market;

pub(crate) mod actions;
pub(crate) mod analyser;
pub(crate) mod art;
pub(crate) mod bestiary;
pub(crate) mod bosstiary;
pub(crate) mod bug_report;
pub(crate) mod chat;
#[cfg(test)]
pub(super) use chat::fixture_transcript_text;
pub(crate) mod container_tools;
pub(crate) mod cyclopedia_frame;
pub(crate) mod cyclopedia_items;
pub(crate) mod cyclopedia_map;
#[cfg(test)]
#[path = "cyclopedia/tests.rs"]
mod cyclopedia_tests;
pub(crate) mod cyclopedia_tracker;
pub(crate) mod depot;
pub(crate) mod feature_dialogs;
pub(crate) mod feature_forms;
pub(crate) mod forge;
pub(crate) mod highscores;
pub(crate) mod hud;
pub(crate) mod hud_panes;
pub(crate) mod imbuement_tracker;
pub(crate) mod imbuing;
mod install;
pub(super) use install::install;
pub(crate) mod inventory;
pub(super) use inventory::ItemPointerCapture;
#[cfg(test)]
pub(super) use inventory::initialize_item_pointer_test_state;
pub(crate) mod item_details;
pub(crate) mod journal;
pub(crate) mod layout;
#[cfg(test)]
pub(super) mod live_client_tests;
pub(crate) mod map_zoom;
pub(crate) mod market;
pub(crate) mod minimap;
pub(crate) mod npc_shop;
pub(crate) mod options;
pub(crate) mod outfit;
pub(crate) mod parts;
pub(crate) mod party;
pub(crate) mod prey;
pub(crate) mod proficiency;
pub(crate) mod quick_loot;
#[cfg(test)]
mod refusal_tests;
pub(crate) mod reward_calendar;
pub(crate) mod reward_wall;
pub(crate) mod rule_violation;
pub(crate) mod satellite_map;
pub(crate) mod spell_dock;
pub(crate) mod stash;
pub(crate) mod store;
pub(crate) mod task_board;
pub(crate) mod task_tracker;
pub(crate) mod team_finder;
pub(crate) mod trade;
pub(crate) mod tutorial;
pub(crate) mod unjustified_points;
pub(crate) mod wheel;
#[cfg(test)]
use bevy::prelude::*;
#[cfg(test)]
use oteryn_client_ui_bevy as source;

pub(crate) mod regions;

#[cfg(test)]
mod native_tests;

#[cfg(test)]
#[path = "native_tests/pointer_layout.rs"]
mod pointer_layout;

#[cfg(test)]
pub(crate) fn lifecycle_app(
    link: crate::play::PlayLink,
    journal: bool,
) -> Result<App, Box<dyn std::error::Error + Send + Sync>> {
    use super::owner::{ActivePlay, HostOwner, Phase};
    use bevy::{asset::AssetPlugin, input_focus::InputFocus};

    let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
    owner.play = Some(ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, super::ui::setup);
    modal::install(&mut app);
    if journal {
        app.add_message::<bevy::input::keyboard::KeyboardInput>();
        parts::install(&mut app);
        self::journal::install(&mut app);
    } else {
        store_inbox::install(&mut app);
    }
    app.update();
    Ok(app)
}

#[cfg(test)]
pub(crate) fn lifecycle_open_journal(app: &mut App) {
    open_spells(&mut app.world_mut().non_send_mut::<super::owner::HostOwner>());
    app.update();
}

#[cfg(test)]
pub(crate) fn paging_sweep_app(
    link: crate::play::PlayLink,
    window: &str,
) -> Result<App, Box<dyn std::error::Error + Send + Sync>> {
    use super::owner::{ActivePlay, HostOwner, Phase};
    use bevy::{asset::AssetPlugin, input_focus::InputFocus};

    let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
    owner.play = Some(ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    owner.phase = Phase::Playing;
    if window == "bosstiary" {
        owner
            .settings
            .preferences
            .visible_panels
            .push("bosstiary".into());
    }
    let generation = owner.generation();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_non_send(owner)
        .add_systems(Startup, super::ui::setup);
    modal::install(&mut app);
    match window {
        "analyser" => analyser::install(&mut app),
        "bosstiary" => bosstiary::install(&mut app),
        "boss-cooldowns" => feature_forms::install(&mut app),
        "journal" => {
            app.add_message::<bevy::input::keyboard::KeyboardInput>();
            journal::install(&mut app);
        }
        "houses" => {
            app.add_message::<bevy::input::keyboard::KeyboardInput>();
            feature_dialogs::paging_sweep_houses(&mut app, generation);
        }
        "stash" => stash::install(&mut app),
        "atlas" => cyclopedia_map::install(&mut app),
        "store" => store::install(&mut app),
        "outfit" => outfit::install(&mut app),
        _ => return Err("unknown paging fixture".into()),
    }
    app.update();
    Ok(app)
}
