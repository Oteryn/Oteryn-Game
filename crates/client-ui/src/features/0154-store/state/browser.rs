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
    pending_browse: Option<PendingBrowse>,
    pub gender: usize,
    pub direction: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingBrowse {
    query: b::Query,
    recent: bool,
    cursors: Vec<String>,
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
            pending_browse: None,
            gender: 0,
            direction: 2,
        }
    }
}

impl Browser {
    fn commit_query(&mut self, pending: PendingBrowse) {
        self.recent = pending.recent;
        self.category = pending.query.category;
        self.search = pending.query.search;
        self.sort = pending.query.sort;
        self.cursors = pending.cursors;
    }
}

impl StorePanel {
    /// Search text for the editor when opening a filtered product view.
    pub fn browse_search_draft(&self) -> &str {
        let browser = &self.browser;
        if self.pending
            && matches!(
                self.pending_action,
                b::COMMAND_TYPE | b::COMMAND_TYPE_RECENT
            )
            && let Some(pending) = &browser.pending_browse
        {
            return &pending.query.search;
        }
        &browser.search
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
    panel.category = BLESSINGS_CATEGORY.into();
    panel.catalogue = None;
    let command = if panel.browser.page.is_none() || panel.browser.recent {
        browse(panel, BLESSINGS_CATEGORY, "", 0, 0)?
    } else {
        super::protocol::catalogue(panel)?
    };
    panel.page = super::StorePage::Catalogue;
    panel.open = true;
    panel.browse_on_open = false;
    panel.product_navigation = panel.product_navigation.wrapping_add(1);

    let browser = &mut panel.browser;
    browser.category = BLESSINGS_CATEGORY.into();
    browser.search.clear();
    browser.recent = false;
    browser.sort = 0;
    browser.selected = 0;
    browser.cursors = vec![String::new()];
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

/// A product shortcut adopts its filter immediately and starts a fresh catalogue.
pub fn browse_shortcut(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
) -> Option<ServerMechanicCommand> {
    let (command, query) = request_page(panel, category, search, 0, 0, false)?;
    let browser = &mut panel.browser;
    browser.pending_browse = None;
    browser.commit_query(query);
    browser.page = None;
    browser.selected = 0;
    panel.catalogue = None;
    panel.browse_on_open = false;
    panel.product_navigation = panel.product_navigation.wrapping_add(1);
    Some(command)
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
    let (command, pending) = request_page(panel, category, search, sort, step, recent)?;
    // Keep the displayed page, query and cursor history together until the reply decodes.
    panel.browser.pending_browse = Some(pending);
    Some(command)
}

fn request_page(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
    step: i8,
    recent: bool,
) -> Option<(ServerMechanicCommand, PendingBrowse)> {
    if !panel.selected || panel.pending {
        return None;
    }
    let browser = &panel.browser;
    let changed = browser.recent != recent
        || browser.category != category
        || browser.search != search
        || browser.sort != sort;
    let reset = changed || step == 0;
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
    let command = super::protocol::request(
        panel,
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
        },
    )?;
    Some((
        command,
        PendingBrowse {
            query,
            recent,
            cursors,
        },
    ))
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
pub fn apply_browse(panel: &mut StorePanel, result: &ServerMechanicResponse) {
    panel.pending = false;
    let pending = panel.browser.pending_browse.take();
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        panel.feedback = Some("Store browse refused; refresh the page".into());
        return;
    }
    match b::Page::decode(&result.payload) {
        Ok(page) => {
            let view_changed = pending
                .as_ref()
                .is_some_and(|request| request.recent != panel.browser.recent);
            if panel.confirmed_purchase.is_none() || view_changed {
                panel.catalogue = None;
            }
            let browser = &mut panel.browser;
            if let Some(pending) = pending {
                browser.commit_query(pending);
            }
            browser.page = Some(page);
            browser.selected = 0;
            select_product(panel, 0);
            panel.feedback = None;
        }
        Err(_) => panel.feedback = Some("Invalid Store browser reply".into()),
    }
}
#[cfg(test)]
#[path = "browser/tests.rs"]
mod tests;
