//! The Exaltation Forge with the tabs Fusion, Transfer, Conversion and History, laid out as
//! OTClient's `game_forge`. The server owns every rule, price and outcome.
mod conversion;
mod history;
pub mod pair;
mod result;
pub mod shell;
mod wording;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
    parts::{self, List, Picture},
};
use crate::play::{
    PlayLink,
    feature_0152_item_forge::view::{ForgeControl as Intent, forge_action_enabled},
};
use bevy::{
    input_focus::InputFocus, picking::events::PointerOver, prelude::*, ui_widgets::Activate,
};
use oteryn_client_runtime::{
    cui3::item_forge::{Operation, Request},
    forge_preview as wire,
};
use oteryn_client_ui::item_forge::{
    ItemForgePanel as Panel, MAX_CANDIDATES,
    reply::{Receipt, Reply},
    resource_dialog::Content,
};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Fusion,
    Transfer,
    Conversion,
    History,
}
impl Tab {
    pub const ALL: [Self; 4] = [
        Self::Fusion,
        Self::Transfer,
        Self::Conversion,
        Self::History,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Fusion => tr!("Fusion"),
            Self::Transfer => tr!("Transfer"),
            Self::Conversion => tr!("Conversion"),
            Self::History => tr!("History"),
        }
    }
    /// The operation this tab forges with, while the panel still holds the other one.
    pub fn wanted(self, operation: Operation) -> Option<Operation> {
        use Operation::{ConvergenceFusion, ConvergenceTransfer, Fusion, Transfer};
        match self {
            Self::Fusion if !matches!(operation, Fusion | ConvergenceFusion) => Some(Fusion),
            Self::Transfer if !matches!(operation, Transfer | ConvergenceTransfer) => {
                Some(Transfer)
            }
            _ => None,
        }
    }
    /// Whether this tab forges the panel's operation.
    fn forges(self, operation: Operation) -> bool {
        matches!(self, Self::Fusion | Self::Transfer) && self.wanted(operation).is_none()
    }
}
pub fn convergence(operation: Operation) -> bool {
    matches!(
        operation,
        Operation::ConvergenceFusion | Operation::ConvergenceTransfer
    )
}

/// What a button of the window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Close,
    Convergence,
    /// The kept or upgraded item and the consumed one; 0 leaves a place empty.
    Choose(u64, u64),
    Boost,
    Protect,
    Submit,
    Retry,
    /// What each tier of the chosen item gives.
    Effects,
    HistoryPage(usize),
    Convert(Operation),
    /// From the result to its bonus, or back to the forge.
    ResultNext,
}
#[derive(Clone, Component, Copy, Debug, PartialEq)]
pub struct Control(pub Kind);
/// The text of the description box while the pointer is over this part.
#[derive(Clone, Component, Debug, PartialEq)]
pub struct Hint(pub String);

pub struct Pending {
    generation: u64,
    pub request: Option<Request>,
    since: Duration,
    refreshed: bool,
}

/// What the character owns, as far as the server has told it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Balance {
    gold: Option<u64>,
    /// Where that gold is: in the main backpack, and in the bank if this character may spend it.
    gold_places: Option<(u64, Option<u64>)>,
    dust: Option<u64>,
    limit: Option<u64>,
    cores: Option<u64>,
    slivers: Option<u64>,
}

/// The items and the price of the attempt under way, for its result.
#[derive(Clone, Debug, PartialEq)]
struct Attempt {
    operation: Operation,
    target: Option<wire::Item>,
    donor: Option<wire::Item>,
    tier: u8,
    cost: wire::Cost,
}

#[derive(Resource, Default)]
pub struct State {
    generation: u64,
    pub window: Option<shell::Window>,
    /// The panel the window shows.
    seen: Option<Panel>,
    /// The player changed something the panel does not hold.
    touched: bool,
    pub tab: Tab,
    history_page: usize,
    /// The history tab still has to ask for its rows.
    history_owed: bool,
    history: Option<Vec<history::Entry>>,
    /// The forgeable items; they stay on the screen while the server lists them anew.
    pub items: Vec<wire::Item>,
    balance: Balance,
    dust_asked: bool,
    /// The last answered price; an option that needs a new answer does not change it.
    pub quote: Option<wire::Quote>,
    /// The pair whose price was asked for; a refusal is not asked again.
    asked: Option<wire::Selection>,
    /// The item page that was asked for last.
    paged: Option<u64>,
    hint: String,
    attempt: Option<Attempt>,
    pub result: Option<result::Show>,
    pub pending: Option<Pending>,
}
impl State {
    /// A window opens with nothing chosen but what an unresolved attempt still holds.
    pub fn open(&mut self, generation: u64, window: shell::Window, panel: &Panel) {
        *self = Self {
            generation,
            window: Some(window),
            touched: true,
            tab: if Tab::Transfer.forges(panel.operation) {
                Tab::Transfer
            } else {
                Tab::Fusion
            },
            pending: self.pending.take(),
            // The result of an attempt whose window was closed still shows its items.
            attempt: self
                .attempt
                .take()
                .filter(|_| self.generation == generation),
            ..default()
        };
    }
    pub fn item(&self, handle: u64) -> Option<&wire::Item> {
        self.items.iter().find(|item| item.handle.get() == handle)
    }
    /// The price of the chosen pair.
    fn price<'a>(&'a self, panel: &'a Panel) -> Option<&'a wire::Quote> {
        let same = |quote: &&wire::Quote| {
            matches!(quote.selection, wire::Selection::Pair { operation, first, second, .. }
                if operation == panel.operation
                    && first.get() == panel.first_item
                    && second.get() == panel.second_item)
        };
        panel
            .preview
            .quote
            .as_ref()
            .filter(same)
            .or(self.quote.as_ref().filter(same))
    }
}

/// What the parts of the window draw from.
pub struct Draw<'a> {
    pub skins: &'a Skins,
    pub panel: &'a Panel,
    pub state: &'a State,
}

/// A part of the window that is built again only when what it shows changes.
struct Region<T> {
    entity: Entity,
    shown: Option<T>,
}
impl<T: PartialEq> Region<T> {
    pub fn new(entity: Entity) -> Self {
        Self {
            entity,
            shown: None,
        }
    }
    fn show(&mut self, commands: &mut Commands, next: T, build: impl FnOnce(&mut Commands, &T)) {
        if self.shown.as_ref() != Some(&next) {
            commands.entity(self.entity).despawn_children();
            build(commands, &next);
            self.shown = Some(next);
        }
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, timeout, project).chain());
}
pub fn timeout(owner: NonSend<HostOwner>, time: Res<Time<Real>>, mut state: ResMut<State>) {
    let Some(play) = &owner.play else {
        state.pending = None;
        return;
    };
    let panel = play.link.item_forge_panel();
    if !panel.open || !panel.pending {
        state.pending = None;
        return;
    }
    let generation = owner.generation();
    if state.pending.as_ref().is_none_or(|pending| {
        pending.generation != generation || pending.request != panel.submitted
    }) {
        state.pending = Some(Pending {
            generation,
            request: panel.submitted,
            since: time.elapsed(),
            refreshed: false,
        });
    }
    if let Some(pending) = &mut state.pending
        && !pending.refreshed
        && time.elapsed().saturating_sub(pending.since) >= Duration::from_secs(5)
    {
        pending.refreshed = play.link.forge_timeout_refresh(&panel);
    }
}
fn inside(mut entity: Option<Entity>, ancestor: Entity, parents: &Query<&ChildOf>) -> bool {
    while let Some(current) = entity {
        if current == ancestor {
            return true;
        }
        entity = parents.get(current).ok().map(ChildOf::parent);
    }
    false
}

/// The link of the running game, while the player may act in the window.
fn acting<'a>(owner: &'a HostOwner, state: &State) -> Option<&'a PlayLink> {
    let play = owner.play.as_ref()?;
    (state.generation == owner.generation()
        && !owner.input_locked()
        && !play.view.gameplay_input_blocked(&play.link))
    .then_some(&play.link)
}

/// Reads what the window needs next: the items, the operation of the tab, the history, the
/// price of a chosen pair and the further pages. One read at a time; says whether it asked.
fn read(link: &PlayLink, state: &mut State) -> bool {
    let panel = link.item_forge_panel();
    let send = |intent| link.forge_dispatch_bound(&panel, intent);
    if panel.preview.selected && panel.preview.refresh && panel.editing() {
        state.asked = None;
        state.paged = None;
        state.dust_asked = false;
        return send(Intent::Refresh);
    }
    if let Some(operation) = state.tab.wanted(panel.operation)
        && panel.editing()
    {
        return send(Intent::Operation(operation));
    }
    if panel.preview.pending.is_some() {
        return false;
    }
    if state.history_owed && send(Intent::Convert(Operation::QueryHistory)) {
        state.history_owed = false;
        return true;
    }
    // Without a backpack the server lists no items; the dust and its limit have their own read.
    let refused = panel.preview.page.is_none()
        && panel.preview.feedback.is_some()
        && state.balance.limit.is_none();
    if (refused || !panel.preview.selected) && !state.dust_asked && send(Intent::CurrentDust) {
        state.dust_asked = true;
        return true;
    }
    if !panel.preview.selected {
        return false;
    }
    if !panel.editing() {
        return false;
    }
    let pair = panel
        .selection()
        .filter(|pair| pair.canonical([0; 16]).is_some());
    if state.tab.forges(panel.operation)
        && !panel.forged()
        && !panel.verified_quote()
        && pair.is_some()
        && state.asked != pair
    {
        state.asked = pair;
        return send(Intent::Quote);
    }
    let next = panel.preview.page.as_ref().and_then(|page| page.next);
    if next.is_some() && next != state.paged && panel.preview.items.len() < MAX_CANDIDATES {
        state.paged = next;
        return send(Intent::Next);
    }
    false
}

/// Keeps what the panel forgets while it is read anew.
fn remember(state: &mut State, panel: &Panel) {
    let preview = &panel.preview;
    let reading = preview.items.is_empty()
        && preview.page.is_none()
        && (preview.pending.is_some() || preview.refresh || panel.pending);
    let partial = preview
        .page
        .as_ref()
        .is_some_and(|page| page.next.is_some());
    if !reading && (!partial || preview.items.len() > state.items.len()) {
        state.items.clone_from(&preview.items);
    }
    if let Some(quote) = &preview.quote {
        state.quote = Some(quote.clone());
    }
    if let Some(Reply::History(rows)) = &panel.decoded {
        state.history = Some(rows.clone());
    }
    let last = history::last_page(state.history.as_deref().unwrap_or_default());
    state.history_page = state.history_page.min(last);
    let resources = preview
        .quote
        .as_ref()
        .map(|quote| quote.resources)
        .or(preview.page.as_ref().map(|page| page.resources));
    if let Some(owned) = resources {
        let bank = owned.bank_spendable.then_some(owned.bank_gold);
        state.balance = Balance {
            gold: Some(owned.carried_gold.saturating_add(bank.unwrap_or(0))),
            gold_places: Some((owned.carried_gold, bank)),
            dust: Some(owned.dust.into()),
            limit: Some(owned.dust_limit.into()),
            cores: Some(owned.cores),
            slivers: Some(owned.slivers),
        };
        return;
    }
    let known = state
        .seen
        .as_ref()
        .is_some_and(|seen| seen.decoded == panel.decoded);
    let dust = match &panel.decoded {
        _ if known => None,
        Some(Reply::CurrentDust { dust, limit }) => Some((*dust, *limit)),
        Some(Reply::Result(receipt)) => receipt.resources.as_ref().map(|r| (r.dust, r.dust_limit)),
        _ => None,
    };
    if let Some((dust, limit)) = dust {
        state.balance.dust = Some(dust);
        state.balance.limit = Some(limit);
    }
}

#[allow(clippy::too_many_arguments)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    time: Res<Time<Real>>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    mut lists: Query<(&mut List, &mut pair::Grid)>,
    parents: Query<&ChildOf>,
) {
    let link = owner.play.as_ref().map(|play| &play.link);
    let open = link.is_some_and(|link| link.item_forge_panel().open);
    if let Some(root) = state.window.as_ref().map(|window| window.root)
        && (!open || state.generation != owner.generation())
    {
        if inside(focus.get(), root, &parents) {
            focus.clear();
        }
        commands.entity(root).try_despawn();
        state.window = None;
        state.seen = None;
    }
    let Some(link) = link.filter(|_| open) else {
        return;
    };
    if state.window.is_none() {
        let window = shell::build(&mut commands, &skins);
        state.open(owner.generation(), window, &link.item_forge_panel());
    }
    // A choice can end one read and need the next; more than a few in a frame do not follow.
    for _ in 0..4 {
        if !read(link, &mut state) {
            break;
        }
    }
    let panel = link.item_forge_panel();
    remember(&mut state, &panel);
    result::follow(&mut state, &panel, time.elapsed());
    if !state.touched && state.seen.as_ref() == Some(&panel) {
        return;
    }
    state.touched = false;
    if let Some(mut window) = state.window.take() {
        let draw = Draw {
            skins: &skins,
            panel: &panel,
            state: &state,
        };
        window.show(&mut commands, &draw, &mut lists);
        state.window = Some(window);
    }
    state.seen = Some(panel);
}

/// Does what a button says; `false` when it cannot now.
pub fn perform(owner: &HostOwner, state: &mut State, kind: Kind) -> bool {
    state.touched = true;
    if kind == Kind::Close {
        return state.generation == owner.generation()
            && !owner.input_locked()
            && owner.play.as_ref().is_some_and(|play| {
                play.link
                    .forge_dispatch_bound(&play.link.item_forge_panel(), Intent::Close)
            });
    }
    let Some(link) = acting(owner, state) else {
        return false;
    };
    let current = || link.item_forge_panel();
    // A paid click acts on the price the player saw.
    let paid = |state: &State, intent| {
        state
            .seen
            .as_ref()
            .is_some_and(|seen| link.forge_dispatch_bound(seen, intent))
    };
    match kind {
        Kind::Close => false,
        Kind::HistoryPage(page) => {
            state.history_page = page;
            true
        }
        Kind::ResultNext => {
            let Some(show) = &mut state.result else {
                return false;
            };
            if show.next() {
                return true;
            }
            let serial = show.serial;
            if !link.forge_dispatch_bound(&current(), Intent::Dismiss(serial)) {
                return false;
            }
            state.result = None;
            state.attempt = None;
            true
        }
        Kind::Choose(first, second) => {
            settle(link, state);
            link.forge_dispatch_bound(&current(), Intent::Choose(first, second))
        }
        Kind::Convergence => {
            settle(link, state);
            state.tab.forges(current().operation)
                && link.forge_dispatch_bound(&current(), Intent::Convergence)
        }
        Kind::Boost | Kind::Protect => {
            settle(link, state);
            let intent = if kind == Kind::Boost {
                Intent::Boost
            } else {
                Intent::Protect
            };
            link.forge_dispatch_bound(&current(), intent)
        }
        Kind::Effects => link.forge_dispatch_bound(&current(), Intent::Effects),
        Kind::Submit => {
            let attempt = state
                .seen
                .as_ref()
                .filter(|panel| state.tab.forges(panel.operation) && !panel.forged())
                .and_then(|panel| {
                    let quote = panel.preview.quote.as_ref()?;
                    Some(Attempt {
                        operation: panel.operation,
                        target: state.item(panel.first_item).cloned(),
                        donor: state.item(panel.second_item).cloned(),
                        tier: quote.target_tier,
                        cost: quote.cost,
                    })
                });
            if attempt.is_none() || !paid(state, Intent::Submit) {
                return false;
            }
            state.attempt = attempt;
            // A refusal ends the price, which is then asked for again.
            state.asked = None;
            true
        }
        Kind::Retry => paid(state, Intent::Retry),
        Kind::Convert(operation) => {
            conversion::possible(state, operation) && paid(state, Intent::Convert(operation))
        }
    }
}

/// The player goes on: an old message, the shown tier effects and a refused price end.
fn settle(link: &PlayLink, state: &mut State) {
    state.asked = None;
    state.paged = None;
    let panel = link.item_forge_panel();
    if panel.resource_dialog.content.is_some() && !panel.forged() {
        link.forge_dispatch_bound(&panel, Intent::Dismiss(panel.resource_dialog.serial));
    }
}

/// OTClient's tabs open at any time; the server is asked as soon as it can answer.
pub fn open_tab(owner: &HostOwner, state: &mut State, tab: Tab) {
    if let Some(link) = acting(owner, state) {
        settle(link, state);
        state.tab = tab;
        state.hint.clear();
        state.history_page = 0;
        state.history_owed = tab == Tab::History;
        state.touched = true;
    }
}

fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(Control(kind)) = controls.get(event.entity)
    {
        perform(&owner, &mut state, *kind);
    }
}

fn describe(
    event: On<PointerOver>,
    hints: Query<&Hint>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    if guard.allows(event.entity)
        && let Ok(Hint(text)) = hints.get(event.entity)
        && state.hint != *text
    {
        state.hint.clone_from(text);
        state.touched = true;
    }
}

/// Escape closes the result, or the window.
pub fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let allowed = state
        .window
        .as_ref()
        .is_some_and(|window| guard.allows(window.root));
    let pressed = events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    });
    if !allowed || !pressed {
        return;
    }
    let kind = match &mut state.result {
        Some(show) => {
            show.finish();
            Kind::ResultNext
        }
        None => Kind::Close,
    };
    perform(&owner, &mut state, kind);
}
