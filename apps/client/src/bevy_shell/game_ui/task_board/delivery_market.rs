//! Market shortcuts on the Task Board's Weekly delivery rows.
use super::{HostOwner, ModalGuard, State, Tab, TaskBoardPanel};
use crate::bevy_shell::game_ui::market::shortcut::Navigation;
use bevy::{
    input_focus::InputFocus,
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::*,
};

#[derive(Component)]
struct DeliveryMarket {
    generation: u64,
    revision: u64,
    definition: u32,
}

pub(super) fn attach(
    commands: &mut Commands,
    entity: Entity,
    state: &State,
    definition: Option<u32>,
    panel: &TaskBoardPanel,
) {
    if let Some(definition) = definition
        && panel.selected
        && !panel.pending
    {
        commands
            .entity(entity)
            .insert((
                DeliveryMarket {
                    generation: state.generation,
                    revision: state.revision,
                    definition,
                },
                Pickable::default(),
            ))
            .observe(delivery_market);
    }
}

fn delivery_market(
    event: On<PointerClick>,
    rows: Query<&DeliveryMarket>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
    focus: Option<Res<InputFocus>>,
    mut navigation: Navigation,
) {
    if event.button != PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.modal_active()
        || state.tab != Tab::Weekly
    {
        return;
    }
    let Ok(row) = rows.get(event.entity) else {
        return;
    };
    if row.generation != owner.generation() || row.revision != state.revision {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.task_board_panel();
    if panel.open && state.seen.as_ref() == Some(&panel) {
        let market = play.link.market_panel();
        if play.link.market_open_book(row.definition) {
            navigation.requested(
                owner.generation(),
                event.entity,
                focus.and_then(|focus| focus.get()),
                &market,
            );
        }
    }
}
