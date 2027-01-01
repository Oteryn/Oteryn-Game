//! The market of OTClient's `game_market` over the retained MARKET_V1 owner.
pub mod actions;
mod drafts;
pub mod driver;
pub mod offers;
pub mod purse;
pub mod refresh;
pub mod sections;
pub mod shortcut;
pub mod state;
mod tables;
mod terms;
pub mod widgets;
/// What the window of the Tibia Coins shares with the market.
pub(super) mod look {
    pub(in crate::bevy_shell::game_ui) use super::{
        offers::{fee, signed, widgets::COIN},
        state::MOST_GOLD,
        tables::{CELL, column, text},
        terms::term,
        widgets::{button_node, gap, label, line, separator, spaced},
    };
}
use super::{
    super::{
        owner::{ActivePlay, HostOwner},
        ui::Skins,
    },
    GameModal,
    modal::ModalGuard,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui_widgets::Activate,
};
use oteryn_client_ui::market::{
    Intent, MarketPanel, MarketView,
    details::{Query as MarketQuery, Ware},
};
use oteryn_client_ui_bevy as source;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub generation: u64,
    pub revision: u64,
}
#[derive(Clone, Copy, Component)]
pub struct Action {
    pub key: Key,
    pub kind: Kind,
}
use actions::{Kind, activate};
use drafts::{Draft, DraftRole, Drafts};
use state::State;
#[derive(Component)]
pub struct Overlay;
#[derive(Component)]
pub struct Search;
pub type Editors = Or<(With<Search>, With<offers::Price>)>;

pub fn install(app: &mut App) {
    offers::install(app);
    app.init_resource::<State>()
        .init_resource::<refresh::Refresh>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(
            Update,
            (keyboard, refresh::own, project, driver::drive).chain(),
        )
        .add_systems(
            PostUpdate,
            actions::finish.after(bevy::text::EditableTextSystems),
        );
}
pub fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("market"),
        GlobalZIndex(157),
        sheet::styled(
            "market.overlay",
            Node {
                display: Display::None,
                ..default()
            },
        ),
    ));
}
// The projection reads the retained owner, hierarchy and text-focus owner together.
#[allow(clippy::too_many_arguments)]
pub fn project(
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
    let mut arrived = false;
    let panel = owner.play.as_ref().and_then(|play| {
        play.link.market_request_hand();
        if let Some(present) =
            shortcut.resolve(generation, focus.get(), play.link.market_shortcut_waiting())
            && play.link.market_finish_open_book(present)
        {
            focus.set(overlay, FocusCause::Navigated);
            arrived = true;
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
    let same_scope = state
        .seen
        .as_ref()
        .is_none_or(|seen| seen.scope == panel.scope);
    if !same_session || !same_scope {
        state.bootstrap_catalogue = true;
        state.funds_due = true;
        state.coins_due = true;
    }
    if panel.selected
        && !panel.trade_pending()
        && panel.details.pending.is_none()
        && let Some(play) = &owner.play
        && !play.link.market_shortcut_busy()
    {
        // A newly opened window starts with the whole catalogue and without filters.
        let opened = std::mem::take(&mut state.bootstrap_catalogue);
        if opened && let Some(hand) = panel.hand_filter {
            play.link.market_toggle_hands(hand);
        }
        let restart =
            opened && (panel.details.page > 0 || panel.details.filter != Default::default());
        if !restart || !play.link.market_restart_catalogue() {
            play.link.market_refresh_stock(opened);
        }
        panel = play.link.market_panel();
    }
    let paid = owner
        .play
        .as_ref()
        .is_some_and(|play| purse::follow(play, &mut state));
    let changed = std::mem::take(&mut state.changed) | paid;
    if same_session && state.seen.as_ref() == Some(&panel) && !state.dirty && !changed {
        return;
    }
    let mut rebuild = std::mem::take(&mut state.dirty) || !same_scope;
    let revision = state.key.map_or(0, |key| key.revision.wrapping_add(1));
    if state.key.is_none_or(|key| key.generation != generation) {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        // Another session starts with a blank window.
        *state = State {
            bootstrap_catalogue: state.bootstrap_catalogue,
            funds_due: true,
            purse: state.purse,
            create_amount: 1,
            amounts: [1; 2],
            ..default()
        };
    }
    state.collect(&panel);
    if state.next.is_none() && !matches!(panel.details.pending, Some(MarketQuery::Book { .. })) {
        let definition = panel.book_definition();
        let open = |ware: &Ware| Some(ware.definition) == definition;
        let listed = state.wares.iter().find(|ware| open(ware)).cloned();
        let kept = state.selected.take().filter(open);
        state.selected = listed.or(kept);
        // The server refused the chosen item: its form never goes to the item that stays open.
        if let Some(definition) = definition
            && state
                .form_item
                .replace(definition)
                .is_some_and(|old| old != definition)
        {
            state.start_item();
            state.dirty = false;
        }
    }
    let shown = state.displayed(&panel);
    let next = sections::Look::of(&state, &shown);
    rebuild |= !state
        .sections
        .as_ref()
        .is_some_and(|drawn| drawn.holds(&next));
    let changes = sections::changes(&state, &next, rebuild);
    if changes.is_empty() {
        // The buttons act on what the server said last.
        state.seen = Some(panel);
        state.shown = Some(shown);
        return;
    }
    let kept = previous
        .iter()
        .filter(|(_, draft)| same_session && changes.contains(&draft.part))
        .collect();
    let opened = state.root.is_none();
    let search = sections::draw(
        &mut commands,
        &skin,
        overlay,
        &mut state,
        (&shown, next),
        rebuild.then_some(Key {
            generation,
            revision,
        }),
        (changes.as_slice(), kept),
    );
    if let Some(search) = search.filter(|_| opened && !arrived) {
        focus.set(search, FocusCause::Navigated);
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
    state.shown = Some(shown);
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
    if owner.input_locked() {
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
