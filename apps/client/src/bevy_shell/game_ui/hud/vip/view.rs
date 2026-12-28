#[path = "contact_row.rs"]
mod contact_row;
use super::*;
use bevy::picking::{events::PointerClick, hover::Hovered, pointer::PointerButton};
use bevy::ui_widgets::Activate;
use oteryn_session::VipPresenceStatus;
pub(super) fn setup(
    mut commands: Commands,
    regions: Res<super::super::super::GameRegions>,
    skins: Res<Skins>,
) {
    // VipWidget.qml: no header row; the list actions live in the list's right-click menu
    // and each contact's actions in its own right-click menu.
    let menu = commands
        .spawn((
            ListMenu,
            ScrollArea,
            Name::new("vip.list_menu"),
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                row_gap: px(1.),
                max_height: px(124.),
                overflow: Overflow::scroll_y(),
                flex_shrink: 0.,
                display: Display::None,
                ..default()
            },
        ))
        .id();
    for (label, command, id) in [
        ("Add new VIP", Action::Add, "vip.add"),
        ("Next page", Action::Next(0), "vip.next"),
        ("Refresh", Action::Refresh, "vip.refresh"),
        ("Close", Action::Close, "vip.close"),
    ] {
        let button = button(
            &mut commands,
            &skins,
            Control {
                generation: 0,
                revision: 0,
                command,
            },
            label,
            MENU_WIDTH,
            id,
        );
        commands.entity(button).observe(close_list_menu);
        commands.entity(menu).add_child(button);
    }
    let list = commands
        .spawn((
            List,
            crate::bevy_shell::ui::window_layout::ContentMenu,
            ScrollArea,
            Node {
                width: percent(100.),
                min_height: px(124.),
                max_height: px(200.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                padding: UiRect {
                    bottom: px(7.),
                    ..UiRect::all(px(2.))
                },
                ..default()
            },
        ))
        .observe(open_list_menu)
        .id();
    groups::setup(&mut commands, &skins, list, menu);
    let message = commands
        .spawn((
            Message,
            source::text("", source::font(skins.font.clone(), true)),
            Node {
                width: percent(100.),
                ..default()
            },
        ))
        .try_insert(TextLayout::default())
        .id();
    commands
        .entity(regions.vip)
        .add_children(&[menu, list, message]);
}
/// Width of the list menu entries.
pub(super) const MENU_WIDTH: f32 = 160.;
/// The VIP list's right-click menu.
#[derive(Component)]
pub(super) struct ListMenu;
/// Resolve the physical button using the same preferences for contact and list clicks.
pub(super) fn button_role(owner: &HostOwner, button: PointerButton) -> PointerButton {
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == crate::play::MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons;
    match (swapped, button) {
        (true, PointerButton::Primary) => PointerButton::Secondary,
        (true, PointerButton::Secondary) => PointerButton::Primary,
        _ => button,
    }
}

/// A right-click on the list itself (not on a contact) toggles the list menu.
fn open_list_menu(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut commands: Commands,
    menus: Query<(Entity, &Node), With<ListMenu>>,
    parents: Query<&ChildOf>,
    controls: Query<(), With<Control>>,
) {
    if button_role(&owner, event.button) != PointerButton::Secondary
        || std::iter::once(event.original_event_target())
            .chain(parents.iter_ancestors(event.original_event_target()))
            .take_while(|id| *id != event.entity)
            .any(|id| controls.contains(id))
        || !guard.allows(event.entity)
        || !available(&owner)
    {
        return;
    }
    for (menu, node) in &menus {
        let display = if node.display == Display::None {
            Display::Flex
        } else {
            Display::None
        };
        commands
            .entity(menu)
            .entry::<Node>()
            .and_modify(move |mut node| node.display = display);
    }
}
/// Choosing a list menu entry closes the menu once the entry's own action has run.
pub(super) fn close_list_menu(
    _: On<Activate>,
    mut commands: Commands,
    menus: Query<Entity, With<ListMenu>>,
) {
    for menu in &menus {
        commands
            .entity(menu)
            .entry::<Node>()
            .and_modify(|mut node| node.display = Display::None);
    }
}
// The retained entry list, action state and labels are independently mutable ECS roles.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    lists: Query<Entity, With<List>>,
    rows: Query<(Entity, &Row, &Hovered, &ComputedNode, &UiGlobalTransform)>,
    mut names: Query<(&VipNameLabel, &mut Text, &mut TextColor), Without<Message>>,
    mut messages: Query<&mut Text, With<Message>>,
    mut controls: Query<(
        Entity,
        &mut Control,
        Has<InteractionDisabled>,
        Option<&Visibility>,
    )>,
    mut entered: Local<Option<u64>>,
    time: Res<Time<Real>>,
    mut hover: Local<Option<(Entity, std::time::Duration)>>,
    metadata: Query<
        (Entity, &VipMetadata, &Text, &Node),
        (Without<VipNameLabel>, Without<Message>),
    >,
    guard: ModalGuard,
    presentation: Res<presentation::Preferences>,
) {
    let generation = owner.generation();
    if state.generation != Some(generation) || owner.play.is_none() {
        state.generation = Some(generation);
        state.clipboard_feedback = None;
        state.copy_pending = None;
        state.draft = None;
        state.pending = None;
    }
    let Some(play) = &owner.play else {
        for (entity, _, _, _, _) in &rows {
            commands.entity(entity).despawn();
        }
        for mut message in &mut messages {
            if message.0 != "VIP unavailable in this session" {
                message.0 = "VIP unavailable in this session".into();
            }
        }
        for (entity, role, _, _) in &metadata {
            if role.description {
                commands.entity(entity).despawn();
            }
        }
        *entered = None;
        return;
    };
    if *entered != Some(generation) {
        play.link.vip_hud_first_read();
        *entered = Some(generation);
    }
    let panel = play.link.vip_panel();
    if let Some((revision, name, result)) = &state.copy_pending
        && let Some(copied) = result.get()
    {
        state.clipboard_feedback = Some((
            *revision,
            if *copied {
                format!("Copied {name}")
            } else {
                format!("Could not copy {name} to the clipboard")
            },
            panel.feedback.clone(),
        ));
        state.copy_pending = None;
    }
    let snapshot = Snapshot::read(&panel);
    let entries = snapshot
        .as_ref()
        .map(|value| value.entries.as_slice())
        .unwrap_or(&[]);
    let presence = play.link.vip_presence_panel();
    let (_, channel_names) = play.link.social_channels();
    let copy_result = state
        .clipboard_feedback
        .as_ref()
        .filter(|(revision, _, seen)| *revision == panel.revision && *seen == panel.feedback)
        .map(|(_, message, _)| message.as_str());
    let message = if !panel.selected {
        "VIP unavailable in this session".to_owned()
    } else if let Some(copy_result) = copy_result {
        copy_result.to_owned()
    } else if let Some(feedback) = &panel.feedback {
        feedback.clone()
    } else if panel.pending {
        "Updating…".to_owned()
    } else {
        snapshot.as_ref().err().copied().unwrap_or("").to_owned()
    };
    for mut text in &mut messages {
        if text.0 != message {
            text.0.clone_from(&message);
        }
    }
    let mut projected = Vec::new();
    for entry in entries {
        let mut added = false;
        if presentation.grouped
            && let Ok(snapshot) = &snapshot
        {
            for group in &snapshot.groups {
                if entry
                    .groups
                    .as_ref()
                    .is_some_and(|groups| groups.contains(&group.group))
                {
                    projected.push((entry, Some(group.group)));
                    added = true;
                }
            }
        }
        if !added {
            projected.push((entry, None));
        }
    }
    // Build indices from this frame's snapshot so presence changes and regrouping
    // are reflected immediately, without rescanning the entire list per row.
    let contacts: std::collections::HashMap<_, _> = entries.iter().map(|e| (e.entry, e)).collect();
    let live_rows: std::collections::HashMap<_, _> = presence
        .presence
        .entries
        .iter()
        .map(|e| (e.entry, e))
        .collect();
    let expected: std::collections::HashSet<_> = projected
        .iter()
        .map(|(entry, group)| (entry.entry, *group))
        .collect();
    let mut retained = std::collections::HashSet::new();
    for (entity, row, _, _, _) in &rows {
        if row.generation != generation || !expected.contains(&(row.entry, row.group)) {
            commands.entity(entity).despawn();
        } else {
            retained.insert((row.entry, row.group));
        }
    }
    if let Ok(list) = lists.single() {
        let mut descriptions: std::collections::HashSet<_> = metadata
            .iter()
            .filter(|(_, role, _, _)| role.description && role.generation == generation)
            .map(|(_, role, _, _)| role.entry)
            .collect();
        for (entry, group) in projected
            .into_iter()
            .filter(|(entry, group)| !retained.contains(&(entry.entry, *group)))
        {
            contact_row::spawn(
                &mut commands,
                &skins,
                list,
                (generation, panel.revision),
                entry,
                group,
                descriptions.insert(entry.entry),
            );
        }
    }
    let highlighted = rows.iter().find(|(entity, _, over, _, _)| {
        over.get() && !owner.modal_active() && guard.allows(*entity)
    });
    let target = highlighted.filter(|_| owner.settings.preferences.tooltips_enabled);
    let now = time.elapsed();
    if hover.map(|(entity, _)| entity) != target.map(|(entity, ..)| entity) {
        *hover = target.map(|(entity, ..)| (entity, now));
    }
    let ready = hover.is_some_and(|(_, since)| {
        now.saturating_sub(since)
            >= std::time::Duration::from_millis(owner.settings.preferences.tooltip_delay_ms.into())
    });
    for (entity, role, text, node) in &metadata {
        let entry = contacts
            .get(&role.entry)
            .filter(|_| role.generation == generation);
        let Some(entry) = entry else {
            if role.description {
                commands.entity(entity).despawn();
            }
            continue;
        };
        let value = if role.description {
            entry.description.as_deref().unwrap_or("")
        } else {
            vip_icon_text(entry.icon)
        };
        if text.0 != value {
            // Regrouping can despawn the icon along with its previous row.
            commands.entity(entity).try_insert(Text::new(value));
        }
        if role.description {
            let at = target
                .filter(|(_, row, ..)| ready && row.entry == role.entry)
                .map(|(_, _, _, node, transform)| {
                    (transform.translation + node.size() * Vec2::new(-0.5, 0.5))
                        * node.inverse_scale_factor
                });
            let display = if at.is_some() && !value.is_empty() {
                Display::Flex
            } else {
                Display::None
            };
            let left = px(at.unwrap_or_default().x);
            let top = px(at.unwrap_or_default().y + 3.);
            if node.display == display
                && (display == Display::None || (node.left == left && node.top == top))
            {
                continue;
            }
            commands.entity(entity).try_insert(Node {
                display,
                position_type: PositionType::Absolute,
                left,
                top,
                max_width: px(240.),
                padding: UiRect::all(px(5.)),
                ..default()
            });
        }
    }
    for (label, mut text, mut color) in &mut names {
        if label.generation != generation {
            continue;
        }
        let Some(entry) = contacts.get(&label.entry) else {
            continue;
        };
        let live = live_rows.get(&entry.entry).copied();
        // chsw (capability 513): an Online row names the Channel ("Online — Aurelia-3").
        let shown = live.filter(|value| value.channel.is_some()).map_or_else(
            || entry.name.clone(),
            |value| oteryn_client_ui::social_channel::vip_entry_text(&channel_names, value),
        );
        let shown = if presentation.grouped {
            let name = label
                .group
                .and_then(|id| {
                    snapshot
                        .as_ref()
                        .ok()?
                        .groups
                        .iter()
                        .find(|g| g.group == id)
                })
                .map_or("Ungrouped", |group| group.name.as_str());
            format!("{name} · {shown}")
        } else {
            shown
        };
        if text.0 != shown {
            text.0 = shown;
        }
        let status = live.map(|value| value.status);
        // TibiaStyle VipOnline/VipOffline/VipPending; no inferred online status.
        let next = match status {
            _ if highlighted.is_some_and(|(_, row, ..)| {
                row.entry == label.entry && row.group == label.group
            }) =>
            {
                Color::srgb_u8(247, 247, 247)
            }
            Some(VipPresenceStatus::Online) => Color::srgb_u8(96, 248, 96),
            Some(VipPresenceStatus::Offline) => Color::srgb_u8(248, 96, 96),
            _ => Color::srgb_u8(255, 165, 0),
        };
        if color.0 != next {
            color.0 = next;
        }
    }
    let available = available(&owner);
    for (entity, mut control, disabled, visibility) in &mut controls {
        if matches!(control.command,Action::Edit(entry) | Action::Context(entry) if control.generation!=generation || !contacts.contains_key(&entry))
        {
            continue;
        }
        if matches!(
            control.command,
            Action::Add
                | Action::Refresh
                | Action::Next(_)
                | Action::Close
                | Action::Sort
                | Action::Grouped
                | Action::HideOffline
        ) {
            control.generation = generation;
        } else if control.generation != generation {
            continue;
        }
        if matches!(
            control.command,
            Action::Add
                | Action::Refresh
                | Action::Next(_)
                | Action::Close
                | Action::Sort
                | Action::Grouped
                | Action::HideOffline
                | Action::Edit(_)
                | Action::Context(_)
        ) {
            control.revision = panel.revision;
            if matches!(control.command, Action::Next(_)) {
                let cursor = snapshot
                    .as_ref()
                    .ok()
                    .and_then(|snapshot| snapshot.next_entry)
                    .filter(|cursor| *cursor != 0);
                control.command = Action::Next(cursor.unwrap_or(0));
                let next = if cursor.is_some() {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                if visibility != Some(&next) {
                    commands.entity(entity).try_insert(next);
                }
            }
            let blocked = !available
                || (!matches!(control.command, Action::Close)
                    && (!panel.selected
                        || panel.pending
                        || (!matches!(control.command, Action::Refresh) && snapshot.is_err())));
            // Regrouping can retire a row and its controls while the contact remains present.
            if blocked && !disabled {
                commands.entity(entity).try_insert(InteractionDisabled);
            } else if !blocked && disabled {
                commands.entity(entity).try_remove::<InteractionDisabled>();
            }
        }
    }
}
#[allow(clippy::too_many_arguments)] // Modal lifecycle and editor projection stay independent of retained contact rows.
pub(super) fn dialog(
    mut commands: Commands,
    skins: Res<Skins>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut previous: Local<Option<(u64, Entity)>>,
    fields: Query<(Entity, &Field)>,
    mut labels: Query<(&DraftLabel, &mut Text)>,
    toggles: Query<(Entity, &Toggle, Has<bevy::ui::Checked>)>,
    mut indicators: Query<(&ToggleIndicator, &mut ImageNode)>,
    mut focus: ResMut<InputFocus>,
) {
    if state
        .draft
        .as_ref()
        .is_some_and(|draft| !current(&owner, draft))
    {
        state.draft = None;
        state.pending = None;
    }
    let serial = state.draft.as_ref().map(|draft| draft.serial);
    if previous.as_ref().map(|(serial, _)| *serial) != serial {
        if let Some((_, root)) = previous.take() {
            if focus.get().is_some_and(|entity| fields.contains(entity)) {
                focus.clear();
            }
            commands.entity(root).despawn();
        }
        if let Some(draft) = &state.draft {
            let (root, field) = super::dialog::build(&mut commands, &skins, draft);
            *previous = Some((draft.serial, root));
            focus.set(field, FocusCause::Navigated);
        }
    }
    let Some(draft) = &state.draft else { return };
    let checked = |label: Label| match label {
        Label::Notify => draft.notify == Some(true),
        Label::Group(group) => draft
            .groups
            .as_ref()
            .is_some_and(|groups| groups.contains(&group)),
        _ => false,
    };
    // The toggles from a replaced dialog may still be in this query.
    for (entity, toggle, installed) in &toggles {
        let value = checked(toggle.0);
        if value && !installed {
            commands.entity(entity).try_insert(bevy::ui::Checked);
        } else if !value && installed {
            commands.entity(entity).try_remove::<bevy::ui::Checked>();
        }
    }
    for (indicator, mut image) in &mut indicators {
        image.image = if checked(indicator.0) {
            skins.checked.clone()
        } else {
            skins.unchecked.clone()
        };
    }
    for (label, mut text) in &mut labels {
        let value = match label.0 {
            Label::Icon => format!(
                "Icon: {}",
                draft
                    .icon
                    .map_or_else(|| "Unavailable".into(), |value| value.to_string())
            ),
            Label::Notify => "Notify on login".to_owned(),
            Label::Group(group) => draft
                .catalog
                .iter()
                .find(|row| row.group == group)
                .map(|row| row.name.clone())
                .unwrap_or_default(),
            Label::Feedback => draft.feedback.clone(),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}

#[derive(Component, Clone, Copy)]
struct PrivateMessage {
    generation: u64,
    revision: u64,
    entry: u64,
}
fn message(owner: &HostOwner, target: PrivateMessage) {
    if !available(owner) || target.generation != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.vip_panel();
    if !panel.selected || panel.pending || panel.revision != target.revision {
        return;
    }
    if let Ok(snapshot) = Snapshot::read(&panel)
        && let Some(contact) = snapshot
            .entries
            .iter()
            .find(|contact| contact.entry == target.entry)
    {
        play.link.chat_open_conversation(&contact.name);
    }
}
fn row_click(
    event: On<PointerClick>,
    rows: Query<&Row>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
) {
    let Ok(row) = rows.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) || !available(&owner) || row.generation != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.vip_panel();
    if !panel.selected || panel.pending {
        return;
    }
    let target = PrivateMessage {
        generation: row.generation,
        revision: panel.revision,
        entry: row.entry,
    };
    // Secondary clicks open the shared presentation context menu (`presentation::click`).
    if button_role(&owner, event.button) == PointerButton::Primary && event.count >= 2 {
        message(&owner, target);
    }
}
