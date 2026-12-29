//! Use the same scaled HUD popup and command paths as the expanded report.
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::{Item, Look};
use oteryn_client_ui::analyser::Panel;

#[derive(Component)]
pub(super) struct Header {
    pub generation: u64,
    pub tool: Tool,
    pub resize: widgets::Resize,
}

#[derive(Component)]
pub(super) struct Open {
    header: Entity,
    pub closing: bool,
}

#[derive(Component)]
pub(super) struct Trigger(pub Entity);

enum Action {
    Target(targets::Goal),
    Expand,
    Config(ConfigKind),
    Reset,
    Close,
}

fn rows(tool: Tool, panel: &Panel, expanded: bool) -> Vec<(Item, Option<Action>)> {
    let mut list = vec![(
        Item::check(
            if labels::polish() {
                "Szczeg\u{f3}\u{142}y"
            } else {
                "Details"
            },
            expanded,
        ),
        Some(Action::Expand),
    )];
    for &(owner, rate, _) in Rate::CONTROLS {
        if owner == tool {
            let goal = targets::Goal::Rate(rate);
            list.push((Item::entry(goal.label()), Some(Action::Target(goal))));
        }
    }
    if tool == Tool::LootTracker {
        let goal = targets::Goal::Drops;
        list.push((Item::entry(goal.label()), Some(Action::Target(goal))));
    }
    for &(owner, section, label) in Section::CONTROLS {
        if owner == tool {
            list.push((
                Item::check(labels::translate(label), panel.display.visible(section)),
                Some(Action::Config(ConfigKind::Toggle(section))),
            ));
        }
    }
    if tool == Tool::Bosses {
        for (label, name) in [("Sort by cooldown", false), ("Sort by name", true)] {
            list.push((
                Item::check(
                    labels::translate(label),
                    panel.display.boss_name_order == name,
                ),
                Some(Action::Config(ConfigKind::BossOrder(name))),
            ));
        }
    }
    let session = match tool {
        Tool::Input => Some(panel.display.input_session),
        Tool::Impact => Some(panel.display.impact_session),
        _ => None,
    };
    if let Some(session) = session {
        list.push((
            Item::check(
                if labels::polish() {
                    "\u{15a}rednia sesji"
                } else {
                    "Session average"
                },
                session,
            ),
            Some(Action::Config(ConfigKind::Mode)),
        ));
    }
    list.push((Item::Separator, None));
    list.push((
        Item::entry(labels::translate("Copy report")),
        Some(Action::Config(ConfigKind::Copy)),
    ));
    if tool == Tool::Hunting {
        list.push((
            Item::entry(labels::translate("Save hunt report")),
            Some(Action::Config(ConfigKind::Save(false))),
        ));
    }
    if tool == Tool::Party {
        list.push((
            Item::entry(labels::translate("Copy settlement instructions")),
            Some(Action::Config(ConfigKind::CopySplit)),
        ));
    }
    let reset = match tool {
        Tool::Hunting => "Start new session",
        Tool::Party if panel.capabilities.party_interval => "Reset party interval",
        _ => "Reset session",
    };
    list.push((Item::entry(labels::translate(reset)), Some(Action::Reset)));
    list.push((Item::Separator, None));
    list.push((Item::entry(labels::translate("Close")), Some(Action::Close)));
    list
}

// A 12 px gutter shared with the checkboxes keeps all captions aligned.
// Native pixel runs only exist while this menu is open.
fn action_icon(commands: &mut Commands, row: Entity, action: &Action) {
    let (ink, bitmap) = match action {
        Action::Config(ConfigKind::Copy) => (
            Color::srgb_u8(182, 207, 218),
            [0xfc, 0x84, 0xbf, 0xa1, 0xa1, 0xe1, 0x21, 0x3f],
        ),
        Action::Config(ConfigKind::CopySplit) => (
            Color::srgb_u8(182, 207, 218),
            [0x18, 0x18, 0x7e, 0x42, 0x42, 0xe7, 0x42, 0x00],
        ),
        Action::Reset => (
            Color::srgb_u8(229, 183, 108),
            [0x3c, 0x42, 0xa1, 0xe1, 0x01, 0x81, 0x42, 0x3c],
        ),
        Action::Close => (
            Color::srgb_u8(205, 197, 186),
            [0x00, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x00],
        ),
        _ => return,
    };
    let icon = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                width: px(12.),
                height: px(12.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    for (y, bits) in bitmap.into_iter().enumerate() {
        let mut x = 0;
        while x < 8 {
            if bits & (0x80 >> x) == 0 {
                x += 1;
                continue;
            }
            let start = x;
            while x < 8 && bits & (0x80 >> x) != 0 {
                x += 1;
            }
            let run = commands
                .spawn((
                    Pickable::IGNORE,
                    BackgroundColor(ink),
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(2. + start as f32),
                        top: px(2. + y as f32),
                        width: px((x - start) as f32),
                        height: px(1.),
                        ..default()
                    },
                ))
                .id();
            commands.entity(icon).add_child(run);
        }
    }
    commands.entity(row).insert_children(0, &[icon]);
}

#[allow(clippy::too_many_arguments)] // The observer checks the modal guard and places the menu from the live layout.
pub(super) fn show(
    event: On<PointerClick>,
    headers: Query<&Header>,
    nodes: Query<&Node>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    if event.button != bevy::picking::pointer::PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.modal_active()
    {
        return;
    }
    open(
        event.entity,
        event.pointer.location().position,
        &headers,
        &nodes,
        &owner,
        &skins,
        scale.as_deref(),
        &mut commands,
    );
}

#[allow(clippy::too_many_arguments)] // The observer checks the modal guard and places the menu from the live layout.
pub(super) fn toggle(
    event: On<Activate>,
    trigger: Query<(&Trigger, &bevy::ui::UiGlobalTransform, &ComputedNode)>,
    headers: Query<&Header>,
    nodes: Query<&Node>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
        return;
    }
    let Ok((button, at, size)) = trigger.get(event.entity) else {
        return;
    };
    let anchor = at.translation * size.inverse_scale_factor * scale.as_deref().map_or(1., |s| s.0);
    open(
        button.0,
        anchor,
        &headers,
        &nodes,
        &owner,
        &skins,
        scale.as_deref(),
        &mut commands,
    );
}

#[allow(clippy::too_many_arguments)]
fn open(
    entity: Entity,
    anchor: Vec2,
    headers: &Query<&Header>,
    nodes: &Query<&Node>,
    owner: &HostOwner,
    skins: &Skins,
    scale: Option<&UiScale>,
    commands: &mut Commands,
) {
    let Ok(header) = headers.get(entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    let generation = header.generation;
    let tool = header.tool;
    if owner.generation() != generation || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let Some(panel) = play.link.open_analyser_panel() else {
        return;
    };
    if !panel.open_tools.contains(&tool) {
        return;
    }
    let expanded = nodes.get(header.resize.body).is_ok_and(|node| {
        node.display != Display::None && node.height != px(header.resize.compact)
    });
    let choices = rows(tool, &panel, expanded);
    let look = Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    let items = choices
        .iter()
        .map(|(item, _)| item.clone())
        .collect::<Vec<_>>();
    let (popup, layer) =
        super::super::hud_panes::context_menu::spawn(commands, &look, anchor, scale, &items);
    commands
        .entity(popup.root)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.min_width = px(148.);
            node.padding = UiRect {
                left: px(5.),
                right: px(5.),
                top: px(4.),
                bottom: px(4.),
            };
        });
    commands.entity(layer).try_insert(Open {
        header: entity,
        closing: false,
    });
    commands
        .entity(popup.scrim)
        .observe(move |_: On<PointerClick>, mut commands: Commands| {
            commands.entity(layer).try_despawn();
        });
    for (entity, action) in popup
        .entries
        .iter()
        .copied()
        .zip(choices.into_iter().filter_map(|(_, action)| action))
    {
        action_icon(commands, entity, &action);
        let mut row = commands.entity(entity);
        match action {
            Action::Target(goal) => {
                row.try_insert(targets::Launch {
                    generation,
                    tool,
                    goal,
                });
            }
            Action::Expand => {
                row.try_insert(header.resize).observe(widgets::resize);
            }
            Action::Config(kind) => {
                row.try_insert(ConfigControl {
                    generation,
                    tool,
                    kind,
                });
            }
            Action::Reset | Action::Close => {
                row.try_insert(Control {
                    generation,
                    tool,
                    reset: matches!(action, Action::Reset),
                });
            }
        }
        row.observe(move |_: On<Activate>, mut opened: Query<&mut Open>| {
            if let Ok(mut menu) = opened.get_mut(layer) {
                menu.closing = true;
            }
        });
    }
}

// Configuration uses the originating widget as a modal guard through PostUpdate.
pub(super) fn cleanup(
    opened: Query<(Entity, &Open)>,
    headers: Query<&Header>,
    owner: NonSend<HostOwner>,
    mut commands: Commands,
) {
    for (entity, menu) in &opened {
        if menu.closing
            || owner.modal_active()
            || owner.play.is_none()
            || !headers
                .get(menu.header)
                .is_ok_and(|header| header.generation == owner.generation())
        {
            commands.entity(entity).try_despawn();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_own_sections_show_and_checks_follow_current_preferences() {
        let mut panel = Panel::default();
        panel.display.hidden.insert(Section::InputGraph);
        panel.display.input_session = true;
        let entries = rows(Tool::Input, &panel, true);
        let checked: Vec<_> = entries
            .iter()
            .filter_map(|(item, _)| match item {
                Item::Entry { checked, .. } => *checked,
                Item::Separator => None,
            })
            .collect();
        assert_eq!(checked, [true, false, true, true, true]);
        assert!(
            entries
                .iter()
                .all(|(item, action)| matches!(item, Item::Separator) == action.is_none())
        );
        assert!(
            rows(Tool::Xp, &panel, false)
                .iter()
                .all(|(_, action)| !matches!(action, Some(Action::Config(ConfigKind::Mode))))
        );
    }
}
