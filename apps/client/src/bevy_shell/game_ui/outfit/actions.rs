//! What the outfit window's buttons do.
use super::*;

pub(super) fn intent(kind: &Kind) -> Option<Intent> {
    matches!(kind, Kind::Ok).then_some(Intent::Apply)
}

pub(super) fn edit(panel: &mut Panel, kind: &Kind) -> bool {
    if panel.pending || !panel.selected {
        return false;
    }
    match kind {
        Kind::Addon(bit) => panel.toggle_addon(*bit),
        Kind::Outfit(key) => {
            let Some(outfit) = panel
                .catalogue
                .as_ref()
                .and_then(|c| c.outfits.iter().find(|o| &o.key == key))
            else {
                return false;
            };
            panel.fields[0] = key.clone();
            panel.fields[1] =
                (panel.fields[1].parse::<u8>().unwrap_or(0) & outfit.permitted_addons).to_string();
            true
        }
        Kind::Mount(key) => {
            if !key.is_empty()
                && !panel
                    .catalogue
                    .as_ref()
                    .is_some_and(|c| c.mounts.contains(key))
            {
                return false;
            }
            panel.fields[2] = key.clone();
            true
        }
        Kind::Colour(part, colour) => {
            if *part >= 4
                || !panel
                    .catalogue
                    .as_ref()
                    .is_some_and(|c| *colour < c.palette.len())
            {
                return false;
            }
            let mut colours: Vec<_> = panel.fields[3].split(',').map(str::to_owned).collect();
            if colours.len() != 4 {
                return false;
            }
            colours[*part] = colour.to_string();
            panel.fields[3] = colours.join(",");
            true
        }
        Kind::Familiar(_)
        | Kind::Gallery(_)
        | Kind::Preset(_)
        | Kind::Preview(_)
        | Kind::Ok
        | Kind::Close
        | Kind::PresetsTab
        | Kind::Bars
        | Kind::MountTab(_)
        | Kind::FamiliarTab
        | Kind::ColourPart(_)
        | Kind::Riding => false,
    }
}

pub(super) fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut owner: NonSendMut<HostOwner>,
    names: Query<&bevy::text::EditableText, With<presets::NameField>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if action.generation != owner.generation() || owner.input_locked() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if matches!(action.kind, Kind::Bars) {
        state.show_bars = !state.show_bars;
        state.dirty = true;
        return;
    }
    if matches!(action.kind, Kind::PresetsTab) {
        state.presets_tab = !state.presets_tab;
        state.dirty = true;
        return;
    }
    if matches!(action.kind, Kind::FamiliarTab) {
        state.familiar_tab = true;
        state.mount_tab = false;
        state.presets_tab = false;
        state.dirty = true;
        return;
    }
    if let Kind::MountTab(mounts) = &action.kind {
        if state.presets_tab || state.familiar_tab {
            state.presets_tab = false;
            state.familiar_tab = false;
            state.dirty = true;
        }
        if state.mount_tab != *mounts {
            state.mount_tab = *mounts;
            state.dirty = true;
        }
        return;
    }
    if let Kind::ColourPart(part) = &action.kind {
        if *part < PARTS.len() && state.colour_part != *part {
            state.colour_part = *part;
            state.dirty = true;
        }
        return;
    }
    if matches!(action.kind, Kind::Close) {
        cancel(&play.link);
        state.reset_gallery();
        return;
    }
    // OK was pressed and the outfit follows the answer about the familiar: exactly what the
    // player confirmed goes out then.
    if state.familiar.confirming() {
        return;
    }
    if let Kind::Familiar(control) = &action.kind {
        familiar::activate(control, &play.link, &mut state);
        return;
    }
    if let Kind::Gallery(action) = &action.kind {
        gallery::activate(action, &play.link, &mut state);
        return;
    }
    if let Kind::Preset(control) = &action.kind {
        presets::activate(
            &mut owner,
            &mut state,
            control,
            names
                .single()
                .ok()
                .map(|field| field.value().to_string())
                .unwrap_or_default(),
        );
        return;
    }
    if let Kind::Preview(control) = &action.kind {
        state.playback.edit(control);
        state.dirty |= matches!(
            control,
            animation::Control::Floor
                | animation::Control::Character
                | animation::Control::Mount
                | animation::Control::Movement(_)
        );
        return;
    }
    presets::send_selection(&play.link, &action.kind, &mut state);
}

pub(super) fn restore_draft(link: &crate::play::PlayLink) {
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

pub(super) fn cancel(link: &crate::play::PlayLink) {
    restore_draft(link);
    link.appearance_close();
}

pub(super) fn send(link: &crate::play::PlayLink, kind: &Kind) {
    let mut panel = link.appearance_panel();
    if panel.pending {
        return;
    }
    if let Some(intent) = intent(kind) {
        link.appearance_request(intent);
    } else if edit(&mut panel, kind) {
        for (index, value) in panel.fields.into_iter().enumerate() {
            link.appearance_edit(index, value);
        }
    }
}
