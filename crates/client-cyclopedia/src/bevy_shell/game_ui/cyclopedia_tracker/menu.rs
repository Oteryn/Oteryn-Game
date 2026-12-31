//! The clicks of the tracker windows: a row opens its page and its "stop Tracking" menu, the "..."
//! button opens the row order (`Cyclopedia.createTrackerContextMenu`).
use super::{
    super::{cyclopedia_navigation::CharmPage, hud_panes::context_menu},
    *,
};
use crate::bevy_shell::{
    gameplay_dialogs::popup,
    ui::{Control as ToolbarControl, toolbar::open_toolbar},
};
use bevy::{
    picking::{events::PointerClick, pointer::PointerButton},
    ui::{InteractionDisabled, UiGlobalTransform},
};
use oteryn_client_ui::cyclopedia_tracker::Intent;

/// The width of `bestiaryTrackerMenu`.
const SORT_MENU: f32 = 304.;

/// Whether the player may act in a tracker window of this session now.
fn acts(owner: &HostOwner) -> bool {
    owner.phase == Phase::Playing
        && !owner.modal_active()
        && (owner.play.as_ref()).is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
}

/// The left button opens the entry, the right button asks to stop the tracking.
#[allow(clippy::too_many_arguments)] // The menu needs the owner, the fence, its skins and scale.
pub(super) fn click_row(
    mut event: On<PointerClick>,
    rows: Query<&Row>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut charms: Option<ResMut<CharmPage>>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    let Ok(row) = rows.get(event.entity) else {
        return;
    };
    event.propagate(false);
    if !guard.allows(event.entity) || state.generation != Some(owner.generation()) || !acts(&owner)
    {
        return;
    }
    match event.button {
        PointerButton::Primary => {
            if open_entry(&mut owner, row)
                && !row.boss
                && let Some(charms) = &mut charms
            {
                charms.0 = false;
            }
        }
        PointerButton::Secondary => {
            let caption = format!("{} {}", loc("stop Tracking", "przestań śledzić"), row.name);
            let layer = open_menu(
                &mut commands,
                &skins,
                (event.pointer.location().position, scale.as_deref()),
                (owner.generation(), row.boss),
                vec![(
                    popup::Item::entry(caption),
                    Some(Action::Stop(row.key.clone())),
                )],
                None,
            );
            state.menu = Some((layer, row.boss));
        }
        _ => {}
    }
}

/// Turns the Cyclopedia to the page of the creature or the boss.
fn open_entry(owner: &mut HostOwner, row: &Row) -> bool {
    let Some(play) = &owner.play else {
        return false;
    };
    if !row.boss {
        play.link.tracked_creature_open(&row.name);
        return true;
    }
    if !play.link.tracked_boss_open(&row.key) {
        return false;
    }
    if !owner.settings.preferences.panel_visible("bosstiary") {
        let mut preferences = owner.settings.preferences.clone();
        preferences.visible_panels.push("bosstiary".into());
        owner.settings.apply(preferences);
    }
    owner.boss_tab = Default::default();
    owner.boss_slots_due = false;
    true
}

/// The entries of the "..." menu, with the present order marked.
fn sort_items(order: TrackerOrder) -> Vec<(popup::Item, Option<Action>)> {
    let by = |by: TrackerSort, en, pl| {
        (
            popup::Item::check(loc(en, pl), order.by == by),
            Some(Action::Sort(by)),
        )
    };
    let direction = |descending: bool, en, pl| {
        (
            popup::Item::check(loc(en, pl), order.descending == descending),
            Some(Action::Descending(descending)),
        )
    };
    vec![
        by(TrackerSort::Name, "sort by name", "sortuj według nazwy"),
        by(
            TrackerSort::Completion,
            "Short by completion percentage",
            "sortuj według procentu ukończenia",
        ),
        by(
            TrackerSort::Remaining,
            "sort by remaining kills",
            "sortuj według brakujących zabić",
        ),
        (popup::Item::Separator, None),
        direction(false, "sort by ascending", "sortuj rosnąco"),
        direction(true, "sort by descending", "sortuj malejąco"),
    ]
}

/// A menu at the pointer; a click beside it closes it. Returns its layer.
fn open_menu(
    commands: &mut Commands,
    skins: &Skins,
    (at, scale): (Vec2, Option<&UiScale>),
    (generation, boss): (u64, bool),
    rows: Vec<(popup::Item, Option<Action>)>,
    width: Option<f32>,
) -> Entity {
    let look = popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: Some(skins.checked.clone()),
        unchecked: Some(skins.unchecked.clone()),
    };
    let (items, actions): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    let (menu, layer) = context_menu::spawn(commands, &look, at, scale, &items);
    if let Some(width) = width {
        commands
            .entity(menu.root)
            .entry::<Node>()
            .and_modify(move |mut node| node.min_width = px(width));
    }
    commands
        .entity(menu.scrim)
        .observe(move |_: On<PointerClick>, mut commands: Commands| {
            commands.entity(layer).try_despawn();
        });
    for (entry, action) in menu.entries.into_iter().zip(actions.into_iter().flatten()) {
        commands
            .entity(entry)
            .try_insert(Control {
                generation,
                boss,
                action,
            })
            .observe(activate);
    }
    layer
}

#[allow(clippy::too_many_arguments)] // The observer checks the fence and places the menu.
pub(super) fn activate(
    event: On<Activate>,
    controls: Query<(&Control, Has<InteractionDisabled>)>,
    places: Query<(&UiGlobalTransform, &ComputedNode)>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut charms: Option<ResMut<CharmPage>>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    let Ok((control, false)) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || control.generation != owner.generation()
        || owner.modal_active()
    {
        return;
    }
    let boss = control.boss;
    let index = usize::from(boss);
    match &control.action {
        Action::Close => toggle(&mut owner, boss),
        Action::Open => {
            let panel = if boss { "bosstiary" } else { "bestiary" };
            // The toolbar would close a Bosstiary that is already open.
            let shown = boss && owner.settings.preferences.panel_visible(panel);
            if acts(&owner)
                && !shown
                && open_toolbar(&mut owner, ToolbarControl::Panel(panel))
                && !boss
                && let Some(charms) = &mut charms
            {
                charms.0 = false;
            }
        }
        Action::Menu => {
            let Ok((place, node)) = places.get(event.entity) else {
                return;
            };
            let at = place.translation
                * node.inverse_scale_factor
                * scale.as_deref().map_or(1., |scale| scale.0);
            let order = owner.settings.preferences.tracker_orders[index];
            let layer = open_menu(
                &mut commands,
                &skins,
                (at, scale.as_deref()),
                (control.generation, boss),
                sort_items(order),
                Some(SORT_MENU),
            );
            state.menu = Some((layer, boss));
            return;
        }
        Action::Stop(key) => {
            if acts(&owner)
                && let Some(play) = &owner.play
            {
                play.link
                    .cyclopedia_tracker_change(boss, Intent::Remove, key);
            }
        }
        Action::Sort(_) | Action::Descending(_) => {
            let mut preferences = owner.settings.preferences.clone();
            let order = &mut preferences.tracker_orders[index];
            match control.action {
                Action::Sort(by) => order.by = by,
                Action::Descending(descending) => order.descending = descending,
                _ => {}
            }
            if preferences.tracker_orders != owner.settings.preferences.tracker_orders {
                owner.settings.apply(preferences);
            }
        }
    }
    // A choice closes the menu.
    if let Some((layer, _)) = state.menu.take() {
        commands.entity(layer).try_despawn();
    }
}
