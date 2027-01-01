use super::super::GameModal;
use super::extras::ItemExtras;
use super::view::Projection;
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use crate::bevy_shell::gameplay_dialogs::popup;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui_bevy as source;
pub fn button(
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
pub fn menu_height(slot: Slot, more: ItemExtras) -> f32 {
    let rows = menu_entries(slot, more);
    let lines: f32 = rows
        .iter()
        .map(|(row, _)| match row {
            popup::Item::Entry { .. } => popup::ENTRY_HEIGHT,
            popup::Item::Separator => 1.,
        })
        .sum();
    lines + (rows.len() as f32 - 1.) * popup::ENTRY_SPACING + 8.
}
/// The item menu in the order and with the lines of OTClient's `createThingMenu`; a line has no
/// control. Writing and the timed item window are entries of this client only.
pub fn menu_entries(slot: Slot, more: ItemExtras) -> Vec<(popup::Item, Option<Control>)> {
    use super::extras::MenuKind;
    use oteryn_client_ui::world_interaction::menu::Action;
    let entry = |label: &'static str, control: Control| (popup::Item::entry(label), control);
    let hinted = |label: &'static str, hint: &'static str, control: Control| {
        let mut item = popup::Item::shortcut(label, hint);
        item.hint_for(more.scheme);
        (item, control)
    };
    let mut item = vec![hinted(
        "Look",
        "Shift",
        Control::Context(slot, Action::Look),
    )];
    if more.cyclopedia {
        item.push(entry("Inspect", Control::InspectItem(slot)));
        item.push(entry("Cyclopedia", Control::Cyclopedia(slot)));
    }
    if more.proficiency {
        item.push(entry("Weapon Proficiency", Control::Proficiency(slot)));
    }
    if more.kind == MenuKind::Targeted {
        let use_with = Control::Context(slot, Action::UseWith);
        item.push(hinted("Use with ...", "Ctrl", use_with));
    }
    if matches!(
        more.kind,
        MenuKind::Ordinary | MenuKind::Coin | MenuKind::Unknown
    ) {
        item.push(hinted("Use", "Ctrl", Control::Context(slot, Action::Use)));
    }
    if more.kind == MenuKind::Coin {
        let use_with = Control::Context(slot, Action::UseWith);
        item.push(entry("Use with ...", use_with));
    }
    if matches!(more.kind, MenuKind::Container | MenuKind::Unknown) {
        item.push(if more.kind == MenuKind::Container {
            hinted("Open", "Ctrl", Control::Open(slot))
        } else {
            entry("Open", Control::Open(slot))
        });
        if matches!(slot.location, Location::Container { .. }) {
            item.push(entry("Open in New Window", Control::OpenSeparate(slot)));
        }
    }
    if more.rotate {
        item.push(entry("Rotate", Control::Rotate(slot)));
    }
    if more.quick_loot {
        item.push(entry("Quick Loot", Control::QuickLoot(slot)));
    }
    let mut carried = Vec::new();
    if more.trade {
        carried.push(entry("Trade with ...", Control::TradeWith(slot)));
    }
    if let Some(parent) = more.parent {
        carried.push(entry("Move up", Control::MoveUp(slot, parent)));
    }
    let mut own = Vec::new();
    if more.write {
        own.push(entry("Write ...", Control::Write(slot)));
    }
    if more.timed {
        own.push(entry("Timed item ...", Control::Timed(slot)));
    }
    let mut loot = Vec::new();
    if more.manage {
        loot.push(entry(
            "Manage Loot Containers",
            Control::ManageContainers(slot),
        ));
    }
    if let Some((_, listed)) = more.loot {
        let caption = if listed {
            "Remove from Loot List"
        } else {
            "Add to Loot List"
        };
        loot.push(entry(caption, Control::LootList(slot, listed)));
    }
    let mut stash = Vec::new();
    if more.stow {
        stash.push(entry("Stow", Control::Stow(slot)));
    }
    if more.stow_matching {
        stash.push(entry(
            "Stow all items of this type",
            Control::StowMatching(slot),
        ));
    }
    if more.stow_contents {
        stash.push(entry(
            "Stow container's content",
            Control::StowContents(slot),
        ));
    }
    let mut rows = Vec::new();
    for group in [item, carried, own, loot, stash] {
        if !rows.is_empty() && !group.is_empty() {
            rows.push((popup::Item::Separator, None));
        }
        rows.extend(group.into_iter().map(|(row, control)| (row, Some(control))));
    }
    rows
}
/// The item popup menu at `position`; a press outside, Escape or a resize closes it.
pub fn context(
    commands: &mut Commands,
    skins: &Skins,
    slot: Slot,
    position: Vec2,
    more: ItemExtras,
) {
    let entries = menu_entries(slot, more);
    let items: Vec<_> = entries.iter().map(|(item, _)| item.context_row()).collect();
    let look = crate::bevy_shell::game_ui::hud_panes::context_menu::look(skins);
    let opened = popup::spawn(commands, &look, position, &items);
    commands
        .spawn((
            Projection,
            GameModal,
            sheet::styled(
                "inventory.menu",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
            GlobalZIndex(148),
        ))
        .add_children(&[opened.scrim, opened.root]);
    commands
        .entity(opened.scrim)
        .try_insert(MenuScrim)
        .observe(dismiss_menu);
    let controls = entries.into_iter().filter_map(|(_, control)| control);
    for (entity, control) in opened.entries.iter().zip(controls) {
        commands
            .entity(*entity)
            .try_insert(control)
            .observe(activate);
    }
}
#[derive(Component)]
struct MenuScrim;
fn dismiss_menu(
    event: On<bevy::picking::events::PointerPress>,
    guard: ModalGuard,
    scrims: Query<(), With<MenuScrim>>,
    mut ui: ResMut<InventoryUi>,
) {
    if guard.allows(event.entity) && scrims.contains(event.entity) {
        ui.menu = None;
    }
}
/// As OTClient's `UIPopupMenu`, a new window size closes the menu.
pub(super) fn close_on_resize(
    mut resized: MessageReader<bevy::window::WindowResized>,
    mut ui: ResMut<InventoryUi>,
) {
    if resized.read().count() > 0 && ui.menu.is_some() {
        ui.menu = None;
    }
}
