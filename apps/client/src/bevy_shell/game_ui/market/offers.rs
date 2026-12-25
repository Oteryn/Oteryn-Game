//! Offer editing uses the retained market intents and the currently displayed server rows.
mod widgets;
use super::widgets::{FilterApply, FilterDepot, FilterEditor, FilterKind};
use super::*;
use bevy::ui::InteractionDisabled;
use oteryn_client_ui::market::{
    details::DepotCount,
    market::{self, MarketRow},
};
pub(super) use widgets::{editor, list, select_button};
#[derive(Clone, Copy, Component)]
struct Control {
    key: Key,
    operation: Operation,
}
#[derive(Clone, Copy)]
enum Operation {
    Select(usize),
    Cancel,
    Accept,
    Create,
    Sell(bool),
}
#[derive(Clone, Copy, Component, PartialEq, Eq)]
pub(super) enum Field {
    Amount,
    Price,
    Quantity,
}
#[derive(Component)]
enum Preview {
    Summary,
    PriceWarning,
}
#[derive(Resource, Default)]
struct Pending(Option<(Entity, Control, Vec<Entity>)>);
#[derive(Resource, Default)]
struct Anonymity {
    generation: Option<u64>,
    enabled: bool,
}
impl Anonymity {
    fn value(&self, generation: u64) -> bool {
        self.generation == Some(generation) && self.enabled
    }
}
#[derive(Component)]
struct Anonymous(Key);
#[derive(Component)]
struct AnonymousIndicator;

#[derive(Resource, Default)]
pub(super) struct PendingFilter(pub Option<(Key, Entity)>);
pub(super) fn install(app: &mut App) {
    app.init_resource::<Pending>()
        .init_resource::<Anonymity>()
        .init_resource::<PendingFilter>()
        .add_systems(
            PostUpdate,
            (finish, validate, sync_anonymity, finish_filter)
                .chain()
                .after(bevy::text::EditableTextSystems),
        );
}
pub(super) fn current(owner: &HostOwner, state: &State, key: Key) -> Option<MarketPanel> {
    let play = owner.play.as_ref()?;
    let panel = play.link.market_panel();
    (state.key == Some(key)
        && key.generation == owner.generation()
        && owner.phase == crate::bevy_shell::owner::Phase::Playing
        && !owner.modal_active()
        && !play.view.gameplay_input_blocked(&play.link)
        && panel.open
        && panel.selected
        && !play.link.market_shortcut_busy()
        && panel.pending.is_none()
        && panel.details.pending.is_none()
        && state.seen.as_ref() == Some(&panel))
    .then_some(panel)
}
fn selected<'a>(state: &State, panel: &'a MarketPanel) -> Option<&'a MarketRow> {
    panel.rows.get(state.offer?).filter(|row| {
        panel.offer_selectable(row) && row.amount > 0 && row.price > 0 && matches!(row.side, 1 | 2)
    })
}
fn limit(panel: &MarketPanel, row: &MarketRow) -> u32 {
    let maximum = row.amount.min(64_000);
    if row.side == 1 {
        panel.sale_limit(row.definition, maximum)
    } else {
        maximum
    }
}
fn amount(panel: &MarketPanel, row: &MarketRow, value: &str) -> Option<u32> {
    let maximum = limit(panel, row);
    if maximum == 0 {
        return None;
    }
    Some(value.trim().parse::<u32>().ok()?.clamp(1, maximum))
}
/// The open item owns the form; the listed page can hold other wares. A chosen ware
/// whose book is still opening owns the title already, so nothing can be offered yet.
fn open_item(state: &State, panel: &MarketPanel) -> Option<u32> {
    panel.book_definition().filter(|definition| {
        panel.view == MarketView::Browse
            && state
                .selected
                .as_ref()
                .is_none_or(|ware| ware.definition == *definition)
    })
}
/// A complete offer for the open item, before its depot stock is checked.
fn draft(
    state: &State,
    panel: &MarketPanel,
    quantity: &str,
    price: &str,
    anonymous: bool,
) -> Option<market::MarketRequest> {
    let request = market::MarketRequest {
        action: if state.sell.unwrap_or(panel.sell) {
            6
        } else {
            5
        },
        definition: open_item(state, panel)?,
        offer: [0; 16],
        amount: quantity.trim().parse().ok()?,
        price: price.trim().parse().ok()?,
        anonymous,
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
fn side_enabled(state: &State, panel: &MarketPanel, sell: bool) -> bool {
    panel.view == MarketView::Browse
        && (!sell
            || stock_unknown(state, panel)
            || open_item(state, panel)
                .is_some_and(|definition| panel.sale_limit(definition, 1) > 0))
}
fn required(operation: Operation) -> &'static [Field] {
    match operation {
        Operation::Create => &[Field::Amount, Field::Price],
        Operation::Accept => &[Field::Quantity],
        Operation::Cancel | Operation::Select(_) | Operation::Sell(_) => &[],
    }
}
fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    fields: Query<(Entity, &Field, &EditableText)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut pending: ResMut<Pending>,
    guard: ModalGuard,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    let Some(panel) = current(&owner, &state, control.key).filter(|_| guard.allows(event.entity))
    else {
        return;
    };
    pending.0 = None;
    match control.operation {
        Operation::Select(index) => {
            if state.offer != Some(index)
                && panel.view != MarketView::History
                && panel
                    .rows
                    .get(index)
                    .is_some_and(|row| panel.offer_selectable(row))
            {
                state.offer = Some(index);
                state.dirty = true;
            }
        }
        Operation::Sell(sell) => {
            if side_enabled(&state, &panel, sell) {
                state.sell = Some(sell);
                if sell && let Some(play) = &owner.play {
                    play.link.market_request_sale_stock(&panel);
                }
            }
        }
        operation => {
            let mut editors = Vec::new();
            for needed in required(operation) {
                let Some((entity, _, _)) = fields.iter().find(|(_, field, _)| *field == needed)
                else {
                    return;
                };
                editors.push(entity);
            }
            pending.0 = Some((event.entity, *control, editors));
        }
    }
}
fn finish(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut pending: ResMut<Pending>,
    anonymity: Res<Anonymity>,
    fields: Query<(Entity, &Field, &EditableText)>,
    controls: Query<&Control>,
    guard: ModalGuard,
) {
    let Some((source, control, editors)) = pending.0.take() else {
        return;
    };
    let Some(panel) = current(&owner, &state, control.key) else {
        return;
    };
    if !guard.allows(source) || !controls.get(source).is_ok_and(|c| c.key == control.key) {
        return;
    }
    let mut values = Vec::new();
    for (entity, expected) in editors.iter().zip(required(control.operation)) {
        let Ok((_, field, text)) = fields.get(*entity) else {
            return;
        };
        if field != expected || !guard.allows(*entity) {
            return;
        }
        if editing(text) {
            pending.0 = Some((source, control, editors));
            return;
        }
        values.push(text.value().to_string());
    }
    let Some(play) = &owner.play else {
        return;
    };
    match control.operation {
        Operation::Create => {
            let [quantity, price] = values.as_slice() else {
                return;
            };
            let Some(request) = draft(
                &state,
                &panel,
                quantity,
                price,
                anonymity.value(owner.generation()),
            )
            .filter(|request| stocked(&panel, request)) else {
                return;
            };
            play.link.market_create_bound(&panel, request);
        }
        Operation::Accept => {
            let Some(row) = selected(&state, &panel) else {
                return;
            };
            let [quantity] = values.as_slice() else {
                return;
            };
            if let Some(amount) = amount(&panel, row, quantity) {
                play.link.market_accept_bound(&panel, row, amount);
            }
        }
        Operation::Cancel => {
            let Some(row) = selected(&state, &panel).filter(|_| panel.view == MarketView::Own)
            else {
                return;
            };
            let Some(index) = oteryn_client_ui::market::visible_rows(&panel)
                .iter()
                .position(|index| Some(*index) == state.offer)
            else {
                return;
            };
            play.link.market_select_offer(index);
            if play.link.market_panel().selected_offer == Some(row.offer) {
                play.link.market_request(Intent::CancelOffer);
            }
        }
        Operation::Select(_) | Operation::Sell(_) => {}
    }
}

fn validate(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    controls: Query<(Entity, &Control, Has<InteractionDisabled>)>,
    mut fields: Query<(&Field, &mut EditableText)>,
    mut preview: Query<(&Preview, &mut Text)>,
    anonymity: Res<Anonymity>,
) {
    let Some(key) = state.key else {
        return;
    };
    let panel = current(&owner, &state, key);
    if let Some(panel) = &panel
        && let Some(row) = selected(&state, panel)
    {
        for (field, mut text) in &mut fields {
            if *field == Field::Quantity
                && !editing(&text)
                && let Some(amount) = amount(panel, row, &text.value().to_string())
                && text.value().to_string() != amount.to_string()
            {
                text.editor_mut().set_text(&amount.to_string());
            }
        }
    }
    let value = |wanted| {
        fields
            .iter()
            .find(|(field, _)| **field == wanted)
            .filter(|(_, text)| !editing(text))
            .map(|(_, text)| text.value().to_string())
    };
    let piece_price = value(Field::Price);
    let drafted = panel.as_ref().and_then(|panel| {
        draft(
            &state,
            panel,
            &value(Field::Amount)?,
            piece_price.as_deref()?,
            anonymity.value(owner.generation()),
        )
    });
    let request =
        drafted.filter(|request| panel.as_ref().is_some_and(|panel| stocked(panel, request)));
    let warning = panel.as_ref().and_then(|panel| {
        let definition = open_item(&state, panel)?;
        let stats = panel.details.statistics.as_ref()?;
        if stats.definition != definition {
            return None;
        }
        let average = u128::from(stats.average?);
        let price = piece_price.as_deref()?.trim().parse::<u64>().ok()?;
        let scaled_price = u128::from(price) * 100;
        // soc-008 applies the Tibia trading manual's 25% deviation to draft prices with strict bounds.
        (price > 0 && (scaled_price < average * 75 || scaled_price > average * 125))
            .then_some("Piece price is far from the market average.")
    });
    for (kind, mut text) in &mut preview {
        if matches!(kind, Preview::PriceWarning) {
            let message = warning.unwrap_or_default();
            if text.0 != message {
                text.0 = message.into();
            }
            continue;
        }
        text.0 = if let Some(request) = request {
            let gross = u128::from(request.amount) * u128::from(request.price);
            // Same accepted placement rule as gameplay/economy::market::placement_fee.
            let fee = (gross * 25 / 1000).clamp(20, 2_500_000);
            if request.action == 6 {
                format!(
                    "Sell offer · Item value: {gross} gold · Fee: {fee} gold · Debit now: {fee} gold · Net if filled: {} gold",
                    gross as i128 - fee as i128
                )
            } else {
                format!(
                    "Buy offer · Item value: {gross} gold · Fee: {fee} gold · Debit now: {} gold",
                    gross + fee
                )
            }
        } else if drafted.is_some() {
            if panel
                .as_ref()
                .is_some_and(|panel| stock_unknown(&state, panel))
            {
                oteryn_client_ui::tr!(
                    "Depot stock for this item is not loaded. Choose Sell to check it."
                )
            } else {
                oteryn_client_ui::tr!("You do not have that many of this item in your depot.")
            }
            .into()
        } else {
            "Enter an item, amount (1–64000) and price ≥ 1; total ≤ 999999999999 gold.".into()
        };
    }
    for (entity, control, disabled) in &controls {
        let enabled = panel.as_ref().is_some_and(|panel| {
            control.key == key
                && match control.operation {
                    Operation::Create => request.is_some(),
                    Operation::Accept => {
                        panel.view == MarketView::Browse
                            && selected(&state, panel).is_some_and(|row| {
                                value(Field::Quantity)
                                    .and_then(|value| amount(panel, row, &value))
                                    .is_some()
                            })
                    }
                    Operation::Cancel => {
                        panel.view == MarketView::Own && selected(&state, panel).is_some()
                    }
                    Operation::Select(index) => {
                        panel.view != MarketView::History
                            && panel
                                .rows
                                .get(index)
                                .is_some_and(|row| panel.offer_selectable(row))
                    }
                    Operation::Sell(sell) => side_enabled(&state, panel, sell),
                }
        });
        if enabled && disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        } else if !enabled && !disabled {
            commands.entity(entity).try_insert(InteractionDisabled);
        }
    }
}

pub(super) fn anonymity(commands: &mut Commands, skin: &Skins, parent: Entity, key: Key) {
    let checkbox = commands
        .spawn((
            source::checkbox(source::checkbox_row(false)),
            Anonymous(key),
            Name::new("market.create.anonymous"),
        ))
        .observe(change_anonymity)
        .id();
    commands.entity(parent).add_child(checkbox);
    let indicator = commands
        .spawn((
            source::checkbox_indicator(skin.unchecked.clone()),
            AnonymousIndicator,
        ))
        .id();
    commands.entity(checkbox).add_child(indicator);
    let caption = commands
        .spawn(source::button_caption("Anonymous offer", skin.font.clone()))
        .id();
    commands.entity(checkbox).add_child(caption);
}
fn change_anonymity(
    event: On<bevy::ui_widgets::ValueChange<bool>>,
    controls: Query<&Anonymous>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut anonymity: ResMut<Anonymity>,
    guard: ModalGuard,
) {
    if guard.allows(event.source)
        && let Ok(control) = controls.get(event.source)
        && current(&owner, &state, control.0).is_some()
    {
        anonymity.generation = Some(owner.generation());
        anonymity.enabled = event.value;
    }
}
fn sync_anonymity(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    anonymity: Res<Anonymity>,
    skin: Res<Skins>,
    controls: Query<(Entity, &Anonymous)>,
    mut indicators: Query<&mut ImageNode, With<AnonymousIndicator>>,
) {
    let enabled = anonymity.value(owner.generation());
    for (entity, control) in &controls {
        if enabled && control.0.generation == owner.generation() {
            commands.entity(entity).try_insert(bevy::ui::Checked);
        } else {
            commands.entity(entity).remove::<bevy::ui::Checked>();
        }
    }
    for mut indicator in &mut indicators {
        indicator.image = if enabled {
            skin.checked.clone()
        } else {
            skin.unchecked.clone()
        };
    }
}

fn optional_number<T: std::str::FromStr>(value: &str) -> Option<Option<T>> {
    if value.trim().is_empty() {
        Some(None)
    } else {
        value.trim().parse().ok().map(Some)
    }
}
// Bevy injects the independent editor, checkbox, action and modal queries together.
#[allow(clippy::too_many_arguments)]
fn finish_filter(
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut pending: ResMut<PendingFilter>,
    guard: ModalGuard,
    fields: Query<(Entity, &FilterEditor, &EditableText)>,
    search: Query<(Entity, &EditableText), With<Search>>,
    depot: Query<(Entity, &FilterDepot, Has<bevy::ui::Checked>)>,
    controls: Query<&FilterApply>,
) {
    let Some((key, source)) = pending.0.take() else {
        return;
    };
    if !guard.allows(source) || !controls.get(source).is_ok_and(|c| c.0 == key) {
        return;
    }
    let Some(panel) = current(&owner, &state, key) else {
        return;
    };
    let (Ok((search_id, search)), Ok((depot_id, depot, checked))) =
        (search.single(), depot.single())
    else {
        return;
    };
    if fields.iter().count() != 4 + usize::from(panel.details.presentation_selected)
        || depot.0 != key
        || !guard.allows(depot_id)
        || !guard.allows(search_id)
        || fields
            .iter()
            .any(|(id, field, _)| field.key != key || !guard.allows(id))
    {
        return;
    }
    let editing = |text: &EditableText| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    };
    if editing(search) || fields.iter().any(|(_, _, text)| editing(text)) {
        pending.0 = Some((key, source));
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let mut filter = panel.details.filter;
    filter.search = search.value().to_string();
    filter.depot_only = checked;
    let invalid = || {
        play.link
            .market_filter_error(oteryn_client_ui::tr!("Enter valid catalogue filter values"));
    };
    for (_, field, text) in &fields {
        let value = text.value().to_string();
        match field.kind {
            FilterKind::Vocation => {
                let Some(value) = optional_number(&value) else {
                    return invalid();
                };
                filter.vocation = value;
            }
            FilterKind::Minimum => {
                let Some(value) = optional_number(&value) else {
                    return invalid();
                };
                filter.minimum_level = value;
            }
            FilterKind::Maximum => {
                let Some(value) = optional_number(&value) else {
                    return invalid();
                };
                filter.maximum_level = value;
            }
            FilterKind::Forge => {
                let Some(value) = optional_number(&value) else {
                    return invalid();
                };
                filter.forge_class = value;
            }
            FilterKind::Tier => {
                let Some(value) = optional_number(&value) else {
                    play.link
                        .market_filter_error("Enter a forge tier from 0 to 255 or leave it blank.");
                    return;
                };
                filter.forge_tier = value;
            }
        }
    }
    if filter.valid() {
        play.link
            .market_query(MarketQuery::Catalogue { filter, page: 0 });
    } else {
        invalid();
    }
}
