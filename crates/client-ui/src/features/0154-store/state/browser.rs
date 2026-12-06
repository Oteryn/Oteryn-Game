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
    pending_catalogue: Option<PendingCatalogue>,
    refused_shortcut: Option<BrowseRequest>,
    pub gender: usize,
    pub direction: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingBrowse {
    request: BrowseRequest,
    cursors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestOrigin {
    UserNavigation,
    Shortcut,
    BackgroundRefresh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingCatalogue {
    origin: RequestOrigin,
    browse: Option<PendingBrowse>,
}

pub(super) enum CatalogueOutcome {
    Installed,
    Refused,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BrowseRequest {
    query: b::Query,
    recent: bool,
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
            pending_catalogue: None,
            refused_shortcut: None,
            gender: 0,
            direction: 2,
        }
    }
}

impl Browser {
    pub(super) fn discard_pending_catalogue(&mut self) {
        self.pending_catalogue = None;
    }

    pub(super) fn begin_catalogue(&mut self, origin: RequestOrigin, browse: Option<PendingBrowse>) {
        if origin != RequestOrigin::BackgroundRefresh {
            self.refused_shortcut = None;
        }
        self.pending_catalogue = Some(PendingCatalogue { origin, browse });
    }

    pub(super) fn finish_catalogue(&mut self, outcome: CatalogueOutcome) -> Option<PendingBrowse> {
        let PendingCatalogue { origin, browse } = self.pending_catalogue.take()?;
        match outcome {
            CatalogueOutcome::Installed => {
                if origin != RequestOrigin::BackgroundRefresh {
                    self.refused_shortcut = None;
                }
                browse
            }
            CatalogueOutcome::Refused if origin == RequestOrigin::Shortcut => {
                self.refused_shortcut = browse.map(|pending| pending.request);
                None
            }
            CatalogueOutcome::Refused | CatalogueOutcome::Invalid => None,
        }
    }
}

impl StorePanel {
    /// Search text for the editor when opening a filtered product view.
    pub fn browse_search_draft(&self) -> &str {
        let browser = &self.browser;
        if self.pending
            && let Some(pending) = &browser.pending_catalogue
            && pending.origin != RequestOrigin::BackgroundRefresh
            && let Some(browse) = &pending.browse
        {
            return &browse.request.query.search;
        }
        browser
            .refused_shortcut
            .as_ref()
            .map_or(&browser.search, |request| &request.query.search)
    }

    /// Search the refused shortcut's catalogue when a retry is available.
    pub fn browse_search(
        &mut self,
        search: &str,
        sort: Option<u8>,
    ) -> Option<ServerMechanicCommand> {
        let browser = &self.browser;
        let (recent, category, current_sort) = browser.refused_shortcut.as_ref().map_or(
            (browser.recent, browser.category.as_str(), browser.sort),
            |request| {
                (
                    request.recent,
                    request.query.category.as_str(),
                    request.query.sort,
                )
            },
        );
        let sort = sort.unwrap_or(current_sort);
        if recent {
            browse_recent(self, search, sort, 0)
        } else {
            let category = category.to_owned();
            browse(self, &category, search, sort, 0)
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
    panel.category = BLESSINGS_CATEGORY.into();
    panel.catalogue = None;
    let command = if panel.browser.page.is_none() || panel.browser.recent {
        browse(panel, BLESSINGS_CATEGORY, "", 0, 0)?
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
    browse_with_origin(
        panel,
        category,
        search,
        sort,
        step,
        RequestOrigin::UserNavigation,
    )
}

pub fn browse_with_origin(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
    step: i8,
    origin: RequestOrigin,
) -> Option<ServerMechanicCommand> {
    browse_page(panel, category, search, sort, step, false, origin)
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
    browse_page(
        panel,
        "featured",
        search,
        sort,
        step,
        true,
        RequestOrigin::UserNavigation,
    )
}

fn browse_page(
    panel: &mut StorePanel,
    category: &str,
    search: &str,
    sort: u8,
    step: i8,
    recent: bool,
    origin: RequestOrigin,
) -> Option<ServerMechanicCommand> {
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
    // Keep the displayed page, query and cursor history together until the reply decodes.
    panel.browser.begin_catalogue(
        origin,
        Some(PendingBrowse {
            request: BrowseRequest { query, recent },
            cursors,
        }),
    );
    Some(command)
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
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        let _ = panel.browser.finish_catalogue(CatalogueOutcome::Refused);
        panel.feedback = Some("Store browse refused; refresh the page".into());
        return;
    }
    match b::Page::decode(&result.payload) {
        Ok(page) => {
            let pending = panel.browser.finish_catalogue(CatalogueOutcome::Installed);
            let view_changed = pending
                .as_ref()
                .is_some_and(|pending| pending.request.recent != panel.browser.recent);
            if panel.confirmed_purchase.is_none() || view_changed {
                panel.catalogue = None;
            }
            let browser = &mut panel.browser;
            if let Some(PendingBrowse {
                request: BrowseRequest { query, recent },
                cursors,
            }) = pending
            {
                browser.recent = recent;
                browser.category = query.category;
                browser.search = query.search;
                browser.sort = query.sort;
                browser.cursors = cursors;
            }
            browser.page = Some(page);
            browser.selected = 0;
            select_product(panel, 0);
            panel.feedback = None;
        }
        Err(_) => {
            let _ = panel.browser.finish_catalogue(CatalogueOutcome::Invalid);
            panel.feedback = Some("Invalid Store browser reply".into());
        }
    }
}
#[cfg(test)]
#[path = "browser/tests.rs"]
mod tests;
