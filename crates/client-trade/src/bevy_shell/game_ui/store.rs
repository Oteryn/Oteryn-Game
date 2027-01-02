//! The Store of OTClient's modules/game_store over the retained catalogue, purchase and
//! coin-transfer owners: categories and search left, the products or the history right, the coins
//! below, and its boxes over the window.
mod actions;
pub mod art;
pub mod extensions;
mod filter;
pub mod notices;
pub mod offers;
mod widgets;
use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    dialog::{Controls, hold},
    modal::ModalGuard,
    shared::says_waiting,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::InputFocus, prelude::*, text::EditableText, ui::InteractionDisabled,
    ui_widgets::Activate,
};
use oteryn_client_runtime::{
    cui3::store::cosmetic_tokens,
    cui3::store::{CoinHistoryPage, StoreCataloguePage, StoreHistoryPage, browse::Category},
};
use oteryn_client_ui::{
    purchase_history,
    store::{self, StorePanel},
};
use oteryn_client_ui_bevy as source;
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    generation: u64,
    pub revision: u64,
}
#[derive(Clone, Copy, Component)]
pub struct Action {
    pub key: Key,
    pub kind: Kind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Buy,
    /// Another amount of the shown product, by its place on the page.
    BuyOther(usize),
    Cancel,
    Category(usize),
    ClearSearch,
    Close,
    CoinCheckout,
    Confirm,
    /// The Ok of a box.
    Dismiss,
    /// Shows only the transactions that fit the typed words and days.
    Filter,
    GiftControl(usize),
    HirelingSex(u8),
    History(bool),
    HistoryBack,
    Ledger(bool),
    /// A product of the home page, which opens it among the products.
    Open(usize),
    Page(i8),
    Product(usize),
    Products,
    RetryPurchase,
    Search,
    Sort(u8),
    TokenPayment,
    Transfer,
    ValidateName,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Products,
    History,
    Ledger,
}
/// The windows that OTClient opens over the Store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dialog {
    #[default]
    None,
    Rename,
    Transfer,
}
/// What the server has been asked about the gift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gifting {
    Quote,
    Transfer,
}
/// The places of the typed texts.
pub const HIRELING: usize = 0;
pub const SEX: usize = 1;
pub const NEW_NAME: usize = 2;
pub const SEARCH: usize = 3;
pub const RECIPIENT: usize = 4;
/// The words, the first and the last day of the history's filter.
pub const WORDS: usize = 5;
pub const SINCE: usize = 6;
pub const UNTIL: usize = 7;
pub const FIELDS: usize = 8;
#[derive(Component)]
pub struct Overlay;
#[derive(Component)]
pub struct Field(pub usize);
#[derive(Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub store: StorePanel,
    pub history: purchase_history::Panel,
    pub coin_checkout: bool,
}
impl Snapshot {
    pub fn read(link: &crate::play::PlayLink) -> Self {
        Self {
            store: link.store_panel(),
            history: link.discovery_panel().history,
            coin_checkout: link.coin_checkout_available(),
        }
    }
}
pub struct Confirmation {
    pub quote: StoreCataloguePage,
    pub fields: [String; FIELDS],
}
#[derive(Resource, Default)]
pub struct State {
    pub key: Option<Key>,
    seen: Option<Snapshot>,
    /// What the window shows of `seen`.
    drawn: Option<Snapshot>,
    pub root: Option<Entity>,
    body: Option<Entity>,
    pub page: Page,
    /// The history whose filter stands in the fields.
    filtered: Page,
    /// The typed days are no days.
    misdated: bool,
    pub dialog: Dialog,
    pub confirmation: Option<Confirmation>,
    pub fields: [String; FIELDS],
    /// The coins to transfer.
    pub coins: u32,
    /// The offer the typed purchase details belong to.
    pub offer: Option<String>,
    pub categories: Vec<Category>,
    /// The names of the offers seen so far, for the history.
    pub titles: BTreeMap<String, String>,
    purchases: Pages<StoreHistoryPage>,
    ledger: Pages<CoinHistoryPage>,
    /// The new name the server checks before the purchase.
    renaming: Option<String>,
    gifting: Option<Gifting>,
    /// A purchase was sent and the player has not closed its result.
    pub bought: bool,
    gift_notice: bool,
    processing_hidden: bool,
    /// The gift of a purchase the player has clicked, while it opens.
    opening: Option<Timer>,
    /// The message the player has closed.
    read: Option<String>,
    pub dirty: bool,
    pub pending: Option<(Action, Entity)>,
}
/// The pages of a history that came from the server: it only leads on, so the way back is kept.
struct Pages<T> {
    pages: Vec<T>,
    at: usize,
    next: bool,
    seen: Option<T>,
}
impl<T> Default for Pages<T> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            at: 0,
            next: false,
            seen: None,
        }
    }
}
impl<T: Clone + PartialEq> Pages<T> {
    fn take(&mut self, page: Option<&T>) {
        let Some(page) = page.filter(|page| self.seen.as_ref() != Some(page)) else {
            return;
        };
        if !std::mem::take(&mut self.next) {
            self.pages.clear();
        }
        self.pages.push(page.clone());
        self.at = self.pages.len() - 1;
        self.seen = Some(page.clone());
    }
    pub fn shown(&self) -> Option<&T> {
        self.pages.get(self.at)
    }
    /// Shows the next page, asking for it when it is not here yet. `None` when the server is not
    /// on the last page any more, so the history has to start again.
    pub fn forward(&mut self, ask: impl FnOnce() -> bool) -> Option<bool> {
        if self.at + 1 < self.pages.len() {
            self.at += 1;
            return Some(true);
        }
        if self.seen.as_ref() != self.pages.last() {
            return None;
        }
        self.next = ask();
        Some(self.next)
    }
    pub fn first(&mut self) {
        self.next = false;
        self.at = 0;
        self.pages.truncate(1);
    }
}
pub fn install(app: &mut App) {
    extensions::register_art(app);
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Startup, setup.after(super::setup))
        .add_systems(Update, (keyboard, project, widgets::wait).chain())
        .add_systems(
            PostUpdate,
            (actions::finish, extensions::name_feedback)
                .chain()
                .after(bevy::text::EditableTextSystems),
        )
        .add_systems(
            Update,
            (extensions::rotate_banners, extensions::open_gift).after(project),
        );
}
fn setup(mut commands: Commands) {
    commands.spawn((
        Overlay,
        GameModal,
        crate::bevy_shell::ui::window_layout::WindowLayer("store"),
        GlobalZIndex(158),
        sheet::styled(
            "store.overlay",
            Node {
                display: Display::None,
                ..default()
            },
        ),
    ));
}
/// The snapshot as the window shows it. A question on its way changes nothing around products or
/// transactions that are already there; `widgets::wait` stops the buttons. A purchase, a gift
/// and a new name have boxes that say how far they are.
fn displayed(state: &State, snapshot: &Snapshot) -> Snapshot {
    let mut shown = snapshot.clone();
    let store = &mut shown.store;
    store.token_balance_refresh = false;
    store.balance_refresh = false;
    let listed = match state.page {
        Page::Products => store.browser.page.is_some(),
        Page::History => state.purchases.shown().is_some(),
        Page::Ledger => state.ledger.shown().is_some(),
    };
    if listed
        && state.dialog == Dialog::None
        && state.renaming.is_none()
        && state.gifting.is_none()
        && store.confirmed_purchase.is_none()
    {
        store.pending = false;
        store.pending_action = 0;
        store.background = false;
        store.home_banners_pending = false;
        store.inbox_query_pending = None;
        store.retained_feedback = None;
        store.browser = std::mem::take(&mut store.browser).without_pending();
        shown.history.pending = false;
        if state.page != Page::Products {
            store.coin_history.pending = false;
            // The window keeps its own page.
            store.page = store::StorePage::default();
            // What the last answer said stays until the next one.
            if says_waiting(&shown.history.feedback)
                && let Some(before) = &state.drawn
            {
                shown.history.feedback.clone_from(&before.history.feedback);
            }
        }
    }
    shown
}
/// The balances are read again only after the current request completes.
fn reread(owner: &HostOwner, store: &StorePanel) {
    let Some(play) = owner.play.as_ref().filter(|_| !store.pending) else {
        return;
    };
    if store.token_balance_refresh {
        play.link.store_refresh_tokens();
    } else if store.balance_refresh && store.gift.pending.is_none() {
        play.link.store_reload_page();
    }
}
/// Puts the typed fields in the places of the new ones.
fn put_back(world: &mut World, typed: &[(usize, Entity)]) {
    for (index, old) in typed {
        let new = world
            .query::<(Entity, &Field, &ChildOf)>()
            .iter(world)
            .find_map(|(entity, field, parent)| {
                (field.0 == *index && entity != *old).then_some((entity, parent.parent()))
            });
        let place = new.and_then(|(new, parent)| {
            let children = world.get::<Children>(parent)?;
            let at = children.iter().position(|child| child == new)?;
            Some((new, parent, at))
        });
        if let Some((new, parent, at)) = place {
            world.entity_mut(new).despawn();
            world.entity_mut(parent).insert_children(at, &[*old]);
        } else if let Ok(old) = world.get_entity_mut(*old) {
            old.despawn();
        }
    }
}
// Projection jointly owns the hierarchy, snapshot and focus invalidation.
#[allow(clippy::too_many_arguments)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    mut state: ResMut<State>,
    mut overlays: Query<(Entity, &mut Node), With<Overlay>>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(Entity, &Field, &EditableText)>,
) {
    let Ok((overlay, mut node)) = overlays.single_mut() else {
        return;
    };
    let read = || {
        owner
            .play
            .as_ref()
            .map(|p| Snapshot::read(&p.link))
            .filter(|s| s.store.open)
    };
    let mut snapshot = read();
    if let Some(seen) = &snapshot
        && notices::advance(&owner, &mut state, &seen.store, &fields)
    {
        snapshot = read();
    }
    let Some(snapshot) = snapshot else {
        if node.display != Display::None {
            node.display = Display::None;
        }
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        if focus.get().is_some_and(|id| fields.contains(id)) {
            focus.clear();
        }
        *state = State::default();
        return;
    };
    if node.display != Display::Flex {
        node.display = Display::Flex;
    }
    if snapshot.store.page == store::StorePage::History
        && state
            .seen
            .as_ref()
            .is_none_or(|seen| seen.store.page != store::StorePage::History)
    {
        state.page = Page::History;
    }
    if snapshot.store.page == store::StorePage::Catalogue
        && state.page == Page::History
        && state
            .seen
            .as_ref()
            .is_some_and(|seen| seen.store.page == store::StorePage::History)
    {
        state.page = Page::Products;
    }
    let generation = owner.generation();
    let same_session = state.key.is_some_and(|key| key.generation == generation);
    let drawn = displayed(&state, &snapshot);
    if same_session && state.drawn.as_ref() == Some(&drawn) && !state.dirty {
        if state.seen.as_ref() != Some(&snapshot) {
            reread(&owner, &snapshot.store);
            // The controls act on what the server said last.
            state.seen = Some(snapshot);
        }
        return;
    }
    if !same_session {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        *state = State::default();
        state.fields[SEARCH] = searched(&snapshot.store);
    } else {
        // Actions already captured their input; do not overwrite a newly selected form.
        if !state.dirty {
            for (_, field, text) in &fields {
                state.fields[field.0] = text.value().to_string();
            }
        }
        if state.drawn.as_ref() != Some(&drawn) {
            state.confirmation = None;
        }
    }
    if state
        .seen
        .as_ref()
        .is_some_and(|seen| seen.store.product_navigation != snapshot.store.product_navigation)
    {
        state.page = Page::Products;
        state.dialog = Dialog::None;
        state.fields[SEARCH] = searched(&snapshot.store);
    }
    if snapshot.store.confirmed_purchase.is_some() {
        state.bought = true;
    }
    if snapshot.store.feedback.is_none() {
        state.read = None;
    }
    if let Some(page) = &snapshot.store.browser.page {
        state.categories.clone_from(&page.categories);
        for product in &page.products {
            state
                .titles
                .insert(product.offer.offer_key.clone(), product.offer.title.clone());
        }
    }
    state.purchases.take(snapshot.history.page.as_ref());
    state.ledger.take(snapshot.store.coin_history.page.as_ref());
    let offer = snapshot
        .store
        .catalogue
        .as_ref()
        .and_then(|quote| quote.offers.first())
        .map(|offer| &offer.offer_key);
    if let Some(offer) = offer
        && state.offer.as_ref() != Some(offer)
    {
        // Details typed for one product must not buy another.
        if state.offer.is_some() {
            for field in &mut state.fields[..SEARCH] {
                field.clear();
            }
        }
        state.offer = Some(offer.clone());
    }
    let listing = state.body.is_some() && state.page != Page::Products;
    if !same_session && snapshot.store.page == store::StorePage::History {
        state.page = Page::History;
    }
    filter::seed(&mut state, &snapshot);
    // The page and the answers taken above decide what the window shows of the snapshot.
    let drawn = displayed(&state, &snapshot);
    // The fields of a history stay, with the cursor in them, unless another text belongs there.
    let typed: Vec<(usize, Entity)> = fields
        .iter()
        .filter(|(_, field, text)| {
            listing
                && state.page != Page::Products
                && matches!(field.0, SEARCH | WORDS | SINCE | UNTIL)
                && text.value() == state.fields[field.0].as_str()
        })
        .map(|(entity, field, _)| (field.0, entity))
        .collect();
    if focus
        .get()
        .is_some_and(|id| fields.contains(id) && !typed.iter().any(|(_, entity)| *entity == id))
    {
        focus.clear();
    }
    for (_, entity) in &typed {
        commands.entity(*entity).remove::<ChildOf>();
    }
    let key = Key {
        generation,
        revision: state.key.map_or(0, |key| key.revision.wrapping_add(1)),
    };
    state.key = Some(key);
    state.pending = None;
    state.dirty = false;
    let root = *state
        .root
        .get_or_insert_with(|| widgets::build(&mut commands, &skin, overlay));
    if let Some(body) = state.body.take() {
        commands.entity(body).despawn();
    }
    state.body = Some(widgets::render(
        &mut commands,
        &skin,
        root,
        key,
        &state,
        &drawn,
    ));
    if !typed.is_empty() {
        commands.queue(move |world: &mut World| put_back(world, &typed));
    }
    reread(&owner, &snapshot.store);
    state.drawn = Some(drawn);
    state.seen = Some(snapshot);
}
fn activate(
    event: On<Activate>,
    actions: Query<(&Action, Has<InteractionDisabled>)>,
    typed: actions::Typed,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok((action, false)) = actions.get(event.entity)
    {
        actions::submit(&owner, &mut state, *action, event.entity, &typed);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    overlays: Query<Entity, With<Overlay>>,
    focus: Res<InputFocus>,
    typed: actions::Typed,
    guard: ModalGuard,
) {
    for event in events.read() {
        if event.state != bevy::input::ButtonState::Pressed
            || event.repeat
            || !overlays.iter().any(|e| guard.allows(e))
        {
            continue;
        }
        let Some(key) = state.key else {
            continue;
        };
        match event.key_code {
            KeyCode::Escape => {
                let kind = notices::escape(&state);
                let values = state.fields.clone();
                state.pending = None;
                actions::perform(&owner, &mut state, Action { key, kind }, values);
            }
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let focused = focus.get().and_then(|id| typed.fields.get(id).ok());
                let Some((entity, field, _)) = focused else {
                    continue;
                };
                let kind = match field.0 {
                    SEARCH => Kind::Search,
                    WORDS | SINCE | UNTIL => Kind::Filter,
                    NEW_NAME => Kind::ValidateName,
                    RECIPIENT => Kind::GiftControl(0),
                    _ => continue,
                };
                let action = Action { key, kind };
                if field.0 == RECIPIENT {
                    // Sent at the end of the frame, when the typed amount has arrived too.
                    state.pending = Some((action, entity));
                } else {
                    actions::submit(&owner, &mut state, action, entity, &typed);
                }
            }
            _ => {}
        }
    }
}
/// The words of the shown search. A product opened from the home is found by its key, which is not
/// for the player.
fn searched(panel: &StorePanel) -> String {
    let search = &panel.browser.search;
    if search.starts_with("store:") {
        String::new()
    } else {
        search.clone()
    }
}
pub const HIRE_OFFER: &str = "store:hireling:25440";
/// The wire numbers a hire purchase accepts, with their names.
fn hireling_sexes() -> [(u8, &'static str); 2] {
    [
        (1, oteryn_client_ui::tr!("Male")),
        (2, oteryn_client_ui::tr!("Female")),
    ]
}
fn hireling_sex(fields: &[String; FIELDS]) -> Option<&'static str> {
    hireling_sexes()
        .into_iter()
        .find_map(|(sex, name)| (fields[SEX] == sex.to_string()).then_some(name))
}
fn hiring(quote: &StoreCataloguePage) -> bool {
    quote
        .offers
        .first()
        .is_some_and(|offer| offer.offer_key == HIRE_OFFER)
}
/// No Store request can start while another one, or a gift, is on its way.
fn idle(panel: &StorePanel) -> bool {
    panel.selected && !panel.pending && panel.gift.pending.is_none()
}
