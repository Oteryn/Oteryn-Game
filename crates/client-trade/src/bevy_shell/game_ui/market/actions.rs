use super::{state::busy, *};
use crate::bevy_shell::pending_text::editing;
use oteryn_client_ui::market::details::Filter;
#[derive(Clone, Copy)]
pub enum Kind {
    Close,
    Coins,
    Funds,
    GetCoins,
    Hands(u8),
    MyLevel,
    MyVocation,
    Potions,
    Search,
    Category(usize),
    Depot(bool),
    /// The option of the class or tier box; the first one sets no limit.
    Class(usize),
    Tier(usize),
    /// A row of the loaded catalogue.
    Item(usize),
    /// A row of the table of a side.
    Offer(usize, usize),
    Sort(usize, usize),
    ClearSearch,
    Catalogue(i32),
    Book(i32),
    Statistics,
    Intent(Intent),
    Browse,
}

pub(super) fn submit(
    owner: &HostOwner,
    state: &mut State,
    action: Action,
    source: Entity,
    fields: &Query<(Entity, &EditableText), With<Search>>,
) {
    state.pending = None;
    if matches!(action.kind, Kind::Search) {
        let Ok((entity, text)) = fields.single() else {
            return;
        };
        if editing(text) {
            state.pending = Some((action, source, entity));
            return;
        }
        perform(owner, state, action, &text.value().to_string());
    } else {
        perform(owner, state, action, "");
    }
}
pub fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<(Entity, &EditableText), With<Search>>,
    guard: ModalGuard,
) {
    let Some((action, source, field)) = state.pending.take() else {
        return;
    };
    if !guard.allows(source) || !guard.allows(field) {
        return;
    }
    let Ok((_, text)) = fields.get(field) else {
        return;
    };
    if editing(text) {
        state.pending = Some((action, source, field));
        return;
    }
    perform(&owner, &mut state, action, &text.value().to_string());
}
pub(super) fn perform(owner: &HostOwner, state: &mut State, action: Action, search: &str) -> bool {
    if state.key != Some(action.key)
        || owner.generation() != action.key.generation
        || owner.input_locked()
    {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    let panel = play.link.market_panel();
    if !panel.open || state.seen.as_ref() != Some(&panel) {
        return false;
    }
    if matches!(action.kind, Kind::Close) {
        play.link.market_cancel_open_book();
        play.link.market_set_open(false);
        return true;
    }
    if !panel.selected {
        return false;
    }
    let mut filter = state
        .want
        .clone()
        .unwrap_or_else(|| panel.details.filter.clone());
    match action.kind {
        Kind::Sort(side, column) => {
            state.sort_by(side, column);
            return true;
        }
        Kind::Offer(side, index) => {
            // A row counts in the order the player sees, not in one not drawn yet.
            if state.dirty {
                return false;
            }
            let rows = state.rows(state.shown.as_ref().unwrap_or(&panel), side);
            let (Some(row), true) = (rows.get(index), side < state.offers.len()) else {
                return false;
            };
            (state.offers[side], state.prices[side]) = (Some(row.offer), row.price);
            state.amounts[side] = 1;
            state.dirty = true;
            return true;
        }
        Kind::Item(index) => return choose_item(play, state, &panel, index),
        Kind::Hands(hand) => {
            let changed = play.link.market_toggle_hands(hand);
            // The weapon positions are looked up page by page, from the first one on.
            if changed && panel.details.page > 0 {
                state.asked_items = None;
                state.want = Some(filter);
            }
            return changed;
        }
        Kind::Search => {
            state.all_weapons = false;
            search_for(play, &panel, &mut filter, search);
        }
        Kind::ClearSearch => {
            filter.search.clear();
            state.search_epoch += 1;
        }
        Kind::Category(index) => {
            if index >= state.category_rows() {
                return false;
            }
            filter.category = index
                .checked_sub(1)
                .and_then(|index| state.categories.get(index))
                .cloned();
            let weapons = index > state.categories.len();
            if state.all_weapons != weapons {
                state.all_weapons = weapons;
                // The same pages can answer both rows, and the list still starts at its top.
                state.items_epoch += 1;
            }
            filter.search.clear();
            filter.forge_class = None;
            filter.forge_tier = None;
            state.search_epoch += 1;
            if !state.all_weapons {
                drop_hands(play, &panel, &filter);
            }
        }
        Kind::Depot(only) => filter.depot_only = only,
        Kind::Class(option) => filter.forge_class = option_value(option),
        Kind::Tier(option) => filter.forge_tier = option_value(option),
        Kind::MyLevel | Kind::MyVocation => {
            if !character_filter(play, state, action, &mut filter) {
                return false;
            }
        }
        _ => return command(owner, play, state, &panel, action),
    }
    state.character_filter = None;
    look_up(play, state, &panel, filter)
}

/// The search covers every category.
fn search_for(play: &ActivePlay, panel: &MarketPanel, filter: &mut Filter, search: &str) {
    filter.search = search.into();
    filter.category = None;
    drop_hands(play, panel, filter);
}

/// The hand filter belongs to the weapon categories; without one its buttons are disabled.
fn drop_hands(play: &ActivePlay, panel: &MarketPanel, filter: &Filter) {
    if let Some(hand) = panel
        .hand_filter
        .filter(|_| !weapons(filter.category.as_deref()))
    {
        play.link.market_toggle_hands(hand);
    }
}

/// The text of the search field. The field tells it once, so a text that cannot be asked for in
/// this frame waits for the driver.
pub(super) fn typed(owner: &HostOwner, state: &mut State, action: Action, search: &str) {
    if perform(owner, state, action, search) {
        return;
    }
    state.dirty = true;
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|_| owner.generation() == action.key.generation)
    else {
        return;
    };
    let panel = play.link.market_panel();
    if !panel.open || !panel.selected {
        return;
    }
    let mut filter = state
        .want
        .clone()
        .unwrap_or_else(|| panel.details.filter.clone());
    state.all_weapons = false;
    search_for(play, &panel, &mut filter, search);
    if filter.valid() {
        state.asked_items = None;
        state.want = Some(filter);
    }
}

fn option_value(option: usize) -> Option<u8> {
    option
        .checked_sub(1)
        .and_then(|value| u8::try_from(value).ok())
}

/// OTClient offers the one-handed and two-handed filters only in these categories.
pub(super) fn weapons(category: Option<&str>) -> bool {
    const WEAPONS: [&str; 6] = [
        "axes",
        "clubs",
        "distance weapons",
        "fist weapons",
        "swords",
        "wands and rods",
    ];
    category.is_some_and(|name| WEAPONS.contains(&name.to_lowercase().as_str()))
}

/// OTClient leaves the class and tier boxes empty in the categories whose items have neither.
pub(super) fn classified(category: Option<&str>) -> bool {
    const PLAIN: [&str; 14] = [
        "Neckwear",
        "Containers",
        "Decorations",
        "Food",
        "Other items",
        "Potions",
        "Rings",
        "Runes",
        "Tools",
        "Ammunition",
        "Premium items",
        "Coin items",
        "Soul cores",
        "Unclassified",
    ];
    category.is_none_or(|name| !PLAIN.contains(&name))
}

/// Reads the catalogue with this filter now, or right after the answer that is on its way.
fn look_up(play: &ActivePlay, state: &mut State, panel: &MarketPanel, filter: Filter) -> bool {
    if !filter.valid() {
        return false;
    }
    state.asked_items = None;
    state.wanted = 0;
    state.changed = true;
    if busy(panel) {
        state.want = Some(filter);
        return true;
    }
    state.want = None;
    play.link
        .market_query(MarketQuery::Catalogue { filter, page: 0 })
}

fn choose_item(play: &ActivePlay, state: &mut State, panel: &MarketPanel, index: usize) -> bool {
    let Some(ware) = state
        .wares
        .get(index)
        .filter(|ware| panel.matches_hand_filter(ware.definition))
        .cloned()
    else {
        return false;
    };
    if busy(panel) {
        state.next = Some(ware.definition);
    } else if !play.link.market_open_catalogue_book(ware.definition) {
        return false;
    }
    state.select(ware);
    true
}

/// Sets the character's level or vocation, or drops that filter when it is set.
fn character_filter(
    play: &ActivePlay,
    state: &mut State,
    action: Action,
    filter: &mut Filter,
) -> bool {
    if matches!(action.kind, Kind::MyLevel) {
        filter.minimum_level = None;
        if filter.maximum_level.take().is_some() {
            return true;
        }
        let Some(level) = play.link.spellbook_actor_level() else {
            let skills = play.link.skill_progress_panel();
            if skills.complete_selected {
                if !skills.pending {
                    play.link.skill_progress_request();
                }
                state.character_filter = Some(action);
            }
            return false;
        };
        filter.maximum_level = Some(u16::try_from(level).unwrap_or(u16::MAX));
        return true;
    }
    if filter.vocation.take().is_some() {
        return true;
    }
    // General Stats includes promotions. Market filters use the base vocation.
    let character = play.link.cyclopedia_character_panel();
    let (hud_vocation, hud_pending) = play.link.own_hud_vocation();
    let vocation = character
        .vocation_id
        .filter(|_| character.target.is_none())
        .or(hud_vocation);
    let family = match vocation {
        Some(1) => 6,
        Some(2 | 3) => 1,
        Some(4 | 5) => 5,
        Some(6 | 7) => 2,
        Some(8 | 9) => 4,
        Some(10 | 11) => 3,
        None if character.selected && character.extensions.vocation => {
            use oteryn_client_runtime::cyclopedia_character::CharacterTab;
            use oteryn_client_ui::cyclopedia_character::Intent;
            let independent = character.request_pending()
                || character.target.is_some()
                || character.tab != CharacterTab::GeneralStats
                || hud_pending;
            let requested = if independent {
                hud_pending || play.link.request_hud_stamina()
            } else {
                play.link
                    .market_character_request(Intent::SelectTab(CharacterTab::GeneralStats))
            };
            if requested {
                state.character_filter = Some(action);
            }
            return false;
        }
        _ => return false,
    };
    filter.vocation = Some(family);
    true
}

/// The buttons that leave the filters alone.
fn command(
    owner: &HostOwner,
    play: &ActivePlay,
    state: &mut State,
    panel: &MarketPanel,
    action: Action,
) -> bool {
    match action.kind {
        Kind::Funds => return play.link.market_request_funds(),
        Kind::GetCoins => return play.link.open_coin_checkout(),
        Kind::Potions => return play.link.market_open_potions(),
        Kind::Coins => {
            return owner.phase == crate::bevy_shell::owner::Phase::Playing
                && !play.view.gameplay_input_blocked(&play.link)
                && play.link.coin_market_open_bound();
        }
        Kind::Statistics if panel.view == MarketView::Browse => {
            if panel.book_definition().is_none() {
                return false;
            }
            // The page opens at once with what the book brought.
            state.details_tab = true;
            state.dirty = true;
        }
        // The offers are still there, so the way back does not wait for a read of the details.
        Kind::Browse if panel.view == MarketView::Browse && state.details_tab => {
            state.details_tab = false;
            state.dirty = true;
            return true;
        }
        _ => {}
    }
    if busy(panel) {
        // A read the window started itself must not swallow the click.
        if matches!(action.kind, Kind::Browse | Kind::Intent(_)) && !panel.trade_pending() {
            state.queued = Some(action.kind);
            // The newer click wins over an item chosen before it.
            state.next = None;
        }
        return false;
    }
    let query = match action.kind {
        Kind::Intent(intent) => {
            state.details_tab = false;
            play.link.market_request(intent);
            return true;
        }
        Kind::Browse if panel.view == MarketView::Browse => {
            state.details_tab = false;
            state.dirty = true;
            return true;
        }
        Kind::Browse => {
            if let Some(definition) = panel.book_definition() {
                MarketQuery::Book {
                    definition,
                    page: 0,
                }
            } else {
                play.link.market_request(Intent::Wares);
                return true;
            }
        }
        Kind::Catalogue(delta) => {
            if delta > 0 && !panel.details.has_next {
                return false;
            }
            MarketQuery::Catalogue {
                filter: panel.details.filter.clone(),
                page: panel.details.page.saturating_add_signed(delta),
            }
        }
        Kind::Book(delta) => {
            let Some(definition) = panel.book_definition() else {
                return false;
            };
            if delta > 0 && !panel.details.book_has_next {
                return false;
            }
            // My offers and history count their own pages; the book starts at its first.
            let page = if panel.view == MarketView::Browse {
                panel.page.saturating_add_signed(delta)
            } else {
                0
            };
            MarketQuery::Book { definition, page }
        }
        Kind::Statistics if panel.view == MarketView::Browse => {
            let Some(definition) = panel.book_definition() else {
                return false;
            };
            MarketQuery::Statistics { definition }
        }
        _ => return false,
    };
    play.link.market_query(query)
}

pub(super) fn finish_character_filter(owner: &HostOwner, state: &mut State) {
    let Some(mut action) = state.character_filter else {
        return;
    };
    let Some(play) = owner.play.as_ref() else {
        return;
    };
    if action.key.generation != owner.generation() || owner.input_locked() {
        state.character_filter = None;
        return;
    }
    let Some(key) = state
        .key
        .filter(|key| key.generation == action.key.generation)
    else {
        state.character_filter = None;
        return;
    };
    if state.seen.as_ref() != Some(&play.link.market_panel()) {
        return;
    }
    action.key = key;
    let (waiting, available) = if matches!(action.kind, Kind::MyLevel) {
        let skills = play.link.skill_progress_panel();
        (skills.pending, skills.complete.is_some())
    } else {
        let stats = play.link.cyclopedia_character_panel();
        let (hud_vocation, hud_pending) = play.link.own_hud_vocation();
        let available =
            hud_vocation.is_some() || (stats.target.is_none() && stats.vocation_id.is_some());
        (hud_pending || (stats.pending && !available), available)
    };
    if !waiting {
        let panel = play.link.market_panel();
        // A market read in flight would refuse the filter; send it after the reply.
        if available && (panel.details.pending.is_some() || panel.pending.is_some()) {
            return;
        }
        state.character_filter = None;
        if available {
            perform(owner, state, action, "");
        }
    }
}

pub fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    fields: Query<(Entity, &EditableText), With<Search>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(action) = actions.get(event.entity)
    {
        submit(&owner, &mut state, *action, event.entity, &fields);
    }
}
