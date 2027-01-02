//! Source-shaped NPC trade controls over retained, server-issued quotes.
//! The window floats: opening it does not stop world movement.
use super::{
    super::{gameplay_dialogs::popup::context_caption, owner::HostOwner, ui::Skins},
    modal::ModalGuard,
    parts::HoverText,
};
use bevy::{input_focus::InputFocus, prelude::*, text::EditableText, ui_widgets::Activate};
use oteryn_client_ui::npc_shop::{LiveShop, NpcTradeSide, Quote};
use oteryn_client_ui_bevy as source;
pub mod amount;
pub mod conversation;
pub mod frame;
pub mod goods;
mod menu;
pub mod sales;
mod submission;
pub mod widgets;
#[derive(Component)]
pub struct Panel;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Search,
    Amount,
}
#[derive(Component, Clone, Copy)]
pub struct Action {
    pub generation: u64,
    pub kind: Kind,
}
#[derive(Clone, Copy)]
pub enum Kind {
    Side(NpcTradeSide),
    Select(Quote),
    /// The entries of an offer's right-click menu.
    LookAt(Quote),
    InspectAt(Quote),
    /// Opens the menu of the orders and checks.
    Options,
    Trade,
    Look,
    ClearSearch,
    SellAll,
    Close,
    IgnoreCapacity,
    OnlyOwned,
    BuyInBackpacks,
    IncludeEquipped,
    SortName,
    SortWeight,
    SortPrice,
    OpenBackpack,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    Price,
    Weight,
}
pub struct RenderedOffers {
    sell_items: std::collections::BTreeSet<u32>,
    pub shop: LiveShop,
    pub side: Option<NpcTradeSide>,
    pub query: String,
    pub selection: Option<Quote>,
    pub rows: Vec<Quote>,
    sort: Sort,
}

#[derive(Resource, Default)]
pub struct State {
    pub generation: Option<u64>,
    pub selection: Option<Quote>,
    pub side: Option<NpcTradeSide>,
    pub query: String,
    pub feedback: String,
    pub widgets: Option<widgets::Widgets>,
    pub rendered: Option<RenderedOffers>,
    pub sort: Sort,
    /// The amount field starts again for the goods just chosen.
    pub reset_amount: bool,
    /// The goods the player chose are gone and the choice moved to other goods by itself.
    /// Nothing is sold until the player chooses again.
    pub moved: bool,
    /// What the line texts were last made from.
    pub lines: Option<goods::Shown>,
    pub sale_inventory: Option<sales::Sale>,
    pub sales: std::collections::VecDeque<Quote>,
    pub pending: Option<submission::Pending>,
    pub conversation: conversation::Ui,
}
impl State {
    fn selling_all(&self) -> bool {
        !self.sales.is_empty() || self.sale_inventory.is_some()
    }
    /// Ends the running Sell All.
    fn stop_sales(&mut self) {
        self.sales.clear();
        self.sale_inventory = None;
    }
    /// A new request; neither an old answer nor why the last words were not said hides its own.
    fn clear_feedback(&mut self) {
        self.feedback.clear();
        self.conversation.clear_feedback();
    }
    fn sale_unchosen(&self) -> bool {
        self.moved && self.side == Some(NpcTradeSide::Sell)
    }
}
pub fn install(app: &mut App) {
    conversation::install(app);
    app.init_resource::<State>()
        .init_resource::<frame::Portrait>()
        .add_systems(
            Update,
            (project, conversation::project, frame::project, frame::hints).chain(),
        )
        .add_systems(
            PostUpdate,
            submission::finish.after(bevy::text::EditableTextSystems),
        );
}
pub fn perform(owner: &mut HostOwner, state: &mut State, action: Action, amount: &str) -> bool {
    if action.generation != owner.generation() || owner.input_locked() {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    if matches!(action.kind, Kind::Close) {
        let visible = play.link.npc_window_is_open();
        conversation::close(&play.link, state);
        return visible;
    }
    if !play.link.npc_shop_is_open() {
        return false;
    }
    let panel = play.link.npc_shop_panel();
    if !panel.live.selected && !panel.selected {
        return false;
    }
    if panel.pending || panel.live.pending {
        return false;
    }
    match action.kind {
        Kind::Side(side) => {
            state.side = Some(side);
            state.selection = None;
            state.moved = false;
            true
        }
        Kind::ClearSearch => {
            state.query.clear();
            true
        }
        Kind::SortPrice | Kind::SortName | Kind::SortWeight => {
            state.sort = match action.kind {
                Kind::SortPrice => Sort::Price,
                Kind::SortWeight => Sort::Weight,
                _ => Sort::Name,
            };
            state.rendered = None;
            true
        }
        Kind::Select(quote) => {
            if !panel
                .live
                .filtered_quotes(state.side, &state.query)
                .contains(&quote)
            {
                return false;
            }
            state.selection = Some(quote);
            state.moved = false;
            state.reset_amount = true;
            state.clear_feedback();
            true
        }
        Kind::IgnoreCapacity | Kind::OnlyOwned | Kind::BuyInBackpacks | Kind::IncludeEquipped => {
            let mut options = panel.live.options;
            match action.kind {
                Kind::IgnoreCapacity => options.ignore_capacity = !options.ignore_capacity,
                Kind::OnlyOwned => options.only_owned = !options.only_owned,
                Kind::BuyInBackpacks if state.side == Some(NpcTradeSide::Buy) => {
                    options.buy_in_backpacks = !options.buy_in_backpacks;
                }
                Kind::IncludeEquipped
                    if state.side == Some(NpcTradeSide::Sell) && !state.selling_all() =>
                {
                    options.ignore_equipped = !options.ignore_equipped;
                }
                _ => return false,
            }
            play.link.npc_shop_options(options)
        }
        Kind::LookAt(quote) => {
            if !panel.selected || !panel.live.quotes().contains(&quote) {
                return false;
            }
            play.link.npc_shop_look_request(quote);
            state.clear_feedback();
            true
        }
        Kind::InspectAt(quote) => {
            panel.live.quotes().contains(&quote) && play.link.item_catalogue_show(quote.item)
        }
        Kind::OpenBackpack => play.link.npc_shop_open_backpack(),
        Kind::SellAll => {
            if !panel.selected || state.side != Some(NpcTradeSide::Sell) || state.selling_all() {
                return false;
            }
            let mut seen = std::collections::BTreeSet::new();
            state.sales = sales::eligible(&panel)
                .filter(|quote| seen.insert(quote.item))
                .collect();
            if let Some(first) = state.sales.pop_front() {
                let sent = play.link.npc_sell_all_request(first);
                state.sale_inventory =
                    sent.then(|| sales::Sale::new(first, panel.live.quote_sale_owned(first)));
                if sent {
                    state.clear_feedback();
                } else {
                    state.sales.clear();
                }
                sent
            } else {
                false
            }
        }
        Kind::Trade | Kind::Look => {
            let Some(quote) = state
                .selection
                .filter(|quote| panel.live.quotes().contains(quote))
            else {
                return false;
            };
            match action.kind {
                Kind::Trade => {
                    if state.sale_unchosen() {
                        return false;
                    }
                    let Some(amount) = oteryn_client_ui::npc_shop::parse_amount(amount) else {
                        state.feedback = context_caption(
                            "Amount must be a positive integer within this offer's limit.",
                            "Wpisz liczbę dodatnią w granicach tej oferty.",
                        )
                        .into();
                        return false;
                    };
                    if !panel.live.selected || !panel.live.can_trade(quote, amount) {
                        state.feedback = context_caption(
                            "This amount exceeds the offer limit or current backpack capacity.",
                            "Tyle nie mieści się w ofercie albo w plecaku.",
                        )
                        .into();
                        return false;
                    }
                    play.link.npc_trade_request(quote, amount);
                }
                Kind::Look if panel.selected => play.link.npc_shop_look_request(quote),
                _ => return false,
            }
            state.clear_feedback();
            true
        }
        Kind::Close | Kind::Options => false,
    }
}
pub fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut editors: submission::Editors,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    if matches!(action.kind, Kind::Options) {
        return;
    }
    if matches!(action.kind, Kind::Trade | Kind::Look) {
        submission::request(&mut owner, &mut state, event.entity, *action, &editors);
        return;
    }
    state.pending = None;
    if perform(&mut owner, &mut state, *action, "1") && matches!(action.kind, Kind::ClearSearch) {
        for (_, field, mut text) in &mut editors {
            if matches!(field, Field::Search) {
                text.pending_edits.clear();
                text.pending_paste = None;
                text.editor_mut().set_text("");
            }
        }
    }
}
#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    pub static CATALOGUE_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn catalogue_rows(
    shop: &LiveShop,
    side: Option<NpcTradeSide>,
    query: &str,
    sort: Sort,
) -> Vec<Quote> {
    #[cfg(any(test, feature = "test-support"))]
    CATALOGUE_PASSES.with(|passes| passes.set(passes.get() + 1));
    let mut rows = shop.filtered_quotes(side, query);
    goods::sort(shop, side, sort, &mut rows);
    rows
}

// One retained model, its fields and source widget entities compose this floating panel.
#[allow(clippy::too_many_arguments)]
pub fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut editors: Query<(&Field, &mut EditableText)>,
    panels: Query<Entity, With<Panel>>,
    mut focus: ResMut<InputFocus>,
    ancestry: Query<&ChildOf>,
    mut text: Query<&mut Text, Without<goods::Line>>,
    mut lines: Query<(&goods::Line, &mut Text, &mut TextColor)>,
    controls: Query<(Entity, &Action)>,
    (mut quantity, mut hovers): (amount::Projection, Query<&mut HoverText>),
) {
    let current = owner
        .play
        .as_ref()
        .filter(|play| play.link.npc_window_is_open());
    let Some(play) = current else {
        for panel in &panels {
            clear_focus(panel, &mut focus, &ancestry);
            commands.entity(panel).despawn();
        }
        *state = State::default();
        return;
    };
    let panel = play.link.npc_shop_panel();
    let generation = owner.generation();
    let fresh = state.generation != Some(generation);
    if fresh {
        for panel in &panels {
            clear_focus(panel, &mut focus, &ancestry);
            commands.entity(panel).despawn();
        }
        *state = State {
            generation: Some(generation),
            side: Some(NpcTradeSide::Buy),
            ..default()
        };
        state.widgets = Some(widgets::build(
            &mut commands,
            &skins,
            generation,
            panel.live.options_selected,
        ));
    }
    sales::advance(&mut state, &owner, &play.link, &panel);
    if panel.live.weight_pending.is_none() {
        let needed = state
            .selection
            .filter(|q| !panel.live.weights.contains_key(&q.item))
            .or_else(|| {
                panel.live.quotes().into_iter().find(|q| {
                    Some(q.side) == state.side && !panel.live.weights.contains_key(&q.item)
                })
            });
        if let Some(quote) = needed {
            play.link.npc_request_weight(quote);
        }
    }
    let quotes = &panel.live.window.offers;
    if panel.live.window.open.is_some()
        && !quotes.is_empty()
        && !quotes.iter().any(|quote| Some(quote.side) == state.side)
    {
        state.side = Some(
            if quotes.iter().any(|quote| quote.side == NpcTradeSide::Buy) {
                NpcTradeSide::Buy
            } else {
                NpcTradeSide::Sell
            },
        );
        state.moved |= state.selection.take().is_some();
    }
    let mut amount = "1".to_owned();
    if !fresh {
        for (field, value) in &editors {
            match field {
                Field::Search if !submission::editing(value) => {
                    state.query = value.value().to_string()
                }
                Field::Search => {}
                Field::Amount => amount = value.value().to_string(),
            }
        }
    }
    let Some(widgets) = state.widgets else {
        return;
    };
    let State {
        rendered,
        sort,
        side,
        query,
        selection,
        ..
    } = &mut *state;
    let changed_rows = match rendered.as_mut() {
        Some(shown)
            if (*sort != Sort::Weight || shown.shop.weights == panel.live.weights)
                && shown.shop.window == panel.live.window
                && (*side == Some(NpcTradeSide::Buy)
                    || (shown.shop.options.only_owned == panel.live.options.only_owned
                        && shown.shop.includes_equipment() == panel.live.includes_equipment()))
                && shown.side == *side
                && shown.query == *query
                && shown.selection == *selection =>
        {
            widgets::inventory_changed_rows(shown, &panel.live)
        }
        _ => Some(catalogue_rows(&panel.live, *side, query, *sort)),
    };
    if let Some(rows) = &changed_rows {
        let clicked = state.selection.is_some()
            && state.rendered.as_ref().map(|shown| shown.selection) != Some(state.selection);
        // A sale out of a closed bag shows no count here, so its goods stay chosen.
        let keep = clicked || amount::hides_stock(&owner, &panel.live);
        let chosen = goods::pick(&panel.live, state.selection, keep, rows);
        if !state
            .selection
            .zip(chosen)
            .is_some_and(|(old, new)| goods::same_goods(old, new))
        {
            state.reset_amount = true;
            state.moved |= state.selection.is_some();
        }
        state.selection = chosen;
    }
    let replacing_rows = changed_rows.is_some();
    if let Some(rows) = changed_rows {
        let pictures = goods::pictures(&panel.live, &play.link, &rows);
        commands.entity(widgets.rows).despawn_children();
        widgets::rows(
            &mut commands,
            &skins,
            widgets.rows,
            generation,
            &rows,
            &panel.live,
            &pictures,
            state.selection,
        );
        commands.entity(widgets.chosen).despawn_children();
        if let Some(quote) = state.selection {
            let appearance = pictures.get(&quote.item).copied();
            widgets::artwork(
                &mut commands,
                &skins,
                widgets.chosen,
                appearance,
                quote.count,
            );
        }
        state.lines = Some(goods::shown(&panel.live));
        state.rendered = Some(RenderedOffers {
            sell_items: quotes
                .iter()
                .filter(|offer| offer.side == NpcTradeSide::Sell && offer.count == 1)
                .map(|offer| offer.item_definition_ref)
                .collect(),
            shop: panel.live.clone(),
            sort: state.sort,
            side: state.side,
            query: state.query.clone(),
            selection: state.selection,
            rows,
        });
    }
    if state.lines != Some(goods::shown(&panel.live)) {
        state.lines = Some(goods::shown(&panel.live));
        goods::relabel(&panel.live, &mut lines);
    }
    let limit = amount::limit(&owner, &state, &panel);
    for (field, mut editor) in &mut editors {
        if *field == Field::Amount {
            amount::settle(&mut state, &panel.live, limit, &mut editor);
            amount = editor.value().to_string();
        }
    }
    quantity.update(
        &mut commands,
        widgets.amount,
        limit,
        oteryn_client_ui::npc_shop::parse_amount(&amount),
    );
    for (entity, action) in &controls {
        // The query still sees controls whose despawn was queued above.
        if action.generation != generation
            || replacing_rows && matches!(action.kind, Kind::Select(_))
        {
            continue;
        }
        let supported = match action.kind {
            Kind::Close => true,
            _ if panel.pending || panel.live.pending || state.pending.is_some() => false,
            Kind::InspectAt(_) => play.link.inspection_panel().selected,
            Kind::Look => panel.selected && state.selection.is_some(),
            Kind::LookAt(_) => panel.selected,
            Kind::BuyInBackpacks => {
                panel.live.options_selected
                    && panel.live.selected
                    && state.side == Some(NpcTradeSide::Buy)
            }
            Kind::IncludeEquipped => {
                panel.live.options_selected
                    && panel.selected
                    && state.side == Some(NpcTradeSide::Sell)
                    && !state.selling_all()
            }
            Kind::SellAll => {
                panel.selected
                    && state.side == Some(NpcTradeSide::Sell)
                    && state.rendered.as_ref().is_some_and(|shown| {
                        panel.live.sale_entries().any(|entry| {
                            let id = entry.item_definition_ref.get();
                            !panel.sale_exclusions.contains(&id) && shown.sell_items.contains(&id)
                        })
                    })
            }
            Kind::Trade => {
                panel.live.selected
                    && !state.sale_unchosen()
                    && state.selection.is_some_and(|quote| {
                        oteryn_client_ui::npc_shop::parse_amount(&amount)
                            .is_some_and(|amount| panel.live.can_trade(quote, amount))
                    })
            }
            _ => true,
        };
        if supported {
            commands
                .entity(entity)
                .remove::<bevy::ui::InteractionDisabled>();
        } else {
            commands
                .entity(entity)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        if let Kind::Side(side) = action.kind {
            if Some(side) == state.side {
                commands.entity(entity).try_insert(bevy::ui::Checked);
            } else {
                commands.entity(entity).remove::<bevy::ui::Checked>();
            }
        }
    }
    let selling = state.side == Some(NpcTradeSide::Sell);
    quantity.show(widgets.sell_all, selling);
    if selling && let Ok(mut hover) = hovers.get_mut(widgets.sell_all) {
        let about = sales::summary(&panel);
        if hover.0 != about {
            hover.0 = about;
        }
    }
    let mut status = if !state.conversation.feedback().is_empty() {
        state.conversation.feedback().to_owned()
    } else if !play.link.npc_shop_is_open() {
        String::new()
    } else if !state.feedback.is_empty() {
        state.feedback.clone()
    } else if panel.selected
        && (panel.pending || panel.feedback.is_some() || panel.result.is_some())
    {
        let mut status = oteryn_client_ui::npc_shop::panel_text(&panel);
        if !panel.pending
            && panel.feedback.is_some()
            && panel.result.as_ref().is_some_and(|result| {
                result.disposition == oteryn_session::NpcIntentDisposition::Stale
            })
            && !panel.live.feedback.is_empty()
        {
            status.push('\n');
            status.push_str(&panel.live.feedback);
        }
        status
    } else if !panel.live.feedback.is_empty() {
        panel.live.feedback.clone()
    } else {
        String::new()
    };
    let mut add = |line: &str| {
        if !status.is_empty() {
            status.push('\n');
        }
        status.push_str(line);
    };
    if play.link.npc_shop_is_open()
        && let Some(purchase) = panel.live.purchase_text()
    {
        add(&purchase);
    }
    if play.link.npc_shop_is_open() && state.sale_unchosen() && state.selection.is_some() {
        add(tr!("Choose the goods to sell."));
    }
    quantity.show(widgets.status, !status.is_empty());
    let mut write = |entity, value: String| {
        if let Ok(mut caption) = text.get_mut(entity)
            && caption.0 != value
        {
            caption.0 = value;
        }
    };
    write(widgets.status, status);
    let amount = oteryn_client_ui::npc_shop::parse_amount(&amount);
    let (price, mut about) = match (state.selection, amount) {
        (Some(quote), Some(amount)) => (
            panel.live.purchase_price(quote, amount).to_string(),
            panel.live.total(quote, amount),
        ),
        (Some(_), None) => (
            "-".into(),
            context_caption(
                "Enter an amount within the offer limit",
                "Wpisz liczbę w granicach oferty",
            )
            .to_owned(),
        ),
        (None, _) => (
            "0".into(),
            context_caption("Select goods", "Wybierz towar").to_owned(),
        ),
    };
    write(widgets.price, price);
    let weight = state
        .selection
        .zip(amount)
        .and_then(|(quote, amount)| panel.live.total_weight(quote, amount));
    if let Some(weight) = weight {
        about.push_str(&format!(
            "\n{} {}.{:02} oz",
            context_caption("Weight", "Waga"),
            weight / 100,
            weight % 100
        ));
    }
    if let Some(free) = panel.live.free_capacity {
        about.push_str(&format!(
            "\n{} {}.{:02} oz",
            context_caption("Free", "Wolny udźwig"),
            free / 100,
            free % 100
        ));
    }
    if let Ok(mut hover) = hovers.get_mut(widgets.price_row)
        && hover.0 != about
    {
        hover.0 = about;
    }
    let balance = goods::funds(&panel.live)
        .map(|funds| funds.to_string())
        .unwrap_or_else(|| context_caption("Unknown", "Nieznane").into());
    write(widgets.balance, balance);
    write(
        widgets.trade_caption,
        if selling {
            context_caption("Sell", "Sprzedaj")
        } else {
            context_caption("Buy", "Kup")
        }
        .into(),
    );
}
fn clear_focus(panel: Entity, focus: &mut InputFocus, ancestry: &Query<&ChildOf>) {
    let mut current = focus.get();
    while let Some(entity) = current {
        if entity == panel {
            focus.clear();
            return;
        }
        current = ancestry.get(entity).ok().map(ChildOf::parent);
    }
}
