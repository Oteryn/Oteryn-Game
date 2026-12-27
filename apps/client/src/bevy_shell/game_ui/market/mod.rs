//! Named catalogue, offer books and confirmed purchases over the retained MARKET_V1 owner.
mod actions;
mod drafts;
mod offers;
mod purchase;
mod refresh;
pub(super) mod shortcut;
mod statistics;
#[cfg(test)]
mod tests;
mod widgets;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
};
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui_widgets::Activate,
};
use oteryn_client_ui::market::{
    Intent, MarketPanel, MarketView,
    details::{Query as MarketQuery, Ware, shortcut_book},
};
use oteryn_client_ui_bevy as source;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    generation: u64,
    revision: u64,
}
#[derive(Clone, Copy, Component)]
struct Action {
    key: Key,
    kind: Kind,
}
use actions::Kind;
use drafts::{Draft, DraftRole, Drafts};
#[derive(Component)]
struct Overlay;
#[derive(Component)]
struct Search;
type Editors = Or<(
    With<Search>,
    With<offers::Field>,
    With<widgets::FilterEditor>,
)>;

#[derive(Resource, Default)]
struct State {
    key: Option<Key>,
    seen: Option<MarketPanel>,
    selected: Option<Ware>,
    offer: Option<usize>,
    sell: Option<bool>,
    dirty: bool,
    details_tab: bool,
    bootstrap_catalogue: bool,
    root: Option<Entity>,
    body: Option<Entity>,
    pending: Option<(Action, Entity, Entity)>,
    character_filter: Option<Action>,
}
pub(super) fn install(app: &mut App) {
    offers::install(app);
    purchase::install(app);
    app.init_resource::<State>()
        .init_resource::<refresh::Refresh>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, (keyboard, refresh::own, project).chain())
        .add_systems(
            PostUpdate,
            actions::finish.after(bevy::text::EditableTextSystems),
        );
}
pub(super) fn open(owner: &mut HostOwner) {
    if owner.modal_active() {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.market_set_open(true);
    }
}
fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("market"),
        GlobalZIndex(157),
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            width: percent(100.),
            height: percent(100.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    ));
}
// The projection reads the retained owner, hierarchy and text-focus owner together.
#[allow(clippy::too_many_arguments)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<State>,
    mut overlay: Query<(Entity, &mut Node), With<Overlay>>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(), Editors>,
    previous: Query<(Entity, &Draft)>,
    mut shortcut: shortcut::Navigation,
) {
    let Ok((overlay, mut node)) = overlay.single_mut() else {
        return;
    };
    let generation = owner.generation();
    let panel = owner.play.as_ref().and_then(|play| {
        play.link.market_request_hand();
        if let Some(present) =
            shortcut.resolve(generation, focus.get(), play.link.market_shortcut_waiting())
            && play.link.market_finish_open_book(present)
        {
            focus.set(overlay, FocusCause::Navigated);
        }
        let panel = play.link.market_panel();
        panel.open.then_some(panel)
    });
    let Some(mut panel) = panel else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        if focus.get().is_some_and(|entity| fields.contains(entity)) {
            focus.clear();
        }
        *state = State::default();
        return;
    };
    if node.display != Display::Flex {
        node.display = Display::Flex;
    }
    actions::finish_character_filter(&owner, &mut state);
    let same_session = state.key.is_some_and(|key| key.generation == generation);
    if !same_session {
        state.bootstrap_catalogue = true;
    }
    if !panel.trade_pending()
        && panel.details.pending.is_none()
        && let Some(play) = &owner.play
        && !play.link.market_shortcut_busy()
    {
        if play.link.market_refresh_stock(state.bootstrap_catalogue) {
            panel = play.link.market_panel();
        }
        state.bootstrap_catalogue = false;
    }
    if same_session && state.seen.as_ref() == Some(&panel) && !state.dirty {
        return;
    }
    let mut drafts = Drafts(previous.iter().filter(|_| same_session).collect());
    if state.seen.as_ref() != Some(&panel) {
        // Only the unchanged offer in the same listing stays selected; its index may move.
        state.offer = state.offer.and_then(|index| {
            let old = state.seen.as_ref().filter(|_| same_session)?;
            if old.view != panel.view || old.definition != panel.definition {
                return None;
            }
            let row = old.rows.get(index)?;
            panel.rows.iter().position(|next| next == row)
        });
    }
    state.dirty = false;
    let revision = state.key.map_or(0, |key| key.revision.wrapping_add(1));
    if state.key.is_none_or(|key| key.generation != generation) {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        state.body = None;
        state.selected = None;
        state.details_tab = false;
    }
    if !matches!(panel.details.pending, Some(MarketQuery::Book { .. })) {
        let definition = panel.book_definition();
        state.selected = panel
            .details
            .items
            .iter()
            .find(|ware| Some(ware.definition) == definition)
            .cloned()
            .or_else(|| {
                state
                    .selected
                    .take()
                    .filter(|ware| Some(ware.definition) == definition)
            });
    }
    let key = Key {
        generation,
        revision,
    };
    state.key = Some(key);
    state.pending = None;
    let root = *state
        .root
        .get_or_insert_with(|| widgets::build(&mut commands, &skin, overlay));
    if let Some(body) = state.body.take() {
        // Retain live editors while the old scroll areas publish their final offsets.
        for (field, _) in &drafts.0 {
            commands.entity(*field).remove::<ChildOf>();
        }
        commands.entity(body).despawn();
    }
    state.body = Some(widgets::render(
        &mut commands,
        &skin,
        root,
        key,
        &panel,
        state.selected.as_ref(),
        state.offer,
        state.details_tab,
        state.sell.unwrap_or(panel.sell),
        &mut drafts,
    ));
    for (obsolete, _) in drafts.0 {
        commands.entity(obsolete).despawn();
    }
    if let Some(entity) = focus.get().filter(|id| fields.contains(*id)) {
        commands.queue(move |world: &mut World| {
            if world.get_entity(entity).is_err()
                && world.resource::<InputFocus>().get() == Some(entity)
            {
                world.resource_mut::<InputFocus>().clear();
            }
        });
    }
    state.seen = Some(panel);
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    fields: Query<(Entity, &EditableText), With<Search>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(action) = actions.get(event.entity)
    {
        actions::submit(&owner, &mut state, *action, event.entity, &fields);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    focus: Res<InputFocus>,
    fields: Query<(Entity, &EditableText), With<Search>>,
    overlays: Query<Entity, With<Overlay>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if owner.modal_active() {
        events.clear();
        return;
    }
    for event in events.read() {
        if event.state != bevy::input::ButtonState::Pressed || event.repeat {
            continue;
        }
        let Some(key) = state.key else {
            continue;
        };
        let Some(overlay) = overlays.iter().find(|entity| guard.allows(*entity)) else {
            continue;
        };
        let kind = match event.key_code {
            KeyCode::Escape
                if state.details_tab
                    && state
                        .seen
                        .as_ref()
                        .is_some_and(|p| p.view == MarketView::Browse) =>
            {
                state.details_tab = false;
                state.dirty = true;
                continue;
            }
            KeyCode::Escape => Kind::Close,
            KeyCode::Enter | KeyCode::NumpadEnter
                if focus.get().is_some_and(|id| fields.contains(id)) =>
            {
                Kind::Search
            }
            _ => continue,
        };
        actions::submit(&owner, &mut state, Action { key, kind }, overlay, &fields);
    }
}
