//! Query the complete server catalogue; local browsing never rewrites a purchase quote.
use super::StorePanel;
use oteryn_client_runtime::{
    cui3::store::{self, browse as b},
    server_mechanic::{CommandStatus, ServerMechanicCommand, ServerMechanicResponse},
};
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    pub page: Option<b::Page>,
    pub recent: bool,
    pub category: String,
    pub search: String,
    pub sort: u8,
    pub selected: usize,
    pub cursors: Vec<String>,
    pending: Option<PendingBrowse>,
    page_query: Option<(bool, b::Query)>,
    pub gender: usize,
    pub direction: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingBrowse {
    recent: bool,
    query: b::Query,
    cursors: Vec<String>,
    choice: Choice,
}

/// The product to select from the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Choice {
    First,
    /// Exactly this offer with its payment: when the reply lacks it, nothing is selected.
    Offer {
        key: String,
        tokens: bool,
    },
    Nothing,
}

impl Browser {
    /// The browser as it is shown: a lookup on its way changes nothing of it.
    pub fn without_pending(mut self) -> Self {
        self.pending = None;
        self
    }
    /// The filter that issued the displayed page's opaque cursors.
    pub fn page_filter(&self) -> (bool, &str, &str, u8) {
        if let Some((recent, query)) = &self.page_query {
            (*recent, &query.category, &query.search, query.sort)
        } else {
            (self.recent, &self.category, &self.search, self.sort)
        }
    }
}

impl StorePanel {
    pub fn abandon_browse(&mut self) {
        self.browser.pending = None;
        self.home_banners_pending = false;
        self.pending = false;
    }
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            page: None,
            recent: false,
            category: "featured".into(),
            search: String::new(),
            sort: 0,
            selected: 0,
            cursors: vec![String::new()],
            pending: None,
            page_query: None,
            gender: 0,
            direction: 2,
        }
    }
}
pub(super) const BLESSINGS_CATEGORY: &str = "consumables.blessings";

pub fn open_blessings(panel: &mut StorePanel) -> Option<ServerMechanicCommand> {
    if !panel.selected
        || panel.pending
        || panel.confirmed_purchase.is_some()
        || panel.gift.confirmed.is_some()
        || panel.gift.pending.is_some()
    {
        return None;
    }
    panel.balance_refresh = false;
    panel.category = BLESSINGS_CATEGORY.into();
    panel.catalogue = None;
    let command = if panel.browser.page.is_none() || panel.browser.page_filter().0 {
        browse_products(panel, BLESSINGS_CATEGORY, "", 0)?
    } else {
        super::protocol::catalogue(panel)?
    };
    panel.page = super::StorePage::Catalogue;
    panel.open = true;
    panel.product_navigation = panel.product_navigation.wrapping_add(1);

    let browser = &mut panel.browser;
    browser.category = BLESSINGS_CATEGORY.into();
    browser.search.clear();
    browser.recent = false;
    browser.sort = 0;
    browser.selected = 0;
    browser.cursors = vec![String::new()];
    browser.page_query = None;
    if let Some(page) = &mut browser.page {
        page.products.clear();
        page.next.clear();
    }
    Some(command)
}

pub(super) fn apply_blessings(panel: &mut StorePanel, catalogue: store::StoreCataloguePage) {
    let Some(page) = &mut panel.browser.page else {
        panel.selected_offer = 0;
        panel.catalogue = Some(catalogue);
        return;
    };
    page.products = catalogue
        .offers
        .into_iter()
        .map(|offer| b::Product {
            details: None,
            category: BLESSINGS_CATEGORY.into(),
            revision: catalogue.catalog_revision.clone(),
            offer,
            artwork: b::Artwork::default(),
        })
        .collect();
    // The catalogue cursor cannot be used by the Store browser.
    page.next.clear();
    page.total = catalogue.total_coins;
    page.transferable = catalogue.transferable_coins;
    page.transferable_known = true;
    select_product(panel, 0);
}

pub fn browse(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
    step: i8,
) -> Option<ServerMechanicCommand> {
    browse_page(panel, category, search, sort, step, false)
}

/// Explicit Products navigation retains the existing view-switch behavior.
pub fn browse_products(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
) -> Option<ServerMechanicCommand> {
    browse(panel, category, search, sort, 0)
}

/// Open the first Products page for a shortcut's filter.
pub fn browse_shortcut(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
) -> Option<ServerMechanicCommand> {
    browse(panel, category, search, 0, 0)
}

fn switch_view(panel: &mut StorePanel, recent: bool) {
    let browser = &mut panel.browser;
    if browser.page_filter().0 != recent {
        browser.page = None;
        browser.page_query = None;
        browser.selected = 0;
        browser.cursors = vec![String::new()];
        panel.catalogue = None;
    }
}

pub fn browse_recent(
    panel: &mut StorePanel,
    search: &str,
    sort: u8,
    step: i8,
) -> Option<ServerMechanicCommand> {
    if !panel.home_supported || panel.confirmed_purchase.is_some() {
        return None;
    }
    browse_page(panel, "featured", search, sort, step, true)
}

fn browse_page(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
    step: i8,
    recent: bool,
) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let browser = &panel.browser;
    let reset = step == 0 || browser.page_filter() != (recent, category, search, sort);
    let mut cursors = if reset {
        vec![String::new()]
    } else {
        browser.cursors.clone()
    };
    if !reset && step > 0 {
        let next = &browser.page.as_ref()?.next;
        if cursors.len() >= 32 || next.is_empty() {
            return None;
        }
        cursors.push(next.clone());
    } else if !reset {
        if cursors.len() < 2 {
            return None;
        }
        cursors.pop();
    }
    let query = b::Query {
        category: category.into(),
        search: search.into(),
        sort,
        cursor: cursors.last()?.clone(),
    };
    let payload = match query.encode() {
        Ok(payload) => payload,
        Err(_) => {
            panel.feedback = Some("Search must fit within 128 UTF-8 bytes".into());
            return None;
        }
    };
    let command = super::protocol::request(panel, browse_command(recent, payload))?;
    if reset {
        switch_view(panel, recent);
    }
    // Paging also replaces the filter of a lookup that never got its reply.
    let browser = &mut panel.browser;
    browser.recent = recent;
    browser.category.clone_from(&query.category);
    browser.search.clone_from(&query.search);
    browser.sort = sort;
    panel.balance_refresh = false;
    panel.browser.pending = Some(PendingBrowse {
        recent,
        query,
        cursors,
        choice: Choice::First,
    });
    Some(command)
}

/// Read the current page again after a payment, keeping its place and the chosen product.
/// This also runs while a purchase is locked: it only refreshes the balance.
pub fn reload_page(panel: &mut StorePanel) -> Option<ServerMechanicCommand> {
    let browser = &panel.browser;
    let recent = browser.recent;
    if panel.gift.pending.is_some() || recent && !panel.home_supported {
        return None;
    }
    let shown = browser.page.as_ref().filter(|_| {
        browser.page_filter()
            == (
                recent,
                browser.category.as_str(),
                browser.search.as_str(),
                browser.sort,
            )
    });
    let choice = if let Some(offer) = panel
        .catalogue
        .as_ref()
        .filter(|_| shown.is_some())
        .and_then(|quote| quote.offers.get(panel.selected_offer))
    {
        Choice::Offer {
            key: offer.offer_key.clone(),
            tokens: offer.currency == store::cosmetic_tokens::CURRENCY,
        }
    } else if shown.is_some_and(|page| !page.products.is_empty()) {
        Choice::Nothing
    } else {
        Choice::First
    };
    let cursors = if shown.is_some() {
        browser.cursors.clone()
    } else {
        vec![String::new()]
    };
    let query = b::Query {
        category: browser.category.clone(),
        search: browser.search.clone(),
        sort: browser.sort,
        cursor: cursors.last()?.clone(),
    };
    let payload = query.encode().ok()?;
    let command = super::protocol::background(panel, browse_command(recent, payload))?;
    panel.balance_refresh = false;
    panel.browser.pending = Some(PendingBrowse {
        recent,
        query,
        cursors,
        choice,
    });
    Some(command)
}

/// Open an offer among its category by its stable key; it can sit on any page of the category.
pub fn open_offer(
    panel: &mut StorePanel,
    category: &str,
    offer: &str,
) -> Option<ServerMechanicCommand> {
    let command = browse(panel, category, offer, 0, 0)?;
    if let Some(pending) = &mut panel.browser.pending {
        pending.choice = Choice::Offer {
            key: offer.into(),
            tokens: false,
        };
    }
    Some(command)
}

fn browse_command(recent: bool, payload: Vec<u8>) -> ServerMechanicCommand {
    ServerMechanicCommand {
        capability: if recent {
            b::CAPABILITY_HOME_V1
        } else {
            store::CAPABILITY_STORE_V1
        },
        command_type: if recent {
            b::COMMAND_TYPE_RECENT
        } else {
            b::COMMAND_TYPE
        },
        payload,
    }
}
pub fn select_product(panel: &mut StorePanel, index: usize) -> bool {
    if panel.pending || panel.confirmed_purchase.is_some() {
        return false;
    }
    let Some(page) = &panel.browser.page else {
        return false;
    };
    let Some(product) = page.products.get(index) else {
        return false;
    };
    panel.name_input = None;
    panel.browser.selected = index;
    panel.selected_offer = 0;
    panel.purchase_confirmed = false;
    panel.catalogue = Some(store::StoreCataloguePage {
        catalog_revision: product.revision.clone(),
        offers: vec![product.offer.clone()],
        next_page_cursor: String::new(),
        total_coins: page.total,
        transferable_coins: if page.transferable_known {
            page.transferable
        } else {
            0
        },
    });
    true
}
fn quoted_offer(panel: &StorePanel) -> Option<String> {
    let offers = &panel.catalogue.as_ref()?.offers;
    Some(offers.get(panel.selected_offer)?.offer_key.clone())
}
pub fn apply_browse(panel: &mut StorePanel, result: &ServerMechanicResponse) {
    panel.pending = false;
    let pending = panel.browser.pending.take();
    use oteryn_client_runtime::cui3::refusal_detail::RefusalDetail;
    if let Some(reason) = super::protocol::store_refusal(result) {
        panel.feedback = Some(
            match reason {
                RefusalDetail::InvalidCursor => {
                    panel.browser.cursors = vec![String::new()];
                    if let Some(page) = &mut panel.browser.page {
                        page.next.clear();
                    }
                    "The Store page changed. Reopen the first page."
                }
                RefusalDetail::CatalogueUnavailable => {
                    "The Store catalogue is currently unavailable"
                }
                RefusalDetail::AuthorityChanged => "You no longer have control for Store browsing",
                RefusalDetail::InvalidRequest => "The Store browse request was invalid",
                _ => "Store browsing is currently unavailable",
            }
            .into(),
        );
        return;
    }
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = Some("Store browse refused; refresh the page".into());
        return;
    }
    match b::Page::decode(&result.payload) {
        Ok(page) => {
            // A reload nobody asked for keeps the name entered for the quoted offer.
            let entered = panel
                .background
                .then(|| Some((quoted_offer(panel)?, panel.name_input.clone()?)))
                .flatten();
            if panel.confirmed_purchase.is_none() {
                panel.catalogue = None;
            }
            let mut choice = Choice::First;
            if let Some(pending) = pending {
                let browser = &mut panel.browser;
                browser.cursors = pending.cursors;
                browser.page_query = Some((pending.recent, pending.query));
                choice = pending.choice;
                let filter = (
                    browser.recent,
                    browser.category.as_str(),
                    browser.search.as_str(),
                    browser.sort,
                );
                if browser.page_filter() != filter {
                    // The Store was closed during this lookup: offer nothing from it and read
                    // the products that are meant to be shown.
                    choice = Choice::Nothing;
                    panel.balance_refresh = true;
                }
            }
            let tokens = matches!(&choice, Choice::Offer { tokens: true, .. });
            // An index past the page selects nothing.
            let index = match choice {
                Choice::First => Some(0),
                Choice::Offer { key, .. } => page
                    .products
                    .iter()
                    .position(|product| product.offer.offer_key == key),
                Choice::Nothing => None,
            }
            .unwrap_or(usize::MAX);
            panel.browser.page = Some(page);
            panel.browser.selected = index;
            if select_product(panel, index) {
                if tokens && !super::protocol::choose_payment(panel, true) {
                    // Tokens no longer pay for this offer: never fall back to coins unasked.
                    panel.catalogue = None;
                    panel.browser.selected = usize::MAX;
                } else if let Some((offer, name)) = entered
                    && quoted_offer(panel) == Some(offer)
                {
                    panel.name_input = Some(name);
                }
            }
            panel.feedback = None;
        }
        Err(_) => panel.feedback = Some("Invalid Store browser reply".into()),
    }
}
#[cfg(test)]
#[path = "browser/tests.rs"]
mod tests;
