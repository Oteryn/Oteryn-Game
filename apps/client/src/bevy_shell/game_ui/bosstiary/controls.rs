//! Tabs, filters, searches and lists of the boss window.
use super::*;

/// The lists of the two slots; the third list belongs to the Encounter page.
pub(super) const SLOT_LISTS: usize = 2;

/// The search of the Bosstiary page.
#[derive(Component)]
pub(super) struct BossSearch;
/// One of the three boss lists and the search below it.
#[derive(Component)]
pub(super) struct BossList(pub usize);
#[derive(Component)]
pub(super) struct BossFind(pub usize);
/// A check box of the Bosstiary page.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    Type(usize),
    Stage(usize),
}

pub(super) fn close(
    event: On<Activate>,
    targets: Query<&Close>,
    mut owner: NonSendMut<HostOwner>,
    guard: WindowAccess,
) {
    if guard.allows(event.entity)
        && targets
            .get(event.entity)
            .is_ok_and(|c| c.0 == owner.generation())
        && owner.phase == Phase::Playing
        && owner.settings.preferences.panel_visible("bosstiary")
    {
        use crate::bevy_shell::ui::{Control, toolbar::open_toolbar};
        open_toolbar(&mut owner, Control::Panel("bosstiary"));
    }
}

pub(in crate::bevy_shell::game_ui) fn bind_tab(
    commands: &mut Commands,
    id: Entity,
    generation: u64,
    section: BossTab,
) {
    commands
        .entity(id)
        .try_insert(TabButton(generation, section))
        .observe(change_tab);
}

fn change_tab(
    event: On<Activate>,
    buttons: Query<&TabButton>,
    guard: WindowAccess,
    mut owner: NonSendMut<HostOwner>,
) {
    if let Ok(button) = buttons.get(event.entity)
        && guard.allows(event.entity)
        && owner.generation() == button.0
        && owner.phase == Phase::Playing
        && !owner.modal_active()
        && owner.settings.preferences.panel_visible("bosstiary")
        && owner.boss_tab != button.1
    {
        owner.boss_tab = button.1;
        owner.boss_slots_due = button.1 == BossTab::Slots
            && owner
                .play
                .as_ref()
                .is_some_and(|p| p.link.boss_encounter_panel().slots.is_none());
        owner.poll_boss_slots();
    }
}

/// `changeBosstiaryFilter`.
pub(super) fn filtered(
    event: On<ValueChange<bool>>,
    filters: Query<&Filter>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && let Ok(filter) = filters.get(event.source)
    {
        let view = &mut state.view;
        view.follow = None;
        match *filter {
            Filter::Type(index) => view.types[index] = event.value,
            Filter::Stage(index) => view.stages[index] = event.value,
        }
    }
}

pub(super) fn searched_bosses(event: On<ValueChange<String>>, mut state: ResMut<State>) {
    state.view.follow = None;
    state.view.search.clone_from(&event.value);
}

/// `SelectBossSearchText`: typing takes the pick back.
pub(super) fn found_bosses(
    event: On<ValueChange<String>>,
    finds: Query<&BossFind>,
    mut state: ResMut<State>,
) {
    if let Ok(find) = finds.get(event.source) {
        state.view.finds[find.0].clone_from(&event.value);
        if let Some(pick) = state.view.picks.get_mut(find.0) {
            *pick = None;
        }
    }
}

pub(super) fn picked_boss(
    event: On<ValueChange<usize>>,
    lists: Query<&BossList>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.source) || state.generation != owner.generation() {
        return;
    }
    let Ok(list) = lists.get(event.source) else {
        return;
    };
    let Some(boss) = (state.rows[list.0].0.get(event.value)).map(|row| row.key.clone()) else {
        return;
    };
    if let Some(pick) = state.view.picks.get_mut(list.0) {
        *pick = Some(boss);
    } else if let Some(play) = actions::playing(&owner) {
        order(play, &mut state, actions::Order::Pick(boss));
    }
}

/// Bosstiary is an ordinary sidebar window. Its controls can sit above an
/// existing dialog without turning the window itself into a gameplay fence.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct WindowAccess<'w, 's> {
    guard: ModalGuard<'w, 's>,
    windows: Query<'w, 's, &'static GlobalZIndex, With<Shell>>,
    parents: Query<'w, 's, &'static ChildOf>,
    modals: Query<'w, 's, (Entity, &'static GlobalZIndex), With<super::super::GameModal>>,
    nodes: Query<'w, 's, (&'static Node, Option<&'static Visibility>)>,
}

impl WindowAccess<'_, '_> {
    pub fn allows(&self, entity: Entity) -> bool {
        if self.guard.allows(entity) {
            return true;
        }
        for ancestor in std::iter::once(entity).chain(self.parents.iter_ancestors(entity)) {
            if self.nodes.get(ancestor).is_ok_and(|(node, visibility)| {
                node.display == Display::None || visibility == Some(&Visibility::Hidden)
            }) {
                return false;
            }
            if let Ok(window) = self.windows.get(ancestor) {
                return self
                    .modals
                    .iter()
                    .any(|(modal, depth)| depth.0 < window.0 && self.guard.allows(modal));
            }
        }
        false
    }
}
