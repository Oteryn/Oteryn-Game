//! The popup menus of the trackers: the "..." button orders the rows, as
//! `createTrackerContextMenu`, and the right button on a row, as `onTrackerClick`, stops tracking.
use super::{super::hud_panes::context_menu, *};
use crate::bevy_shell::gameplay_dialogs::popup::Item;
use bevy::{
    picking::{events::PointerClick, pointer::PointerButton},
    ui::UiGlobalTransform,
};

/// A row, with the control that stops tracking its creature.
#[derive(Component)]
pub(super) struct Tracked(pub(super) Control);

pub(super) fn of_window(
    event: On<Activate>,
    buttons: Query<(&Control, &ComputedNode, &UiGlobalTransform)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    let Ok((control, node, place)) = buttons.get(event.entity) else {
        return;
    };
    let boss = control.boss;
    let Some(window) = &state.shown[usize::from(boss)] else {
        return;
    };
    if !guard.allows(event.entity)
        || control.generation != owner.generation()
        || owner.modal_active()
    {
        return;
    }
    let view = &window.view;
    let entry = |action| {
        Some(Control {
            generation: control.generation,
            boss,
            action,
        })
    };
    let order = |sort, en, pl| {
        (
            Item::check(loc(en, pl), view.sort == sort),
            entry(Action::Sort(sort)),
        )
    };
    let direction = |descending: bool, en, pl| {
        (
            Item::check(loc(en, pl), view.reversed == descending),
            entry(Action::Direction(descending)),
        )
    };
    let mut rows = vec![
        order(TrackerSort::Name, "sort by name", "sortuj według nazwy"),
        order(
            TrackerSort::Completion,
            "sort by completion percentage",
            "sortuj według postępu",
        ),
        order(
            TrackerSort::Remaining,
            "sort by remaining kills",
            "sortuj według pozostałych zabić",
        ),
        (Item::Separator, None),
        direction(false, "sort by ascending", "sortuj rosnąco"),
        direction(true, "sort by descending", "sortuj malejąco"),
        (Item::Separator, None),
        (
            Item::check(
                loc("Hide completed", "Ukryj ukończone"),
                view.hide_completed,
            ),
            entry(Action::HideCompleted(!view.hide_completed)),
        ),
        (
            Item::entry(loc("Refresh", "Odśwież")),
            entry(Action::Refresh).filter(|_| !view.busy),
        ),
    ];
    if !boss {
        rows.push((
            Item::check(
                loc("Creature key", "Identyfikator stworzenia"),
                window.editing,
            ),
            entry(Action::KeyEditor),
        ));
    }
    let scale = scale.as_deref();
    let place = (context_menu::below(node, place, scale), scale);
    context_menu::open_with(&mut commands, &skins, place, rows, choose);
}

pub(super) fn of_row(
    mut event: On<PointerClick>,
    rows: Query<&Tracked>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.modal_active()
    {
        return;
    }
    let Ok(Tracked(stop)) = rows.get(event.entity) else {
        return;
    };
    let Action::Stop(key) = &stop.action else {
        return;
    };
    let Some(window) = &state.shown[usize::from(stop.boss)] else {
        return;
    };
    event.propagate(false);
    let rows = vec![(
        Item::entry(format!(
            "{} {}",
            loc("stop Tracking", "przestań śledzić"),
            creature_name(key)
        )),
        Some(stop.clone()).filter(|_| !window.view.busy),
    )];
    let place = (event.pointer.location().position, scale.as_deref());
    context_menu::open_with(&mut commands, &skins, place, rows, choose);
}

fn choose(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if control.generation == owner.generation() && !owner.modal_active() {
        state.request = Some(Request {
            boss: control.boss,
            action: control.action.clone(),
            from_menu: true,
        });
    }
}
