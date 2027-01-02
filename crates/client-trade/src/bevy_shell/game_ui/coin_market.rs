//! Tibia Coins for gold: the offers in the tables of the Market, over the retained coin owner.
//! A press sends the terms the player sees once; a trade that is not settled yet stays there to
//! be asked for again.
mod reckon;
mod widgets;
use super::{
    super::{
        owner::{ActivePlay, HostOwner, Phase},
        ui::Skins,
    },
    GameModal,
    dialog::clear_frame,
    modal::ModalGuard,
    parts::{Amount, FillCell},
};
use bevy::{
    ecs::system::SystemParam,
    input::keyboard::KeyboardInput,
    input_focus::InputFocus,
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_ui::market::{CoinOffer, CoinPanel};
use oteryn_client_ui_bevy as source;

/// Tibia trades its coins in packs of this many.
const STEP: u32 = 25;
/// The most coins in one offer.
const MOST: u32 = 64_000;

/// The field of the piece price.
#[derive(Component)]
struct Price;
/// Which amount an amount control sets: that of a table or of the new offer.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
enum Quantity {
    Accept(usize),
    Create,
}
/// A list of the window: the sell offers, the buy offers or the history.
#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
enum Table {
    Offers(usize),
    History,
}
/// A line of the form that follows the typed price and the amount.
#[derive(Clone, Copy, Component)]
enum Sum {
    Gross,
    Fee,
    Total,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Market,
    Own,
    History,
}
impl Tab {
    /// The control of the coin owner that reads the page.
    fn read(self) -> usize {
        match self {
            Self::Market => 0,
            Self::Own => 1,
            Self::History => 8,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Close,
    Open(Tab),
    Accept(usize),
    Cancel(usize),
    Sell(bool),
    Create,
    Retry,
    /// Asks what became of the trade without sending it again.
    Check,
}
#[derive(Component)]
struct Control {
    generation: u64,
    binding: usize,
    revision: u64,
    operation: Operation,
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    binding: usize,
    revision: u64,
    seen: Option<CoinPanel>,
    /// What the window shows of `seen`.
    drawn: Option<CoinPanel>,
    /// A trade is not settled and no question about it is on its way.
    unresolved: bool,
    root: Option<Entity>,
    /// The window in the overlay; it stays while its content is drawn again.
    frame: Option<Entity>,
    tab: Tab,
    buying: bool,
    /// The chosen offer of each table; without a listed one the first row is chosen.
    chosen: [Option<String>; 2],
    /// The amounts of both tables and of the new offer.
    amounts: [u32; 3],
    price: String,
    /// The form starts blank again instead of keeping what its fields hold.
    blank: bool,
    /// A choice changed, so the content is drawn again.
    dirty: bool,
    /// A trade is on its way, and what the server said about the last one.
    trading: bool,
    said: Option<String>,
    /// The page has to be read again.
    due: bool,
    /// The gold counted when the market opened is no longer right after a trade.
    spent: bool,
    /// The further page asked for last, and whether the end of the history is in view.
    asked: String,
    more: bool,
}
impl State {
    fn amount(&mut self, quantity: Quantity) -> Option<&mut u32> {
        self.amounts.get_mut(match quantity {
            Quantity::Accept(side) => side,
            Quantity::Create => 2,
        })
    }
    /// The offers of a table with their numbers in the loaded list: sell offers from the
    /// cheapest, buy offers from the dearest.
    fn rows(&self, side: usize) -> Vec<(usize, CoinOffer)> {
        let own = self.tab == Tab::Own;
        let mut rows: Vec<_> = (self.drawn.iter())
            .filter(|panel| panel.own_quotes == own)
            .flat_map(CoinPanel::offers)
            .enumerate()
            .filter(|(_, offer)| offer.sell == (side == 0))
            .collect();
        rows.sort_by(|(_, a), (_, b)| {
            let order = a.price.cmp(&b.price);
            if side == 0 { order } else { order.reverse() }
        });
        rows
    }
    /// The chosen row of a table, its number in the loaded list and the offer.
    fn choice(&self, side: usize) -> Option<(usize, usize, CoinOffer)> {
        let mut rows = self.rows(side);
        let wanted = self.chosen.get(side).and_then(Option::as_ref);
        let row = wanted
            .and_then(|wanted| rows.iter().position(|(_, offer)| offer.offer == *wanted))
            .unwrap_or(0);
        (row < rows.len()).then(|| {
            let (number, offer) = rows.swap_remove(row);
            (row, number, offer)
        })
    }
}

pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<KeyboardInput>()
        .add_systems(Update, (keyboard, follow, project).chain())
        .add_systems(
            PostUpdate,
            reckon::reckon.after(bevy::text::EditableTextSystems),
        );
}
fn available(owner: &HostOwner) -> bool {
    owner.phase == Phase::Playing
        && !owner.input_locked()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link))
}
fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    }) && available(&owner)
        && state.generation == owner.generation()
        && state.root.is_some_and(|root| guard.allows(root))
        && let (Some(play), Some(panel)) = (&owner.play, &state.seen)
    {
        play.link.coin_market_close_bound(state.binding, panel);
    }
}

/// The fields of the window that are typed into.
#[derive(SystemParam)]
struct Typed<'w, 's> {
    amounts: Query<'w, 's, (&'static Quantity, &'static Amount)>,
    fields: Query<'w, 's, &'static EditableText>,
    prices: Query<'w, 's, &'static EditableText, With<Price>>,
}
impl Typed<'_, '_> {
    /// The amount the player sees, or nothing while typed digits are still on their way.
    fn amount(&self, quantity: Quantity) -> Option<u32> {
        let (_, amount) = self.amounts.iter().find(|(kind, _)| **kind == quantity)?;
        amount.settled(&self.fields)
    }
    fn price(&self) -> Option<u64> {
        let field = self.prices.single().ok()?;
        (!super::super::pending_text::editing(field))
            .then(|| field.value().to_string().parse().ok())
            .flatten()
    }
}

fn activate(
    event: On<Activate>,
    controls: Query<(&Control, Has<InteractionDisabled>)>,
    typed: Typed,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let Ok((control, false)) = controls.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || !available(&owner)
        || control.generation != owner.generation()
        || control.generation != state.generation
        || control.binding != state.binding
        || control.revision != state.revision
    {
        return;
    }
    let (Some(play), Some(panel)) = (&owner.play, state.seen.clone()) else {
        return;
    };
    let number = |row: Option<(usize, usize, CoinOffer)>| row.map(|(_, number, _)| number + 1);
    let sent = match control.operation {
        Operation::Close => {
            play.link.coin_market_close_bound(control.binding, &panel);
            return;
        }
        Operation::Sell(sell) => {
            if state.buying == sell {
                state.buying = !sell;
                state.blank = true;
                state.dirty = true;
            }
            return;
        }
        Operation::Open(tab) => {
            let fields = panel.fields.clone();
            let sent = (play.link).coin_market_bound(control.binding, &panel, tab.read(), fields);
            if sent {
                state.dirty |= state.tab != tab || state.said.is_some();
                state.tab = tab;
                state.asked.clear();
                state.said = None;
            }
            return;
        }
        Operation::Retry => {
            (play.link).coin_market_bound(control.binding, &panel, 7, panel.fields.clone())
        }
        Operation::Check => {
            (play.link).coin_market_bound(control.binding, &panel, 12, panel.fields.clone())
        }
        Operation::Accept(side) => {
            let (Some(amount), Some(row)) = (
                typed.amount(Quantity::Accept(side)),
                number(state.choice(side)),
            ) else {
                return;
            };
            let fields = [amount.to_string(), String::new(), row.to_string()];
            trade(play, control.binding, &panel, 4, fields)
        }
        Operation::Cancel(side) => {
            let Some(row) = number(state.choice(side)) else {
                return;
            };
            let fields = [String::new(), String::new(), row.to_string()];
            trade(play, control.binding, &panel, 5, fields)
        }
        Operation::Create => {
            let (Some(amount), Some(price)) = (typed.amount(Quantity::Create), typed.price())
            else {
                return;
            };
            let fields = [amount.to_string(), price.to_string(), String::new()];
            let side = if state.buying { 3 } else { 2 };
            trade(play, control.binding, &panel, side, fields)
        }
    };
    state.said = None;
    state.dirty = true;
    if sent {
        state.blank |= control.operation == Operation::Create;
        state.trading = true;
    }
}

/// Checks the terms against the panel the player sees and sends exactly these, once.
fn trade(
    play: &ActivePlay,
    binding: usize,
    panel: &CoinPanel,
    review: usize,
    fields: [String; 3],
) -> bool {
    let link = &play.link;
    link.coin_market_bound(binding, panel, review, fields.clone())
        && link.coin_market_snapshot().is_some_and(|(now, reviewed)| {
            now == binding
                && reviewed.reviewed.is_some()
                && link.coin_market_bound(binding, &reviewed, 6, fields)
        })
}

/// Takes the answer to a trade, reads the page again after it and the further pages of a list.
fn follow(owner: NonSend<HostOwner>, mut state: ResMut<State>) {
    let Some(play) = owner.play.as_ref().filter(|_| available(&owner)) else {
        return;
    };
    let Some((binding, panel)) = play.link.coin_market_snapshot() else {
        return;
    };
    if state.root.is_none()
        || binding != state.binding
        || state.generation != owner.generation()
        || panel.pending.is_some()
    {
        return;
    }
    if state.trading {
        state.trading = false;
        state.due = true;
        state.spent = true;
        play.link.store_reload_page();
        state.said = panel.notice().map(str::to_owned);
        state.dirty = true;
    }
    let action = if state.due {
        state.due = false;
        state.asked.clear();
        state.tab.read()
    } else if state.tab == Tab::History {
        if !std::mem::take(&mut state.more)
            || panel.cursor.is_empty()
            || state.asked == panel.cursor
        {
            return;
        }
        state.asked.clone_from(&panel.cursor);
        9
    } else {
        // Both tables show every offer. A refused page is not asked for again.
        if !panel.book_view || panel.offer_cursor.is_empty() || state.asked == panel.offer_cursor {
            return;
        }
        state.asked.clone_from(&panel.offer_cursor);
        14
    };
    (play.link).coin_market_bound(binding, &panel, action, panel.fields.clone());
}

/// The panel as the window shows it. A question on its way changes nothing under rows that are
/// already there, where the last answer stays until the next one; `reckon` stops the buttons.
fn displayed(panel: &CoinPanel, before: Option<&CoinPanel>) -> CoinPanel {
    let mut shown = panel.clone();
    if shown.view.is_some()
        && let Some(before) = before
    {
        shown.pending = None;
        if super::shared::says_waiting(&shown.feedback) {
            shown.feedback.clone_from(&before.feedback);
        }
    }
    shown
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    fields: Query<&EditableText, With<Price>>,
    typed: Query<(), With<EditableText>>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| available(&owner))
        .and_then(|play| play.link.coin_market_snapshot());
    let binding = panel.as_ref().map_or(0, |(binding, _)| *binding);
    let panel = panel.map(|(_, panel)| panel);
    let same_owner = state.binding == binding && state.generation == owner.generation();
    let before = state.drawn.as_ref().filter(|_| same_owner);
    let drawn = panel.as_ref().map(|panel| displayed(panel, before));
    let unresolved =
        (panel.as_ref()).is_some_and(|panel| panel.confirmed.is_some() && panel.pending.is_none());
    if same_owner && state.drawn == drawn && state.unresolved == unresolved && !state.dirty {
        state.seen = panel;
        return;
    }
    if focus.get().is_some_and(|entity| typed.contains(entity)) {
        focus.clear();
    }
    if !same_owner || panel.is_none() {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        // Another opening starts on the offers with a blank form.
        *state = State {
            revision: state.revision,
            amounts: [STEP; 3],
            ..default()
        };
    } else if std::mem::take(&mut state.blank) {
        state.price.clear();
        state.amounts[2] = STEP;
    } else if let Ok(field) = fields.single() {
        state.price = field.value().to_string();
    }
    state.binding = binding;
    state.generation = owner.generation();
    state.revision = state.revision.wrapping_add(1);
    state.seen = panel;
    state.drawn = drawn;
    state.unresolved = unresolved;
    state.dirty = false;
    if state.drawn.is_none() {
        return;
    }
    let frame = if let Some(frame) = state.frame {
        clear_frame(&mut commands, frame);
        frame
    } else {
        let (root, frame) = widgets::shell(&mut commands, &skins);
        state.root = Some(root);
        state.frame = Some(frame);
        frame
    };
    widgets::build(&mut commands, &skins, frame, &state);
}

/// The player's choice of a row, by a press or with the arrow keys.
fn choose(
    event: On<ValueChange<usize>>,
    tables: Query<&Table>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let Ok(Table::Offers(side)) = tables.get(event.source) else {
        return;
    };
    if !guard.allows(event.source) {
        return;
    }
    let chosen = (state.rows(*side).into_iter().nth(event.value)).map(|(_, offer)| offer.offer);
    if let (Some(chosen), Some(place)) = (chosen, state.chosen.get_mut(*side)) {
        *place = Some(chosen);
        if let Some(amount) = state.amount(Quantity::Accept(*side)) {
            *amount = STEP;
        }
    }
}
fn change_amount(
    event: On<ValueChange<u32>>,
    quantities: Query<&Quantity>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.source)
        && let Ok(quantity) = quantities.get(event.source)
        && let Some(amount) = state.amount(*quantity)
    {
        *amount = event.value;
    }
}
fn fill(
    event: On<FillCell>,
    tables: Query<&Table>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    match tables.get(event.list) {
        Ok(Table::Offers(side)) => {
            if let Some((_, offer)) = state.rows(*side).get(event.index) {
                widgets::offer(&mut commands, &skins, event.cell, state.tab, offer);
            }
        }
        Ok(Table::History) => {
            let Some(panel) = &state.drawn else {
                return;
            };
            if let Some(entry) = panel.history.get(event.index) {
                widgets::entry(&mut commands, &skins, event.cell, entry);
            }
            if event.index + 8 >= panel.history.len() {
                state.more = true;
            }
        }
        Err(_) => {}
    }
}
