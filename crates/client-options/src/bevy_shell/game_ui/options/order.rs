//! The HUD page orders the skill rows; the Skills window shows the saved order.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::Activate;
use oteryn_client_ui::skill_progress::SKILL_LABELS;

#[derive(Component, Clone, Copy)]
pub struct Move {
    pub index: usize,
    pub down: bool,
}

/// The skill families in display order.
pub fn families(draft: &crate::play::ReferencePreferences) -> Vec<usize> {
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

pub fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
) {
    section::label(commands, parent, skins, tr!("Skill Order"));
    for (index, family) in families(draft).into_iter().enumerate() {
        let bar = commands
            .spawn((
                sheet::styled(
                    "options.order.row",
                    Node {
                        width: percent(100.),
                        align_items: AlignItems::Center,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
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
                sheet::styled(
                    "options.order.caption",
                    Node {
                        flex_grow: 1.,
                        ..default()
                    },
                ),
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
                .try_insert((
                    Move { index, down },
                    crate::bevy_shell::local_art::controls::MOVE[usize::from(down)],
                ))
                .observe(shift);
            if (!down && index == 0) || (down && index + 1 == SKILL_LABELS.len()) {
                commands
                    .entity(button)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        }
    }
}

pub fn shift(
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
