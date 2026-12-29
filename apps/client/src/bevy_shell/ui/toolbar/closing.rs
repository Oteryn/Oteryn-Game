//! The second click on a toolbar button closes its window, as the reference client's `toggle()`
//! does. [`super::open_toolbar`] stays open-only, because menus and info rows call it too.
use super::{
    Control, HostOwner, Manager,
    grid::{ControlButton, Extra},
    open_toolbar,
};
use crate::{
    bevy_shell::{
        controls::WindowRequest, game_ui, owner::BossTab, ui::window_layout::OpenWindows,
    },
    play::{FeatureForm, PlayLink},
};
use bevy::{
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::*,
    ui::{CalculatedClip, UiGlobalTransform},
    window::PrimaryWindow,
};
use oteryn_client_ui::analyser::Tool;

/// The entries whose window dims the whole screen and takes every click beside itself.
pub(super) const DIMMED: &[&str] = &[
    "bug",
    "memorial",
    "premium",
    "private",
    "report",
    "returner",
    "sanctions",
    "shell.change_channel",
    "shell.notices",
    "tibia.friends",
    "tibia.manage_shortcuts",
    "tibia.player_guide",
];

fn id(button: ControlButton) -> Option<&'static str> {
    match button {
        ControlButton::Grid(control) => Some(control.id()),
        ControlButton::Extra(extra) => Some(extra.id()),
        ControlButton::Manage => Some(Extra::ManageShortcuts.id()),
        ControlButton::Store | ControlButton::Options | ControlButton::Logout => None,
    }
}

/// Closes the window of this button; `false` when it was not open. The entries that switch a
/// panel or a tracker on and off keep their own toggle and are not known here.
pub(super) fn close(
    owner: &mut HostOwner,
    manager: &mut Manager,
    windows: &OpenWindows,
    button: ControlButton,
) -> bool {
    let Some(id) = id(button) else {
        return false;
    };
    match id {
        "tibia.manage_shortcuts" => return std::mem::take(&mut manager.open),
        "shell.change_channel" => return owner.cancel_channel_switch(),
        "tibia.boss_slots" => {
            return owner.settings.preferences.panel_visible("bosstiary")
                && owner.boss_tab == BossTab::Slots
                && open_toolbar(owner, Control::Panel("bosstiary"));
        }
        "highscores" => {
            let open = owner.controls.highscores_generation == Some(owner.generation());
            if open {
                owner.controls.highscores_generation = None;
                if let Some(play) = &owner.play {
                    play.link.highscores_close();
                }
            }
            return open;
        }
        "houses" | "map" => {
            let open = windows.shows(if id == "map" { "satellite_map" } else { id });
            if open {
                owner.request_window(WindowRequest::Close(id));
            }
            return open;
        }
        _ => {}
    }
    let Some(play) = &owner.play else {
        return false;
    };
    let link = &play.link;
    if id == "proficiency" {
        // An unsaved draft still asks before the window goes.
        let open = link.weapon_proficiency_is_open();
        if open {
            owner.request_window(WindowRequest::Close(id));
        }
        return open;
    }
    close_panel(link, id)
}

fn close_panel(link: &PlayLink, id: &str) -> bool {
    if let Some(form) = FeatureForm::of_button(id) {
        let open = link.feature_form_view(form).open;
        if open {
            link.feature_form_close(form);
        }
        return open;
    }
    let (open, close): (bool, fn(&PlayLink)) = match id {
        "bestiary" => (
            link.charm_progression_panel().open,
            PlayLink::bestiary_close,
        ),
        "bug" => (
            link.player_report_panel().bug.open,
            PlayLink::bug_report_close,
        ),
        "cyclopedia" => (link.cyclopedia_character_panel().open, |link| {
            link.window_toggle("0199-cyclopedia-character-open", &[]);
        }),
        "forge" => (link.item_forge_panel().open, |link| {
            use crate::play::feature_0152_item_forge::view::ForgeControl;
            link.forge_dispatch_bound(&link.item_forge_panel(), ForgeControl::Close);
        }),
        "imbuing" => (link.imbue_panel().open, |link| {
            use crate::play::feature_0068_imbue::input::ImbueViewAction;
            link.imbue_dispatch_bound(&link.imbue_panel(), ImbueViewAction::Close);
        }),
        "outfit" => (link.appearance_panel().open, game_ui::cancel_outfit),
        "prey" => (link.prey_panel().open, |link| link.prey_set_open(false)),
        "report" => (
            link.player_report_panel().open,
            PlayLink::rule_violation_close,
        ),
        "rewards" => (link.daily_reward_panel().open, PlayLink::daily_reward_close),
        "shell.cyclopedia_map" => (
            link.cyclopedia_map_panel().geometry.open,
            PlayLink::cyclopedia_atlas_close,
        ),
        "shell.depot" => (link.depot_panel().open, |link| {
            use crate::play::feature_0037_depot::view::DepotUiAction;
            link.depot_action_bound(&link.depot_panel(), DepotUiAction::Close, None);
        }),
        "shell.inspection" => (link.inspection_panel().open, |link| {
            link.inspection_set_open(false);
        }),
        "shell.loot" => (link.discovery_panel().loot.open, |link| {
            use crate::play::feature_0098_quick_loot::view::QuickLootControl;
            link.quick_loot_dispatch_bound(&link.quick_loot_panel(), QuickLootControl::Close);
        }),
        "shell.market" => (link.market_panel().open, |link| link.market_set_open(false)),
        "shell.notices" | "tibia.player_guide" => (link.notices_panel().open, |link| {
            link.notices_set_open(false);
        }),
        "shell.party" => (link.party_is_open(), PlayLink::party_close),
        // `quest_window_open` is true for the tracker alone as well.
        "shell.quests" => (link.window_open("0016-quest-log-open"), |link| {
            link.quest_set_open(false);
        }),
        "shell.social" => (link.discovery_panel().teams.open, |link| {
            let panel = link.discovery_panel();
            link.team_dispatch_bound(
                &panel.teams,
                &panel.leader,
                crate::play::feature_0232_team_finder_members::input::TeamControl::Close,
            );
        }),
        "shell.store_inbox" => (link.cyclopedia_character_panel().inbox_items.open, |link| {
            link.store_inbox_set_open(false)
        }),
        "shell.unjustified_points" => (link.party_skull_panel().open, PlayLink::party_skull_close),
        "stash" => (link.stash_panel().open, PlayLink::stash_close),
        "tasks" => (link.task_board_panel().open, |link| {
            link.task_board_set_open(false);
        }),
        "tibia.kill_tracker" => {
            let panel = link.analyser_panel();
            (
                panel.open && panel.open_tools.contains(&Tool::Kills),
                |link| {
                    // The close acts on the chosen tool; the other analysers stay open.
                    link.analyser_select(Tool::Kills.key());
                    link.analyser_close();
                },
            )
        }
        "wheel" => (link.wheel_panel().open, |link| {
            use crate::play::WheelControl;
            link.wheel_control_bound(&link.wheel_panel(), WheelControl::Close, false);
        }),
        _ => return false,
    };
    if open {
        close(link);
    }
    open
}

type Buttons<'w, 's> = Query<
    'w,
    's,
    (
        &'static ControlButton,
        &'static ComputedNode,
        &'static UiGlobalTransform,
        &'static InheritedVisibility,
        Option<&'static CalculatedClip>,
    ),
>;

/// A dimmed window takes the click meant for the button behind it. When that button is the
/// window's own, the click closes the window; every other button stays fenced.
pub(in crate::bevy_shell) fn close_behind_dimmed(
    event: On<PointerClick>,
    buttons: Buttons,
    screens: Query<&Window, With<PrimaryWindow>>,
    windows: OpenWindows,
    mut owner: NonSendMut<HostOwner>,
    mut manager: ResMut<Manager>,
) {
    if event.button != PointerButton::Primary
        || event.entity != event.original_event_target()
        || !windows.only_dialog(event.entity)
    {
        return;
    }
    let point = event.pointer.position * screens.single().map_or(1., Window::scale_factor);
    let Some(button) = buttons
        .iter()
        .find_map(|(button, node, transform, visible, clip)| {
            (visible.get()
                && node.contains_point(*transform, point)
                && clip.is_none_or(|clip| clip.contains_point(point)))
            .then_some(*button)
        })
    else {
        return;
    };
    if id(button).is_some_and(|id| {
        DIMMED.contains(&id) && (id == "shell.change_channel" || !owner.modal_active())
    }) {
        close(&mut owner, &mut manager, &windows, button);
    }
}
