//! Depot boxes over capability 37's authoritative, paged owner.
mod widgets;
use super::{GameModal, item_facts, modal::ModalGuard};
use crate::bevy_shell::{
    gameplay_dialogs::popup::context_caption as caption,
    owner::{HostOwner, Phase},
    ui::Skins,
};
use crate::play::feature_0037_depot::view::DepotUiAction as Kind;
use bevy::{prelude::*, text::EditableText, ui_widgets::Activate};
use oteryn_client_ui::depot::{DepotPanel, deposit_items};
use oteryn_client_ui_bevy as source;

#[derive(Component, Clone, Copy)]
pub struct Control {
    generation: u64,
    revision: u64,
    pub kind: Kind,
}
#[derive(Component)]
pub struct TownField;
/// The dialog's scroll areas in the order they are built.
#[derive(Component)]
struct Scroll(usize);

#[derive(Resource, Default)]
struct State {
    generation: u64,
    revision: u64,
    panel: Option<DepotPanel>,
    /// The names of the listed items that the server has told by now.
    names: item_facts::Names,
    root: Option<Entity>,
    /// The typed Town ID and the scroll offsets carried over a rebuild.
    draft: Option<String>,
    scrolls: Vec<Vec2>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project).chain());
}
/// Every item the window lists: those of the box, then the carried ones.
fn definitions(panel: &DepotPanel) -> Vec<u32> {
    let stored = panel.reply.iter().flat_map(|reply| &reply.entries);
    stored
        .map(|item| item.definition)
        .chain(
            deposit_items(panel)
                .iter()
                .map(|item| item.item_definition_ref.get()),
        )
        .collect()
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    towns: Query<&EditableText, With<TownField>>,
    scrolls: Query<(&Scroll, &ScrollPosition)>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.depot_panel())
        .filter(|panel| panel.open);
    let names = panel
        .as_ref()
        .zip(owner.play.as_ref())
        .map_or_else(item_facts::Names::default, |(panel, play)| {
            play.link.item_names(&definitions(panel))
        });
    if state.generation == owner.generation() && state.panel == panel && state.names == names {
        return;
    }
    let town = |panel: &Option<DepotPanel>| {
        panel
            .as_ref()
            .and_then(|panel| panel.reply.as_ref())
            .and_then(|reply| reply.town)
    };
    // The offsets and typed town belong to this session and the same confirmed town.
    let retained = state.root.is_some()
        && state.generation == owner.generation()
        && town(&state.panel) == town(&panel);
    state.draft = towns
        .single()
        .ok()
        .filter(|_| retained)
        .map(|field| field.value().to_string());
    let mut offsets: Vec<_> = scrolls.iter().filter(|_| retained).collect();
    offsets.sort_by_key(|(scroll, _)| scroll.0);
    state.scrolls = offsets.into_iter().map(|(_, offset)| offset.0).collect();
    // Another box or page is another list: it starts at the top. It is built before the carried one.
    let shown = |panel: &Option<DepotPanel>| {
        panel
            .as_ref()
            .and_then(|panel| panel.reply.as_ref())
            .map(|reply| (reply.box_number, reply.page))
    };
    if shown(&state.panel) != shown(&panel)
        && shown(&state.panel).is_some()
        && let Some(index) = state.scrolls.len().checked_sub(2)
    {
        state.scrolls[index] = Vec2::ZERO;
    }
    if let Some(root) = state.root.take() {
        commands.entity(root).despawn();
    }
    state.generation = owner.generation();
    state.revision = state.revision.saturating_add(1);
    state.panel = panel;
    state.names = names;
    if let Some(panel) = &state.panel {
        state.root = Some(widgets::build(&mut commands, &skins, &state, panel));
    }
}
fn perform(owner: &HostOwner, state: &State, control: Control, town: Option<u16>) {
    if owner.phase != Phase::Playing
        || owner.input_locked()
        || control.generation != owner.generation()
        || control.generation != state.generation
        || control.revision != state.revision
    {
        return;
    }
    if let (Some(play), Some(panel)) = (&owner.play, &state.panel)
        && (control.kind == Kind::Close || !play.view.gameplay_input_blocked(&play.link))
    {
        play.link.depot_action_bound(panel, control.kind, town);
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<(&Control, Has<bevy::ui::InteractionDisabled>)>,
    towns: Query<&EditableText, With<TownField>>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok((control, false)) = controls.get(event.entity)
    {
        let town = if control.kind == Kind::OpenTown {
            towns
                .single()
                .ok()
                .and_then(|field| field.value().to_string().trim().parse().ok())
        } else {
            None
        };
        perform(&owner, &state, *control, town);
    }
}
/// The search of the whole locker takes the place of the window.
fn search_locker(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    state: Res<State>,
    mut owner: NonSendMut<HostOwner>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
        && control.generation == owner.generation()
        && owner.request_container_tool(
            crate::bevy_shell::controls::ContainerTool::Search,
            None,
            None,
        )
    {
        perform(&owner, &state, *control, None);
    }
}
fn open_stash(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    state: Res<State>,
    owner: NonSend<HostOwner>,
) {
    if guard.allows(event.entity)
        && !owner.input_locked()
        && let Ok(control) = controls.get(event.entity)
        && control.generation == owner.generation()
        && let Some(play) = &owner.play
    {
        play.link.open_stash();
        perform(&owner, &state, *control, None);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    for event in events.read() {
        if event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
            && event.key_code == KeyCode::Escape
            && state.root.is_some_and(|root| guard.allows(root))
        {
            perform(
                &owner,
                &state,
                Control {
                    generation: state.generation,
                    revision: state.revision,
                    kind: Kind::Close,
                },
                None,
            );
        }
    }
}
