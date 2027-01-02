//! What the boss window's buttons do, and the order of its requests.
use super::*;

/// A change the player asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Request(Intent),
    /// This hazard level.
    Hazard(u8),
    /// A way into or out of the room of the boss that was chosen at the click.
    Room {
        intent: Intent,
        boss: String,
    },
    /// The boss of the Encounter page.
    Pick(String),
    Equip {
        slot: usize,
        boss: String,
    },
    Remove(Removal),
}
impl Order {
    /// Two presses of these mean two steps; a second press of another button repeats the first.
    fn steps(&self) -> bool {
        matches!(
            self,
            Self::Request(Intent::HazardLower | Intent::HazardRaise)
        )
    }
    /// Whether the later of the two decides alone: the chosen boss, one slot or the room.
    fn settles(&self, other: &Self) -> bool {
        let slot = |order: &Self| match order {
            Self::Equip { slot, .. } => Some(*slot),
            Self::Remove(removal) => Some(removal.slot),
            _ => None,
        };
        match (self, other) {
            (Self::Request(own), Self::Request(other)) => own == other,
            // A step between two choices makes the second one a new order.
            (
                Self::Hazard(_) | Self::Request(Intent::HazardLower | Intent::HazardRaise),
                Self::Hazard(_),
            ) => true,
            (Self::Room { .. }, Self::Room { .. }) | (Self::Pick(_), Self::Pick(_)) => true,
            _ => slot(self).is_some_and(|own| slot(other) == Some(own)),
        }
    }
}
/// The removal the player is asked about; another boss or price withdraws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    slot: usize,
    boss: String,
    fee: u64,
}
impl Removal {
    fn new(panel: &BossEncounterPanel, slot: usize) -> Option<Self> {
        let slots = panel.slots.as_ref()?;
        let boss = slots.bosses.get(slot).filter(|boss| !boss.is_empty())?;
        Some(Self {
            slot,
            boss: boss.clone(),
            fee: slots.remove_fee,
        })
    }
    fn holds(&self, panel: &BossEncounterPanel) -> bool {
        Self::new(panel, self.slot).as_ref() == Some(self)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Waiting {
    order: Order,
    /// The slots were read again for an order that came during their cooldown.
    refreshed: bool,
}

pub(super) fn playing(owner: &HostOwner) -> Option<&ActivePlay> {
    (owner.play.as_ref()).filter(|_| {
        owner.phase == Phase::Playing
            && !owner.input_locked()
            && owner.settings.preferences.panel_visible("bosstiary")
    })
}

/// The orders the player can give ahead of the replies.
const ORDERS: usize = 8;

/// Sends the order now, or keeps it until the requests before it are answered. A press that
/// repeats an order on its way is dropped, unless the player chose something else in between.
pub(super) fn order(play: &ActivePlay, state: &mut State, order: Order) {
    let panel = play.link.boss_encounter_panel();
    let newest = (state.waiting.iter().rev().map(|waiting| &waiting.order))
        .chain(state.sent.iter().filter(|_| panel.pending))
        .find(|earlier| earlier.settles(&order));
    let repeated = !order.steps() && newest == Some(&order);
    if repeated || state.waiting.len() >= ORDERS {
        return;
    }
    state.waiting.push_back(Waiting {
        order,
        refreshed: false,
    });
    if state.waiting.len() == 1 {
        send_next(play, state);
    }
}

/// The boss the player picked last, while that pick still waits.
pub(super) fn picked(state: &State) -> Option<String> {
    state.waiting.iter().rev().find_map(|waiting| {
        if let Order::Pick(boss) = &waiting.order {
            Some(boss.clone())
        } else {
            None
        }
    })
}

/// Whether the slots are being read or are about to be.
pub(super) fn reading_slots(owner: &HostOwner, state: &State, panel: &BossEncounterPanel) -> bool {
    owner.boss_slots_due
        || asking_slots(panel)
        || (state.waiting.iter())
            .any(|waiting| waiting.order == Order::Request(Intent::SlotsDetailed))
}

fn asking_slots(panel: &BossEncounterPanel) -> bool {
    use oteryn_client_runtime::boss_encounter::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS;
    panel.pending && panel.pending_kind == COMMAND_TYPE_BOSSTIARY_SLOTS
}

/// The room buttons act on the boss the player sees or has just picked, not on a later one.
fn room(play: &ActivePlay, state: &mut State, intent: Intent) {
    let panel = play.link.boss_encounter_panel();
    let boss = picked(state).unwrap_or_else(|| panel.fields[0].clone());
    if !boss.is_empty() || !panel.pending {
        order(play, state, Order::Room { intent, boss });
    }
}

/// Sends the first order that waits, if nothing is in the way.
fn send_next(play: &ActivePlay, state: &mut State) {
    if let Some(waiting) = state.waiting.pop_front() {
        let sent = waiting.order.clone();
        match send(play, waiting) {
            Some(waiting) => state.waiting.push_front(waiting),
            None => state.sent = Some(sent),
        }
    }
}

/// Returns the order when it still has to wait.
fn send(play: &ActivePlay, mut waiting: Waiting) -> Option<Waiting> {
    let link = &play.link;
    let panel = link.boss_encounter_panel();
    if panel.pending {
        return Some(waiting);
    }
    let cooling = (panel.slots.as_ref())
        .and_then(|slots| Some((slots.details.as_ref()?.now, slots.ready_at_ms)))
        .is_some_and(|(now, ready)| now < ready);
    if matches!(waiting.order, Order::Equip { .. } | Order::Remove(_))
        && cooling
        && !waiting.refreshed
    {
        // The reply before told an older time; ask whether the slots are ready by now.
        waiting.refreshed = true;
        link.boss_encounter_request(Intent::SlotsDetailed);
        return Some(waiting);
    }
    match waiting.order {
        Order::Request(intent) => link.boss_encounter_request(intent),
        Order::Hazard(level) => {
            link.boss_encounter_edit(2, level.to_string());
            link.boss_encounter_request(Intent::HazardSelect);
        }
        Order::Room { intent, boss } => {
            if panel.fields[0] != boss {
                link.boss_encounter_edit(0, boss);
            }
            link.boss_encounter_request(intent);
        }
        Order::Pick(boss) => link.boss_encounter_edit(0, boss),
        Order::Equip { slot, boss } => {
            link.boss_encounter_edit(1, (slot + 1).to_string());
            link.boss_encounter_edit(0, boss);
            link.boss_encounter_request(Intent::SlotEquipSelected);
        }
        Order::Remove(removal) => {
            if removal.holds(&panel) {
                link.boss_encounter_edit(1, (removal.slot + 1).to_string());
                link.boss_encounter_request(Intent::SlotRemoveSelected);
            }
        }
    }
    None
}

/// The window's own reads: its list after a restart, the slots when their page opens, and the
/// rest of the list, which the server sends in parts.
pub fn advance(play: &ActivePlay, state: &mut State, owner: &HostOwner, slots_open: bool) {
    let link = &play.link;
    let panel = link.boss_encounter_panel();
    if !panel.selected {
        return;
    }
    if !panel.pending {
        state.sent = None;
    }
    recover(play, state, &panel, owner);
    // A window restored as visible was never opened, so it asks for its catalogue itself, once.
    // Another read in flight drops the request, so ask after its reply.
    if state.asked != Some(state.generation) && (panel.catalogue.is_some() || !panel.pending) {
        state.asked = Some(state.generation);
        if panel.catalogue.is_none() {
            link.boss_encounter_request(Intent::Catalogue);
        }
    }
    // A first visit without any answer is asked for by the tab itself (`boss_slots_due`), and
    // the toolbar button has asked before the window opens.
    if slots_open
        && !owner.boss_slots_due
        && !asking_slots(&panel)
        && panel.slots.is_some()
        && state.waiting.is_empty()
    {
        state.waiting.push_back(Waiting {
            order: Order::Request(Intent::SlotsDetailed),
            refreshed: false,
        });
    }
    if !state.waiting.is_empty() {
        send_next(play, state);
        return;
    }
    if owner.boss_slots_due {
        return;
    }
    let panel = link.boss_encounter_panel();
    let next = panel.catalogue.as_ref().and_then(|page| page.next);
    if !panel.pending && next.is_some() && state.asked_next != next {
        state.asked_next = next;
        link.boss_encounter_request(Intent::CatalogueNext);
    }
}

/// A boss room takes the lists away, and a new activity starts with an empty panel. The open
/// window then reads them again and keeps its boss. A refused read is not repeated.
fn recover(play: &ActivePlay, state: &mut State, panel: &BossEncounterPanel, owner: &HostOwner) {
    let lost = panel.catalogue.is_none()
        && !panel.pending
        && state.asked == Some(state.generation)
        && (state.loaded || panel.feedback.is_none());
    if lost {
        state.waiting.clear();
        state.asked = None;
        state.asked_next = None;
        if panel.fields[0].is_empty()
            && panel.tracker_target.is_none()
            && let Some(boss) = state.chosen.take()
        {
            play.link.boss_encounter_edit(0, boss);
        }
    }
    if panel.catalogue.is_some() || lost {
        state.loaded = panel.catalogue.is_some();
    }
    if !panel.fields[0].is_empty() {
        state.chosen = Some(panel.fields[0].clone());
    }
    let had_slots = std::mem::replace(&mut state.slots_loaded, panel.slots.is_some());
    if had_slots
        && panel.slots.is_none()
        && owner.boss_tab == BossTab::Slots
        && !owner.boss_slots_due
    {
        state.waiting.push_back(Waiting {
            order: Order::Request(Intent::SlotsDetailed),
            refreshed: false,
        });
    }
}

/// Asks before a removal, and withdraws the question when it no longer holds.
pub(super) fn question(
    commands: &mut Commands,
    skins: &Skins,
    state: &mut State,
    panel: &BossEncounterPanel,
    tab: BossTab,
    root: Entity,
) {
    if (state.removal.as_ref())
        .is_some_and(|removal| tab != BossTab::Slots || !removal.holds(panel))
    {
        state.removal = None;
    }
    let Some(removal) = &state.removal else {
        if let Some(question) = state.question.take() {
            commands.entity(question).try_despawn();
        }
        return;
    };
    if state.question.is_none() {
        let name = model::boss_name(panel, &removal.boss);
        let price = thousands(removal.fee);
        let message = if model::pl() {
            format!(
                "Czy usunąć bossa {name} z miejsca {}? Koszt: {price} złota.",
                removal.slot + 1
            )
        } else {
            format!(
                "Do you want to remove {name} from slot {}? This will cost you {price} gold.",
                removal.slot + 1
            )
        };
        state.question = Some(parts::ask(
            commands,
            skins,
            root,
            caption("Remove Boss", "Usuń bossa"),
            &message,
        ));
    }
}

pub(super) fn answered(
    event: On<parts::Answer>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    state.question = None;
    if let Some(removal) = state.removal.take()
        && event.yes
        && state.generation == owner.generation()
        && let Some(play) = playing(&owner)
    {
        order(play, &mut state, Order::Remove(removal));
    }
}

/// `onBosstiaryTrackCheckChange`.
pub(super) fn track(
    event: On<ValueChange<bool>>,
    toggles: Query<&TrackToggle, Without<InteractionDisabled>>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    use oteryn_client_ui::cyclopedia_tracker::Intent;
    if guard.allows(event.source)
        && let Ok(toggle) = toggles.get(event.source)
        && owner.generation() == toggle.generation
        && let Some(play) = playing(&owner)
    {
        let intent = if event.value {
            Intent::Add
        } else {
            Intent::Remove
        };
        play.link
            .cyclopedia_tracker_change(true, intent, &toggle.key);
        // The box shows what the server confirmed, also after a refusal.
        state.model = None;
    }
}

pub fn activate(
    event: On<Activate>,
    controls: Query<&Action, Without<InteractionDisabled>>,
    mut state: ResMut<State>,
    owner: NonSend<HostOwner>,
    guard: WindowAccess,
) {
    let Ok(action) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) || owner.generation() != action.generation {
        return;
    }
    let Some(play) = playing(&owner) else {
        return;
    };
    match action.kind {
        Kind::Request(intent @ (Intent::Enter | Intent::Defeated | Intent::Timeout)) => {
            room(play, &mut state, intent);
        }
        Kind::Request(intent) => order(play, &mut state, Order::Request(intent)),
        Kind::Hazard(level) => order(play, &mut state, Order::Hazard(level)),
        Kind::Difficulty => play.link.bosstiary_difficulty_open(),
        Kind::Page { forward } => {
            if let Some(Model::Gallery(gallery)) = &state.model {
                let page = if forward {
                    (gallery.page + 1).min(gallery.pages - 1)
                } else {
                    gallery.page.saturating_sub(1)
                };
                state.view.page = page;
                state.view.follow = None;
            }
        }
        Kind::Select(slot) => {
            if let Some(boss) = state.view.picks[slot].clone() {
                order(play, &mut state, Order::Equip { slot, boss });
            }
        }
        Kind::Remove(slot) => {
            state.removal = Removal::new(&play.link.boss_encounter_panel(), slot);
        }
    }
}
