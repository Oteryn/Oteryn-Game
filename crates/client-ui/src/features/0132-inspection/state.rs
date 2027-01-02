use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub allow_inspection: bool,
    pub permission_pending: Option<bool>,
    /// The last successful poll, with acknowledged grants removed.
    pub permission_requests: Option<Vec<oteryn_client_runtime::combat::EntityRef>>,
    /// Outbound grants acknowledged during this session.
    pub confirmed_grants: std::collections::BTreeSet<oteryn_client_runtime::combat::EntityRef>,
    /// Separate, individually acknowledged grants to inspect allocated wheel points.
    pub wheel_grants: std::collections::BTreeSet<oteryn_client_runtime::combat::EntityRef>,
    pub permission_retry_at: Option<(bool, std::time::Instant)>,
    /// How often in a row the server left this change unanswered.
    pub permission_tries: u8,
    pub equipment_details: std::collections::BTreeMap<u32, Option<InspectedItem>>,
    pub equipment_pending: Option<u32>,
    pub catalogue_open: bool,
    /// The item another window opened the catalogue for.
    pub catalogue_item: Option<u32>,
    pub catalogue_loaded: bool,
    pub catalogue_next: Option<u32>,
    /// The browse ended at the most items this client keeps; the server has more.
    pub catalogue_cut: bool,
    pub catalogue_drop_next: Option<u16>,
    pub catalogue_query_categories: Vec<String>,
    pub catalogue_market: Option<u32>,
    pub catalogue: std::collections::BTreeMap<u32, InspectedItem>,
    /// Confirmed detail replies retained independently of paged browse summaries.
    pub inspected_items: std::collections::VecDeque<InspectedItem>,
    pub catalogue_query: Option<catalogue::PageQuery>,
    pub catalogue_items_query: Option<catalogue::Query>,
    pub catalogue_market_requested: Option<u32>,
    pub catalogue_sources: Vec<String>,
    pub catalogue_source_next: Option<u32>,
    pub catalogue_source_definition: u32,
    pub catalogue_page: Option<catalogue::Page>,
    pub catalogue_categories: std::collections::BTreeSet<String>,
    pub catalogue_definition: String,
    pub search: String,
    pub category: String,
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub last_request: Option<Request>,
    /// The trade item to look at once the answer on its way is here.
    pub wished_trade_look: Option<Request>,
    pub reply: Option<Reply>,
    pub player_description: Option<String>,
    pub feedback: String,
}
impl Panel {
    /// A permission change got no answer. It is tried again only a few times, but the player's
    /// opposite choice goes out at once.
    pub fn permission_unanswered(&mut self, allow: bool, now: std::time::Instant) {
        const TRIES: u8 = 3;
        let again = self
            .permission_retry_at
            .is_some_and(|(previous, _)| previous == allow);
        self.permission_tries = if again {
            self.permission_tries.saturating_add(1)
        } else {
            1
        };
        let wait = if self.permission_tries < TRIES {
            std::time::Duration::from_secs(5)
        } else {
            std::time::Duration::from_secs(24 * 60 * 60)
        };
        self.permission_retry_at = Some((allow, now + wait));
    }
}

pub(super) fn item_categories(item: &InspectedItem) -> impl Iterator<Item = &str> {
    catalogue::categories(item)
}
impl Panel {
    pub fn categories(&self) -> Vec<&str> {
        if !self.catalogue_query_categories.is_empty() {
            return self
                .catalogue_query_categories
                .iter()
                .map(String::as_str)
                .collect();
        }
        let mut categories = std::collections::BTreeMap::new();
        for category in self
            .catalogue_categories
            .iter()
            .map(String::as_str)
            .chain(self.catalogue.values().flat_map(item_categories))
        {
            categories
                .entry(category.to_lowercase())
                .or_insert(category);
        }
        categories.into_values().collect()
    }
    pub fn select_category(&mut self, previous: bool) {
        let categories = self.categories();
        let count = categories.len() + 1;
        let current = categories
            .iter()
            .position(|category| category.eq_ignore_ascii_case(&self.category))
            .map_or(0, |index| index + 1);
        let index = if previous {
            (current + count - 1) % count
        } else {
            (current + 1) % count
        };
        self.category = if index == 0 {
            String::new()
        } else {
            categories[index - 1].to_owned()
        };
    }
}

impl Panel {
    pub(super) fn clear_sources(&mut self) {
        self.catalogue_market_requested = None;
        self.catalogue_sources.clear();
        self.catalogue_source_next = None;
        self.catalogue_source_definition = 0;
    }
    pub fn ordered_items(&self) -> impl Iterator<Item = &InspectedItem> {
        let mut rows: Vec<_> = self.catalogue.values().collect();
        if matches!(
            self.catalogue_items_query,
            Some(catalogue::Query::Items {
                alphabetical: true,
                ..
            })
        ) {
            rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.definition_ref));
        }
        rows.into_iter()
    }
    pub fn select_item(&mut self, previous: bool) -> bool {
        if !self.selected || self.pending || self.catalogue.is_empty() {
            return false;
        }
        let ids: Vec<_> = self
            .ordered_items()
            .map(|item| item.definition_ref)
            .collect();
        let selected = self.catalogue_definition.parse::<u32>().ok();
        let index = ids
            .iter()
            .position(|id| Some(*id) == selected)
            .map_or(0, |index| {
                if previous {
                    (index + ids.len() - 1) % ids.len()
                } else {
                    (index + 1) % ids.len()
                }
            });
        if selected != Some(ids[index]) {
            self.clear_sources();
        }
        self.catalogue_definition = ids[index].to_string();
        true
    }
}

impl Panel {
    pub fn invalidate_catalogue(&mut self) {
        let had_catalogue = self.catalogue_loaded || !self.catalogue.is_empty();
        self.catalogue.clear();
        self.inspected_items.clear();
        self.catalogue_query_categories.clear();
        self.catalogue_next = None;
        self.catalogue_cut = false;
        self.catalogue_drop_next = None;
        self.catalogue_market = None;
        self.catalogue_loaded = false;
        self.catalogue_query = None;
        self.catalogue_items_query = None;
        self.catalogue_page = None;
        self.catalogue_categories.clear();
        self.catalogue_definition.clear();
        self.category.clear();
        self.clear_sources();
        if matches!(
            self.last_request,
            Some(
                Request::Catalogue(_)
                    | Request::CatalogueQuery(_)
                    | Request::CataloguePage(_)
                    | Request::CatalogueSources { .. }
            )
        ) {
            self.pending = false;
            self.last_request = None;
            self.reply = None;
        }
        if had_catalogue {
            self.feedback = "The catalogue scope changed; browse again".into();
        }
    }
}
