//! The calls that open or close a window from outside of it.
use super::super::owner::HostOwner;
use oteryn_client_ui::party_skull::Intent;
pub(in crate::bevy_shell) fn open_quests(owner: &mut HostOwner) {
    if owner.input_locked() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.spellbook_set_open(false);
        play.link.open_quest_log(false);
    }
}

pub(in crate::bevy_shell) fn open_spells(owner: &mut HostOwner) {
    if owner.input_locked() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.quest_set_open(false);
        play.link.spell_catalog_open();
    }
}

pub(in crate::bevy_shell) fn open_market(owner: &mut HostOwner) {
    if owner.input_locked() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.market_set_open(true);
    }
}

pub(in crate::bevy_shell) fn open_party(owner: &mut HostOwner) {
    if !owner.modal_active()
        && let Some(play) = &owner.play
    {
        play.link.open_party();
    }
}

pub(in crate::bevy_shell) fn open_unjustified_points(owner: &HostOwner) {
    if owner.input_locked() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.party_skull_open();
        play.link.party_skull_request(Intent::PvpStatus);
    }
}

/// The saved-layout panel id of a tracker window.
pub(in crate::bevy_shell) fn tracker_layout_id(boss: bool) -> &'static str {
    if boss {
        "bosstiary-tracker"
    } else {
        "bestiary-tracker"
    }
}

/// Opens or closes a tracker window and records it in the saved layout, so the next session
/// reopens it.
pub(in crate::bevy_shell) fn toggle_cyclopedia_tracker(owner: &mut HostOwner, boss: bool) {
    let Some(play) = &owner.play else {
        return;
    };
    play.link.cyclopedia_tracker_widget_toggle(boss);
    let panel = play.link.cyclopedia_tracker_panel();
    let open = if boss {
        panel.bosstiary_widget_open
    } else {
        panel.bestiary_widget_open
    };
    if owner
        .settings
        .preferences
        .panel_visible(tracker_layout_id(boss))
        == open
    {
        return;
    }
    let mut preferences = owner.settings.preferences.clone();
    if open {
        preferences
            .visible_panels
            .push(tracker_layout_id(boss).into());
    } else {
        preferences
            .visible_panels
            .retain(|id| id != tracker_layout_id(boss));
    }
    owner.settings.apply(preferences);
}

pub(in crate::bevy_shell) fn restore_outfit_draft(link: &crate::play::PlayLink) {
    let panel = link.appearance_panel();
    if panel.pending {
        return;
    }
    let selection = panel
        .confirmed
        .as_ref()
        .map(|confirmed| &confirmed.selection);
    let fields = if let Some(selection) = selection {
        let [head, body, legs, feet] = selection.colours;
        [
            selection.outfit_key.clone(),
            selection.addons.to_string(),
            selection.mount_key.clone().unwrap_or_default(),
            format!("{head},{body},{legs},{feet}"),
        ]
    } else {
        [
            panel
                .catalogue
                .as_ref()
                .and_then(|catalogue| catalogue.outfits.first())
                .map_or_else(String::new, |outfit| outfit.key.clone()),
            "0".into(),
            String::new(),
            "0,0,0,0".into(),
        ]
    };
    for (index, value) in fields.into_iter().enumerate() {
        link.appearance_edit(index, value);
    }
}

/// Closes the editor as its Cancel button does; the edited look is dropped.
pub(in crate::bevy_shell) fn cancel_outfit(link: &crate::play::PlayLink) {
    restore_outfit_draft(link);
    link.appearance_close();
}
