//! The menu of the Task Board's Weekly delivery rows: the item's page and its market book.
use super::{HostOwner, ModalGuard, State, Tab, TaskBoardPanel};
use crate::bevy_shell::{
    game_ui::{market::shortcut::Navigation, row_menu},
    ui::{Skins, window_layout::ContentMenu},
};
use bevy::{
    input_focus::InputFocus,
    picking::{events::PointerClick, pointer::PointerButton},
    prelude::*,
    ui_widgets::Activate,
};

#[derive(Component)]
struct DeliveryMarket {
    generation: u64,
    revision: u64,
    definition: u32,
}

pub fn attach(
    commands: &mut Commands,
    entity: Entity,
    state: &State,
    definition: Option<u32>,
    panel: &TaskBoardPanel,
) {
    if definition.is_some() {
        // The right click belongs to the row also while its menu cannot open.
        commands.entity(entity).try_insert(ContentMenu);
    }
    if let Some(definition) = definition
        && panel.selected
        && !panel.pending
    {
        commands
            .entity(entity)
            .try_insert((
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
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.input_locked()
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
    let (generation, definition, entity) = (row.generation, row.definition, event.entity);
    let entries = row_menu::open(
        &mut commands,
        &skins,
        scale.as_deref(),
        event.pointer.location().position,
        generation,
        &[tr!("Cyclopedia"), tr!("Show in Market")],
    );
    let [page, book] = entries.as_slice() else {
        return;
    };
    commands
        .entity(*page)
        .observe(move |_: On<Activate>, owner: NonSend<HostOwner>| {
            if owner.generation() == generation
                && let Some(play) = &owner.play
            {
                play.link.item_catalogue_show(definition);
            }
        });
    commands.entity(*book).observe(
        move |_: On<Activate>,
              owner: NonSend<HostOwner>,
              focus: Option<Res<InputFocus>>,
              mut navigation: Navigation| {
            if owner.generation() == generation
                && let Some(play) = &owner.play
                && play.link.task_board_panel().open
                && play.link.market_open_book(definition)
            {
                let focus = focus.and_then(|focus| focus.get());
                navigation.requested(generation, entity, focus);
            }
        },
    );
}
