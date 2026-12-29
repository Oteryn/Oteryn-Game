//! What a mouse click on a carried item asks for, as OTClient's `processMouseAction` and
//! `UIItem.onMouseRelease` decide it.
use super::actions::{can_rotate, choose, select_slot};
use super::extras::ItemExtras;
use super::*;
use crate::bevy_shell::game_ui::modal::ModalGuard;
use crate::play::MouseScheme;
use bevy::picking::{events::PointerClick, pointer::PointerButton};

/// The modifier keys held with a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    None,
    Shift,
    Control,
    ControlShift,
    /// Alt and the other combinations do nothing on an item.
    Other,
}
impl Held {
    fn of(keys: Option<&ButtonInput<KeyCode>>) -> Self {
        let held = |wanted: [KeyCode; 2]| keys.is_some_and(|keys| keys.any_pressed(wanted));
        match (
            held([KeyCode::ControlLeft, KeyCode::ControlRight]),
            held([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            held([KeyCode::AltLeft, KeyCode::AltRight]),
        ) {
            (false, false, false) => Self::None,
            (false, true, false) => Self::Shift,
            (true, false, false) => Self::Control,
            (true, true, false) => Self::ControlShift,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Look,
    Menu,
    /// Opens a container and uses any other item.
    Use,
    OpenSeparate,
    QuickLoot,
}

/// The step for one click. `loot` is the quick loot control, which only Classic has.
fn step(
    scheme: MouseScheme,
    loot: u8,
    held: Held,
    right: bool,
    container: bool,
    worn: bool,
    lootable: bool,
) -> Option<Step> {
    use crate::play::feature_local_reference_preferences::settings::{
        RIGHT_CLICK_LOOT, SHIFT_RIGHT_CLICK_LOOT,
    };
    let classic = scheme == MouseScheme::Classic;
    match held {
        Held::ControlShift => container.then_some(Step::OpenSeparate),
        // With the right click for looting, Shift opens without looting.
        Held::Shift if classic && right && loot == RIGHT_CLICK_LOOT => Some(Step::Use),
        Held::Shift if classic && right && loot == SHIFT_RIGHT_CLICK_LOOT && lootable => {
            Some(Step::QuickLoot)
        }
        Held::Shift => Some(Step::Look),
        Held::Control if classic => Some(Step::Menu),
        // Left Smart opens a container outside other containers; any other item has its menu.
        Held::Control if scheme == MouseScheme::LeftSmart && !(worn && container) => {
            Some(Step::Menu)
        }
        Held::Control => Some(Step::Use),
        Held::None if classic => right.then_some(Step::Use),
        Held::None if right => Some(Step::Menu),
        Held::None => (scheme == MouseScheme::LeftSmart).then_some(Step::Use),
        Held::Other => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn click(
    event: On<PointerClick>,
    guard: ModalGuard,
    slots: Query<&Slot>,
    owner: NonSend<HostOwner>,
    scale: Res<UiScale>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut ui: ResMut<InventoryUi>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let right = match event.button {
        PointerButton::Primary => false,
        PointerButton::Secondary => true,
        PointerButton::Middle => return,
    };
    // The second button of a look with both goes up without a click of its own.
    if std::mem::take(&mut ui.looked_with_both) || ui.prompt.is_some() {
        return;
    }
    let Ok(slot) = slots.get(event.entity) else {
        return;
    };
    if slot.current_item(&owner).is_none() {
        return;
    }
    let Some(play) = &owner.play else { return };
    let controls = &owner.settings.preferences.controls;
    let other = if right {
        MouseButton::Left
    } else {
        MouseButton::Right
    };
    if controls.scheme == MouseScheme::Classic
        && buttons.is_some_and(|buttons| buttons.pressed(other))
    {
        ui.looked_with_both = true;
        let look = oteryn_client_ui::world_interaction::menu::Action::Look;
        choose(Control::Context(*slot, look), &owner, &mut ui);
        return;
    }
    let container = is_container(*slot, &owner);
    match step(
        controls.scheme,
        owner.settings.preferences.gameplay.loot_click,
        Held::of(keys.as_deref()),
        right,
        container,
        matches!(slot.location, Location::Equipment(_)),
        slot.offers_quick_loot(play),
    ) {
        None => {}
        Some(Step::Look) => {
            let look = oteryn_client_ui::world_interaction::menu::Action::Look;
            choose(Control::Context(*slot, look), &owner, &mut ui);
        }
        Some(Step::OpenSeparate) => choose(Control::OpenSeparate(*slot), &owner, &mut ui),
        Some(Step::QuickLoot) => choose(Control::QuickLoot(*slot), &owner, &mut ui),
        Some(Step::Menu) => open_menu(
            *slot,
            event.pointer.position,
            windows.single().ok(),
            scale.0,
            &owner,
            &mut ui,
        ),
        Some(Step::Use) => use_item(*slot, container, &owner, &mut ui),
    }
}

fn open_menu(
    slot: Slot,
    mut position: Vec2,
    window: Option<&Window>,
    scale: f32,
    owner: &HostOwner,
    ui: &mut InventoryUi,
) {
    select_slot(slot, owner, ui);
    // The same capability flags decide which rows the menu shows (view::project).
    let extra = owner.play.as_ref().map_or((false, false, false), |play| {
        (
            play.link.mail_panel().selected,
            play.link.timed_item_panel().selected,
            slot.offers_quick_loot(play),
        )
    });
    use crate::bevy_shell::gameplay_dialogs::popup::{ENTRY_HEIGHT, ENTRY_SPACING};
    let rotate_height = if can_rotate(slot, owner) {
        ENTRY_HEIGHT + ENTRY_SPACING
    } else {
        0.
    };
    if let Some(window) = window {
        let height = rotate_height
            + super::dialogs::menu_height(
                slot,
                extra,
                owner
                    .play
                    .as_ref()
                    .and_then(|play| slot.parent_container(&play.link.container_panel())),
                ItemExtras::of(slot, owner),
            );
        position.x = position
            .x
            .clamp(0., (window.width() - 145. * scale).max(0.));
        position.y = position
            .y
            .clamp(0., (window.height() - height * scale).max(0.));
    }
    ui.menu = Some((slot, position));
}

fn use_item(slot: Slot, container: bool, owner: &HostOwner, ui: &mut InventoryUi) {
    use oteryn_client_ui::world_interaction::menu::Action;
    let (Some(item), Some(play)) = (slot.current_item(owner), owner.play.as_ref()) else {
        return;
    };
    let control = if container {
        Control::Open(slot)
    } else {
        Control::Context(
            slot,
            match play.view.scene().smart_item_action(item.appearance_id) {
                Some(Action::Look)
                    if owner.settings.preferences.controls.scheme == MouseScheme::LeftSmart =>
                {
                    Action::Look
                }
                Some(Action::UseWith) => Action::UseWith,
                _ => Action::Use,
            },
        )
    };
    choose(control, owner, ui);
}

/// The backpack, an item with an open window, or an item whose appearance is a container.
fn is_container(slot: Slot, owner: &HostOwner) -> bool {
    use oteryn_client_ui::world_interaction::menu::Action;
    let (Some(item), Some(play)) = (slot.current_item(owner), owner.play.as_ref()) else {
        return false;
    };
    play.link
        .inventory_panel()
        .inventory
        .and_then(|inventory| inventory.main_backpack)
        .is_some_and(|pack| pack.handle == item.handle)
        || play.link.container_panel().views.is_some_and(|set| {
            set.views
                .iter()
                .any(|view| view.container_handle == item.handle)
        })
        || play.view.scene().smart_item_action(item.appearance_id) == Some(Action::Open)
}
