//! Retained source-shaped VIP rows over canonical 0043 requests and 0258 presence.
use super::*;
use bevy::{
    input_focus::{
        FocusCause, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    text::{EditableText, TextCursorStyle},
    ui_widgets::{ScrollArea, TextInput},
};
use model::{Contact, Snapshot};
use oteryn_client_ui::vip::Intent;
#[cfg(test)]
#[path = "vip/batch13_edit_wire.rs"]
mod batch13_edit_wire;
#[cfg(test)]
#[path = "vip/batch18_sort_and_hide.rs"]
mod batch18_sort_and_hide;
#[cfg(test)]
#[path = "vip/batch25_consent.rs"]
mod batch25_consent;
#[cfg(test)]
#[path = "vip/batch9_login_wire.rs"]
mod batch9_login_wire;
#[path = "vip/consent.rs"]
mod consent;
#[cfg(test)]
#[path = "vip/context_menu_tests.rs"]
mod context_menu_tests;
#[path = "vip/dialog.rs"]
mod dialog;
#[path = "vip/groups.rs"]
mod groups;
#[cfg(test)]
#[path = "vip/groups_tests.rs"]
mod groups_tests;
#[path = "vip/input.rs"]
mod input;
#[path = "vip/model.rs"]
mod model;
#[path = "vip/presentation.rs"]
mod presentation;
#[cfg(test)]
#[path = "vip/tests.rs"]
mod tests;
#[path = "vip/view.rs"]
mod view;
#[derive(Resource, Default)]
struct State {
    generation: Option<u64>,
    copy_pending: Option<(u64, String, std::sync::Arc<std::sync::OnceLock<bool>>)>,
    /// Copy result, shown until the list or the server feedback changes.
    clipboard_feedback: Option<(u64, String, Option<String>)>,
    serial: u64,
    draft: Option<Draft>,
    pending: Option<Pending>,
}
#[derive(Clone)]
struct Draft {
    generation: u64,
    revision: u64,
    serial: u64,
    contact: Option<Contact>,
    group: Option<groups::Draft>,
    text: String,
    icon: Option<u8>,
    notify: Option<bool>,
    groups: Option<Vec<u8>>,
    catalog: Vec<model::Group>,
    feedback: String,
}
#[derive(Clone)]
struct Pending {
    generation: u64,
    revision: u64,
    serial: u64,
    field: Entity,
}
#[derive(Component, Clone, Copy)]
struct Control {
    generation: u64,
    revision: u64,
    command: Action,
}
#[derive(Clone, Copy)]
enum Action {
    Close,
    Sort,
    HideOffline,
    Grouped,
    Context(u64),
    Message(u64),
    CopyName(u64),
    Invite(u64),
    Exclude(u64),
    MenuClose,
    Add,
    GroupAdd,
    GroupRename(u8),
    GroupRemove(u8),
    Refresh,
    Next(u64),
    Edit(u64),
    Remove(u64),
    Save(u64),
    Cancel(u64),
    Icon(u64, i8),
    Notify(u64),
    Group(u64, u8),
    Consent(consent::Action),
    Withdraw(u64),
}
#[derive(Component)]
struct List;
#[derive(Component)]
struct Row {
    group: Option<u8>,
    generation: u64,
    entry: u64,
}
#[derive(Component)]
struct Message;
#[derive(Component)]
struct Dialog(u64);
#[derive(Component)]
struct Field(u64);
#[derive(Component)]
struct DraftLabel(Label);
#[derive(Component)]
struct Toggle(Label);
#[derive(Component)]
struct ToggleIndicator(Label);
#[derive(Clone, Copy)]
enum Label {
    Icon,
    Notify,
    Group(u8),
    Feedback,
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<crate::bevy_shell::game_ui::clipboard_writer::ClipboardWriter>();
    app.init_resource::<State>()
        .init_resource::<presentation::Preferences>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Startup,
            view::setup
                .after(super::super::setup)
                .after(crate::bevy_shell::ui::setup),
        )
        .add_systems(
            Startup,
            (consent::setup, presentation::setup).after(view::setup),
        )
        .add_systems(
            Update,
            (
                view::project,
                presentation::project,
                groups::project,
                consent::project,
                view::dialog,
                input::keyboard,
            )
                .chain(),
        )
        .add_systems(
            PostUpdate,
            input::finish.after(bevy::text::EditableTextSystems),
        );
}
fn available(owner: &HostOwner) -> bool {
    !owner.modal_active()
        && owner.play.as_ref().is_some_and(|play| {
            !play.view.gameplay_input_blocked(&play.link) && !play.link.server_modal_active()
        })
}
fn current(owner: &HostOwner, draft: &Draft) -> bool {
    if !available(owner) || owner.generation() != draft.generation {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    let panel = play.link.vip_panel();
    panel.selected
        && !panel.pending
        && panel.revision == draft.revision
        && groups::current(&panel, draft.group.as_ref())
        && draft.contact.as_ref().is_none_or(|contact| {
            Snapshot::read(&panel)
                .ok()
                .is_some_and(|snapshot| snapshot.entries.iter().any(|entry| entry == contact))
        })
}
fn vip_label(label: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return label;
    }
    match label {
        "Add new VIP" | "Add VIP" => "Dodaj do listy VIP",
        "Add new group" | "Add VIP Group" => "Dodaj grupę VIP",
        "Next page" => "Następna strona",
        "Refresh" => "Odśwież",
        "Close" => "Zamknij",
        "Cancel" => "Anuluj",
        "Sort: Name" => "Sortuj wg nazwy",
        "Sort: Status" => "Sortuj wg statusu",
        "Sort: Icon" => "Sortuj wg ikony",
        "Hide offline" => "Ukryj niedostępnych",
        "Show offline" => "Pokaż niedostępnych",
        "Toggle grouped display" => "Przełącz grupowanie",
        "No Group" => "Bez grupy",
        "Group name" => "Nazwa grupy",
        "Character name" => "Nazwa postaci",
        "Edit VIP" => "Edytuj kontakt VIP",
        "Rename VIP Group" => "Zmień nazwę grupy VIP",
        _ => label,
    }
}

fn button(
    commands: &mut Commands,
    skins: &Skins,
    control: Control,
    label: &str,
    width: f32,
    id: &str,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            control,
            Name::new(id.to_owned()),
        ))
        .observe(input::activate)
        .id();
    let text = commands
        .spawn(source::button_caption(vip_label(label), skins.font.clone()))
        .id();
    commands.entity(entity).add_child(text);
    entity
}
