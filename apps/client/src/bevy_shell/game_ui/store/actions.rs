use super::*;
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
    fields: &Query<(Entity, &Field, &EditableText)>,
) {
    if editing(fields) {
        state.pending = Some((action, entity));
        return;
    }
    let mut values = state.fields.clone();
    for (_, field, text) in fields {
        values[field.0] = text.value().to_string();
    }
    perform(owner, state, action, values);
}
pub(super) fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<(Entity, &Field, &EditableText)>,
    guard: ModalGuard,
) {
    let Some((action, entity)) = state.pending.take() else {
        return;
    };
    if guard.allows(entity) {
        submit(&owner, &mut state, action, entity, &fields);
    }
}
pub(super) fn perform(
    owner: &HostOwner,
    state: &mut State,
    action: Action,
    values: [String; 5],
) -> bool {
    if owner.modal_active()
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
            state.notice_ended = true;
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
    state.fields = values;
    if matches!(
        action.kind,
        Kind::Product(_)
            | Kind::Category(_)
            | Kind::Search
            | Kind::ClearSearch
            | Kind::Sort(_)
            | Kind::Home
            | Kind::Products
            | Kind::NameChange
            | Kind::Gift
            | Kind::Transfer
            | Kind::History(_)
            | Kind::Ledger(_)
    ) {
        // Only the window drops the notice: other panels still wait for the purchase result.
        state.notice_ended = true;
        if !matches!(action.kind, Kind::History(_)) {
            link.store_leave_history();
        }
    }
    let success = match action.kind {
        Kind::CoinCheckout => link.open_coin_checkout(),
        Kind::Buy => {
            if !buy_enabled(panel, &state.fields) {
                return false;
            }
            let Some(quote) = store::confirmation_quote(panel) else {
                return false;
            };
            if !owner.settings.preferences.confirm_store_purchase {
                let [name, sex, identity, _, _] = &state.fields;
                let sent = link.store_confirm_purchase(&quote, name, sex, identity);
                state.notice_ended &= !sent;
                return sent;
            }
            state.confirmation = Some(Confirmation {
                quote,
                fields: state.fields.clone(),
            });
            true
        }
        Kind::Confirm => {
            let Some(confirmation) = state.confirmation.take() else {
                return false;
            };
            if !buy_enabled(panel, &confirmation.fields)
                || panel.catalogue.as_ref() != Some(&confirmation.quote)
            {
                return false;
            }
            let [name, sex, identity, _, _] = &confirmation.fields;
            link.store_confirm_purchase(&confirmation.quote, name, sex, identity)
        }
        Kind::HirelingSex(sex) => {
            state.fields[1] = sex.to_string();
            true
        }
        Kind::Category(index) => {
            let Some(category) = panel
                .browser
                .page
                .as_ref()
                .and_then(|p| p.categories.get(index))
            else {
                return false;
            };
            state.fields[3] = panel.browser.search.clone();
            if panel.home_supported && category.key == "featured" {
                state.fields[3].clear();
                link.store_home()
            } else {
                link.store_browse(&category.key, &panel.browser.search, panel.browser.sort, 0);
                true
            }
        }
        Kind::Product(index) => {
            if index != panel.browser.selected {
                state.fields[4].clear();
            }
            link.store_select_product(index)
        }
        Kind::Home => {
            state.page = Page::Products;
            state.products = None;
            state.fields = Default::default();
            link.store_home()
        }
        Kind::NameChange => {
            state.page = Page::NameChange;
            // A gift recipient or hireling detail typed before is not part of this form.
            state.fields[..3].fill(String::new());
            let browser = &panel.browser;
            if state.products.is_none()
                && browser.search != oteryn_client_runtime::cui3::store::CHARACTER_NAME_CHANGE_OFFER
            {
                state.products = Some((
                    browser.category.clone(),
                    browser.search.clone(),
                    browser.sort,
                ));
            }
            link.store_open_name_change()
        }
        Kind::ValidateName => {
            (state.page == Page::NameChange || store::is_name_change(panel))
                && link.store_validate_name(&state.fields[4])
        }
        Kind::Products => {
            state.page = Page::Products;
            state.fields = Default::default();
            if let Some((category, search, sort)) = state.products.take() {
                link.store_browse(&category, &search, sort, 0);
                state.fields[3] = search;
            } else {
                state.fields[3] = panel.browser.search.clone();
                link.store_refresh_products();
            }
            true
        }
        Kind::RetryPurchase => link.store_retry_purchase_bound(panel),
        Kind::Search | Kind::ClearSearch | Kind::Sort(_) => {
            if action.kind == Kind::ClearSearch {
                state.fields[3].clear();
            }
            let sort = match action.kind {
                Kind::Sort(sort) => sort,
                _ => panel.browser.sort,
            };
            // Home lists recent offers only; a search looks through the whole Store.
            if panel.browser.recent && state.fields[3].trim().is_empty() {
                link.store_browse_recent(&state.fields[3], sort, 0);
            } else {
                link.store_browse(&panel.browser.category, &state.fields[3], sort, 0);
            }
            true
        }
        Kind::Page(_) => return false,
        Kind::Gift | Kind::Transfer => {
            state.page = if action.kind == Kind::Gift {
                Page::Gift
            } else {
                Page::Transfer
            };
            state.fields = [
                panel.gift_fields[0].clone(),
                panel.gift_fields[1].clone(),
                String::new(),
                panel.browser.search.clone(),
                String::new(),
            ];
            link.store_gift_open();
            true
        }
        Kind::GiftControl(control) => {
            link.coin_gift_control(control, [state.fields[0].clone(), state.fields[1].clone()])
        }
        Kind::History(next) => {
            state.page = Page::History;
            if next {
                link.purchase_history(true)
            } else {
                link.store_select_history()
            }
        }
        Kind::Ledger(next) => {
            state.page = Page::Ledger;
            link.coin_history(next)
        }
        Kind::TokenPayment => link.store_payment(
            panel.cosmetic_tokens.is_none()
                || !panel
                    .catalogue
                    .as_ref()
                    .and_then(|p| p.offers.first())
                    .is_some_and(|o| o.currency == "COSMETIC_TOKEN"),
        ),
        Kind::Close | Kind::Cancel => return false,
    };
    if success && matches!(action.kind, Kind::Confirm | Kind::RetryPurchase) {
        // Only a purchase that was sent has a new result to show.
        state.notice_ended = false;
    }
    state.dirty = true;
    success
}
