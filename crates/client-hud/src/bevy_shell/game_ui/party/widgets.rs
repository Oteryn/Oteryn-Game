use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabGroup,
    ui::InteractionDisabled,
    ui_widgets::{Button, ScrollArea},
};
use oteryn_client_ui::social_channel::{
    channel_text, party_member_on_other_channel, party_member_text,
};
use std::borrow::Cow;
/// The most height a list takes before it scrolls.
pub(super) const ROWS: f32 = 180.;
// The reused control entities join the widget inputs; bundling them would add a type for one call.
#[allow(clippy::too_many_arguments)]
pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    dock: Entity,
    (generation, serial): (u64, u64),
    panel: &PartyPanel,
    outgoing: &[(EntityRef, String)],
    member_rows: f32,
    portraits: &std::collections::BTreeMap<EntityRef, Handle<Image>>,
    kept: &mut Vec<(Kind, Entity)>,
) -> Entity {
    // TibiaStyle.sidebarWidth176; Party is an ordinary battle-list sidebar, not a modal.
    let root = commands
        .spawn((
            TabGroup::new(4),
            // The window picture has a bevel of four pixels. With less, the rest of it is part of
            // the tiled middle and comes back as lines across the content.
            source::frame(skin.frame.clone(), [4., 17., 4., 4.]),
            sheet::styled(
                "party.sidebar",
                Node {
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(dock).add_child(root);
    let caption = source::dialog_caption(commands, root, rename::title(panel), skin.font.clone());
    commands
        .entity(caption)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.overflow = Overflow::clip();
        });
    let header = row(commands, root);
    button(
        commands,
        skin,
        kept,
        header,
        Control {
            generation,
            serial,
            kind: Kind::Refresh,
        },
        tr!("Refresh"),
        68.,
        panel.selected && !panel.busy(),
    );
    button(
        commands,
        skin,
        kept,
        header,
        Control {
            generation,
            serial,
            kind: Kind::Close,
        },
        tr!("Close"),
        60.,
        true,
    );
    if !panel.selected {
        label(
            commands,
            skin,
            root,
            tr!("Party unavailable in this session"),
        );
        return root;
    }
    let pending = panel.busy();
    if let Some(state) = &panel.state {
        let elapsed_ms = panel.received_at.map_or(0, |received| {
            u64::try_from(received.elapsed().as_millis()).unwrap_or(u64::MAX)
        });
        label(
            commands,
            skin,
            root,
            if state.shared_xp_enabled {
                tr!("Shared experience: enabled")
            } else {
                tr!("Shared experience: disabled")
            },
        );
        combat::controls(commands, skin, kept, root, generation, serial, panel);
        label(commands, skin, root, tr!("Members"));
        let members = list(commands, root, 0, member_rows);
        let rows = panel.list_rows();
        let entries = rows
            .iter()
            .map(|(handle, row)| {
                (
                    *handle,
                    row.name.as_str(),
                    state.members.iter().find(|m| m.handle == *handle),
                    Some(*row),
                )
            })
            .chain(
                state
                    .members
                    .iter()
                    .filter(|m| m.list.is_empty() && !panel.list_hidden[0])
                    .map(|m| (m.handle, m.name.as_str(), Some(m), None)),
            );
        for (handle, member_name, member, combat_row) in entries {
            let summon = combat_row.is_some_and(|row| row.summon);
            let selected = !summon && panel.selected_member == Some(handle);
            let reused = (!summon)
                .then(|| take(kept, Kind::Member(handle)))
                .flatten();
            let mut row = if let Some(entity) = reused {
                let mut row = commands.entity(entity);
                row.despawn_children().remove::<InteractionDisabled>();
                row
            } else {
                commands.spawn_empty()
            };
            row.try_insert((
                sheet::styled(
                    "party.member",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        overflow: Overflow::clip_x(),
                        ..default()
                    },
                ),
                BackgroundColor(if selected {
                    Color::srgb_u8(88, 88, 88)
                } else {
                    Color::NONE
                }),
            ));
            let control = Control {
                generation,
                serial,
                kind: Kind::Member(handle),
            };
            if reused.is_some() {
                row.try_insert(control);
            } else if !summon {
                row.try_insert((
                    Button,
                    control,
                    bevy::input_focus::tab_navigation::TabIndex(0),
                    crate::bevy_shell::primary_button::KeyActivated,
                ))
                // Keep the accessibility role, then handle clicks with their actual button.
                .remove::<Button>()
                .observe(member_click)
                .observe(activate);
            }
            if !summon && pending {
                row.try_insert(InteractionDisabled)
                    .remove::<bevy::ui::Pressed>();
            }
            let button = row.id();
            let mut caption = match (member.filter(|_| panel.own_channel.is_some()), combat_row) {
                (Some(member), Some(row)) if !row.summon => Cow::Owned(format!(
                    "{member_name} — {}",
                    channel_text(&panel.channel_names, member.channel)
                )),
                (Some(member), None) => Cow::Owned(party_member_text(&panel.channel_names, member)),
                _ => Cow::Borrowed(member_name),
            };
            if !summon
                && let Some(durations) = member.and_then(|member| member.party_spell_remaining_ms)
            {
                for (name, duration) in [
                    tr!("Train Party"),
                    tr!("Protect Party"),
                    tr!("Enchant Party"),
                    tr!("Heal Party"),
                    tr!("Enlighten Party"),
                ]
                .into_iter()
                .zip(durations)
                {
                    let remaining = u64::from(duration).saturating_sub(elapsed_ms);
                    if remaining > 0 {
                        let caption = caption.to_mut();
                        caption.push('\n');
                        caption.push_str(&lfmt!(
                            "{name}: {}s",
                            remaining.div_ceil(1000),
                            name = name
                        ));
                    }
                }
            }
            let name = if let Some(row) = combat_row {
                combat::row(
                    commands,
                    skin,
                    button,
                    row,
                    portraits.get(&row.entity),
                    &caption,
                )
            } else {
                label(commands, skin, button, &caption)
            };
            if member.is_some_and(|member| party_member_on_other_channel(panel.own_channel, member))
            {
                commands
                    .entity(name)
                    .try_insert(TextColor(Color::srgb_u8(128, 128, 128)));
            } else if member.is_some_and(|member| member.leader) {
                commands
                    .entity(name)
                    .try_insert(TextColor(Color::srgb_u8(248, 219, 56)));
            }
            commands.entity(members).add_child(button);
        }
        if rows.is_empty() && state.members.iter().all(|m| !m.list.is_empty()) {
            label(commands, skin, members, tr!("No visible members"));
        }
        if !state.invitations.is_empty() {
            label(commands, skin, root, tr!("Invitations"));
            let invitations = list(commands, root, 1, ROWS);
            for invitation in &state.invitations {
                let entry = button(
                    commands,
                    skin,
                    kept,
                    invitations,
                    Control {
                        generation,
                        serial,
                        kind: Kind::Invitation(invitation.handle),
                    },
                    &invitation.name,
                    164.,
                    !pending,
                );
                if panel.selected_invitation == Some(invitation.handle) {
                    commands.entity(entry).try_insert(bevy::ui::Checked);
                }
            }
        }
        if !outgoing.is_empty() {
            label(commands, skin, root, tr!("Outgoing invitations"));
            let invitations = list(commands, root, 2, ROWS);
            for (entity, name) in outgoing {
                let entry = row(commands, invitations);
                label(commands, skin, entry, name);
                button(
                    commands,
                    skin,
                    kept,
                    entry,
                    Control {
                        generation,
                        serial,
                        kind: Kind::Revoke(*entity),
                    },
                    tr!("Revoke"),
                    58.,
                    panel.can_revoke(*entity),
                );
            }
        }
        let actions = row(commands, root);
        button(
            commands,
            skin,
            kept,
            actions,
            Control {
                generation,
                serial,
                kind: Kind::Join,
            },
            tr!("Join"),
            74.,
            !pending && panel.selected_invitation.is_some(),
        );
        button(
            commands,
            skin,
            kept,
            actions,
            Control {
                generation,
                serial,
                kind: Kind::Leave,
            },
            tr!("Leave"),
            74.,
            !pending && !state.members.is_empty(),
        );
        let actions = row(commands, root);
        button(
            commands,
            skin,
            kept,
            actions,
            Control {
                generation,
                serial,
                kind: Kind::Pass,
            },
            tr!("Pass leader"),
            90.,
            panel.can_manage_member(),
        );
        button(
            commands,
            skin,
            kept,
            actions,
            Control {
                generation,
                serial,
                kind: Kind::Kick,
            },
            tr!("Kick"),
            60.,
            panel.can_manage_member(),
        );
        button(
            commands,
            skin,
            kept,
            root,
            Control {
                generation,
                serial,
                kind: Kind::Shared,
            },
            tr!("Shared experience"),
            160.,
            !pending && panel.chat_selected && panel.is_leader(),
        );
    } else {
        label(
            commands,
            skin,
            root,
            tr!("Refresh to load the current party."),
        );
    }
    if pending && panel.state.is_none() {
        label(commands, skin, root, tr!("Waiting for the server…"));
    }
    // The row stays without an answer, so that an action does not resize the window.
    let answer = commands
        .spawn((
            Answer,
            ChildOf(root),
            Node {
                width: percent(100.),
                min_height: px(14.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    if let Some(feedback) = panel.feedback {
        label(commands, skin, answer, feedback);
    }
    if let Some(feedback) = &panel.server_feedback {
        label(commands, skin, answer, feedback);
    }
    if let Some(feedback) = &panel.refresh_feedback {
        label(commands, skin, answer, feedback);
    }
    root
}
/// The row of the server's answer under the party.
#[derive(Component)]
pub struct Answer;
pub fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(sheet::styled(
            "party.row",
            Node {
                width: percent(100.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn list(commands: &mut Commands, parent: Entity, role: u32, rows: f32) -> Entity {
    let entity = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("party", role),
            sheet::styled(
                "party.rows",
                Node {
                    width: percent(100.),
                    max_height: px(rows),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
pub fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) -> Entity {
    let entity = commands
        .spawn(source::text(text, source::font(skin.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "party.text",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn take(kept: &mut Vec<(Kind, Entity)>, kind: Kind) -> Option<Entity> {
    let index = kept.iter().position(|(held, _)| *held == kind)?;
    Some(kept.swap_remove(index).1)
}
// The reused control entities join the widget inputs; bundling them would add a type for one call.
#[allow(clippy::too_many_arguments)]
pub fn button(
    commands: &mut Commands,
    skin: &Skins,
    kept: &mut Vec<(Kind, Entity)>,
    parent: Entity,
    control: Control,
    label: &str,
    width: f32,
    enabled: bool,
) -> Entity {
    let entity = if let Some(entity) = take(kept, control.kind) {
        commands
            .entity(entity)
            .despawn_children()
            .remove::<(InteractionDisabled, bevy::ui::Checked)>()
            .try_insert(control);
        entity
    } else {
        commands
            .spawn((source::button(skin.buttons.clone(), width), control))
            .observe(activate)
            .id()
    };
    if !enabled {
        commands
            .entity(entity)
            .try_insert(InteractionDisabled)
            .remove::<bevy::ui::Pressed>();
    }
    let caption = commands
        .spawn(source::button_caption(label, skin.font.clone()))
        .id();
    if matches!(control.kind, Kind::Invitation(_)) {
        commands.entity(entity).try_insert(sheet::styled_as(
            "party.invitation",
            Node {
                width: px(width),
                max_width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ));
        commands.entity(caption).try_insert((
            TextLayout::default(),
            sheet::styled(
                "party.text",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ));
    }
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
    entity
}
