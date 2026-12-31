//! Source-shaped, nonmodal player trade sidebar over the canonical trade owner.
#[cfg(test)]
mod tests;
mod widgets;
use super::{
    super::{owner::HostOwner, ui::Skins},
    TradeDock,
    modal::ModalGuard,
};
use crate::play::feature_0060_player_trade::view::{
    TradeAction, TradePhase, same_presentation, trade_action_enabled, trade_phase,
    trade_picker_available,
};
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::player_trade::{Intent, PlayerTradePanel};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub struct OfferSlot;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Accept,
    Cancel,
    Close,
    Look(bool),
    Inspect(bool, u8),
    Select(oteryn_session::ItemHandle),
    Offer,
    Open(oteryn_session::ItemHandle),
}
impl Kind {
    fn action(self) -> TradeAction {
        match self {
            Self::Accept => TradeAction::Request(Intent::Accept),
            Self::Cancel => TradeAction::Request(Intent::Cancel),
            Self::Inspect(counter, index) => TradeAction::Inspect { counter, index },
            Self::Look(false) => TradeAction::Request(Intent::LookOwn),
            Self::Look(true) => TradeAction::Request(Intent::LookCounter),
            Self::Select(item) => TradeAction::Select(item),
            Self::Offer => TradeAction::Offer,
            Self::Open(item) => TradeAction::Open(item),
            Self::Close => TradeAction::Close,
        }
    }
}
#[derive(Component, Clone, Copy)]
pub struct Action {
    pub generation: u64,
    revision: u64,
    pub kind: Kind,
}
#[derive(Resource, Default)]
pub struct State {
    pub generation: u64,
    pub revision: u64,
    pub snapshot: Option<PlayerTradePanel>,
    pub partner_name: Option<String>,
    pub root: Option<Entity>,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(Update, project);
}
fn visible(panel: &PlayerTradePanel) -> bool {
    let phase = trade_phase(panel);
    let terminal_message = phase == TradePhase::Inactive
        && panel
            .state
            .as_ref()
            .is_some_and(|state| !state.message.is_empty());
    panel.selected && (panel.open || panel.show_requested && (phase.active() || terminal_message))
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    docks: Query<Entity, With<TradeDock>>,
    mut state: ResMut<State>,
) {
    let panel = owner
        .play
        .as_ref()
        .map(|play| play.link.player_trade_panel());
    let generation = owner.generation();
    let partner_name = panel
        .as_ref()
        .filter(|p| visible(p))
        .and_then(|p| oteryn_client_ui::player_trade::picker::active_partner(p).or(p.partner))
        .and_then(|partner| owner.play.as_ref()?.link.trade_partner_name(partner));
    if partner_name == state.partner_name
        && generation == state.generation
        && match (&state.snapshot, &panel) {
            (Some(old), Some(new)) => same_presentation(old, new),
            (None, None) => true,
            _ => false,
        }
    {
        return;
    }
    if let Some(root) = state.root.take() {
        commands.entity(root).despawn();
    }
    state.generation = generation;
    state.partner_name = partner_name;
    state.snapshot = panel;
    let Some(next) = state.revision.checked_add(1) else {
        return;
    };
    state.revision = next;
    let Some(panel) = state.snapshot.as_ref().filter(|panel| visible(panel)) else {
        return;
    };
    let Ok(dock) = docks.single() else {
        state.snapshot = None;
        return;
    };
    let openable = owner
        .play
        .as_ref()
        .map(|play| openable(panel, &play.view))
        .unwrap_or_default();
    state.root = Some(widgets::build(
        &mut commands,
        &skins,
        dock,
        generation,
        next,
        panel,
        widgets::Known {
            partner_name: state.partner_name.as_deref(),
            openable,
        },
    ));
}
/// The items of the picker that can be opened: the backpack, an open container and an item
/// whose appearance is a container. An item without an appearance may be one.
fn openable(
    panel: &PlayerTradePanel,
    view: &crate::play::PlayView,
) -> std::collections::BTreeSet<oteryn_session::ItemHandle> {
    use oteryn_client_ui::{player_trade::picker, world_interaction::menu};
    if !panel.items.can_open || !trade_picker_available(panel) {
        return Default::default();
    }
    let items = &panel.items;
    let backpack = items.inventory.main_backpack.map(|pack| pack.handle);
    let views = items.containers.views.iter();
    let mut openable: std::collections::BTreeSet<_> = views
        .map(|view| view.container_handle)
        .chain(backpack)
        .collect();
    openable.extend(picker::rows(items).iter().filter_map(|(_, item)| {
        (item.appearance_id == 0
            || view.scene().smart_item_action(item.appearance_id) == Some(menu::Action::Open))
        .then_some(item.handle)
    }));
    openable
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    guard: ModalGuard,
    state: Res<State>,
    owner: NonSend<HostOwner>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if action.generation != owner.generation() || action.revision != state.revision {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if action.kind != Kind::Close
        && (owner.input_locked() || play.view.gameplay_input_blocked(&play.link))
    {
        return;
    }
    if let Some(expected) = &state.snapshot {
        let _ = play
            .link
            .player_trade_dispatch_bound(expected, action.kind.action());
    }
}
