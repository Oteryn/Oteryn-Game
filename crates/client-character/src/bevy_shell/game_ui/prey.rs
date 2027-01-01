use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    dialog::{Controls, clear_frame, hold},
    modal::ModalGuard,
    parts::{self, LocalPicture, Picture, Symbol, picture},
};
use crate::bevy_shell::local_art::{Art, skin::ButtonColor};
use crate::bevy_shell::ui::sheet;
use bevy::{
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
    ui_widgets::{Activate, TextInput},
};
use oteryn_client_ui::prey::{Intent, PreyPanel};
use oteryn_client_ui_bevy as source;
use std::time::{Duration, Instant};
mod catalogue;
pub mod describe;
pub mod hunted;
pub mod names;
mod purse;
pub mod tracker;
use super::{portraits, shared::PreyTracker, species::race_name};
pub mod view;
use purse::Purse;
use view::project;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Close,
    Refresh,
    ToggleTracker,
    Store,
    /// Opens the Store, where the account gets Premium.
    Premium,
    Reroll(u8),
    Confirm,
    Cancel,
    Select(u8, u8),
    Send(Intent),
    ChooseAny(u8),
    ConfirmAny(Intent),
    Choose(u8, u8),
    /// Sends the creature chosen from the whole list.
    Pick(u8),
    Offer(usize),
}
#[derive(Component)]
struct FreeReroll(u64);
#[derive(Component)]
pub struct Action {
    pub generation: u64,
    pub panel: PreyPanel,
    pub kind: Kind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RerollPrice {
    Free,
    Paid(u32),
    Unknown,
}
impl RerollPrice {
    fn for_slot(
        panel: &PreyPanel,
        slot: u8,
        link: &crate::play::PlayLink,
        server_time: Option<Duration>,
    ) -> Self {
        match panel
            .slot(slot)
            .and_then(|slot| reroll_remaining(slot.free_reroll_at, server_time))
        {
            Some(remaining) if remaining.is_zero() => Self::Free,
            Some(_) => link
                .spellbook_actor_level()
                .map_or(Self::Unknown, Self::Paid),
            None => Self::Unknown,
        }
    }
    /// Whether this gold is known to be too little. While either is unknown the server decides.
    fn exceeds(self, gold: Option<u64>) -> bool {
        matches!((self, gold), (Self::Paid(level), Some(gold)) if gold < u64::from(level) * 200)
    }
}

#[derive(Resource)]
pub struct RerollClock(pub Box<dyn Fn() -> Instant + Send + Sync>);

impl RerollClock {
    fn server_time(&self, link: &crate::play::PlayLink) -> Option<Duration> {
        server_time_at(link, (self.0)())
    }
}

pub(super) fn server_time_at(link: &crate::play::PlayLink, now: Instant) -> Option<Duration> {
    // Character Effects samples the same database clock that prices rerolls. Anchoring
    // that observation at receipt conservatively leaves out the network transit time.
    let (unix_ms, received_at) = link.mechanics_status_clock()?;
    Some(Duration::from_millis(unix_ms).saturating_add(now.saturating_duration_since(received_at)))
}
type Seen = (
    u64,
    PreyPanel,
    Option<u8>,
    Option<Intent>,
    Option<(u8, u8)>,
    Option<RerollPrice>,
    bool,
    Option<u8>,
    Purse,
);
#[derive(Resource, Default)]
pub struct State {
    /// What the window shows.
    seen: Option<Seen>,
    /// What the server said last; the actions are taken on it.
    live: Option<PreyPanel>,
    pub root: Option<Entity>,
    /// The window in the overlay; it stays while its content is drawn again.
    frame: Option<Entity>,
    pub confirmation: Option<u8>,
    pub wildcard: Option<Intent>,
    pub candidate: Option<(u8, u8)>,
    /// The slot whose place shows the list of every creature.
    picker: Option<u8>,
    picked: Option<&'static str>,
    pub search: String,
    /// The carried and banked gold, once the server told it.
    gold: Option<u64>,
}
impl State {
    /// The list of this slot costs more gold than the character has.
    fn poor(&self, slot: u8) -> bool {
        self.seen.as_ref().is_some_and(|seen| seen.8.poor(slot))
    }
    /// A question or a list of creatures is open in the window.
    pub fn choosing(&self) -> bool {
        self.confirmation.is_some()
            || self.wildcard.is_some()
            || self.candidate.is_some()
            || self.picker.is_some()
    }
    fn close_picker(&mut self) -> bool {
        self.picked = None;
        self.search.clear();
        self.picker.take().is_some()
    }
}
pub fn install(app: &mut App) {
    portraits::install(app);
    app.add_systems(Update, portraits::project.after(project))
        .add_systems(
            Update,
            (catalogue::project, catalogue::mark).chain().after(project),
        )
        .init_resource::<PreyTracker>()
        .add_systems(Update, tracker::project)
        .init_resource::<State>()
        .insert_resource(RerollClock(Box::new(Instant::now)))
        .add_systems(
            Update,
            (
                escape.after(crate::bevy_shell::input::RouteInput),
                purse::count,
                project,
                follow,
                wait,
                refresh_rerolls,
                describe::count_down,
                describe::show_prices,
                describe::follow_pointer,
            )
                .chain(),
        );
}
/// The panel as the window shows it. A question on its way changes nothing around slots that are
/// already there; `wait` stops the buttons.
fn displayed(panel: &PreyPanel) -> PreyPanel {
    let mut shown = panel.clone();
    shown.quiet = false;
    if let Some(reply) = &mut shown.confirmed {
        shown.pending = None;
        // The window shows whole minutes, so a running hunt draws it again once a minute.
        for slot in &mut reply.slots {
            slot.hunting_seconds -= slot.hunting_seconds % 60;
        }
    }
    shown
}
/// The actions of the window belong to the panel that it shows, also when it was not drawn again.
fn follow(state: Res<State>, mut actions: Query<&mut Action>) {
    let (Some(seen), Some(live)) = (&state.seen, &state.live) else {
        return;
    };
    for mut action in &mut actions {
        if action.generation == seen.0 && action.panel != *live {
            action.panel.clone_from(live);
        }
    }
}
/// The buttons that ask the server wait for its last answer. The list of every creature stops its
/// own button.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Action>) {
    let pending = (state.live.as_ref()).is_some_and(|panel| panel.pending.is_some());
    hold(&mut commands, &controls, |action| {
        pending && waits(&action.kind) && !matches!(action.kind, Kind::Pick(_))
    });
}
fn waits(kind: &Kind) -> bool {
    !matches!(
        kind,
        Kind::ToggleTracker | Kind::Store | Kind::Premium | Kind::Close | Kind::Cancel
    )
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
        || !state.root.is_some_and(|root| guard.allows(root))
        || !state
            .seen
            .as_ref()
            .is_some_and(|seen| seen.0 == owner.generation())
    {
        return;
    }
    if let Some(play) = &owner.play {
        let pending = state.confirmation.take().is_some()
            | state.wildcard.take().is_some()
            | state.close_picker()
            | play.link.prey_cancel_offer();
        if !pending {
            play.link.prey_set_open(false);
        }
    }
}
fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}
pub(super) fn bonus_name(bonus: u8) -> &'static str {
    [
        local("None", "Brak"),
        local("Damage", "Obrażenia"),
        local("Defense", "Obrona"),
        local("Experience", "Doświadczenie"),
        local("Loot", "Łup"),
    ]
    .get(usize::from(bonus))
    .copied()
    .unwrap_or(local("Unknown", "Nieznana"))
}
/// The small sign of a bonus beside its text; 0 stands for a slot without one.
fn bonus_picture(bonus: u8) -> Picture {
    let file = match bonus {
        1 => "images/prey-bonus-damage-boost-small.png",
        2 => "images/prey-bonus-damage-reduction-small.png",
        3 => "images/prey-bonus-improved-xp-small.png",
        4 => "images/prey-bonus-improved-loot-small.png",
        _ => "images/prey-bonus-none-small.png",
    };
    Picture::Local(LocalPicture::whole(file, 15, 15), Box::default())
}
/// The tall sign of a bonus beside the creature of an active slot.
fn bonus_banner(bonus: u8) -> LocalPicture {
    let file = match bonus {
        1 => "images/prey-bonus-damage-boost.png",
        2 => "images/prey-bonus-damage-reduction.png",
        3 => "images/prey-bonus-improved-xp.png",
        4 => "images/prey-bonus-improved-loot.png",
        _ => "images/prey-bonus-none.png",
    };
    LocalPicture::whole(file, 44, 92)
}
/// The picture on an action of a slot, with its own look while the action cannot be used.
fn symbol(kind: &Kind, text: &str) -> Option<Symbol> {
    let pair = |on, off, width, height| [Art::new(on, width, height), Art::new(off, width, height)];
    let (pictures, size) = match kind {
        Kind::Reroll(_) => (
            pair(
                "images/prey-list-reroll.png",
                "images/prey-list-reroll-disabled.png",
                58,
                45,
            ),
            [66., 66.],
        ),
        Kind::Send(Intent::BonusReroll { .. }) => (
            pair(
                "images/prey-bonus-reroll.png",
                "images/prey-bonus-reroll-disabled.png",
                35,
                52,
            ),
            [66., 66.],
        ),
        Kind::Choose(..) | Kind::Pick(_) => (
            pair(
                "images/prey-confirm-monster-selection.png",
                "images/prey-confirm-monster-selection-disabled.png",
                44,
                35,
            ),
            [66., 66.],
        ),
        Kind::ChooseAny(_) => (
            pair(
                "images/prey-choose-prey.png",
                "images/prey-choose-prey-disabled.png",
                64,
                64,
            ),
            [66., 66.],
        ),
        Kind::Store => (
            [Art::new("images/icon-store-16x10.png", 16, 10); 2],
            [26., 20.],
        ),
        _ => return None,
    };
    Some(Symbol {
        pictures,
        size,
        hover: text.to_owned(),
    })
}
pub fn slot_title(state: u8) -> &'static str {
    match state {
        0 => local("Locked", "Zablokowane"),
        1 => local("Inactive", "Nieaktywne"),
        _ => local("Active", "Aktywne"),
    }
}
pub fn slot_actions(state: u8) -> Vec<Kind> {
    if state == 0 {
        return Vec::new();
    }
    let mut actions = vec![Kind::Reroll(1)];
    if state == 2 {
        actions.extend([
            Kind::Send(Intent::BonusReroll { slot: 1 }),
            Kind::Send(Intent::SetOption { slot: 1, option: 1 }),
            Kind::Send(Intent::SetOption { slot: 1, option: 2 }),
        ]);
    }
    actions
}
pub fn resolve(kind: Kind, confirmation: &mut Option<u8>) -> Option<Intent> {
    match kind {
        Kind::Reroll(slot) => {
            *confirmation = Some(slot);
            None
        }
        Kind::Confirm => confirmation.take().map(|slot| Intent::ListReroll { slot }),
        Kind::Cancel => {
            *confirmation = None;
            None
        }
        Kind::Send(intent) => Some(intent),
        Kind::Refresh => Some(Intent::Refresh),
        _ => None,
    }
}
// These fixed Wildcard costs are the admitted Prey rules; gold quotes are not on the wire.
pub fn wildcards(kind: &Kind) -> u8 {
    match kind {
        Kind::Send(Intent::BonusReroll { .. } | Intent::SetOption { option: 1, .. })
        | Kind::ConfirmAny(Intent::BonusReroll { .. } | Intent::SetOption { option: 1, .. }) => 1,
        Kind::ChooseAny(_)
        | Kind::Pick(_)
        | Kind::ConfirmAny(Intent::SelectAny { .. })
        | Kind::Send(Intent::SetOption { option: 2, .. })
        | Kind::ConfirmAny(Intent::SetOption { option: 2, .. }) => 5,
        _ => 0,
    }
}
pub fn affordable(panel: &PreyPanel, kind: &Kind) -> bool {
    let cost = wildcards(kind);
    cost == 0
        || panel
            .confirmed
            .as_ref()
            .is_some_and(|reply| reply.wildcard_balance >= cost)
}
pub(super) fn reroll_remaining(free_at: u64, server_time: Option<Duration>) -> Option<Duration> {
    if free_at == 0 {
        return Some(Duration::ZERO);
    }
    Some(Duration::from_secs(free_at).saturating_sub(server_time?))
}

fn reroll_time(free_at: u64, server_time: Option<Duration>) -> String {
    let Some(remaining) = reroll_remaining(free_at, server_time) else {
        return local(
            "Free list reroll time unavailable",
            "Brak terminu darmowego losowania",
        )
        .into();
    };
    if remaining.is_zero() {
        local("Free list reroll available", "Darmowe losowanie dostępne").into()
    } else {
        let minutes = remaining
            .as_nanos()
            .div_ceil(Duration::from_secs(60).as_nanos());
        if polish() {
            return format!(
                "Darmowe losowanie za ok. {:02}:{:02}",
                minutes / 60,
                minutes % 60
            );
        }
        format!(
            "Next free list reroll in {:02}:{:02} (estimated)",
            minutes / 60,
            minutes % 60
        )
    }
}
pub fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut tracker: ResMut<PreyTracker>,
    owner: NonSend<HostOwner>,
    (mut state, clock): (ResMut<State>, Res<RerollClock>),
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if owner.input_locked()
        || action.generation != owner.generation()
        || action.panel != play.link.prey_panel()
        || !affordable(&action.panel, &action.kind)
    {
        return;
    }
    if matches!(action.kind, Kind::Confirm)
        && state.confirmation.map(|slot| {
            RerollPrice::for_slot(
                &action.panel,
                slot,
                &play.link,
                clock.server_time(&play.link),
            )
        }) != state.seen.as_ref().and_then(|seen| seen.5)
    {
        return;
    }
    let drawn_again = match action.kind {
        Kind::Reroll(slot) => Some(slot),
        Kind::Confirm => state.confirmation,
        _ => None,
    };
    if drawn_again.is_some_and(|slot| state.poor(slot)) {
        return;
    }
    match action.kind {
        Kind::ToggleTracker => {
            tracker.toggle(owner.generation());
        }
        Kind::Close => {
            play.link.prey_set_open(false);
            state.confirmation = None;
            state.wildcard = None;
        }
        Kind::ChooseAny(slot) => {
            if action.panel.slot(slot).is_none_or(|slot| slot.state != 1)
                || !action.panel.unlocked(slot)
                || action.panel.pending.is_some()
            {
                return;
            }
            state.confirmation = None;
            state.candidate = None;
            state.wildcard = Some(Intent::SelectAny {
                slot,
                creature: String::new(),
            });
        }
        Kind::Pick(slot) => {
            if state.picker == Some(slot)
                && action.panel.pending.is_none()
                && let Some(creature) = state.picked
            {
                state.close_picker();
                play.link.prey_request(Intent::SelectAny {
                    slot,
                    creature: creature.to_owned(),
                });
            }
        }
        Kind::ConfirmAny(ref expected) => {
            if let Intent::SelectAny { slot, .. } = expected
                && action.panel.slot(*slot).is_some_and(|slot| slot.state == 1)
                && state.wildcard.as_ref() == Some(expected)
            {
                state.wildcard = None;
                state.close_picker();
                state.picker = Some(*slot);
            } else if state.wildcard.as_ref() == Some(expected)
                && matches!(
                    expected,
                    Intent::BonusReroll { .. } | Intent::SetOption { option: 1..=2, .. }
                )
            {
                state.wildcard = None;
                play.link.prey_request(expected.clone());
            }
        }
        Kind::Choose(slot, index) => {
            if state.candidate == Some((slot, index)) {
                state.candidate = None;
                play.link.prey_select(slot, index);
            }
        }
        Kind::Cancel => {
            state.confirmation = None;
            state.wildcard = None;
            play.link.prey_cancel_offer();
        }
        Kind::Offer(row) => play.link.prey_confirm_offer(row),
        Kind::Store => {
            state.confirmation = None;
            play.link.store_open_prey_offers();
        }
        Kind::Premium => {
            state.confirmation = None;
            play.link.store_open_from_prey();
        }
        Kind::Select(slot, index) => {
            if action
                .panel
                .slot(slot)
                .is_some_and(|s| s.state == 1 && usize::from(index) <= s.creatures.len())
                && index > 0
                && action.panel.unlocked(slot)
                && action.panel.pending.is_none()
            {
                state.candidate = Some((slot, index));
                state.wildcard = None;
                state.confirmation = None;
            }
        }
        Kind::Send(
            ref intent @ (Intent::BonusReroll { .. } | Intent::SetOption { option: 1..=2, .. }),
        ) => {
            state.confirmation = None;
            state.candidate = None;
            state.wildcard = Some(intent.clone());
        }
        _ => {
            if let Some(intent) = resolve(action.kind.clone(), &mut state.confirmation) {
                play.link.prey_request(intent);
            }
        }
    }
}
fn local(en: &'static str, pl: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current, tr};
    if current() == Language::Pl {
        pl
    } else {
        tr(en)
    }
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) -> Entity {
    let child = commands
        .spawn(source::text(text, source::font(skin.font.clone(), false)))
        .try_insert((TextLayout::default(), sheet::named("prey.text")))
        .id();
    commands.entity(parent).add_child(child);
    child
}
pub fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    panel: &PreyPanel,
    kind: Kind,
    text: &str,
) -> Entity {
    let disabled = (panel.pending.is_some() && waits(&kind)) || !affordable(panel, &kind);
    let footer = matches!(
        kind,
        Kind::ToggleTracker | Kind::Store | Kind::Refresh | Kind::Close
    );
    let width = match &kind {
        Kind::ToggleTracker => 150.,
        Kind::Store => 178.,
        Kind::Refresh => 84.,
        Kind::Close => {
            if polish() {
                61.
            } else {
                43.
            }
        }
        _ => 204.,
    };
    let portrait = matches!(kind, Kind::Select(..));
    let mut symbol = symbol(&kind, text);
    let explained = describe::action(&kind, panel, text);
    if explained.is_some()
        && let Some(symbol) = &mut symbol
    {
        // The box below the slots says it all.
        symbol.hover.clear();
    }
    let color = match &kind {
        Kind::Store | Kind::Premium => Some(ButtonColor::Blue),
        kind if wildcards(kind) > 0 => Some(ButtonColor::Gold),
        _ => None,
    };
    let child = commands
        .spawn((
            source::button(skin.buttons.clone(), 204.),
            Action {
                generation,
                panel: panel.clone(),
                kind,
            },
        ))
        .try_insert(sheet::styled(
            "prey.button",
            Node {
                width: px(width),
                min_height: px(if portrait {
                    36.
                } else if footer {
                    20.
                } else {
                    21.
                }),
                padding: if footer {
                    px(2.).all()
                } else {
                    UiRect::axes(px(5.), px(3.))
                },
                ..default()
            },
        ))
        .observe(activate)
        .id();
    if disabled {
        commands.entity(child).try_insert(InteractionDisabled);
    }
    if let Some(color) = color {
        commands.entity(child).try_insert(color);
        let (sign, size) = if color == ButtonColor::Blue {
            let store = LocalPicture::whole("images/icon-store-16x10.png", 16, 10);
            (store, 16.)
        } else {
            let card = LocalPicture::whole("images/prey-wildcards-icon.png", 12, 12);
            (card, 12.)
        };
        let sign = Picture::Local(sign, Box::default());
        picture(commands, skin, child, &sign, size);
    }
    if let Some(symbol) = symbol {
        commands.entity(child).try_insert(symbol);
    }
    if let Some(explained) = explained {
        commands
            .entity(child)
            .try_insert(describe::Describes(explained));
    }
    let caption = label(commands, skin, child, text);
    commands.entity(caption).try_insert((
        source::ButtonCaption,
        TextLayout::justify(Justify::Center),
        sheet::named("prey.button.caption"),
    ));
    commands.entity(parent).add_child(child);
    child
}

fn refresh_rerolls(
    clock: Res<RerollClock>,
    owner: NonSend<HostOwner>,
    mut labels: Query<(&FreeReroll, &mut Text)>,
) {
    let server_time = owner
        .play
        .as_ref()
        .and_then(|play| clock.server_time(&play.link));
    for (deadline, mut text) in &mut labels {
        let value = reroll_time(deadline.0, server_time);
        if text.0 != value {
            text.0 = value;
        }
    }
}

#[test]
fn prey_localized_free_reroll_preserves_deadlines() {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        assert_eq!(reroll_time(0, None), "Darmowe losowanie dostępne");
        assert_eq!(reroll_time(1, None), "Brak terminu darmowego losowania");
        assert_eq!(
            reroll_time(3602, Some(Duration::from_secs(1))),
            "Darmowe losowanie za ok. 01:01"
        );
    });
    with_language(Language::En, || {
        assert_eq!(reroll_time(0, None), "Free list reroll available");
    });
}
