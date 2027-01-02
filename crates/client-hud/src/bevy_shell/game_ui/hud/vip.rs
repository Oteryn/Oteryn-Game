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
#[path = "vip/consent.rs"]
pub mod consent;
#[path = "vip/dialog.rs"]
mod dialog;
#[path = "vip/groups.rs"]
pub mod groups;
#[path = "vip/input.rs"]
pub mod input;
#[path = "vip/menu.rs"]
pub mod menu;
#[path = "vip/model.rs"]
pub mod model;
#[path = "vip/presentation.rs"]
pub mod presentation;
#[path = "vip/view.rs"]
pub mod view;
#[derive(Resource, Default)]
pub struct State {
    pub generation: Option<u64>,
    copy_pending: Option<(u64, String, std::sync::Arc<std::sync::OnceLock<bool>>)>,
    /// Copy result, shown until the list or the server feedback changes.
    pub clipboard_feedback: Option<(u64, String, Option<String>)>,
    serial: u64,
    pub draft: Option<Draft>,
    pub pending: Option<Pending>,
}
#[derive(Clone)]
pub struct Draft {
    pub generation: u64,
    pub revision: u64,
    serial: u64,
    pub contact: Option<Contact>,
    pub group: Option<groups::Draft>,
    pub text: String,
    pub icon: Option<u8>,
    pub notify: Option<bool>,
    pub groups: Option<Vec<u8>>,
    catalog: Vec<model::Group>,
    feedback: String,
}
#[derive(Clone)]
pub struct Pending {
    pub generation: u64,
    pub revision: u64,
    serial: u64,
    pub field: Entity,
}
#[derive(Component, Clone, Copy)]
pub struct Control {
    pub generation: u64,
    pub revision: u64,
    pub command: Action,
}
#[derive(Clone, Copy)]
pub enum Action {
    Sort(crate::play::VipSort),
    HideOffline,
    Grouped,
    Context(u64),
    Message(u64),
    CopyName(u64),
    Invite(u64),
    Exclude(u64),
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
    Icon(u64, u8),
    Notify(u64),
    Group(u64, u8),
    Consent(consent::Action),
    Withdraw(u64),
}
#[derive(Component)]
pub struct List;
#[derive(Component)]
pub struct Row {
    pub group: Option<u8>,
    pub generation: u64,
    pub entry: u64,
}
#[derive(Component)]
pub struct Message;
#[derive(Component)]
pub struct Dialog(pub u64);
#[derive(Component)]
pub struct Field(pub u64);
#[derive(Component)]
struct DraftLabel(Label);
#[derive(Component)]
struct Toggle(Label);
#[derive(Component)]
struct ToggleIndicator(Label);
#[derive(Clone, Copy)]
enum Label {
    Notify,
    Group(u8),
    Feedback,
}

pub fn install(app: &mut App) {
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
        .add_systems(Startup, presentation::setup.after(view::setup))
        .add_systems(
            PreUpdate,
            view::follow_layout.run_if(resource_exists::<crate::bevy_shell::ui::window_tree::Live>),
        )
        .add_systems(
            Update,
            (
                view::project,
                presentation::project,
                presentation::show_choices,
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
    !owner.input_locked()
        && owner.play.as_ref().is_some_and(|play| {
            !play.view.gameplay_input_blocked(&play.link) && !play.link.server_modal_active()
        })
}
pub fn current(owner: &HostOwner, draft: &Draft) -> bool {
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
        "Add VIP" => "Dodaj do listy VIP",
        "Add VIP Group" => "Dodaj grupę VIP",
        "Cancel" => "Anuluj",
        "No Group" => "Bez grupy",
        "Group name" => "Nazwa grupy",
        "Character name" => "Nazwa postaci",
        "Enemies" => "Wrogowie",
        "Friends" => "Przyjaciele",
        "Trading Partners" => "Partnerzy handlowi",
        "Edit VIP" => "Edytuj kontakt VIP",
        "Rename VIP Group" => "Zmień nazwę grupy VIP",
        _ => label,
    }
}

pub fn button(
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
