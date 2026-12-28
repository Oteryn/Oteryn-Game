//! Row 158: the HUD page's condition matrix; each condition shows or hides on the HUD above the
//! character and in the status bar independently, and Up / Down set the order both use.
use super::*;
use crate::play::ReferencePreferences;
use bevy::ui_widgets::Activate;

#[derive(Component)]
pub(super) struct Toggle {
    key: String,
    hud: bool,
}
#[derive(Component, Clone, Copy)]
pub(super) struct Shift {
    index: usize,
    down: bool,
}

fn visible(p: &ReferencePreferences, key: &str, hud: bool) -> bool {
    let hidden = if hud {
        &p.condition_hud_hidden
    } else {
        &p.condition_status_hidden
    };
    !hidden.iter().any(|value| value == key)
}

fn line(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    label: &str,
    stripe: bool,
) -> Entity {
    let line = commands
        .spawn((
            Node {
                width: percent(100.),
                min_height: px(20.),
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
                column_gap: px(2.),
                padding: px(3.).horizontal(),
                ..default()
            },
            BackgroundColor(if stripe {
                Color::srgba(1., 1., 1., 0.07)
            } else {
                Color::srgba(0., 0., 0., 0.09)
            }),
        ))
        .id();
    let text = commands
        .spawn(source::text(label, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                min_width: px(0.),
                ..default()
            },
        ))
        .id();
    commands.entity(line).add_child(text);
    commands.entity(parent).add_child(line);
    line
}

pub(super) fn build(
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
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(2.)),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(table);
    let heading = line(
        commands,
        table,
        skins,
        widgets::localized("Special Condition"),
        false,
    );
    commands.entity(heading).add_children(headers);
    let list = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            Node {
                width: percent(100.),
                height: px(120.),
                flex_shrink: 0.,
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(table).add_child(list);
    let keys = draft.ordered_condition_keys();
    let count = keys.len();
    for (index, key) in keys.into_iter().enumerate() {
        let bar = line(
            commands,
            list,
            skins,
            (1..=27)
                .find(|&icon| oteryn_client_ui::condition_status::icon_key(icon) == key)
                .map(|icon| oteryn_client_ui::condition_status::icon_label(icon).1)
                .unwrap_or(&key),
            index % 2 == 0,
        );
        for (hud, column) in [(true, "hud"), (false, "status")] {
            let shown = visible(draft, &key, hud);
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
            commands
                .entity(button)
                .try_insert(Shift { index, down })
                .observe(shift);
            if (!down && index == 0) || (down && index + 1 == count) {
                commands
                    .entity(button)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn toggle(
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

fn shift(
    event: On<Activate>,
    shifts: Query<&Shift>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Hud) {
        return;
    }
    let Ok(&Shift { index, down }) = shifts.get(event.entity) else {
        return;
    };
    owner.edit_preferences(|draft| {
        draft.move_special_condition(index, down);
    });
    state.revision = state.revision.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::condition_status::icon_key;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn set_visible(app: &mut App, key: &str, hud: bool, value: bool) {
        let button = app
            .world_mut()
            .spawn(Toggle {
                key: key.to_owned(),
                hud,
            })
            .observe(toggle)
            .id();
        app.world_mut().trigger(bevy::ui_widgets::ValueChange {
            source: button,
            value,
            is_final: true,
        });
    }

    #[test]
    fn condition_matrix_hides_each_column_applies_and_reaches_the_status_row() -> TestResult {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("bevy-options-conditions.json");
        let result = (|| -> TestResult {
            let mut app = super::super::tests::app(Page::Hud, Some(path.clone()))?;
            let poison = icon_key(1);
            set_visible(&mut app, poison, false, false);
            set_visible(&mut app, "Soul War", true, false);
            set_visible(&mut app, "Soul War", true, true);
            set_visible(&mut app, "Rotten Blood", true, false);
            let owner = app.world().non_send::<HostOwner>();
            let draft = owner.preferences_draft().ok_or("draft")?;
            assert!(!visible(draft, poison, false));
            assert!(visible(draft, poison, true));
            assert!(visible(draft, "Soul War", true));
            assert!(!visible(draft, "Rotten Blood", true));
            assert!(
                owner
                    .settings
                    .preferences
                    .condition_status_hidden
                    .is_empty()
            );
            app.world_mut().non_send_mut::<HostOwner>().apply(true);
            let stored = crate::play::SettingsState::new(Some(path.clone()));
            assert_eq!(stored.preferences.condition_status_hidden, [poison]);
            assert_eq!(stored.preferences.condition_hud_hidden, ["Rotten Blood"]);
            // The status-bar column reaches the panel the Bevy status row filters by.
            let (link, _commands, _outbox) = crate::play::play_channel();
            stored.sync_local_preferences(&link);
            assert_eq!(link.condition_status_panel().hidden, [1]);
            Ok(())
        })();
        fixture.close()?;
        result
    }

    #[test]
    fn condition_rows_move_apply_and_reach_the_status_order() -> TestResult {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("bevy-options-condition-order.json");
        let result = (|| -> TestResult {
            let mut app = super::super::tests::app(Page::Hud, Some(path.clone()))?;
            let button = app
                .world_mut()
                .spawn(Shift {
                    index: 0,
                    down: true,
                })
                .observe(shift)
                .id();
            app.world_mut().trigger(Activate { entity: button });
            let owner = app.world().non_send::<HostOwner>();
            let draft = owner.preferences_draft().ok_or("draft")?;
            assert_eq!(
                draft.ordered_condition_keys()[..2],
                [icon_key(2), icon_key(1)]
            );
            app.world_mut().non_send_mut::<HostOwner>().apply(true);
            let stored = crate::play::SettingsState::new(Some(path.clone()));
            let (link, _commands, _outbox) = crate::play::play_channel();
            stored.sync_local_preferences(&link);
            assert_eq!(link.condition_status_panel().order[..2], [2, 1]);
            Ok(())
        })();
        fixture.close()?;
        result
    }
}

#[cfg(test)]
#[test]
fn condition_column_controls_update_all_keys_independently()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = super::tests::app(Page::Hud, None)?;
    for (id, field) in [
        ("hud.conditions_bar_all", "conditions_bar_enabled"),
        ("hud.conditions_hud_all", "conditions_hud_enabled"),
    ] {
        let check = app
            .world_mut()
            .spawn(Control::Check(id))
            .observe(super::toggle)
            .id();
        for enabled in [false, true] {
            app.world_mut().trigger(bevy::ui_widgets::ValueChange {
                source: check,
                value: enabled,
                is_final: true,
            });
            let owner = app.world().non_send::<HostOwner>();
            let draft = owner.preferences_draft().ok_or("draft")?;
            assert_eq!(serde_json::to_value(draft)?[field], enabled);
            assert!(
                draft.condition_hud_hidden.is_empty() && draft.condition_status_hidden.is_empty()
            );
        }
    }
    Ok(())
}
