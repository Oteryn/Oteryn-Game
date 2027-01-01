//! The Items tab of the Cyclopedia (`tab/items/items.otui`): categories, filters, the item list
//! with its live search, and the details and loot value of the chosen item.
pub mod captions;
mod drive;
mod equipment;
pub mod show;
mod widgets;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    modal::ModalGuard,
    parts::{FillCell, List, Picture, picture},
};
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui_widgets::{Activate, ValueChange},
};
use captions::caption;
use equipment::Filters;
use oteryn_client_ui::{
    analyser::PriceSource,
    inspection::{InspectedItem, Panel, Request, catalogue},
    quick_loot::{Action as LootAction, QuickLootFilterMode as Mode},
};
use oteryn_client_ui_bevy as source;
use std::collections::BTreeSet;
use widgets::{View, build};

/// OTClient stops an own value at nine digits.
const MAX_VALUE: u64 = 999_999_999;

/// What the player asked the list to show: a category, or a name in all of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Want {
    category: String,
    search: String,
}
impl Want {
    fn is_empty(&self) -> bool {
        self.category.is_empty() && self.search.is_empty()
    }
}

/// The item whose details are on the right.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub id: u32,
    /// The details the server sent.
    item: Option<InspectedItem>,
    /// The details, the market average and the first drop sources are asked for once.
    asked: bool,
    /// Why the server gave no details.
    refused: Option<String>,
    priced: bool,
    traced: bool,
    /// The creatures that drop it, and the cursor of the page on its way.
    drops: Vec<String>,
    drops_after: Option<u16>,
}

#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub enum Toggle {
    Level,
    Vocation,
    OneHand,
    TwoHands,
}

#[derive(Clone, Copy, Component, Debug, PartialEq, Eq)]
pub enum Check {
    Npc,
    Market,
    Track,
    Sale,
    Loot,
}

#[derive(Resource, Default)]
pub struct State {
    pub view: Option<View>,
    pub generation: u64,
    categories: Vec<String>,
    /// The definitions of the listed rows, with their names.
    pub rows: Vec<(u32, String)>,
    want: Want,
    /// The last request for a list, so that a refused one is not repeated by itself.
    asked: Option<Want>,
    /// The list the requests since then leave behind, with its next page.
    left: Option<(Want, Option<u32>)>,
    asked_categories: bool,
    /// A search chooses its first result, as OTClient does.
    choose_first: bool,
    /// The end of the loaded rows is in view.
    at_end: bool,
    /// The page of that end was asked for.
    paging: bool,
    /// The page after the listed rows, once they are shown.
    pub next: Option<u32>,
    /// The drop tracker's orange names changed.
    repaint: bool,
    filters: Filters,
    pub chosen: Option<Chosen>,
    /// Items valued by the market average instead of what a merchant pays.
    pub market: BTreeSet<u32>,
    notice: String,
}

pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<InputFocus>()
        .add_systems(
            Update,
            (window, keyboard, drive::drive, show::show, show::values).chain(),
        );
}

/// Opens and closes the window with the client's state.
fn window(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let generation = owner.generation();
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.inspection_panel())
        .filter(|panel| panel.catalogue_open);
    let open = panel.is_some();
    if let Some(view) = &state.view
        && (!open || state.generation != generation)
    {
        let overlay = view.overlay;
        if focus
            .get()
            .is_some_and(|focused| parents.iter_ancestors(focused).any(|root| root == overlay))
        {
            focus.clear();
        }
        commands.entity(overlay).try_despawn();
        state.view = None;
    }
    // Another window opens the tab for one item, also while it is open for a different one.
    // The details may be here already.
    let asked = panel
        .and(owner.play.as_ref())
        .and_then(|play| play.link.take_catalogue_item())
        .map(|id| Chosen {
            id,
            asked: true,
            ..default()
        });
    if let Some(view) = &state.view {
        if asked.is_some() {
            focus.set(view.categories, FocusCause::Navigated);
            state.chosen = asked;
            state.notice.clear();
        }
        return;
    }
    if !open {
        return;
    }
    let (market, left) = if state.generation == generation {
        // A request from before the window closed may still be refused.
        (std::mem::take(&mut state.market), state.left.take())
    } else {
        default()
    };
    let view = build(&mut commands, &skins, generation);
    focus.set(view.categories, FocusCause::Navigated);
    *state = State {
        view: Some(view),
        generation,
        chosen: asked,
        market,
        left,
        ..default()
    };
}

fn keyboard(
    keys: Res<ButtonInput<KeyCode>>,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    guard: ModalGuard,
) {
    if owner.phase == Phase::Playing
        && !owner.input_locked()
        && let Some(play) = &owner.play
        && let Some(view) = &state.view
        && guard.allows(view.overlay)
        && keys.just_pressed(KeyCode::Escape)
    {
        play.link.item_catalogue_set_open(false);
    }
}

fn fill_category(
    event: On<FillCell>,
    state: Res<State>,
    skins: Res<Skins>,
    mut commands: Commands,
) {
    if let Some(name) = state.categories.get(event.index) {
        commands.spawn((
            source::text(name.clone(), source::font(skins.font.clone(), false)),
            Node {
                margin: UiRect::left(px(3.)),
                ..default()
            },
            ChildOf(event.cell),
        ));
    }
}

/// An item the drop tracker follows has an orange name.
const TRACKED: Color = Color::srgb_u8(255, 152, 84);

fn fill_item(
    event: On<FillCell>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    if event.index + 2 >= state.rows.len() {
        state.at_end = true;
    }
    let Some((id, name)) = state.rows.get(event.index) else {
        return;
    };
    // The catalogue names an item by its definition only, so there is no picture to draw.
    picture(&mut commands, &skins, event.cell, &Picture::Unknown, 32.);
    let tracked = owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.catalogue_loot_options(Some(*id)).1);
    commands
        .spawn((
            source::text(name.clone(), source::font(skins.font.clone(), false)),
            Node {
                margin: UiRect::left(px(4.)),
                ..default()
            },
            ChildOf(event.cell),
        ))
        .try_insert(TextColor(if tracked {
            TRACKED
        } else {
            source::TEXT_COLOR
        }));
}

/// A category starts over: no search and no filters (`selectItemCategory`).
fn category_chosen(
    event: On<ValueChange<usize>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
    mut fields: Query<&mut EditableText>,
) {
    if !guard.allows(event.source) {
        return;
    }
    let Some(category) = state.categories.get(event.value).cloned() else {
        return;
    };
    state.want = Want {
        category,
        search: String::new(),
    };
    state.asked = None;
    state.filters = Filters::default();
    state.choose_first = false;
    state.notice.clear();
    if let Some(view) = &state.view
        && let Ok(mut field) = fields.get_mut(view.search)
    {
        field.editor_mut().set_text("");
    }
}

/// A search looks in every category (`ItemSearch`), which ends the filters of one category.
fn searched(event: On<ValueChange<String>>, guard: ModalGuard, mut state: ResMut<State>) {
    if !guard.allows(event.source) {
        return;
    }
    let search = event.value.trim();
    let too_long = tr!("Search text is too long");
    if catalogue::items(0, 0, search).is_err() {
        state.notice = too_long.into();
        return;
    }
    if state.notice == too_long {
        state.notice.clear();
    }
    if search == state.want.search {
        return;
    }
    state.want = Want {
        category: String::new(),
        search: search.into(),
    };
    state.filters.hands = 0;
    state.filters.class = None;
    state.asked = None;
    state.choose_first = !search.is_empty();
    state.notice.clear();
}

fn cleared(
    event: On<Activate>,
    guard: ModalGuard,
    state: Res<State>,
    mut fields: Query<&mut EditableText>,
) {
    if guard.allows(event.entity)
        && let Some(view) = &state.view
        && let Ok(mut field) = fields.get_mut(view.search)
    {
        field.editor_mut().set_text("");
    }
}

fn item_chosen(event: On<ValueChange<usize>>, guard: ModalGuard, mut state: ResMut<State>) {
    if guard.allows(event.source)
        && let Some((id, _)) = state.rows.get(event.value)
    {
        let id = *id;
        state.choose(id);
    }
}

impl State {
    fn choose(&mut self, id: u32) {
        self.choose_first = false;
        if self.chosen.as_ref().is_none_or(|chosen| chosen.id != id) {
            self.notice.clear();
            self.chosen = Some(Chosen { id, ..default() });
        }
    }
}

fn class_chosen(event: On<ValueChange<usize>>, guard: ModalGuard, mut state: ResMut<State>) {
    if guard.allows(event.source) {
        state.filters.class = event.value.checked_sub(1).map(|class| class as u8);
    }
}

fn toggled(
    event: On<Activate>,
    guard: ModalGuard,
    toggles: Query<&Toggle>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Ok(toggle) = toggles.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) || owner.phase != Phase::Playing {
        return;
    }
    let filters = &mut state.filters;
    match toggle {
        Toggle::Level => filters.level = !filters.level,
        Toggle::Vocation => filters.vocation = !filters.vocation,
        // One kind of weapon switches the other off.
        Toggle::OneHand => filters.hands = u8::from(filters.hands != 1),
        Toggle::TwoHands => filters.hands = if filters.hands == 2 { 0 } else { 2 },
    }
    let filters = state.filters;
    let Some(play) = &owner.play else {
        return;
    };
    let character = play.link.cyclopedia_character_panel();
    // A level-up leaves the retained level stale, so it is read again on every use.
    if filters.level && (*toggle == Toggle::Level || character.general.is_none())
        || filters.vocation && character.vocation_id.is_none()
    {
        play.link.catalogue_character_request(
            oteryn_client_ui::cyclopedia_character::Intent::SelectTab(
                oteryn_client_runtime::cyclopedia_character::CharacterTab::GeneralStats,
            ),
        );
    }
}

fn checked(
    event: On<ValueChange<bool>>,
    guard: ModalGuard,
    checks: Query<&Check>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if !guard.allows(event.source) || owner.phase != Phase::Playing {
        return;
    }
    let (Ok(check), Some(play), Some(id)) = (
        checks.get(event.source),
        &owner.play,
        state.chosen.as_ref().map(|chosen| chosen.id),
    ) else {
        return;
    };
    match check {
        // One of the two sources is always on.
        Check::Npc | Check::Market => {
            if !event.value {
                return;
            }
            if *check == Check::Market {
                state.market.insert(id);
            } else {
                state.market.remove(&id);
            }
            let prices = Prices::read(&play.link, id, *check == Check::Market);
            if prices.own.is_none() {
                play.link
                    .catalogue_choose_price(id, prices.source, prices.result());
            }
        }
        Check::Track => {
            play.link.catalogue_loot_preference(id, true, event.value);
            state.repaint = true;
        }
        Check::Sale => play.link.catalogue_loot_preference(id, false, event.value),
        Check::Loot => {
            let mode = loot_mode(&play.link.quick_loot_panel());
            play.link.quick_loot_action(if event.value {
                LootAction::Add {
                    mode,
                    definition: id,
                }
            } else {
                LootAction::Remove {
                    mode,
                    definition: id,
                }
            });
        }
    }
}

impl State {
    /// The source chosen for the item, also before the last login; behind an own value the one
    /// chosen on this page.
    fn by_market(&self, link: &crate::play::PlayLink, id: u32) -> bool {
        match link.catalogue_price(id).3 {
            Some(PriceSource::Market) => true,
            Some(PriceSource::Merchant) => false,
            _ => self.market.contains(&id),
        }
    }
}

fn loot_mode(loot: &oteryn_client_ui::quick_loot::Panel) -> Mode {
    loot.active_filter_mode.unwrap_or(Mode::Skip)
}

/// What the chosen item is worth, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Prices {
    market: Option<u64>,
    merchant: Option<u64>,
    own: Option<u64>,
    source: PriceSource,
}
impl Prices {
    fn read(link: &crate::play::PlayLink, id: u32, by_market: bool) -> Self {
        let (market, merchant, value, source) = link.catalogue_price(id);
        Self {
            market,
            merchant,
            own: value.filter(|_| source == Some(PriceSource::Own)),
            source: if by_market {
                PriceSource::Market
            } else {
                PriceSource::Merchant
            },
        }
    }
    /// The own value first, then the chosen source, then the other one (`showItemPrice`).
    fn result(&self) -> Option<u64> {
        self.own.or(if self.source == PriceSource::Market {
            self.market.filter(|price| *price > 0).or(self.merchant)
        } else {
            self.merchant.filter(|price| *price > 0).or(self.market)
        })
    }
}

/// The own value counts while it is typed; an empty field returns to the chosen source.
fn valued(
    event: On<ValueChange<String>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut fields: Query<&mut EditableText>,
) {
    let (Some(play), Some(id)) = (&owner.play, state.chosen.as_ref().map(|chosen| chosen.id))
    else {
        return;
    };
    if !guard.allows(event.source) || owner.phase != Phase::Playing {
        return;
    }
    let by_market = state.by_market(&play.link, id);
    let prices = Prices::read(&play.link, id, by_market);
    let digits: String = event.value.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        if prices.own.is_some() {
            let default = Prices {
                own: None,
                ..prices
            };
            play.link
                .catalogue_choose_price(id, prices.source, default.result());
        }
        return;
    }
    let value = digits.parse().unwrap_or(MAX_VALUE).min(MAX_VALUE);
    if value.to_string() != event.value
        && let Ok(mut field) = fields.get_mut(event.source)
    {
        field.editor_mut().set_text(&value.to_string());
    }
    if prices.own != Some(value) {
        // The own value replaces the source, which counts again once the field is empty.
        if by_market && !state.market.contains(&id) {
            state.market.insert(id);
        }
        play.link
            .catalogue_choose_price(id, PriceSource::Own, Some(value));
    }
}

/// Closes the Cyclopedia and opens the quick loot containers.
fn manage_containers(event: On<Activate>, guard: ModalGuard, owner: NonSend<HostOwner>) {
    if guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && let Some(play) = &owner.play
        && play.link.quick_loot_panel().selected
    {
        play.link.item_catalogue_set_open(false);
        play.link.discovery_open(98);
    }
}
