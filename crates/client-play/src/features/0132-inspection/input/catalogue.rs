use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        mailbox::{Mailbox, lock},
    },
};
use oteryn_client_ui::inspection::{Request, catalogue, request};
use tokio::sync::mpsc::UnboundedSender;
#[cfg(bevy_shell)]
type CataloguePrice = (
    Option<u64>,
    Option<u64>,
    Option<u64>,
    Option<oteryn_client_ui::analyser::PriceSource>,
);
#[cfg(bevy_shell)]
impl Mailbox {
    fn catalogue_price(&self, item: u32) -> CataloguePrice {
        let market = self
            .market
            .details
            .statistics
            .as_ref()
            .filter(|s| s.definition == item)
            .and_then(|s| s.average);
        let merchant = self
            .npc_shop
            .live
            .quotes()
            .iter()
            .filter(|q| {
                q.item == item
                    && q.side == oteryn_client_ui::npc_shop::NpcTradeSide::Sell
                    && q.count == 1
            })
            .map(|q| u64::from(q.price))
            .max();
        (
            market,
            merchant,
            self.analyser.loot_prices.get(&item).copied(),
            self.analyser.loot_sources.get(&item).copied(),
        )
    }
}
impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn catalogue_price(&self, item: u32) -> CataloguePrice {
        let mailbox = lock(&self.mailbox);
        mailbox.catalogue_price(item)
    }
    /// Whether the market values the item, or would without its own value.
    #[cfg(bevy_shell)]
    pub fn catalogue_by_market(&self, item: u32) -> bool {
        use oteryn_client_ui::analyser::PriceSource;
        let analyser = &lock(&self.mailbox).analyser;
        match analyser.loot_sources.get(&item) {
            Some(PriceSource::Market) => true,
            Some(PriceSource::Merchant) => false,
            _ => analyser.loot_market.contains(&item),
        }
    }
    /// Chooses what values the item once it has no own value.
    #[cfg(bevy_shell)]
    pub fn catalogue_choose_market(&self, item: u32, market: bool) {
        let chosen = &mut lock(&self.mailbox).analyser.loot_market;
        if market {
            chosen.insert(item);
        } else {
            chosen.remove(&item);
        }
    }
    /// Values an item in the loot analyser. A source without a price leaves the item without
    /// one until the source reports it.
    #[cfg(bevy_shell)]
    pub fn catalogue_choose_price(
        &self,
        id: u32,
        source: oteryn_client_ui::analyser::PriceSource,
        price: Option<u64>,
    ) -> bool {
        use oteryn_client_ui::analyser::Tool;
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.analyser.selected || !knows(&mailbox.discovery.inspection, id) {
            return false;
        }
        let Some(price) = price else {
            mailbox.analyser.loot_sources.insert(id, source);
            mailbox.refresh_loot_quote(id, None, source);
            return true;
        };
        let analyser = &mut mailbox.analyser;
        let old = analyser.tool;
        analyser.tool = Tool::Loot;
        let saved = oteryn_client_ui::analyser::set_item_price(
            analyser,
            &id.to_string(),
            &price.to_string(),
        );
        analyser.tool = old;
        if saved {
            analyser.loot_sources.insert(id, source);
        }
        saved
    }
    pub fn item_catalogue_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        set_catalogue_open(&mut mailbox, open);
    }
    #[cfg(bevy_shell)]
    pub fn catalogue_loot_options(&self, id: Option<u32>) -> (bool, bool, bool) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.analyser.selected,
            id.is_some_and(|id| mailbox.analyser.loot_tracked.contains(&id)),
            id.is_some_and(|id| mailbox.npc_shop.sale_exclusions.contains(&id)),
        )
    }
    #[cfg(bevy_shell)]
    pub fn catalogue_loot_preference(&self, id: u32, tracking: bool, enabled: bool) {
        let mut mailbox = lock(&self.mailbox);
        if !knows(&mailbox.discovery.inspection, id) {
            return;
        }
        if tracking {
            if mailbox.analyser.selected {
                oteryn_client_ui::analyser::tracking::select_confirmed(
                    &mut mailbox.analyser,
                    id,
                    enabled,
                );
            }
        } else if enabled {
            mailbox.npc_shop.sale_exclusions.insert(id);
        } else {
            mailbox.npc_shop.sale_exclusions.remove(&id);
        }
    }
    /// Keeps the items that the character chose at an earlier login out of the quick sales.
    #[cfg(bevy_shell)]
    pub fn keep_sale_exclusions(&self, items: &std::collections::BTreeSet<u32>) {
        let kept = &mut lock(&self.mailbox).npc_shop.sale_exclusions;
        if !items.is_subset(kept) {
            kept.extend(items);
        }
    }
    pub fn item_catalogue_select(&self, definition: u32) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.discovery.inspection;
        if panel.selected && !panel.pending && panel.catalogue.contains_key(&definition) {
            panel.catalogue_definition = definition.to_string();
            panel.catalogue_drop_next = None;
            panel.catalogue_market = None;
        }
    }

    /// Consume the displayed drop cursor without changing the selected catalogue item.
    pub fn item_catalogue_continue_drops(&self, reference: u32, after: u16) {
        let command = {
            let mut mailbox = lock(&self.mailbox);
            let panel = &mut mailbox.discovery.inspection;
            if panel.pending
                || !panel.selected
                || panel.catalogue_definition.parse() != Ok(reference)
                || panel.catalogue_drop_next != Some(after)
                || !panel.catalogue.contains_key(&reference)
            {
                return;
            }
            panel.catalogue_drop_next = None;
            request(
                panel,
                Request::CatalogueQuery(catalogue::Query::Drops { reference, after }),
            )
        };
        if let Some(command) = command {
            self.discovery_send(command);
        }
    }

    pub fn item_catalogue_filter(&self, search: &str, category: &str) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.discovery.inspection;
        if !panel.pending
            && search.len() <= 256
            && category.len() <= 128
            && !search.contains('\0')
            && !category.contains('\0')
        {
            panel.search = search.into();
            panel.category = category.into();
        }
    }
    /// Puts back the filter and the next page of the list that a refused browse left in place.
    #[cfg(bevy_shell)]
    pub fn item_catalogue_restore(&self, search: &str, category: &str, next: Option<u32>) {
        self.item_catalogue_filter(search, category);
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.discovery.inspection;
        if !panel.pending {
            panel.catalogue_next = next;
        }
    }
    #[cfg(bevy_shell)]
    pub fn request_equipment_details(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.discovery.inspection;
        if let Some(command) = oteryn_client_ui::inspection::request_equipment(panel)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            panel.equipment_pending = None;
            panel.pending = false;
            panel.feedback = "The session has ended".into();
        }
    }
    pub fn item_catalogue_request(&self, action: usize) {
        submit(&mut lock(&self.mailbox), &self.commands, action);
    }
    pub fn item_catalogue_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        set_catalogue_open(&mut mailbox, true);
        mailbox.request_panel_read(
            crate::play::activity_scope::PanelRead::ItemCatalogue,
            &self.commands,
            |mailbox, commands| {
                submit(mailbox, commands, 0);
            },
        );
    }
    pub fn item_catalogue_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        if !oteryn_client_ui::inspection::open_key(events) {
            return false;
        }
        {
            let mailbox = lock(&self.mailbox);
            if !mailbox.discovery.inspection.selected && !mailbox.scope_initialize {
                return false;
            }
        }
        self.item_catalogue_open();
        true
    }
}
/// Whether the open catalogue has shown this item; a page on its way does not matter here.
#[cfg(bevy_shell)]
fn knows(panel: &oteryn_client_ui::inspection::Panel, id: u32) -> bool {
    panel.catalogue_open
        && panel.selected
        && (panel.catalogue.contains_key(&id)
            || panel
                .inspected_items
                .iter()
                .any(|item| item.definition_ref == id))
}
pub(super) fn set_catalogue_open(mailbox: &mut crate::play::mailbox::Mailbox, open: bool) {
    #[cfg(bevy_shell)]
    if open && !mailbox.discovery.inspection.catalogue_open {
        use crate::play::feature_0199_cyclopedia_character::input::Window;
        mailbox.cyclopedia_openings.begin(Window::Catalogue);
    }
    mailbox.discovery.inspection.catalogue_open = open;
    mailbox.discovery.inspection.catalogue_item = None;
}

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
) {
    let panel = &mut mailbox.discovery.inspection;
    if !panel.selected || panel.pending {
        return;
    }
    panel.category = panel.category.trim().into();
    let selected = panel
        .catalogue_definition
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0);
    if let Some(reference) = selected {
        panel.catalogue_definition = reference.to_string();
    }
    if action == 9 {
        let Some(definition) = selected.filter(|n| panel.catalogue.contains_key(n)) else {
            panel.feedback = "Select a catalogue item before browsing offers".into();
            return;
        };
        if crate::play::feature_0063_market::input::enqueue_legacy_book(
            mailbox, commands, definition,
        ) {
            mailbox.discovery.inspection.catalogue_market = Some(definition);
        } else {
            mailbox.discovery.inspection.feedback =
                "Market offers are unavailable or waiting for the server".into();
        }
        return;
    }
    if action == 4 || action == 5 {
        let keys: Vec<_> = panel
            .ordered_items()
            .map(|item| item.definition_ref)
            .collect();
        if keys.is_empty() {
            return;
        }
        let current = selected
            .and_then(|id| keys.iter().position(|key| *key == id))
            .unwrap_or(0);
        let index = if action == 4 {
            (current + keys.len() - 1) % keys.len()
        } else {
            (current + 1) % keys.len()
        };
        panel.catalogue_definition = keys[index].to_string();
        panel.catalogue_drop_next = None;
        panel.catalogue_market = None;
        return;
    }
    let query = match action {
        0..=3 => {
            if action == 2 || action == 3 {
                panel.select_category(action == 2);
            }
            let category = if panel.category.trim().is_empty() {
                0
            } else {
                let Some(index) = panel
                    .catalogue_query_categories
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(panel.category.trim()))
                else {
                    panel.feedback =
                        "Browse first, then select one of the server's categories".into();
                    return;
                };
                (index + 1) as u8
            };
            let after = if action == 1 {
                let same_filters = match panel.catalogue_items_query {
                    Some(
                        query @ catalogue::Query::Items {
                            category: previous, ..
                        },
                    ) => {
                        previous == category
                            && catalogue::search(query).ok().as_deref() == Some(panel.search.trim())
                    }
                    _ => false,
                };
                if !same_filters {
                    panel.feedback = "Browse again after changing catalogue filters".into();
                    return;
                }
                let Some(next) = panel.catalogue_next else {
                    panel.feedback = "End of item catalogue".into();
                    return;
                };
                next
            } else {
                0
            };
            let alphabetical = after == 0
                || matches!(
                    panel.catalogue_items_query,
                    Some(catalogue::Query::Items {
                        alphabetical: true,
                        ..
                    })
                );
            let Ok(query) =
                catalogue::ordered_items(after, category, panel.search.trim(), alphabetical)
            else {
                panel.feedback = "Use a shorter item name for the search".into();
                return;
            };
            Request::CatalogueQuery(query)
        }
        6..=8 => {
            let Some(reference) = selected else {
                panel.feedback = "Select a catalogue item".into();
                return;
            };
            if action == 6 {
                Request::Catalogue(reference)
            } else {
                let after = if action == 8 {
                    if !matches!(panel.last_request, Some(Request::CatalogueQuery(catalogue::Query::Drops { reference: previous, .. })) if previous == reference)
                    {
                        panel.feedback =
                            "Browse drop sources again after changing the selected item".into();
                        return;
                    }
                    let Some(next) = panel.catalogue_drop_next else {
                        panel.feedback = "End of drop sources".into();
                        return;
                    };
                    next
                } else {
                    0
                };
                Request::CatalogueQuery(catalogue::Query::Drops { reference, after })
            }
        }
        _ => return,
    };
    // A refused or malformed reply must not leave a cursor from an older query usable.
    if let Request::CatalogueQuery(catalogue::Query::Items { after, .. }) = query {
        if after == 0 {
            panel.equipment_details.clear();
        }
        panel.catalogue_next = None;
    }
    if matches!(
        query,
        Request::CatalogueQuery(catalogue::Query::Drops { .. })
    ) {
        panel.catalogue_drop_next = None;
    }
    if let Some(command) = request(panel, query)
        && commands.send(PlayCommand::ServerMechanic(command)).is_err()
    {
        panel.pending = false;
        panel.feedback = "The session has ended".into();
    }
}
