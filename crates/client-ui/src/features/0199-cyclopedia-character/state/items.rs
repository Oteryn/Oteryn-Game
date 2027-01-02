use super::{CyclopediaCharacterPanel, Intent};
use oteryn_client_runtime::{
    cyclopedia_character::items::{self as wire, Location, Page, Row},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemSummary {
    pub open: bool,
    pub page: Option<Page>,
    pub location: Option<Location>,
    pub search: String,
    pub names: std::collections::BTreeMap<String, String>,
    pub pending_offset: Option<u16>,
    pub refused_request: Option<u64>,
    pub filtered_unavailable: bool,
    /// The last submitted search exceeded the byte limit and was not sent.
    pub search_too_long: bool,
    pub confirmed_edit_generation: Option<u64>,
    pub(super) pending_filters: Option<(String, Option<Location>)>,
}
impl ItemSummary {
    pub(super) fn filter_input(&self) -> (&str, Option<Location>) {
        self.pending_filters.as_ref().map_or(
            (self.search.as_str(), self.location),
            |(search, location)| (search.as_str(), *location),
        )
    }

    pub fn refusal_message(&self) -> Option<&'static str> {
        if self.search_too_long {
            Some(tr!("Search text is too long"))
        } else if self.filtered_unavailable {
            Some("Filtered Holdings is unavailable in this session")
        } else {
            self.refused_request
                .map(|_| "The server refused or returned an invalid item summary")
        }
    }

    pub fn cancel_request(&mut self) {
        self.pending_offset = None;
        self.pending_filters = None;
    }

    pub fn display_name<'a>(&'a self, row: &'a Row) -> &'a str {
        self.definition_name(&row.definition)
    }

    pub fn definition_name<'a>(&'a self, key: &'a str) -> &'a str {
        self.names.get(key).map_or(key, String::as_str)
    }

    pub fn rows(&self) -> Vec<&Row> {
        let search = self.search.trim().to_lowercase();
        self.page.as_ref().map_or_else(Vec::new, |p| {
            p.rows
                .iter()
                .filter(|r| {
                    self.location.is_none_or(|location| {
                        // Only the server can determine Store origin; it filters before paging.
                        let bucket = match location {
                            Location::StoreInbox => Location::Inbox,
                            other => other,
                        };
                        r.quantities[bucket as usize] > 0
                    }) && (r.definition.to_lowercase().contains(&search)
                        || self.display_name(r).to_lowercase().contains(&search))
                })
                .collect()
        })
    }
}
pub(super) fn request(p: &mut CyclopediaCharacterPanel, intent: Intent) -> Option<FeatureCommand> {
    request_with_filters(p, intent, None)
}

fn request_with_filters(
    p: &mut CyclopediaCharacterPanel,
    intent: Intent,
    filters: Option<(&str, Option<Location>)>,
) -> Option<FeatureCommand> {
    let offset = match intent {
        Intent::ItemsNext => {
            let page = p.items.page.as_ref()?;
            let next = page.offset.checked_add(wire::PAGE_SIZE as u16)?;
            if next >= page.total {
                return None;
            }
            next
        }
        Intent::ItemsPrevious => {
            let offset = p.items.page.as_ref()?.offset;
            if offset == 0 {
                return None;
            }
            offset.saturating_sub(wire::PAGE_SIZE as u16)
        }
        _ => 0,
    };
    request_at(p, offset, filters)
}

pub(super) fn request_at(
    p: &mut CyclopediaCharacterPanel,
    offset: u16,
    filters: Option<(&str, Option<Location>)>,
) -> Option<FeatureCommand> {
    if p.target.is_some() {
        return None;
    }
    let payload = if p.holdings_selected {
        let (search, location) = filters.unwrap_or((&p.items.search, p.items.location));
        wire::filtered::Query {
            offset,
            location,
            search: search.trim().into(),
        }
        .encode()
        .ok()?
    } else {
        wire::request(offset)
    };
    p.pending = true;
    p.command_kind = 388;
    p.feedback = None;
    p.items.pending_offset = Some(offset);
    p.items.refused_request = None;
    p.items.search_too_long = false;
    p.items.filtered_unavailable = false;
    p.items.pending_filters = filters.map(|(search, location)| (search.into(), location));
    Some(FeatureCommand {
        capability: 199,
        kind: 388,
        payload,
    })
}
pub(super) fn apply(p: &mut CyclopediaCharacterPanel, result: &GatedCommandResult) -> bool {
    let wanted = p.items.pending_offset.take();
    let filters = p.items.pending_filters.take();
    if !p.pending {
        return false;
    }
    p.pending = false;
    let Some(offset) = wanted else { return false };
    apply_reply(&mut p.items, offset, p.holdings_selected, filters, result)
}

pub(super) fn apply_reply(
    items: &mut ItemSummary,
    wanted: u16,
    filtered: bool,
    filters: Option<(String, Option<Location>)>,
    result: &GatedCommandResult,
) -> bool {
    items.cancel_request();
    let decoded = if filtered {
        wire::filtered::Page::decode(&result.payload)
            .map(|page| (page.holdings, page.names))
            .ok()
    } else {
        Page::decode(&result.payload)
            .map(|page| (page, Vec::new()))
            .ok()
    };
    let page = matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    )
    .then_some(decoded)
    .flatten()
    .filter(|(page, _)| page.offset == wanted);
    let Some((page, names)) = page else {
        items.refused_request = Some(result.command_id);
        return false;
    };
    items.names = page
        .rows
        .iter()
        .zip(names)
        .map(|(row, name)| (row.definition.clone(), name))
        .collect();
    items.page = Some(page);
    if let Some((search, location)) = filters {
        items.search = search;
        items.location = location;
    }
    true
}

pub fn filter(
    p: &mut CyclopediaCharacterPanel,
    search: &str,
    location: Option<Location>,
) -> Option<FeatureCommand> {
    if !p.selected
        || !p.holdings_selected
        || p.request_pending()
        || search.len() > wire::filtered::MAX_SEARCH_BYTES
    {
        return None;
    }
    wire::filtered::Query {
        offset: 0,
        location,
        search: search.into(),
    }
    .encode()
    .ok()?;
    request_with_filters(p, Intent::Items, Some((search, location)))
}
