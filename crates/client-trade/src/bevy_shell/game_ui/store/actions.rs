use super::{super::parts::Amount, *};
use bevy::ecs::system::SystemParam;

/// What the player typed into the open box.
#[derive(SystemParam)]
pub(super) struct Typed<'w, 's> {
    pub fields: Query<'w, 's, (Entity, &'static Field, &'static EditableText)>,
    amounts: Query<'w, 's, &'static Amount>,
    texts: Query<'w, 's, &'static EditableText>,
}
impl Typed<'_, '_> {
    /// Whether something typed has not reached the values yet; only a gift takes an amount.
    fn waits(&self, kind: Kind) -> bool {
        editing(&self.fields)
            || matches!(kind, Kind::GiftControl(0))
                && (self.amounts.iter()).any(|amount| amount.settled(&self.texts).is_none())
    }
}
fn editing(fields: &Query<(Entity, &Field, &EditableText)>) -> bool {
    fields.iter().any(|(_, _, text)| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    })
}
pub(super) fn submit(
    owner: &HostOwner,
    state: &mut State,
    action: Action,
    entity: Entity,
    typed: &Typed,
) {
    // Another press takes the place of the one that waits.
    state.pending = None;
    if typed.waits(action.kind) {
        state.pending = Some((action, entity));
        return;
    }
    let mut values = state.fields.clone();
    for (_, field, text) in &typed.fields {
        values[field.0] = text.value().to_string();
    }
    perform(owner, state, action, values);
}
pub(super) fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    typed: Typed,
    guard: ModalGuard,
) {
    let Some((action, entity)) = state.pending.take() else {
        return;
    };
    if guard.allows(entity) {
        submit(&owner, &mut state, action, entity, &typed);
    }
}
pub(super) fn perform(
    owner: &HostOwner,
    state: &mut State,
    action: Action,
    values: [String; FIELDS],
) -> bool {
    if owner.input_locked()
        || state.key != Some(action.key)
        || owner.generation() != action.key.generation
    {
        return false;
    }
    let Some(play) = &owner.play else {
        return false;
    };
    if let Kind::Page(step) = action.kind {
        let sent = state.confirmation.is_none()
            && state
                .seen
                .as_ref()
                .is_some_and(|displayed| play.link.store_browse_page(&displayed.store, step));
        if sent {
            state.bought = false;
        }
        return sent;
    }
    let current = Snapshot::read(&play.link);
    if !current.store.open || state.seen.as_ref() != Some(&current) {
        return false;
    }
    let link = &play.link;
    if action.kind == Kind::Close {
        link.store_set_open(false);
        return true;
    }
    if action.kind == Kind::Cancel {
        state.confirmation = None;
        state.dialog = Dialog::None;
        state.renaming = None;
        state.fields = values;
        state.dirty = true;
        return true;
    }
    if action.kind == Kind::Dismiss {
        return dismiss(link, state, &current.store, values);
    }
    if action.kind == Kind::HistoryBack {
        let pages_back = match state.page {
            Page::Products => return false,
            Page::History => &mut state.purchases.at,
            Page::Ledger => &mut state.ledger.at,
        };
        if *pages_back == 0 {
            return false;
        }
        *pages_back -= 1;
        state.fields = values;
        state.dirty = true;
        return true;
    }
    if state.confirmation.is_some() && action.kind != Kind::Confirm {
        return false;
    }
    let panel = &current.store;
    if !idle(panel) {
        return false;
    }
    let before = listing(state);
    state.fields = values;
    if matches!(
        action.kind,
        Kind::Product(_)
            | Kind::Category(_)
            | Kind::Open(_)
            | Kind::Search
            | Kind::ClearSearch
            | Kind::Sort(_)
            | Kind::Buy
            | Kind::BuyOther(_)
            | Kind::Products
            | Kind::Transfer
            | Kind::History(_)
            | Kind::Ledger(_)
    ) {
        // Only the window drops the notice: other panels still wait for the purchase result.
        state.bought = false;
        state.gift_notice = false;
        state.read.clone_from(&panel.feedback);
        if matches!(
            action.kind,
            Kind::Category(_) | Kind::Search | Kind::ClearSearch | Kind::Products | Kind::Ledger(_)
        ) {
            link.store_leave_history();
        }
    }
    let success = match action.kind {
        Kind::CoinCheckout => link.open_coin_checkout(),
        Kind::Buy => return buy(owner, link, state, panel),
        Kind::BuyOther(index) => {
            if !link.store_select_product(index) {
                return false;
            }
            // The choice is the player's own: the question that follows belongs to it.
            let chosen = Snapshot::read(link);
            let panel = chosen.store.clone();
            state.seen = Some(chosen);
            return buy(owner, link, state, &panel);
        }
        Kind::Confirm => {
            let Some(confirmation) = state.confirmation.take() else {
                return false;
            };
            if !offers::buy_enabled(panel, &confirmation.fields)
                || panel.catalogue.as_ref() != Some(&confirmation.quote)
            {
                return false;
            }
            state.dirty = true;
            let [name, sex, ..] = &confirmation.fields;
            send(link, state, &confirmation.quote, name, sex)
        }
        Kind::Filter => filter::apply(link, state),
        Kind::HirelingSex(sex) => {
            state.fields[SEX] = sex.to_string();
            true
        }
        Kind::Category(index) => {
            let Some(category) = state.categories.get(index).map(|c| c.key.clone()) else {
                return false;
            };
            state.page = Page::Products;
            state.fields[SEARCH].clear();
            if panel.home_supported && category == "featured" {
                link.store_home()
            } else {
                link.store_browse(&category, "", panel.browser.sort, 0);
                true
            }
        }
        Kind::Product(index) => link.store_select_product(index),
        Kind::Open(index) => {
            let product = panel
                .browser
                .page
                .as_ref()
                .and_then(|page| page.products.get(index));
            let Some(product) = product else {
                return false;
            };
            state.fields[SEARCH].clear();
            link.store_open_offer(&product.category, &product.offer.offer_key)
        }
        Kind::ValidateName => {
            if state.dialog != Dialog::Rename || !store::is_name_change(panel) {
                return false;
            }
            let name = state.fields[NEW_NAME].clone();
            let asked = link.store_validate_name(&name);
            state.renaming = asked.then_some(name);
            asked
        }
        Kind::Products => {
            state.page = Page::Products;
            state.fields[SEARCH] = searched(panel);
            link.store_refresh_products();
            true
        }
        Kind::RetryPurchase => link.store_retry_purchase_bound(panel),
        Kind::Search | Kind::ClearSearch | Kind::Sort(_) => {
            state.page = Page::Products;
            if let Kind::Sort(sort) = action.kind {
                link.store_browse(&panel.browser.category, &panel.browser.search, sort, 0);
                return true;
            }
            if action.kind == Kind::ClearSearch {
                state.fields[SEARCH].clear();
            }
            // A search looks through the whole Store; without words it is the home again.
            let words = state.fields[SEARCH].trim();
            if words.is_empty() && panel.home_supported {
                link.store_home()
            } else {
                link.store_browse("featured", words, panel.browser.sort, 0);
                true
            }
        }
        Kind::Page(_) => return false,
        Kind::Transfer => {
            if panel.gift.confirmed.is_some() {
                // The last gift is not settled: its box offers the same confirmation again.
                state.gift_notice = true;
                state.read = None;
            } else {
                state.dialog = Dialog::Transfer;
                state.fields[RECIPIENT].clear();
                state.coins = 25;
            }
            true
        }
        Kind::GiftControl(0) => {
            if state.dialog != Dialog::Transfer {
                return false;
            }
            let recipient = state.fields[RECIPIENT].trim().to_owned();
            // OTClient rounds the slider to 25 coins and ignores a gift it cannot make.
            let coins = u64::from((state.coins + 12) / 25 * 25);
            if recipient.chars().count() < 3 || coins < 25 || coins > giftable(panel) {
                return false;
            }
            let asked = link.coin_gift_control(0, [recipient, coins.to_string()]);
            if asked {
                state.gifting = Some(Gifting::Quote);
            } else {
                state.gift_notice = true;
            }
            state.dialog = Dialog::None;
            asked
        }
        Kind::GiftControl(control) => {
            let asked = link.coin_gift_control(control, panel.gift_fields.clone());
            if asked {
                state.gifting = Some(Gifting::Transfer);
            }
            asked
        }
        Kind::History(next) => {
            state.page = Page::History;
            if next {
                state
                    .purchases
                    .forward(|| link.purchase_history(true))
                    .unwrap_or_else(|| link.store_select_history())
            } else {
                state.purchases.first();
                link.store_select_history()
            }
        }
        Kind::Ledger(next) => {
            state.page = Page::Ledger;
            if next {
                state
                    .ledger
                    .forward(|| link.coin_history(true))
                    .unwrap_or_else(|| link.coin_history(false))
            } else {
                state.ledger.first();
                link.coin_history(false)
            }
        }
        Kind::TokenPayment => link.store_payment(
            panel.cosmetic_tokens.is_none()
                || !panel
                    .catalogue
                    .as_ref()
                    .and_then(|p| p.offers.first())
                    .is_some_and(|o| o.currency == "COSMETIC_TOKEN"),
        ),
        Kind::Close | Kind::Cancel | Kind::Dismiss | Kind::HistoryBack => return false,
    };
    if success && action.kind == Kind::RetryPurchase {
        state.processing_hidden = false;
    }
    // A history that only asks the server stays as it is until the answer.
    state.dirty |= !matches!(
        action.kind,
        Kind::Filter | Kind::History(_) | Kind::Ledger(_)
    ) || listing(state) != before;
    success
}
/// What a click on a history can change before the server answers.
fn listing(state: &State) -> impl PartialEq + use<> {
    (
        state.page,
        state.misdated,
        (state.bought, state.gift_notice, state.read.clone()),
        (state.purchases.at, state.purchases.pages.len()),
        (state.ledger.at, state.ledger.pages.len()),
    )
}
/// Asks about the purchase, or sends it at once where the player wants no question.
fn buy(
    owner: &HostOwner,
    link: &crate::play::PlayLink,
    state: &mut State,
    panel: &StorePanel,
) -> bool {
    state.dirty = true;
    if !offers::buy_enabled(panel, &state.fields) {
        return false;
    }
    let Some(quote) = store::confirmation_quote(panel) else {
        return false;
    };
    if store::is_name_change(panel) {
        state.dialog = Dialog::Rename;
        state.fields[NEW_NAME].clear();
        return true;
    }
    if !owner.settings.preferences.confirm_store_purchase {
        let fields = state.fields.clone();
        return send(link, state, &quote, &fields[HIRELING], &fields[SEX]);
    }
    state.confirmation = Some(Confirmation {
        quote,
        fields: state.fields.clone(),
    });
    true
}
/// The server asks which hireling a service is for, so no identity goes with the purchase.
fn send(
    link: &crate::play::PlayLink,
    state: &mut State,
    quote: &StoreCataloguePage,
    name: &str,
    sex: &str,
) -> bool {
    let sent = link.store_confirm_purchase(quote, name, sex, "");
    state.bought |= sent;
    state.processing_hidden &= !sent;
    sent
}
/// Closes the open box; a refused purchase reads the offers and their prices again.
fn dismiss(
    link: &crate::play::PlayLink,
    state: &mut State,
    panel: &StorePanel,
    values: [String; FIELDS],
) -> bool {
    match notices::current(state, panel) {
        Some(notices::Notice::Processing) => state.processing_hidden = true,
        Some(notices::Notice::Purchase(_)) => {
            state.bought = false;
            state.opening = None;
            let refused = panel.purchase.as_ref().is_some_and(|result| {
                result.code != oteryn_client_runtime::cui3::store::StorePurchaseCode::Accepted
            });
            if refused && idle(panel) {
                link.store_refresh_products();
            }
        }
        Some(notices::Notice::Gift(..)) => state.gift_notice = false,
        Some(notices::Notice::Unresolved(_)) | None => return false,
    }
    state.read.clone_from(&panel.feedback);
    state.fields = values;
    state.dirty = true;
    true
}
/// The coins a gift can take. A server that keeps no such balance refuses the rest itself.
pub(super) fn giftable(panel: &StorePanel) -> u64 {
    panel.browser.page.as_ref().map_or(0, |page| {
        if page.transferable_known {
            page.transferable
        } else {
            page.total
        }
    })
}
