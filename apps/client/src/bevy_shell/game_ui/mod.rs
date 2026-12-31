//! Shared in-game regions. Modules project the retained client owners into these anchors.
mod actions;
mod amount_slider;
mod analyser;
mod anchors;
pub(super) use anchors::*;
pub(in crate::bevy_shell) mod art;
mod bestiary;
mod bosstiary;
mod bug_report;
mod chat;
#[cfg(test)]
pub(super) use chat::fixture_transcript_text;
mod clipboard_writer;
mod coin_market;
mod condition_icon;
mod container_tools;
mod cyclopedia;
mod cyclopedia_frame;
mod cyclopedia_items;
mod cyclopedia_map;
mod cyclopedia_navigation;
#[cfg(test)]
#[path = "cyclopedia/tests.rs"]
mod cyclopedia_tests;
mod cyclopedia_tracker;
mod depot;
mod dialog;
pub(super) use dialog::dialog_frame;
mod feature_dialogs;
mod feature_forms;
mod forge;
pub(super) mod highscores;
mod hotkeys;
mod hud;
pub(in crate::bevy_shell) mod hud_panes;
mod imbuement_tracker;
mod imbuing;
mod install;
pub(super) use install::install;
mod inventory;
pub(super) use inventory::ItemPointerCapture;
#[cfg(test)]
pub(super) use inventory::initialize_item_pointer_test_state;
pub(super) mod inspect_player;
mod item_details;
mod item_facts;
mod journal;
pub(super) mod layout;
mod loot_pick;
pub(super) use loot_pick::LootPick;
#[cfg(test)]
pub(super) mod live_client_tests;
mod map_zoom;
mod market;
pub(super) mod minimap;
pub(super) mod modal;
mod npc_shop;
mod open;
pub(super) use open::*;
pub(super) mod options;
pub(in crate::bevy_shell) mod otui;
mod outfit;
#[path = "../../../../../crates/client-play/src/features/0025-appearance/preview.rs"]
mod outfit_preview;
mod party;
pub(super) mod party_target;
// The large windows that use every part follow this change.
#[allow(dead_code, unused_imports)]
mod parts;
mod portraits;
mod prey;
mod proficiency;
mod projection;
pub(super) use projection::project;
mod quick_loot;
#[cfg(test)]
mod refusal_tests;
mod reward_wall;
mod row_menu;
mod rule_violation;
pub(super) mod rule_violation_target;
pub(super) mod satellite_map;
pub(super) mod shared;
pub(in crate::bevy_shell) use shared::PreyTracker;
mod species;
mod spell_art;
mod spell_dock;
pub(in crate::bevy_shell) mod spell_dock_state;
mod stash;
mod store;
mod store_inbox;
mod task_board;
mod task_tracker;
mod team_finder;
mod trade;
mod tutorial;
mod unjustified_points;
pub(super) mod viewport;
mod wheel;
pub(in crate::bevy_shell) mod window_focus;
use super::{owner::HostOwner, ui::Skins};
use bevy::prelude::*;
use oteryn_client_ui_bevy as source;

mod regions;
pub(super) use regions::setup;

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
