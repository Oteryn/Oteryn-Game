//! Named local copies of the appearance draft. Applying a preset still requires OK.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{text::EditableText, ui_widgets::TextInput};

#[derive(Component)]
pub struct NameField(pub String);

#[derive(Clone)]
pub enum Control {
    Apply(String),
    Create,
    Delete,
    Rename,
    Update,
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    owner: &HostOwner,
    panel: &Panel,
    selected: Option<&str>,
    retained: Option<Entity>,
) {
    let generation = owner.generation();
    let presets = &owner.settings.preferences.outfit_presets;
    for (name, (fields, _)) in presets {
        let row = button(
            commands,
            skin,
            root,
            generation,
            Kind::Preset(Control::Apply(name.clone())),
            name,
        );
        picture(commands, row, outfit_look(panel, &fields[0]));
    }
    button(
        commands,
        skin,
        root,
        generation,
        Kind::Preset(Control::Create),
        "Create preset",
    );
    if let Some(name) = selected.filter(|name| presets.contains_key(*name)) {
        let editor = retained.unwrap_or_else(|| {
            let mut text = EditableText::new(name);
            text.max_characters = Some(128);
            commands
                .spawn((
                    NameField(name.into()),
                    TextInput,
                    text,
                    source::font(skin.font.clone(), false),
                    TextColor(source::TEXT_COLOR),
                    bevy::input_focus::tab_navigation::TabIndex(0),
                    bevy::text::TextCursorStyle::default(),
                    sheet::styled(
                        "outfit.preset.name",
                        Node {
                            width: percent(100.),
                            ..default()
                        },
                    ),
                ))
                .id()
        });
        commands.entity(root).add_child(editor);
        for (label, action) in [
            ("Update preset", Control::Update),
            ("Rename preset", Control::Rename),
            ("Delete preset", Control::Delete),
        ] {
            button(
                commands,
                skin,
                root,
                generation,
                Kind::Preset(action),
                label,
            );
        }
    }
}

pub fn activate(owner: &mut HostOwner, state: &mut State, action: &Control, input: String) {
    let Some(play) = &owner.play else { return };
    let panel = play.link.appearance_panel();
    if !panel.open || panel.pending || !panel.selected {
        return;
    }
    state.preset_refusal = None;
    state.dirty = true;
    let mut prefs = owner.settings.preferences.clone();
    let familiars = &mut prefs.outfit_familiars;
    let familiar = state.familiar.kept().map(str::to_owned);
    let presets = &mut prefs.outfit_presets;
    let draft = (
        std::array::from_fn(|index| panel.fields[index].clone()),
        state.preset_riding.or_else(|| play.link.riding()),
    );
    match action {
        Control::Apply(name) => {
            let Some(saved) = presets.get(name) else {
                return;
            };
            if !apply(&play.link, state, name, saved) {
                state.preset_refusal = Some("This character cannot wear that preset.");
                return;
            }
            state.want_familiar(familiars.get(name).map(String::as_str));
        }
        Control::Create => {
            if presets.len() >= 64 {
                state.preset_refusal = Some("You cannot keep more than 64 presets.");
                return;
            }
            if panel.preview().is_none() {
                return;
            }
            let mut name = "New Preset".to_string();
            for index in 2..=65 {
                if !presets.contains_key(&name) {
                    break;
                }
                name = format!("New Preset {index}");
            }
            presets.insert(name.clone(), draft);
            keep_familiar(familiars, &name, familiar);
            state.preset = Some(name);
        }
        Control::Delete | Control::Update | Control::Rename => {
            let Some(name) = state
                .preset
                .as_ref()
                .filter(|name| presets.contains_key(*name))
            else {
                return;
            };
            match action {
                Control::Delete => {
                    presets.remove(name);
                    familiars.remove(name);
                    state.preset = None;
                }
                Control::Update if panel.preview().is_some() => {
                    presets.insert(name.clone(), draft);
                    // Without the owned familiars the player cannot have chosen another one.
                    if familiar.is_some() || state.familiar.known() {
                        keep_familiar(familiars, name, familiar);
                    }
                }
                Control::Rename => {
                    let next = input.trim();
                    let refusal = if next == name {
                        return;
                    } else if next.is_empty() {
                        Some("Enter a name for the preset.")
                    } else if next.len() > 128 || next.chars().any(char::is_control) {
                        Some("This name is too long or has forbidden characters.")
                    } else if presets.contains_key(next) {
                        Some("Another preset already has this name.")
                    } else {
                        None
                    };
                    if refusal.is_some() {
                        state.preset_refusal = refusal;
                        return;
                    }
                    if let Some(saved) = presets.remove(name) {
                        presets.insert(next.into(), saved);
                        let familiar = familiars.remove(name);
                        keep_familiar(familiars, next, familiar);
                        state.preset = Some(next.into());
                    }
                }
                _ => return,
            }
        }
    }
    if prefs != owner.settings.preferences {
        owner.settings.apply(prefs);
    }
}

fn keep_familiar(
    familiars: &mut std::collections::BTreeMap<String, String>,
    name: &str,
    key: Option<String>,
) {
    match key {
        Some(key) => familiars.insert(name.to_owned(), key),
        None => familiars.remove(name),
    };
}

/// Whether the draft is still what the preset holds.
pub(super) fn shown(
    state: &State,
    draft: &[String],
    (fields, riding): &([String; 4], Option<bool>),
) -> bool {
    draft.starts_with(fields)
        && state
            .preset_riding
            .is_none_or(|now| Some(now) == wish(fields, *riding))
}
/// A preset without a mount never asks to ride.
fn wish(fields: &[String; 4], riding: Option<bool>) -> Option<bool> {
    riding.map(|value| value && !fields[2].is_empty())
}
/// Puts a saved preset into the draft.
pub(super) fn apply(
    link: &crate::play::PlayLink,
    state: &mut State,
    name: &str,
    (fields, riding): &([String; 4], Option<bool>),
) -> bool {
    let mut panel = link.appearance_panel();
    let expected = panel.clone();
    panel.fields[..4].clone_from_slice(fields);
    if panel.preview().is_none()
        || !edit(&mut panel, &Kind::Mount(fields[2].clone()))
        || !link.appearance_preset(&expected, fields)
    {
        return false;
    }
    state.preset_riding = wish(fields, *riding);
    state.preset = Some(name.to_owned());
    true
}

/// Sends the outfit; the wish to ride goes out once the server has taken it.
pub(super) fn accept(link: &crate::play::PlayLink, riding: Option<bool>) {
    match riding {
        Some(riding) => {
            link.appearance_accept_preset(riding);
        }
        None => send(link, &Kind::Ok),
    }
}

pub(super) fn send_selection(link: &crate::play::PlayLink, kind: &Kind, state: &mut State) {
    // The box only marks the wish; OK mounts or dismounts.
    if matches!(kind, Kind::Riding) {
        if let Some(riding) = state.preset_riding.or_else(|| link.riding()) {
            state.preset_riding = Some(!riding);
            state.dirty = true;
        }
        return;
    }
    if matches!(kind, Kind::Ok) {
        state.confirm(link);
        return;
    }
    send(link, kind);
    if matches!(kind, Kind::Mount(key) if key.is_empty()) && state.preset_riding.is_some() {
        state.preset_riding = Some(false);
    }
}
