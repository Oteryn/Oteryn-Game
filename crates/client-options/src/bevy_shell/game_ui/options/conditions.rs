//! Row 158: the HUD page's condition matrix; each condition shows or hides on the HUD above the
//! character and in the status bar independently, and Up / Down set the order both use.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::{
        art,
        condition_icon::{Icon, slot_key, state_sentence},
    },
    hints::Hint,
};
use crate::play::ReferencePreferences;
use bevy::{picking::hover::Hovered, ui_widgets::Activate};

#[derive(Component)]
pub struct Toggle {
    pub key: String,
    pub hud: bool,
}
#[derive(Component, Clone, Copy)]
pub struct Shift {
    pub index: usize,
    pub down: bool,
    /// The places to go: the states without a picture have no row, but a place in the order.
    pub places: usize,
}

pub fn visible(p: &ReferencePreferences, key: &str, hud: bool) -> bool {
    let hidden = if hud {
        &p.condition_hud_hidden
    } else {
        &p.condition_status_hidden
    };
    !hidden.iter().any(|value| value == key)
}

/// The name of a condition or of another state.
fn name(key: &str) -> &str {
    use oteryn_client_ui::condition_status::{icon_key, icon_label};
    if let Some(icon) = (1..=27).find(|&icon| icon_key(icon) == key) {
        return icon_label(icon).1;
    }
    match key {
        "Resting Area" => keys::localized("Resting Area", "Strefa odpoczynku"),
        "In Fight" => keys::localized("In Fight", "W walce"),
        "Hungry" => keys::localized("Hungry", "Głód"),
        _ => key,
    }
}

/// The picture of a condition or of another state.
fn icon(key: &str, label: &str) -> Icon {
    let mut icon = Icon::new(key, label, 1);
    // The taints have one picture for each level.
    icon.cell = match key {
        "Soul War" => Some(21),
        "Rotten Blood" => Some(32),
        _ => icon.cell,
    };
    icon
}

/// The picture of the condition before its name, and what it does while the pointer rests there.
fn picture(commands: &mut Commands, line: Entity, skins: &Skins, key: &str, label: &str) {
    let icon = icon(key, label);
    let short: String = label.chars().take(2).collect();
    let slot = art::spawn(
        commands,
        &skins.font,
        slot_key(&icon),
        &short,
        Vec2::splat(9.),
    );
    let holder = commands
        .spawn((
            Name::new(format!("hud.conditions.name.{key}")),
            sheet::styled_as(
                "options.conditions.name",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .id();
    if let Some(sentence) = state_sentence(key) {
        commands
            .entity(holder)
            .try_insert((Hovered::default(), Hint(sentence.to_owned())));
    }
    let text = commands
        .spawn(source::text(label, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            sheet::styled("options.conditions.text", Node::default()),
        ))
        .id();
    commands.entity(holder).add_children(&[slot, text]);
    commands.entity(line).insert_child(0, holder);
}

fn line(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    label: Option<&str>,
    stripe: bool,
) -> Entity {
    let line = commands
        .spawn((
            sheet::styled(
                "options.conditions.line",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    display: Display::Grid,
                    grid_template_columns: vec![
                        GridTrack::flex(1.),
                        GridTrack::px(104.),
                        GridTrack::px(104.),
                        GridTrack::px(30.),
                        GridTrack::px(34.),
                    ],
                    ..default()
                },
            ),
            BackgroundColor(if stripe {
                Color::srgba(1., 1., 1., 0.07)
            } else {
                Color::srgba(0., 0., 0., 0.09)
            }),
        ))
        .id();
    if let Some(label) = label {
        let text = commands
            .spawn(source::text(label, source::font(skins.font.clone(), false)))
            .try_insert((
                TextLayout::default(),
                sheet::styled("options.conditions.caption", Node::default()),
            ))
            .id();
        commands.entity(line).add_child(text);
    }
    commands.entity(parent).add_child(line);
    line
}

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    checks: &CheckSkins,
    draft: &ReferencePreferences,
    headers: &[Entity],
) {
    let table = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "options.conditions.table",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(table);
    let heading = line(
        commands,
        table,
        skins,
        Some(widgets::localized("Special Condition")),
        false,
    );
    commands.entity(heading).add_children(headers);
    let list = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            sheet::styled(
                "options.conditions.list",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(table).add_child(list);
    let keys: Vec<_> = draft
        .ordered_condition_keys()
        .into_iter()
        .enumerate()
        .filter(|(_, key)| icon(key, key).has_picture())
        .collect();
    for (row, (index, key)) in keys.iter().enumerate() {
        let index = *index;
        let bar = line(commands, list, skins, None, row % 2 == 0);
        picture(commands, bar, skins, key, name(key));
        for (hud, column) in [(true, "hud"), (false, "status")] {
            let shown = visible(draft, key, hud);
            let mut node = source::checkbox_row(false);
            node.justify_content = JustifyContent::Center;
            node.width = percent(100.);
            node.height = px(20.);
            let check = commands
                .spawn((
                    source::checkbox(node),
                    Name::new(format!("hud.conditions.{column}.{key}")),
                    Toggle {
                        key: key.clone(),
                        hud,
                    },
                ))
                .observe(toggle)
                .id();
            if shown {
                commands.entity(check).try_insert(bevy::ui::Checked);
            }
            let image = if shown {
                checks.checked.clone()
            } else {
                checks.unchecked.clone()
            };
            let indicator = commands.spawn(source::checkbox_indicator(image)).id();
            commands.entity(check).add_child(indicator);
            commands.entity(bar).add_child(check);
        }
        for (caption, down, width) in [("Up", false, 30.), ("Down", true, 34.)] {
            let button = section::action(
                commands,
                bar,
                skins,
                if down { "v" } else { "^" },
                width,
                &format!("hud.conditions.order.{index}.{caption}"),
                false,
            );
            let neighbour = if down {
                keys.get(row + 1)
            } else {
                row.checked_sub(1).and_then(|row| keys.get(row))
            };
            let places = neighbour.map_or(0, |(other, _)| other.abs_diff(index));
            commands
                .entity(button)
                .try_insert(Shift {
                    index,
                    down,
                    places,
                })
                .observe(shift);
            if neighbour.is_none() {
                commands
                    .entity(button)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn toggle(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    toggles: Query<&Toggle>,
    mut owner: NonSendMut<HostOwner>,
    state: Res<OptionsState>,
    guard: ModalGuard,
    mut commands: Commands,
    checks: Option<Res<CheckSkins>>,
    children: Query<&Children>,
    mut images: Query<&mut ImageNode>,
) {
    if !section::editable(&owner, &state, &guard, event.source, Page::Hud) {
        return;
    }
    let Ok(toggle) = toggles.get(event.source) else {
        return;
    };
    owner.edit_preferences(|draft| {
        draft.set_condition_visible(&toggle.key, toggle.hud, event.value);
    });
    // Update in place to keep the current scroll position while editing multiple rows.
    if event.value {
        commands.entity(event.source).try_insert(bevy::ui::Checked);
    } else {
        commands.entity(event.source).remove::<bevy::ui::Checked>();
    }
    if let (Some(checks), Ok(children)) = (checks, children.get(event.source)) {
        for child in children.iter() {
            if let Ok(mut image) = images.get_mut(child) {
                image.image = if event.value {
                    checks.checked.clone()
                } else {
                    checks.unchecked.clone()
                };
            }
        }
    }
}

pub fn shift(
    event: On<Activate>,
    shifts: Query<&Shift>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Hud) {
        return;
    }
    let Ok(&Shift {
        index,
        down,
        places,
    }) = shifts.get(event.entity)
    else {
        return;
    };
    owner.edit_preferences(|draft| {
        for step in 0..places {
            let from = if down {
                index + step
            } else {
                index.saturating_sub(step)
            };
            draft.move_special_condition(from, down);
        }
    });
    state.revision = state.revision.wrapping_add(1);
}
