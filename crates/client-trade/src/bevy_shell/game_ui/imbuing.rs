//! Imbuing shrine presentation over the retained model and existing commands.
macro_rules! shrine_format {
    ($en:literal, $pl:literal $(, $arg:expr)* $(,)?) => {
        if $crate::bevy_shell::game_ui::imbuing::polish() {
            format!($pl $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}

pub mod carried;
pub mod costs;
pub mod effects;
pub mod pictures;
pub mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    dialog::{Controls, clear_frame, hold},
    modal::ModalGuard,
};
use crate::play::feature_0068_imbue::input::ImbueViewAction;
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_runtime::depot::ItemEntry;
use oteryn_client_ui::imbue::{
    ImbuePanel, Intent, ItemHandle, family_name, imbuement::AppliedImbuement,
};

#[derive(Clone, Copy, Component)]
pub struct Control {
    pub generation: u64,
    pub serial: u64,
    pub kind: Kind,
}
#[derive(Clone, Copy)]
pub enum Kind {
    Pick(Picker),
    Close,
    Refresh,
    Tracker,
    Item(ItemHandle),
    Slot(u8),
    BaseType(u8),
    Offer(usize),
    Apply,
    RequestProtection,
    Clear,
    Confirm,
    Cancel,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Item,
    Scroll,
}

#[derive(Default)]
pub struct Selection {
    pub picker: Option<Picker>,
    pub slot: Option<u8>,
    pub offer: Option<usize>,
    pub base_type: Option<u8>,
    pub confirmation: Option<(ImbuePanel, Intent)>,
    /// The materials and the gold that the client sees.
    pub carried: Option<carried::Carried>,
    /// The gold that the server counted, with the bank.
    pub gold: Option<u64>,
}
impl Selection {
    /// What is chosen before the player's first click.
    fn opened(panel: &ImbuePanel) -> Self {
        panel
            .window
            .as_ref()
            .map_or_else(Self::default, |window| Self {
                slot: Some(panel.slot),
                base_type: window.offers.iter().map(|offer| offer.tier).min(),
                ..Self::default()
            })
    }
    /// The imbuement in the chosen slot.
    fn active<'a>(&self, panel: &'a ImbuePanel) -> Option<&'a AppliedImbuement> {
        let window = panel.window.as_ref()?;
        let slot = self.slot.filter(|slot| *slot == panel.slot)?;
        window.applied.iter().find(|applied| applied.slot == slot)
    }
    fn same_terms(expected: &ImbuePanel, current: &ImbuePanel) -> bool {
        expected.item == current.item
            && expected.slot == current.slot
            && expected.offer == current.offer
            && expected.window == current.window
            && expected.details == current.details
            && expected.details_affordable == current.details_affordable
            && expected.success == current.success
            && expected.success_selected == current.success_selected
            && expected.selected == current.selected
            && expected.pending == current.pending
            && expected.refresh_required == current.refresh_required
    }
    fn can_apply(&self, panel: &ImbuePanel) -> bool {
        self.has_apply_selection(panel) && panel.can_apply()
    }
    fn has_apply_selection(&self, panel: &ImbuePanel) -> bool {
        self.slot == Some(panel.slot) && self.offer == Some(panel.offer)
    }
    pub fn intent(&mut self, panel: &ImbuePanel, kind: Kind) -> Option<Intent> {
        match kind {
            Kind::Apply if self.can_apply(panel) => {
                self.confirmation = Some((panel.clone(), Intent::Apply));
                None
            }
            Kind::Clear if panel.can_clear() => {
                self.confirmation = Some((panel.clone(), Intent::Clear));
                None
            }
            Kind::Confirm => self
                .confirmation
                .take()
                .filter(|(expected, intent)| {
                    Self::same_terms(expected, panel)
                        && match intent {
                            Intent::Apply => self.can_apply(panel),
                            Intent::Clear => panel.can_clear(),
                            Intent::Refresh => false,
                        }
                })
                .map(|(_, intent)| intent),
            _ => {
                self.confirmation = None;
                None
            }
        }
    }
}
#[derive(Resource, Default)]
pub struct State {
    pub polish: bool,
    pub generation: u64,
    pub serial: u64,
    pub panel: Option<ImbuePanel>,
    /// What the window shows of `panel`.
    pub drawn: Option<ImbuePanel>,
    pub notice: Option<&'static str>,
    pub items: Vec<ItemEntry>,
    pub selection: Selection,
    pub root: Option<Entity>,
    /// The window in the overlay; it stays while its content is drawn again.
    pub frame: Option<Entity>,
    pub dirty: bool,
    /// The last operation succeeded; the window says so until the next action.
    pub succeeded: bool,
    /// The gold is to be counted: the window opened or an operation took some.
    pub gold_due: bool,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>().add_systems(
        Update,
        (
            escape.after(crate::bevy_shell::input::RouteInput),
            project,
            wait,
        )
            .chain(),
    );
}
fn escape(
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut state: ResMut<State>,
) {
    if !keys
        .as_ref()
        .is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || owner.input_locked()
        || state.generation != owner.generation()
        || !state.root.is_some_and(|root| guard.allows(root))
    {
        return;
    }
    // A pending confirmation is cancelled first; otherwise close against the live panel.
    if state.selection.confirmation.take().is_some() || state.selection.picker.take().is_some() {
        state.dirty = true;
    } else if let Some(play) = &owner.play {
        state.dirty = true;
        play.link
            .imbue_dispatch_bound(&play.link.imbue_panel(), ImbueViewAction::Close);
    }
}
fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

fn localized(en: &'static str, pl: &'static str) -> &'static str {
    if polish() { pl } else { en }
}

pub fn slot_label(panel: &ImbuePanel, slot: u8) -> String {
    if !polish() {
        return oteryn_client_ui::imbue::slot_label(panel, slot);
    }
    let Some(window) = panel.window.as_ref().filter(|w| slot < w.slot_count) else {
        return String::new();
    };
    let number = slot + 1;
    let Some(active) = window.applied.iter().find(|a| a.slot == slot) else {
        return format!("Gniazdo {number}: puste");
    };
    let alert = match active.remaining_ms {
        0 => " — wygasło",
        1..=300_000 => " — kończy się czas",
        _ => "",
    };
    format!(
        "Gniazdo {number}: {}, poziom {}, pozostało {} s{alert}",
        family_name(active.family),
        active.tier,
        active.remaining_ms / 1000
    )
}

pub fn slot_rows(panel: &ImbuePanel) -> Vec<String> {
    panel.window.as_ref().map_or_else(Vec::new, |window| {
        (0..window.slot_count)
            .map(|slot| slot_label(panel, slot))
            .collect()
    })
}
pub fn offer_rows(panel: &ImbuePanel, base_type: Option<u8>) -> Vec<(usize, String)> {
    let Some(window) = &panel.window else {
        return Vec::new();
    };
    window
        .offers
        .iter()
        .enumerate()
        .filter(|(_, offer)| base_type.is_none_or(|tier| offer.tier == tier))
        .map(|(index, offer)| {
            let mut label = shrine_format!(
                "{} — tier {} — {} gold",
                "{} — poziom {} — {} szt. złota",
                family_name(offer.family),
                offer.tier,
                offer.gold
            );
            let chance = oteryn_client_ui::imbuement_success_chance::success_percent(panel, index)
                .or_else(|| {
                    panel
                        .details
                        .as_ref()
                        .filter(|details| Some(details.item) == panel.item)
                        .and_then(|details| {
                            details.quotes.iter().find(|quote| {
                                quote.family == offer.family && quote.tier == offer.tier
                            })
                        })
                        .map(|quote| quote.success_percent)
                });
            if let Some(chance) = chance {
                label.push_str(&shrine_format!(
                    " — {chance}% success",
                    " — szansa: {chance}%"
                ));
            }
            if let Some(affordable) =
                oteryn_client_ui::imbue::details::gold_affordable(panel, index)
            {
                label.push_str(if affordable {
                    localized(" — Gold cost covered", " — wystarczy złota")
                } else {
                    localized(" — Insufficient gold", " — za mało złota")
                });
            }
            if offer.requires_premium {
                label.push_str(localized(
                    " (premium required)",
                    " (wymagane konto premium)",
                ));
            }
            (index, label)
        })
        .collect()
}
/// The panel as the window shows it. A question on its way changes nothing under slots that are
/// already there; `wait` stops the buttons.
fn displayed(panel: &ImbuePanel) -> ImbuePanel {
    let mut shown = panel.clone();
    shown.details_attempted = false;
    shown.tracker_open = false;
    shown.equipment = default();
    shown.tracker_minutes.clear();
    shown.tracker_hidden = default();
    if shown.window.is_some() {
        shown.pending = false;
        shown.feedback = shown
            .feedback
            .filter(|feedback| !super::shared::says_waiting(feedback));
    }
    shown
}
/// The buttons that ask the server wait for its last answer.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Control>) {
    let pending = state.panel.as_ref().is_some_and(|panel| panel.pending);
    hold(&mut commands, &controls, |control| {
        pending && !matches!(control.kind, Kind::Close | Kind::Tracker | Kind::Cancel)
    });
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
) {
    let play = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing);
    let mut panel = play
        .map(|play| play.link.imbue_panel())
        .filter(|panel| panel.open);
    let items = play
        .filter(|_| panel.is_some())
        .map_or_else(Vec::new, |play| play.link.imbue_carried_items());
    let carried = play
        .filter(|_| panel.is_some())
        .and_then(|play| carried::Carried::read(&play.link));
    if panel.is_some() && state.panel.is_none() {
        state.gold_due = true;
    }
    if let (Some(play), Some(panel)) = (play, &panel)
        && panel.window.is_some()
        && panel.details_selected
        && !panel.details_attempted
    {
        play.link.imbue_details_request();
    }
    if panel.is_none() || state.generation != owner.generation() {
        state.succeeded = false;
    }
    // The answer to an operation carries no slots, so the window asks for them at once.
    if let (Some(play), Some(shown)) = (play, &panel)
        && shown.refresh_required
        && !shown.pending
        && shown.feedback.is_none()
        && !widgets::scroll_created(shown, &items)
        && play
            .link
            .imbue_dispatch_bound(shown, ImbueViewAction::Request(Intent::Refresh))
    {
        state.succeeded = true;
        state.gold_due = true;
        panel = Some(play.link.imbue_panel()).filter(|panel| panel.open);
    }
    if let Some(play) = play.filter(|_| panel.is_some())
        && state.gold_due
        && !play.link.gold_being_counted()
    {
        state.gold_due = false;
        play.link.market_refresh_funds();
    }
    let gold = play
        .filter(|_| panel.is_some())
        .and_then(|play| play.link.counted_gold());
    let notice = play
        .and_then(|play| play.link.imbue_outcome_notice())
        .or_else(|| {
            state
                .succeeded
                .then(|| localized("Imbuement operation succeeded.", "Operacja się powiodła."))
        });
    let drawn = panel.as_ref().map(displayed);
    if state.generation == owner.generation()
        && state.polish == polish()
        && state.drawn == drawn
        && state.notice == notice
        && state.items == items
        && state.selection.carried == carried
        && state.selection.gold == gold
        && !state.dirty
    {
        // The controls act on what the server said last.
        state.panel = panel;
        return;
    }
    if state.generation != owner.generation()
        || state.panel.as_ref().map(|p| (&p.item, &p.window))
            != panel.as_ref().map(|p| (&p.item, &p.window))
    {
        // `imbuementitem.lua` opens on a slot and on the first level.
        state.selection = panel
            .as_ref()
            .map_or_else(Selection::default, Selection::opened);
    }
    if state
        .selection
        .confirmation
        .as_ref()
        .is_some_and(|(expected, _)| {
            panel
                .as_ref()
                .is_none_or(|current| !Selection::same_terms(expected, current))
        })
    {
        state.selection.confirmation = None;
    }
    if (panel.is_none() || state.generation != owner.generation() || state.polish != polish())
        && let Some(root) = state.root.take()
    {
        commands.entity(root).despawn();
        state.frame = None;
    }
    state.generation = owner.generation();
    state.serial = state.serial.saturating_add(1);
    state.panel = panel;
    state.drawn = drawn;
    state.notice = notice;
    state.items = items;
    state.selection.carried = carried;
    state.selection.gold = gold;
    state.polish = polish();
    state.dirty = false;
    if state.drawn.is_some() {
        if let Some(frame) = state.frame {
            clear_frame(&mut commands, frame);
        } else {
            let (root, frame) = widgets::shell(&mut commands, &skins);
            state.root = Some(root);
            state.frame = Some(frame);
        }
    }
    if let (Some(panel), Some(frame)) = (&state.drawn, state.frame) {
        widgets::build(
            &mut commands,
            &skins,
            frame,
            (state.generation, state.serial),
            (panel, state.notice),
            &state.items,
            &state.selection,
        );
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if let Ok(control) = controls.get(event.entity) {
        perform(&owner, &mut state, control);
    }
}
pub fn perform(owner: &HostOwner, state: &mut State, control: &Control) {
    if control.generation != owner.generation()
        || control.serial != state.serial
        || owner.input_locked()
        || owner.phase != Phase::Playing
    {
        return;
    }
    let (Some(play), Some(panel)) = (&owner.play, &state.panel) else {
        return;
    };
    if play.link.imbue_panel() != *panel {
        return;
    }
    if !matches!(control.kind, Kind::Close) && play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let action = match control.kind {
        Kind::Close => ImbueViewAction::Close,
        Kind::Refresh => ImbueViewAction::Request(Intent::Refresh),
        Kind::Tracker => {
            play.link.open_imbue_tracker();
            return;
        }
        Kind::Pick(mode) => {
            if !panel.selected || panel.pending {
                return;
            }
            state.selection.confirmation = None;
            state.selection.picker = (state.selection.picker != Some(mode)).then_some(mode);
            state.dirty = true;
            return;
        }
        Kind::Item(item) => {
            let Some(mode) = state.selection.picker else {
                return;
            };
            if panel.pending
                || !play
                    .link
                    .imbue_carried_items()
                    .iter()
                    .any(|entry| entry.handle == item && widgets::matches_picker(entry, mode))
            {
                return;
            }
            state.selection = Selection::default();
            ImbueViewAction::Item(item)
        }
        Kind::Slot(slot) => {
            state.selection.confirmation = None;
            state.selection.slot = Some(slot);
            ImbueViewAction::Slot(slot)
        }
        Kind::Offer(offer) => {
            state.selection.confirmation = None;
            state.selection.offer = Some(offer);
            ImbueViewAction::Offer(offer)
        }
        Kind::BaseType(tier) => {
            state.selection.base_type = Some(tier);
            state.selection.offer = None;
            state.selection.confirmation = None;
            state.dirty = true;
            return;
        }
        Kind::RequestProtection
            if state.selection.has_apply_selection(panel) && panel.can_request_protection() =>
        {
            ImbueViewAction::RequestProtection
        }
        kind => {
            let intent = state.selection.intent(panel, kind);
            state.dirty = true;
            let Some(intent) = intent else {
                return;
            };
            ImbueViewAction::Request(intent)
        }
    };
    state.dirty = true;
    play.link.imbue_dispatch_bound(panel, action);
    state.succeeded = false;
}
