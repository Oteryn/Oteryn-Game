//! Taking, creating and cancelling offers. Every step uses the panel the player sees; the depot,
//! the gold and the settlement stay with the server.
pub mod widgets;
use super::{
    super::{dialog::Controls, parts::Amount},
    state::limit,
    *,
};
use crate::bevy_shell::pending_text::editing;
use bevy::{ecs::system::SystemParam, ui::InteractionDisabled, ui_widgets::ValueChange};
use oteryn_client_ui::market::{details::DepotCount, market};
use std::sync::Arc;
pub(super) use widgets::{browse, personal};

#[derive(Clone, Copy, Component)]
struct Control {
    key: Key,
    operation: Operation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Accept(usize),
    Cancel(usize),
    Create,
    Sell(bool),
}
/// The field of the piece price.
#[derive(Component)]
pub struct Price;
/// Which amount an amount control sets.
#[derive(Clone, Copy, Component, PartialEq, Eq)]
enum Quantity {
    Accept(usize),
    Create,
}
/// The amount controls with the fields that are typed into.
#[derive(SystemParam)]
struct Amounts<'w, 's> {
    controls: Query<'w, 's, (&'static Quantity, &'static Amount)>,
    fields: Query<'w, 's, &'static EditableText>,
}
impl Amounts<'_, '_> {
    /// Whether the player sees the amount that would be sent.
    fn settled(&self, quantity: Quantity) -> bool {
        self.controls
            .iter()
            .filter(|(kind, _)| **kind == quantity)
            .all(|(_, amount)| amount.settled(&self.fields).is_some())
    }
}
/// A line of the form that follows the typed price and the amount.
#[derive(Clone, Copy, Component)]
pub enum Preview {
    Gross,
    Fee,
    Total,
    Hint,
    Warning,
}
#[derive(Resource, Default)]
struct Pending(Option<(Entity, Control)>);

pub fn install(app: &mut App) {
    app.init_resource::<Pending>().add_systems(
        PostUpdate,
        (finish, validate)
            .chain()
            .after(bevy::text::EditableTextSystems),
    );
}
/// The panel of an open window that the player can use, with or without a request on its way.
fn usable(owner: &HostOwner, state: &State, key: Key) -> Option<MarketPanel> {
    let play = owner.play.as_ref()?;
    let panel = play.link.market_panel();
    (state.key == Some(key)
        && key.generation == owner.generation()
        && owner.phase == crate::bevy_shell::owner::Phase::Playing
        && !owner.input_locked()
        && !play.view.gameplay_input_blocked(&play.link)
        && panel.open
        && panel.selected)
        .then_some(panel)
}
pub(super) fn current(owner: &HostOwner, state: &State, key: Key) -> Option<MarketPanel> {
    let play = owner.play.as_ref()?;
    usable(owner, state, key).filter(|panel| {
        !play.link.market_shortcut_busy()
            && panel.pending.is_none()
            && panel.details.pending.is_none()
            && state.seen.as_ref() == Some(panel)
    })
}
/// The open item owns the form; the listed page can hold other wares. A chosen ware
/// whose book is still opening owns the title already, so nothing can be offered yet.
fn open_item(state: &State, panel: &MarketPanel) -> Option<u32> {
    panel.book_definition().filter(|definition| {
        panel.view == MarketView::Browse
            && state.next.is_none()
            && state
                .selected
                .as_ref()
                .is_none_or(|ware| ware.definition == *definition)
    })
}
fn selling(state: &State) -> bool {
    state.sell.unwrap_or(true)
}
/// A complete offer for the open item, before its depot stock is checked.
fn draft(state: &State, panel: &MarketPanel, price: u64) -> Option<market::MarketRequest> {
    let request = market::MarketRequest {
        action: if selling(state) { 6 } else { 5 },
        definition: open_item(state, panel)?,
        offer: [0; 16],
        amount: state.create_amount,
        price,
        anonymous: state.anonymous,
        page: 0,
    };
    market::encode_request(request).ok()?;
    Some(request)
}
fn stocked(panel: &MarketPanel, request: &market::MarketRequest) -> bool {
    request.action != 6 || panel.sale_limit(request.definition, request.amount) >= request.amount
}
fn stock_unknown(state: &State, panel: &MarketPanel) -> bool {
    open_item(state, panel)
        .is_some_and(|definition| panel.details.depot_count(definition) == DepotCount::Unknown)
}
/// What the server takes from the bank when the offer is made: the fee, and the price of a
/// purchase.
fn cost(sell: bool, gross: u64) -> u64 {
    fee(gross).saturating_add(if sell { 0 } else { gross })
}
/// Whether the bank covers the offer; before the gold is counted the server decides.
fn affordable(panel: &MarketPanel, request: &market::MarketRequest) -> bool {
    let gross = request.price.saturating_mul(u64::from(request.amount));
    state::bank(panel).is_none_or(|bank| cost(request.action == 6, gross) <= bank)
}
/// How many pieces the form can offer: the depot bounds a sale, the gold in the bank a purchase
/// and the fee of both.
fn creatable(state: &State, panel: &MarketPanel, price: u64) -> u32 {
    const MOST: u32 = 64_000;
    let Some(definition) = open_item(state, panel) else {
        return 0;
    };
    let sell = selling(state);
    let most = match panel.details.depot_count(definition) {
        DepotCount::Known(units) if sell => units.min(MOST),
        _ => MOST,
    };
    let Some(bank) = state::bank(panel).filter(|_| price > 0) else {
        return most;
    };
    // The cost only grows with the amount, so the last covered amount is searched for.
    let (mut covered, mut above) = (0, most.saturating_add(1));
    while covered + 1 < above {
        let middle = covered + (above - covered) / 2;
        if cost(sell, price.saturating_mul(u64::from(middle))) <= bank {
            covered = middle;
        } else {
            above = middle;
        }
    }
    covered
}
/// The amount for the chosen offer of a table, from the slider beside it.
fn accepted(state: &State, panel: &MarketPanel, side: usize) -> Option<(market::MarketRow, u32)> {
    open_item(state, panel)?;
    let (_, row) = state.chosen(panel, side)?;
    let maximum = limit(panel, &row);
    (maximum > 0).then(|| {
        let amount = state.amounts.get(side).copied().unwrap_or(1);
        (row, amount.clamp(1, maximum))
    })
}
fn enabled(state: &State, panel: &MarketPanel, operation: Operation, price: Option<u64>) -> bool {
    match operation {
        Operation::Accept(side) => accepted(state, panel, side).is_some(),
        Operation::Cancel(side) => {
            panel.view == MarketView::Own
                && state
                    .chosen(panel, side)
                    .is_some_and(|(_, row)| row.state == 1)
        }
        Operation::Create => price
            .and_then(|price| draft(state, panel, price))
            .is_some_and(|request| stocked(panel, &request) && affordable(panel, &request)),
        Operation::Sell(_) => open_item(state, panel).is_some(),
    }
}

fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut pending: ResMut<Pending>,
    amounts: Amounts,
    guard: ModalGuard,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(panel) = current(&owner, &state, control.key).filter(|_| guard.allows(event.entity))
    else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    pending.0 = None;
    match control.operation {
        // The price field can still hold keys on their way.
        Operation::Create => pending.0 = Some((event.entity, *control)),
        // So can the amount; `finish` sends the offer once the amount has arrived.
        Operation::Accept(side) if !amounts.settled(Quantity::Accept(side)) => {
            pending.0 = Some((event.entity, *control));
        }
        Operation::Accept(side) => {
            if let Some((row, amount)) = accepted(&state, &panel, side) {
                play.link.market_accept_bound(&panel, &row, amount);
            }
        }
        Operation::Cancel(side) => {
            if enabled(&state, &panel, control.operation, None)
                && let Some((_, row)) = state.chosen(&panel, side)
            {
                play.link.market_cancel_offer(row.offer);
            }
        }
        Operation::Sell(sell) => {
            if enabled(&state, &panel, control.operation, None) && selling(&state) != sell {
                state.sell = Some(sell);
                state.clear_form();
            }
            if sell {
                play.link.market_request_sale_stock(&panel);
            }
        }
    }
}
fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut pending: ResMut<Pending>,
    fields: Query<(Entity, &EditableText), With<Price>>,
    controls: Query<&Control>,
    amounts: Amounts,
    guard: ModalGuard,
) {
    let Some((source, control)) = pending.0.take() else {
        return;
    };
    let Some(panel) = current(&owner, &state, control.key) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if !guard.allows(source) || !controls.get(source).is_ok_and(|c| c.key == control.key) {
        return;
    }
    if let Operation::Accept(side) = control.operation {
        if !amounts.settled(Quantity::Accept(side)) {
            pending.0 = Some((source, control));
        } else if let Some((row, amount)) = accepted(&state, &panel, side) {
            play.link.market_accept_bound(&panel, &row, amount);
        }
        return;
    }
    let Ok((field, text)) = fields.single() else {
        return;
    };
    if !guard.allows(field) {
        return;
    }
    if editing(text) || !amounts.settled(Quantity::Create) {
        pending.0 = Some((source, control));
        return;
    }
    let request = text
        .value()
        .to_string()
        .parse()
        .ok()
        .and_then(|price| draft(&state, &panel, price))
        .filter(|request| stocked(&panel, request) && affordable(&panel, request));
    if let Some(request) = request
        && play.link.market_create_bound(&panel, request)
    {
        state.clear_form();
    }
}

fn change_amount(
    event: On<ValueChange<u32>>,
    controls: Query<&Quantity>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.source) {
        return;
    }
    match controls.get(event.source) {
        Ok(Quantity::Create) => state.create_amount = event.value,
        Ok(Quantity::Accept(side)) => {
            if let Some(amount) = state.amounts.get_mut(*side) {
                *amount = event.value;
            }
        }
        Err(_) => {}
    }
}
fn change_anonymity(event: On<ValueChange<bool>>, mut state: ResMut<State>, guard: ModalGuard) {
    if guard.allows(event.source) {
        state.anonymous = event.value;
    }
}

/// The accepted placement rule of gameplay/economy::market::placement_fee.
pub(in crate::bevy_shell::game_ui) fn fee(gross: u64) -> u64 {
    u64::try_from(u128::from(gross) * 25 / 1000)
        .unwrap_or(u64::MAX)
        .clamp(20, 2_500_000)
}

fn warning(state: &State, panel: &MarketPanel, price: u64) -> Option<&'static str> {
    let stats = panel.details.statistics.as_ref()?;
    if Some(stats.definition) != open_item(state, panel) {
        return None;
    }
    let average = u128::from(stats.average?);
    let scaled = u128::from(price) * 100;
    // soc-008 applies the Tibia trading manual's 25% deviation to draft prices with strict bounds.
    (price > 0 && (scaled < average * 75 || scaled > average * 125))
        .then(|| super::widgets::term("Piece price is far from the market average."))
}

// The form reads its field and writes the labels, the slider and the buttons together.
#[allow(clippy::too_many_arguments)]
fn validate(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    controls: Controls<Control>,
    fields: Query<&EditableText, With<Price>>,
    mut amounts: Query<(Entity, &Quantity, &mut Amount)>,
    mut preview: Query<(&Preview, &mut Text)>,
    mut bounds: Local<Option<(Entity, u32)>>,
) {
    let Some(key) = state.key else {
        return;
    };
    let panel = current(&owner, &state, key);
    // The sums and the hints stay while the server is asked; only the buttons wait.
    let shown = usable(&owner, &state, key)
        .and_then(|_| state.shown.clone())
        .or_else(|| panel.clone());
    let price = fields
        .single()
        .ok()
        .filter(|text| !editing(text))
        .and_then(|text| text.value().to_string().parse::<u64>().ok());
    if let (Some(panel), Some(play)) = (&panel, &owner.play)
        && price.is_some()
        && selling(&state)
        && stock_unknown(&state, panel)
        && state.asked_stock != panel.book_definition()
    {
        state.asked_stock = panel.book_definition();
        play.link.market_request_sale_stock(panel);
        return;
    }
    if panel.is_some()
        && let Some(panel) = &shown
    {
        let maximum = creatable(&state, panel, price.unwrap_or(0));
        if let Some((entity, _, mut amount)) = amounts
            .iter_mut()
            .find(|(_, quantity, _)| **quantity == Quantity::Create)
            && *bounds != Some((entity, maximum))
        {
            *bounds = Some((entity, maximum));
            let value = amount.value();
            amount.limit(maximum.min(1), maximum, value, no_total());
            state.create_amount = amount.value();
        }
    }
    let drafted = shown
        .as_ref()
        .zip(price)
        .and_then(|(panel, price)| draft(&state, panel, price).map(|request| (panel, request)));
    let gross = drafted.map(|(_, request)| request.price * u64::from(request.amount));
    let charge = gross.map(fee);
    let sum = gross.zip(charge).map(|(gross, fee)| {
        if selling(&state) {
            i128::from(gross) - i128::from(fee)
        } else {
            i128::from(gross) + i128::from(fee)
        }
    });
    let beyond = shown.is_some()
        && price.is_some_and(|price| {
            u128::from(price) * u128::from(state.create_amount) > u128::from(state::MOST_GOLD)
        });
    // With none in the depot the amount stays at zero, so there is no complete offer to check.
    let none_owned = shown.as_ref().is_some_and(|panel| {
        price.is_some()
            && selling(&state)
            && open_item(&state, panel)
                .is_some_and(|item| panel.details.depot_count(item) == DepotCount::Known(0))
    });
    let lacking = || oteryn_client_ui::tr!("You do not have that many of this item in your depot.");
    let poor =
        || oteryn_client_ui::tr!("The gold in your bank does not cover this offer and its fee.");
    let hint = drafted.and_then(|(panel, request)| {
        if stocked(panel, &request) {
            (!affordable(panel, &request)).then(poor)
        } else if stock_unknown(&state, panel) {
            Some(super::widgets::term("Counting the items in your depot…"))
        } else {
            Some(lacking())
        }
    });
    // With too little gold the amount stays at zero, so there is no complete offer either.
    let short = shown.as_ref().is_some_and(|panel| {
        !none_owned
            && open_item(&state, panel).is_some()
            && price.is_some_and(|price| {
                price > 0
                    && state::bank(panel).is_some_and(|bank| cost(selling(&state), price) > bank)
            })
    });
    let hint = hint
        .or_else(|| none_owned.then(lacking))
        .or_else(|| short.then(poor));
    for (kind, mut text) in &mut preview {
        let number = |value: Option<u64>| super::super::shared::grouped(value.unwrap_or(0));
        let next = match kind {
            Preview::Gross | Preview::Total if beyond => super::widgets::term("TOO LARGE").into(),
            Preview::Gross => signed(gross.unwrap_or(0).into()),
            Preview::Fee => number(charge),
            Preview::Total => signed(sum.unwrap_or(0)),
            Preview::Hint => hint.unwrap_or_default().into(),
            Preview::Warning => shown
                .as_ref()
                .zip(price)
                .and_then(|(panel, price)| warning(&state, panel, price))
                .unwrap_or_default()
                .into(),
        };
        if text.0 != next {
            text.0 = next;
        }
    }
    for (entity, control, disabled, waiting) in &controls {
        let allows = |panel: &Option<MarketPanel>| {
            control.key == key
                && panel
                    .as_ref()
                    .is_some_and(|panel| enabled(&state, panel, control.operation, price))
        };
        if allows(&panel) {
            if disabled || waiting {
                commands
                    .entity(entity)
                    .try_remove::<(InteractionDisabled, source::Waiting)>();
            }
        } else if panel.is_none() && allows(&shown) {
            // It waits for the answer and looks the same.
            if !disabled || !waiting {
                commands
                    .entity(entity)
                    .try_insert((InteractionDisabled, source::Waiting));
            }
        } else if !disabled || waiting {
            commands
                .entity(entity)
                .try_insert(InteractionDisabled)
                .try_remove::<source::Waiting>();
        }
    }
}

/// A sum with its sign, as `convertGold` of OTClient's `game_market` writes it.
pub(in crate::bevy_shell::game_ui) fn signed(sum: i128) -> String {
    let digits = super::super::shared::grouped(u64::try_from(sum.unsigned_abs()).unwrap_or(0));
    match sum.signum() {
        1 => format!("+{digits}"),
        -1 => format!("-{digits}"),
        _ => digits,
    }
}

/// The form has its own lines for the sums.
fn no_total() -> Arc<dyn Fn(u32) -> String + Send + Sync> {
    Arc::new(|_| String::new())
}
