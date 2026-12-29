use super::super::GameModal;
use super::extras::ItemExtras;
use super::view::Projection;
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use crate::bevy_shell::gameplay_dialogs::popup;
use oteryn_client_ui_bevy as source;
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    text: &str,
    control: Control,
    width: f32,
) {
    let entity = commands
        .spawn((control, source::button(skins.buttons.clone(), width)))
        .observe(activate)
        .id();
    if matches!(control, Control::Count(..) | Control::All(_)) {
        commands
            .entity(entity)
            .observe(refocus_amount)
            .observe(refocus_amount_after_drag);
    }
    let caption = commands
        .spawn(source::button_caption(text, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
/// A pointer press focuses an amount button; the field takes the focus back, so Enter and
/// Escape keep working. Keyboard focus on the button is left alone.
fn refocus_amount(
    event: On<bevy::picking::events::PointerRelease>,
    controls: Query<&Control>,
    fields: Query<(Entity, &super::amount::Field)>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
) {
    focus_amount_field(event.entity, &controls, &fields, focus);
}
/// A drag off the button ends without a release on it.
fn refocus_amount_after_drag(
    event: On<bevy::picking::events::PointerDragEnd>,
    controls: Query<&Control>,
    fields: Query<(Entity, &super::amount::Field)>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
) {
    focus_amount_field(event.entity, &controls, &fields, focus);
}
fn focus_amount_field(
    button: Entity,
    controls: &Query<&Control>,
    fields: &Query<(Entity, &super::amount::Field)>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
) {
    let Ok(Control::Count(prompt, _) | Control::All(prompt)) = controls.get(button) else {
        return;
    };
    if let Some(mut focus) = focus
        && let Some((field, _)) = fields.iter().find(|(_, field)| field.0 == *prompt)
    {
        focus.set(field, bevy::input_focus::FocusCause::Navigated);
    }
}
/// Measure exactly the actions admitted for the current item.
pub(super) fn menu_height(
    slot: Slot,
    extra: (bool, bool, bool),
    parent: Option<oteryn_session::ItemHandle>,
    more: ItemExtras,
) -> f32 {
    let rows = menu_entries(slot, extra, parent, more).len() as f32;
    rows * popup::ENTRY_HEIGHT + (rows - 1.) * popup::ENTRY_SPACING + 8.
}
/// The item menu entries in Tibia order. `extra` admits writing, timed items and Quick Loot.
pub(super) fn menu_entries(
    slot: Slot,
    extra: (bool, bool, bool),
    parent: Option<oteryn_session::ItemHandle>,
    more: ItemExtras,
) -> Vec<(popup::Item, Control)> {
    use oteryn_client_ui::world_interaction::menu::Action;
    if more.backpack {
        let mut rows = vec![(
            popup::Item::shortcut("Look", "Shift"),
            Control::Context(slot, Action::Look),
        )];
        if more.cyclopedia {
            rows.push((popup::Item::entry("Inspect"), Control::InspectItem(slot)));
            rows.push((popup::Item::entry("Cyclopedia"), Control::Cyclopedia(slot)));
        }
        rows.push((
            popup::Item::shortcut("Open in New Window", "Ctrl"),
            Control::Open(slot),
        ));
        if more.trade {
            rows.push((
                popup::Item::entry("Trade with ..."),
                Control::TradeWith(slot),
            ));
        }
        if more.manage {
            rows.push((
                popup::Item::entry("Manage Containers"),
                Control::ManageContainers(slot),
            ));
        }
        if let Some((_, listed)) = more.loot {
            rows.push((
                popup::Item::entry(if listed {
                    "Remove from Loot List"
                } else {
                    "Add to Loot List"
                }),
                Control::LootList(slot, listed),
            ));
        }
        if more.stow_contents {
            rows.push((
                popup::Item::entry("Stow container's content"),
                Control::StowContents(slot),
            ));
        }
        return rows;
    }
    use super::extras::MenuKind;
    let mut entries = vec![(
        popup::Item::shortcut("Look", "Shift"),
        Control::Context(slot, Action::Look),
    )];
    if matches!(more.kind, MenuKind::Ordinary | MenuKind::Unknown) {
        entries.push((
            popup::Item::shortcut("Use", "Ctrl"),
            Control::Context(slot, Action::Use),
        ));
    }
    if matches!(more.kind, MenuKind::Targeted | MenuKind::Unknown) {
        entries.push((
            popup::Item::shortcut("Use with ...", "Ctrl"),
            Control::Context(slot, Action::UseWith),
        ));
        // A multi-use appearance alone cannot distinguish a rune from another tool.
        entries.push((
            popup::Item::entry("Use rune ..."),
            Control::Context(slot, Action::UseRune),
        ));
    }
    if matches!(more.kind, MenuKind::Container | MenuKind::Unknown) {
        entries.push((popup::Item::entry("Open"), Control::Open(slot)));
        if matches!(slot.location, Location::Container { .. }) {
            entries.push((
                popup::Item::entry("Open in New Window"),
                Control::OpenSeparate(slot),
            ));
        }
    }
    if more.trade {
        entries.push((
            popup::Item::entry("Trade with ..."),
            Control::TradeWith(slot),
        ));
    }
    if let Some(parent) = parent {
        entries.push((popup::Item::entry("Move up"), Control::MoveUp(slot, parent)));
    }
    if extra.0 {
        entries.push((popup::Item::entry("Write ..."), Control::Write(slot)));
    }
    if extra.1 {
        entries.push((popup::Item::entry("Timed item ..."), Control::Timed(slot)));
    }
    if extra.2 {
        entries.push((popup::Item::entry("Quick Loot"), Control::QuickLoot(slot)));
    }
    if let Some((_, listed)) = more.loot {
        let caption = if listed {
            "Remove from Loot List"
        } else {
            "Add to Loot List"
        };
        entries.push((popup::Item::entry(caption), Control::LootList(slot, listed)));
    }
    if more.stow {
        entries.push((popup::Item::entry("Stow"), Control::Stow(slot)));
    }
    if more.stow_matching {
        entries.push((
            popup::Item::entry("Stow all items of this type"),
            Control::StowMatching(slot),
        ));
    }
    if more.stow_contents {
        entries.push((
            popup::Item::entry("Stow container's content"),
            Control::StowContents(slot),
        ));
    }
    if more.cyclopedia {
        entries.push((popup::Item::entry("Cyclopedia"), Control::Cyclopedia(slot)));
    }
    if more.proficiency {
        entries.push((
            popup::Item::entry("Weapon Proficiency"),
            Control::Proficiency(slot),
        ));
    }
    entries
}
/// The item popup menu at `position`; a click outside or Escape closes it.
pub(super) fn context(
    commands: &mut Commands,
    skins: &Skins,
    slot: Slot,
    position: Vec2,
    extra: (bool, bool, bool),
    parent: Option<oteryn_session::ItemHandle>,
    (rotate, more): (bool, ItemExtras),
) {
    let entries = menu_entries(slot, extra, parent, more);
    let entries = if rotate {
        let mut entries = entries;
        let index = entries
            .iter()
            .position(|(_, control)| {
                matches!(
                    control,
                    Control::TradeWith(_)
                        | Control::Write(_)
                        | Control::Timed(_)
                        | Control::QuickLoot(_)
                        | Control::LootList(..)
                        | Control::Stow(_)
                        | Control::StowMatching(_)
                        | Control::StowContents(_)
                        | Control::Cyclopedia(_)
                        | Control::Proficiency(_)
                )
            })
            .unwrap_or(entries.len());
        entries.insert(index, (popup::Item::entry("Rotate"), Control::Rotate(slot)));
        entries
    } else {
        entries
    };
    let items: Vec<_> = entries.iter().map(|(item, _)| item.context_row()).collect();
    let look = popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    let opened = popup::spawn(commands, &look, position, &items);
    commands
        .spawn((
            Projection,
            GameModal,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
            GlobalZIndex(148),
        ))
        .add_children(&[opened.scrim, opened.root]);
    commands
        .entity(opened.scrim)
        .try_insert(MenuScrim)
        .observe(dismiss_menu);
    for (entity, (_, control)) in opened.entries.iter().zip(entries) {
        commands
            .entity(*entity)
            .try_insert(control)
            .observe(activate);
    }
}
#[derive(Component)]
struct MenuScrim;
fn dismiss_menu(
    event: On<bevy::picking::events::PointerClick>,
    guard: ModalGuard,
    scrims: Query<(), With<MenuScrim>>,
    mut ui: ResMut<InventoryUi>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if scrims.contains(event.entity) {
        ui.menu = None;
    }
}
