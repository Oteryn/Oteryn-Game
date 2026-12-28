//! The HUD page orders the skill rows; the Skills window shows the saved order.
use super::*;
use bevy::ui_widgets::Activate;
use oteryn_client_ui::skill_progress::SKILL_LABELS;

#[derive(Component, Clone, Copy)]
pub(super) struct Move {
    index: usize,
    down: bool,
}

/// The skill families in display order.
fn families(draft: &crate::play::ReferencePreferences) -> Vec<usize> {
    if draft.skill_order.is_empty() {
        (0..SKILL_LABELS.len()).collect()
    } else {
        draft
            .skill_order
            .iter()
            .map(|&id| usize::from(id))
            .collect()
    }
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
) {
    section::label(commands, parent, skins, tr!("Skill Order"));
    for (index, family) in families(draft).into_iter().enumerate() {
        let bar = commands
            .spawn((
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    min_height: px(20.),
                    column_gap: px(2.),
                    padding: px(3.).horizontal(),
                    ..default()
                },
                BackgroundColor(if index % 2 == 0 {
                    Color::srgba(1., 1., 1., 0.07)
                } else {
                    Color::srgba(0., 0., 0., 0.09)
                }),
            ))
            .id();
        commands.entity(parent).add_child(bar);
        let name = SKILL_LABELS.get(family).copied().unwrap_or_default();
        let label = commands
            .spawn(source::text(
                widgets::localized(name),
                source::font(skins.font.clone(), false),
            ))
            .try_insert((
                TextLayout::default(),
                Node {
                    flex_grow: 1.,
                    min_width: px(0.),
                    ..default()
                },
            ))
            .id();
        commands.entity(bar).add_child(label);
        for (caption, down) in [(tr!("Up"), false), (tr!("Down"), true)] {
            let button = section::action(
                commands,
                bar,
                skins,
                if down { "▼" } else { "▲" },
                if down { 34. } else { 30. },
                &format!("hud.skill_order.{index}.{caption}"),
                false,
            );
            commands
                .entity(button)
                .try_insert(Move { index, down })
                .observe(shift);
            if (!down && index == 0) || (down && index + 1 == SKILL_LABELS.len()) {
                commands
                    .entity(button)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        }
    }
}

fn shift(
    event: On<Activate>,
    moves: Query<&Move>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Hud) {
        return;
    }
    let Ok(&Move { index, down }) = moves.get(event.entity) else {
        return;
    };
    owner.edit_preferences(|draft| {
        if draft.move_status_entry(true, index, down) {
            // The Skills window widget lists its rows from the saved layout.
            let order = &draft.skill_order;
            draft
                .skills_layout
                .order
                .sort_by_key(|field| order.iter().position(|row| row == field));
        }
    });
    state.revision = state.revision.wrapping_add(1);
}

#[cfg(test)]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn skill_rows_move_apply_and_reach_the_skills_window_order() -> TestResult {
        let fixture = tempfile::tempdir()?;
        let path = fixture.path().join("bevy-options-skill-order.json");
        let result = (|| -> TestResult {
            let mut app = super::super::tests::app(Page::Hud, Some(path.clone()))?;
            let button = app
                .world_mut()
                .spawn(Move {
                    index: 0,
                    down: true,
                })
                .observe(shift)
                .id();
            app.world_mut().trigger(Activate { entity: button });
            let owner = app.world().non_send::<HostOwner>();
            let draft = owner.preferences_draft().ok_or("draft")?;
            assert_eq!(families(draft)[..3], [1, 0, 2]);
            assert!(owner.settings.preferences.skill_order.is_empty());
            app.world_mut().non_send_mut::<HostOwner>().apply(true);
            let stored = crate::play::SettingsState::new(Some(path.clone()));
            assert_eq!(stored.preferences.skill_order[..3], [1, 0, 2]);
            // The Skills window widget lists its rows from this layout.
            assert_eq!(stored.preferences.skills_layout.order[..3], [1, 0, 2]);
            // The saved order reaches the panel the Skills window lists from.
            let (link, _commands, _outbox) = crate::play::play_channel();
            stored.sync_local_preferences(&link);
            assert_eq!(
                link.skill_progress_panel().ordered_families()[..3],
                [1, 0, 2]
            );
            Ok(())
        })();
        fixture.close()?;
        result
    }
}
