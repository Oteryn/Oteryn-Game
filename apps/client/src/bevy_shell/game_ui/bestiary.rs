//! Bestiary catalogue and discovery details over the capability-67 owner.
#[cfg(test)]
mod tests;
mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    modal::ModalGuard,
};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::{
    charm_progression::{Intent, Panel},
    quick_loot,
};

#[derive(Component)]
struct CreatureSearch;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct Control {
    generation: u64,
    serial: u64,
    kind: Kind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    EndSearch,
    Search(bool),
    Catalogue(usize),
    Select(u16),
    LootFilter {
        row: usize,
        mode: quick_loot::QuickLootFilterMode,
        remove: bool,
    },
    Progress,
    TrackKills,
    /// Choose the charm (by its 1-based index) the charm actions apply to.
    Charm(u32),
    /// Unlock, assign to the selected creature, remove, or reset all charms.
    CharmAction(Intent),
    /// Pay the shown gold fee and send the pending Remove or ResetAll.
    Confirm(Intent),
    /// Drop the pending Remove or ResetAll without sending it.
    Cancel,
    Close,
}
/// A Remove or ResetAll awaiting the player's confirmation, with the fee shown for it
/// (`None` while the character level is not yet reported).
type Pending = (Intent, Option<u64>);
#[derive(Resource, Default)]
struct State {
    generation: u64,
    serial: u64,
    snapshot: Option<Panel>,
    tracking: Option<Tracking>,
    loot_snapshot: Option<quick_loot::Panel>,
    root: Option<Entity>,
    load_progress: bool,
    load_catalogue: bool,
    /// Every charm catalogue page is still to be loaded for this opening.
    load_charms: bool,
    /// The `after` cursor of the last charm catalogue page requested for this opening.
    charm_cursor: Option<u16>,
    confirm: Option<Pending>,
    shown: Option<Pending>,
    /// Standalone bestiary hosts without Cyclopedia navigation show both sections.
    charm_page: Option<bool>,
    search_draft: Option<String>,
}
/// The gold the server charges for a Remove or ResetAll: removal is the level times 100 gold
/// (75 with the Charm Expansion, `charm_state::removal_fee_gold`); a reset is 100,000 gold plus
/// 11,000 per level above 100, a quarter less with the Expansion (`charm::reset_all_fee`).
/// The reply reports the Expansion as no assignment slot limit.
fn fee(intent: Intent, level: u32, expansion: bool) -> Option<u64> {
    let level = u64::from(level);
    match intent {
        Intent::Remove => level.checked_mul(if expansion { 75 } else { 100 }),
        Intent::ResetAll => {
            let fee = level
                .saturating_sub(100)
                .checked_mul(11_000)?
                .checked_add(100_000)?;
            if expansion {
                fee.checked_mul(75).map(|n| n / 100)
            } else {
                Some(fee)
            }
        }
        Intent::Query | Intent::Unlock | Intent::Assign => None,
    }
}
fn current_fee(
    play: &super::super::owner::ActivePlay,
    panel: &Panel,
    intent: Intent,
) -> Option<u64> {
    let reply = panel.reply.as_ref()?;
    if intent == Intent::ResetAll
        && reply
            .totals
            .as_ref()
            .is_some_and(|totals| totals.first_reset_free)
    {
        return Some(0);
    }
    let expansion = reply.charms.assignment_slot_limit.is_none();
    let level = play.link.skill_progress_panel().complete?.level;
    fee(intent, level, expansion)
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct Tracking {
    checked: bool,
    busy: bool,
}

fn tracking_key(panel: &Panel) -> Option<&str> {
    let detail = panel.catalogue.detail_card.as_ref()?;
    let selected = panel.catalogue.selected_card(&panel.fields[1])?;
    if selected.race != detail.race
        || !panel.reply.as_ref()?.bestiary.iter().any(|progress| {
            progress.race.get() == u32::from(detail.race)
                && progress.kill_count > 0
                && !progress.is_complete()
        })
    {
        return None;
    }
    detail.tracker_key.as_deref()
}

fn tracking(play: &super::super::owner::ActivePlay, panel: &Panel) -> Option<Tracking> {
    let key = tracking_key(panel)?;
    let tracker = play.link.cyclopedia_tracker_panel();
    let snapshot = tracker.bestiary_snapshot.as_ref()?;
    tracker.selected.then(|| Tracking {
        checked: snapshot
            .entries
            .iter()
            .any(|entry| entry.creature_key == key),
        busy: tracker.tracker_busy(false),
    })
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project).chain());
}
#[allow(clippy::too_many_arguments)] // Projection owns the retained page, its search editor and input focus together.
fn project(
    mut commands: Commands,
    page: Option<Res<super::cyclopedia_navigation::CharmPage>>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
    editors: Query<(Entity, &bevy::text::EditableText), With<CreatureSearch>>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.charm_progression_panel())
        .filter(|panel| panel.open);
    let changed_session = state.generation != owner.generation();
    if changed_session || panel.is_none() {
        if let Some(root) = state.root.take() {
            clear_focus(&mut focus, root, &parents);
            commands.entity(root).despawn();
        }
        state.snapshot = None;
        state.tracking = None;
        state.loot_snapshot = None;
        state.load_progress = false;
        state.load_catalogue = false;
        state.load_charms = false;
        state.charm_cursor = None;
        state.confirm = None;
        state.shown = None;
        state.search_draft = None;
        state.charm_page = None;
        state.generation = owner.generation();
    }
    let Some(mut panel) = panel else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if state.root.is_none() && state.snapshot.is_none() {
        state.load_progress = true;
        state.load_catalogue = true;
        state.load_charms = true;
        state.charm_cursor = None;
    }
    // A busy owner delays the progress query; it is not dropped.
    if state.load_progress && panel.selected && !panel.pending {
        play.link.charm_progression_request(Intent::Query);
        state.load_progress = false;
        panel = play.link.charm_progression_panel();
    }
    if state.load_catalogue && panel.selected && !panel.pending {
        play.link.bestiary_catalogue_request(0);
        state.load_catalogue = false;
        panel = play.link.charm_progression_panel();
    }
    // Charm names and effect descriptions: every catalogue page, one at a time, after the
    // creature catalogue. A page the server refuses leaves the cursor unchanged and stops.
    if state.load_charms && !state.load_catalogue && panel.selected && !panel.pending {
        let browser = &panel.charm_browser;
        let request = match state.charm_cursor {
            None => Some((false, 0)),
            Some(last) => browser
                .next
                .filter(|next| browser.loaded && *next != last)
                .map(|next| (true, next)),
        };
        if let Some((next, after)) = request {
            play.link.charm_catalogue_request(next);
            state.charm_cursor = Some(after);
            panel = play.link.charm_progression_panel();
        } else {
            state.load_charms = false;
        }
    }
    if panel
        .catalogue
        .search
        .as_ref()
        .is_some_and(|search| search.next.is_some() && search.refusals < 2)
        && !panel.pending
    {
        play.link.bestiary_catalogue_request(10);
        panel = play.link.charm_progression_panel();
    }
    let capture_feedback = panel.capture_feedback;
    if let Some(previous) = &state.snapshot {
        // Capture feedback updates the window without changing the confirmed charm action.
        panel.capture_feedback = previous.capture_feedback;
    }
    let action_changed = state.snapshot.as_ref() != Some(&panel);
    panel.capture_feedback = capture_feedback;
    let charm_page = page.as_ref().map(|value| value.0);
    let page_changed = state.charm_page != charm_page;
    if action_changed || page_changed {
        state.confirm = None;
    } else if let Some((intent, shown)) = state.confirm {
        let fee = current_fee(play, &panel, intent);
        if fee != shown {
            state.confirm = Some((intent, fee));
        }
    }
    let loot = (!panel.catalogue.drops.is_empty()).then(|| play.link.discovery_panel().loot);
    let tracking = tracking(play, &panel);
    if state.snapshot.as_ref() == Some(&panel)
        && state.loot_snapshot == loot
        && state.shown == state.confirm
        && !page_changed
        && state.tracking == tracking
    {
        return;
    }
    // An unsubmitted search and its focus outlive the rebuild.
    let searched = (state.snapshot.as_ref())
        .and_then(|previous| previous.catalogue.search.as_ref())
        .map_or("", |search| search.name.as_str());
    let editor = state.root.and_then(|_| editors.single().ok());
    let focused = editor.is_some_and(|(entity, _)| focus.get() == Some(entity));
    if let Some((_, editor)) = editor {
        state.search_draft = Some(editor.value().to_string())
            .filter(|value| value.trim().to_lowercase() != searched);
    }
    if let Some(root) = state.root.take() {
        clear_focus(&mut focus, root, &parents);
        commands.entity(root).despawn();
    }
    state.serial = state.serial.saturating_add(1);
    let control = Control {
        generation: state.generation,
        serial: state.serial,
        kind: Kind::Close,
    };
    let (root, editor) = widgets::build(
        &mut commands,
        &skins,
        control,
        (&panel, state.search_draft.as_deref(), charm_page),
        loot.as_ref(),
        state.confirm,
        tracking,
    );
    if focused && let Some(editor) = editor {
        focus.set(editor, bevy::input_focus::FocusCause::Navigated);
    }
    state.charm_page = charm_page;
    state.root = Some(root);
    state.tracking = tracking;
    state.snapshot = Some(panel);
    state.loot_snapshot = loot;
    state.shown = state.confirm;
}
fn perform(owner: &HostOwner, state: &mut State, control: Control, search: Option<String>) {
    if owner.phase != Phase::Playing
        || owner.modal_active()
        || owner.generation() != control.generation
        || state.serial != control.serial
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.charm_progression_panel();
    if !panel.open || state.snapshot.as_ref() != Some(&panel) {
        return;
    }
    if control.kind == Kind::Close {
        play.link.bestiary_close();
        return;
    }
    if panel.pending || !panel.selected || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    match control.kind {
        Kind::Search(targets) => {
            if let Some(value) = search {
                play.link.bestiary_search(&value, targets);
            }
        }
        Kind::EndSearch => play.link.bestiary_catalogue_request(11),
        Kind::Catalogue(action) => play.link.bestiary_catalogue_request(action),
        Kind::TrackKills => {
            if let (Some(key), Some(tracking)) = (tracking_key(&panel), tracking(play, &panel))
                && state.tracking == Some(tracking)
                && !tracking.busy
            {
                use oteryn_client_ui::cyclopedia_tracker::Intent;
                let intent = if tracking.checked {
                    Intent::Remove
                } else {
                    Intent::Add
                };
                play.link.cyclopedia_tracker_change(false, intent, key);
            }
        }
        Kind::Progress => play.link.charm_progression_request(Intent::Query),
        Kind::Select(race)
            if panel
                .catalogue
                .visible_cards()
                .iter()
                .any(|card| card.race == race) =>
        {
            play.link.charm_progression_edit(1, race.to_string());
            play.link.bestiary_catalogue_request(2);
        }
        Kind::LootFilter { row, mode, remove } => {
            let Some(definition) = panel
                .catalogue
                .drops
                .get(row)
                .and_then(|drop| drop.definition)
                .map(std::num::NonZeroU32::get)
            else {
                return;
            };
            let loot = play.link.discovery_panel().loot;
            if loot_contains(&loot, mode, definition) == remove {
                let action = if remove {
                    quick_loot::Action::Remove { mode, definition }
                } else {
                    quick_loot::Action::Add { mode, definition }
                };
                play.link.quick_loot_action(action);
            }
        }
        Kind::Charm(charm)
            if panel.reply.as_ref().is_some_and(|reply| {
                reply.charms.charms.iter().any(|c| c.charm.get() == charm)
            }) =>
        {
            if panel
                .catalogue
                .search
                .as_ref()
                .is_some_and(|s| s.eligible.is_some())
            {
                play.link.bestiary_catalogue_request(11);
            }
            play.link.charm_progression_edit(0, charm.to_string());
        }
        Kind::CharmAction(intent @ (Intent::Remove | Intent::ResetAll)) => {
            let fee = current_fee(play, &panel, intent);
            if fee.is_none() {
                // The fee follows the character level; ask for it and show it once reported.
                play.link.skill_progress_request();
            }
            state.confirm = Some((intent, fee));
        }
        Kind::CharmAction(intent @ (Intent::Unlock | Intent::Assign)) => {
            state.confirm = Some((intent, None));
        }
        Kind::Confirm(intent)
            if state.shown == state.confirm
                && state.confirm.is_some_and(|(pending, shown)| {
                    pending == intent
                        && (shown.is_some() || matches!(intent, Intent::Unlock | Intent::Assign))
                        && shown == current_fee(play, &panel, intent)
                }) =>
        {
            state.confirm = None;
            play.link.charm_progression_request(intent);
        }
        Kind::Cancel => state.confirm = None,
        Kind::Select(_)
        | Kind::Charm(_)
        | Kind::CharmAction(Intent::Query)
        | Kind::Confirm(_)
        | Kind::Close => {}
    }
}
fn loot_contains(
    loot: &quick_loot::Panel,
    mode: quick_loot::QuickLootFilterMode,
    definition: u32,
) -> bool {
    match mode {
        quick_loot::QuickLootFilterMode::Skip => loot.skipped.contains(&definition),
        quick_loot::QuickLootFilterMode::Accept => loot.accepted.contains(&definition),
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    search: Query<&bevy::text::EditableText, With<CreatureSearch>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(
            &owner,
            &mut state,
            *control,
            search.single().ok().map(|field| field.value().to_string()),
        );
    }
}
fn toggle_tracking(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.source)
        && let Ok(control) = controls.get(event.source)
    {
        perform(&owner, &mut state, *control, None);
    }
}

fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    focus: Res<InputFocus>,
    editors: Query<&bevy::text::EditableText, With<CreatureSearch>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    for event in events.read() {
        if matches!(event.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
            && state.root.is_some_and(|root| guard.allows(root))
            && let Some(field) = focus.get().and_then(|id| editors.get(id).ok())
            && let query = field.value().to_string()
            && !query.trim().is_empty()
        {
            let control = Control {
                generation: state.generation,
                serial: state.serial,
                kind: Kind::Search(false),
            };
            perform(&owner, &mut state, control, Some(query));
            break;
        }
        if event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
            && state.root.is_some_and(|root| guard.allows(root))
        {
            let control = Control {
                generation: state.generation,
                serial: state.serial,
                kind: Kind::Close,
            };
            perform(&owner, &mut state, control, None);
        }
    }
}

fn clear_focus(focus: &mut InputFocus, root: Entity, parents: &Query<&ChildOf>) {
    let mut current = focus.get();
    while let Some(entity) = current {
        if entity == root {
            focus.clear();
            return;
        }
        current = parents.get(entity).ok().map(ChildOf::parent);
    }
}

#[cfg(test)]
#[path = "bestiary/gap_tests.rs"]
mod gap_tests;
