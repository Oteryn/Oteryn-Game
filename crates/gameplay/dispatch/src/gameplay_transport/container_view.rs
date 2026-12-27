//! BAGS-WIRE-1 (BAGS-0 §5): the server side of capability 14 `CONTAINER_TREE_V1` for one
//! connection.
//!
//! - **Views.** Domain 14 shows up to 16 open containers (`BAGS0-RL-03`), each with its direct
//!   entries and, when visible, its parent. Each delta carries every open view. Views live only on
//!   the connection: every admission, reconnect, resume and transfer starts with none.
//! - **Handles.** A view's container and entries take handles from the session's ITEM-VIEW-1b
//!   table ([`super::item_view`]) as its fourth view, under `ITEMV0-RL-03-CONTAINER-TREE`.
//! - **Command 21.** Opens a container in a new view or in place of an open one, closes a view,
//!   or goes up to the parent. A handle or view that no longer resolves, or a parent that is not
//!   visible, is `STALE`; the Channel owner's observation decides reach and what the item is.
//!   At most 10 view commands per second on a sliding window (`BAGS0-RL-04`): one over the rate
//!   is `REJECTED` with an empty payload before decoding. The window ([`ViewCommandWindow`]) is
//!   per GameSession: it travels in the session continuity across reconnect, resume and transfer.
//! - **`USE`.** With the capability, `USE` on a container handle opens it in a new view; a corpse
//!   stays a domain 11 view at depth 1.
//!
//! - **Refresh (ITEM-LOOP-1, BAGS-USE-1).** After a committed move or USE every open view shows its
//!   container's current observation; a view whose container left carried custody or Ground
//!   reach closes.
//!
//! Nothing here writes: moving an item in the tree is the item loop (`durability::item_loop_move`,
//! BAGS-1).

use super::item_view::{
    ItemHandleTable, ItemKey, ItemViewDelta, ItemViewError, SessionItemView, ViewItem,
};
use oteryn_protocol_oteryn::browse_field::{
    BROWSE_FIELD_CAPACITY, BrowseFieldIntent, BrowseFieldPage,
};
use oteryn_protocol_oteryn::container_tree::{
    ContainerPage, ContainerSeek, ContainerView, ContainerViewIntent, ContainerViewOutcome,
    ContainerViews, MAX_CONTAINER_VIEW_ENTRIES, MAX_CONTAINER_VIEWS,
    encode_container_views_with_appearances,
};
use oteryn_protocol_oteryn::item_view::ItemEntry;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use std::collections::BTreeMap;
use std::iter;
use tokio::time::{Duration, Instant};

pub(super) mod browse_cache;
pub(super) mod browse_projection;
pub(super) mod browse_rules;
pub(super) mod refresh;

/// `BAGS0-RL-04`: view commands per [`VIEW_COMMAND_WINDOW`].
pub const MAX_VIEW_COMMANDS_PER_WINDOW: usize = 10;
pub const VIEW_COMMAND_WINDOW: Duration = Duration::from_secs(1);

/// What the Channel owner observes for a container a view command or `USE` names, with reach
/// already decided against the actor's position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerObservation {
    /// The item is gone or no longer visible to this session.
    Gone,
    /// A visible item that is not a container, or a corpse (domain 11).
    NotAContainer,
    /// A container out of reach.
    TooFar,
    /// A container in reach: its parent, its entry count and its direct entries in display order.
    Container {
        carried: bool,
        parent: Option<ItemKey>,
        capacity: u8,
        entries: Vec<ViewItem>,
    },
    /// The complete eligible tile stack, before page and handle limits are applied.
    BrowseField {
        position: WorldTilePosition,
        entries: Vec<ViewItem>,
        /// Keeps the Channel's weak tile cache alive only while a viewer holds it.
        lease: Option<browse_cache::BrowseLease>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenView {
    carried: bool,
    container: ItemKey,
    parent: Option<ItemKey>,
    capacity: u8,
    entries: Vec<ViewItem>,
    browse: Option<BrowseFieldPage>,
    browse_lease: Option<browse_cache::BrowseLease>,
    page: Option<(u16, u8)>,
    // Rows already returned by a contiguous, full-width rack scan.
    scanned_rows: Vec<ViewItem>,
}

impl OpenView {
    fn keep_browse_order(&mut self, previous: &Self) {
        if self.browse.is_none() || previous.browse.is_none() || self.browse_lease.is_some() {
            return;
        }
        // Tile notifications retain surviving order and append newly added items.
        let mut remaining: BTreeMap<_, _> = self.entries.iter().map(|e| (e.key, *e)).collect();
        let mut ordered = Vec::with_capacity(self.entries.len());
        for entry in &previous.entries {
            if let Some(current) = remaining.remove(&entry.key) {
                ordered.push(current);
            }
        }
        for entry in &self.entries {
            if remaining.remove(&entry.key).is_some() {
                ordered.push(*entry);
            }
        }
        self.entries = ordered;
    }

    fn page_entries(&self) -> &[ViewItem] {
        match self.browse {
            Some(page) => {
                let start = usize::from(page.index);
                let end = (start + usize::from(BROWSE_FIELD_CAPACITY)).min(self.entries.len());
                &self.entries[start..end]
            }
            None => {
                let Some((offset, width)) = self.page else {
                    return &self.entries;
                };
                let start = usize::from(offset);
                let end = (start + usize::from(width)).min(self.entries.len());
                &self.entries[start..end]
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    New,
    View(u8),
    Browse,
    Seek(u8, u16),
}

/// An open or up that waits for the Channel owner's observation of `key`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingOpen {
    key: ItemKey,
    slot: Slot,
}

impl PendingOpen {
    /// `USE` on a container handle: a new view.
    pub const fn new_view(key: ItemKey) -> Self {
        Self {
            key,
            slot: Slot::New,
        }
    }

    pub const fn key(&self) -> ItemKey {
        self.key
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerPlan {
    /// The command is decided; the domain 14 delta, if any, follows the result.
    Decided(ContainerViewOutcome, Option<ItemViewDelta>),
    /// Observe the container, then [`ContainerViewState::apply`].
    Observe(PendingOpen),
}

/// `BAGS0-RL-04`: the instants of one GameSession's view commands still inside the sliding
/// window. It is carried in [`super::item_view::ItemViewContinuity`], so a reconnect, resume or
/// transfer keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewCommandWindow([Option<Instant>; MAX_VIEW_COMMANDS_PER_WINDOW]);

impl ViewCommandWindow {
    pub const EMPTY: Self = Self([None; MAX_VIEW_COMMANDS_PER_WINDOW]);

    /// Whether one more view command fits the sliding window ending at `now`; if so it is
    /// recorded in a place that is free or has left the window.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < VIEW_COMMAND_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

impl Default for ViewCommandWindow {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// One connection's open container views.
#[derive(Debug, Default)]
pub struct ContainerViewState {
    views: BTreeMap<u8, OpenView>,
    browse_field: bool,
    house_capacity_v2: bool,
}

impl ContainerViewState {
    /// Authenticated supplementary capability446, not an intent field.
    pub fn with_house_container_capacity(mut self) -> Self {
        self.house_capacity_v2 = true;
        self
    }
    pub(super) fn house_capacity_v2(&self) -> bool {
        self.house_capacity_v2
    }

    pub fn with_browse_field(mut self) -> Self {
        self.browse_field = true;
        self
    }

    pub(super) fn carried_entry_definition(&self, key: ItemKey) -> Option<std::num::NonZeroU32> {
        self.views
            .values()
            .filter(|view| view.carried)
            .flat_map(OpenView::page_entries)
            .find(|entry| entry.key == key)
            .map(|entry| entry.item_definition_ref)
    }

    pub(super) fn container_for_view(&self, id: u8) -> Option<ItemKey> {
        self.views.get(&id).map(|view| view.container)
    }

    /// Item definition from an open container page.
    pub(super) fn projected_definition(&self, key: ItemKey) -> Option<std::num::NonZeroU32> {
        self.views
            .values()
            .flat_map(|view| view.page_entries().iter().chain(&view.scanned_rows))
            .find(|item| item.key == key)
            .map(|item| item.item_definition_ref)
    }

    /// The parent in the published container view. Two open views can disagree
    /// after another resident moves the item. Such an observation is ambiguous.
    pub(super) fn observed_item_parent(&self, item: ItemKey) -> Result<Option<[u8; 16]>, ()> {
        let mut parent = None;
        for view in self.views.values() {
            if let ItemKey::Instance(candidate) = view.container
                && view.browse.is_none()
                && view
                    .page_entries()
                    .iter()
                    .chain(&view.scanned_rows)
                    .any(|entry| entry.key == item)
            {
                if parent.is_some_and(|previous| previous != candidate) {
                    return Err(());
                }
                parent = Some(candidate);
            }
        }
        Ok(parent)
    }

    #[cfg(test)]
    pub fn open_views(&self) -> usize {
        self.views.len()
    }

    /// The containers of the open views, in view order.
    pub fn containers(&self) -> Vec<ItemKey> {
        self.views.values().map(|view| view.container).collect()
    }

    /// After a committed move or USE: each open view shows the current observation of its container in
    /// `observed`; a view whose container is gone, out of reach, no longer a container or not
    /// observed closes. `None` when nothing changed, or when the refreshed views would not encode
    /// (they then stay as they were).
    pub fn refresh(
        &mut self,
        item_view: &mut SessionItemView,
        observed: &[(ItemKey, Option<ContainerObservation>)],
    ) -> Result<Option<ItemViewDelta>, ItemViewError> {
        let mut next = BTreeMap::new();
        for (id, view) in &self.views {
            let observation = observed
                .iter()
                .find(|(key, _)| *key == view.container)
                .and_then(|(_, observation)| observation.as_ref());
            if let Some(mut refreshed) =
                observation.and_then(|o| self.observed_view(view.container, o))
            {
                refreshed.keep_browse_order(view);
                refreshed
                    .scanned_rows
                    .extend(view.scanned_rows.iter().copied().filter(|seen| {
                        refreshed
                            .entries
                            .iter()
                            .any(|current| current.key == seen.key)
                    }));
                if let Some((offset, width)) = view.page
                    && refreshed.browse.is_none()
                    && width <= refreshed.capacity
                {
                    let last = refreshed.entries.len().saturating_sub(1) / usize::from(width);
                    let last = u16::try_from(last).map_err(|_| ItemViewError::Encode)?;
                    refreshed.page =
                        Some((offset.min(last.saturating_mul(u16::from(width))), width));
                }
                if let (Some(previous), Some(page)) = (view.browse, refreshed.browse.as_mut()) {
                    page.index = browse_rules::refresh_index(previous.index, page.total);
                }
                next.insert(*id, refreshed);
            }
        }
        if next == self.views {
            return Ok(None);
        }
        self.commit(item_view, next)
    }

    fn observed_view(
        &self,
        container: ItemKey,
        observation: &ContainerObservation,
    ) -> Option<OpenView> {
        match observation {
            ContainerObservation::Container {
                carried,
                parent,
                capacity,
                entries,
            } => Some(OpenView {
                carried: *carried,
                container,
                parent: parent
                    .filter(|p| self.browse_field || !matches!(p, ItemKey::BrowseField { .. })),
                capacity: *capacity,
                entries: entries.clone(),
                browse: None,
                browse_lease: None,
                page: (container == ItemKey::Inbox).then_some((0, *capacity)),
                scanned_rows: Vec::new(),
            }),
            ContainerObservation::BrowseField {
                position,
                entries,
                lease,
            } if self.browse_field => Some(OpenView {
                carried: false,
                container,
                parent: None,
                capacity: BROWSE_FIELD_CAPACITY,
                entries: entries.clone(),
                browse: Some(BrowseFieldPage {
                    position: *position,
                    index: 0,
                    total: u16::try_from(entries.len()).ok()?,
                }),
                browse_lease: lease.clone(),
                page: None,
                scanned_rows: Vec::new(),
            }),
            _ => None,
        }
    }

    pub fn plan_browse(&self, intent: BrowseFieldIntent) -> ContainerPlan {
        if !self.browse_field {
            return ContainerPlan::Decided(ContainerViewOutcome::Stale, None);
        }
        let (key, slot) = match intent {
            BrowseFieldIntent::Open { position } => (
                ItemKey::BrowseField {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                },
                Slot::Browse,
            ),
            BrowseFieldIntent::Seek { view_id, index } => {
                let Some(view) = self.views.get(&view_id).filter(|v| v.browse.is_some()) else {
                    return ContainerPlan::Decided(ContainerViewOutcome::Stale, None);
                };
                (view.container, Slot::Seek(view_id, index))
            }
        };
        ContainerPlan::Observe(PendingOpen { key, slot })
    }

    pub(super) fn ordinary_page_container(&self, id: u8) -> Option<ItemKey> {
        self.views
            .get(&id)
            .filter(|view| view.browse.is_none())
            .map(|view| view.container)
    }

    pub(super) fn apply_page(
        &mut self,
        item_view: &mut SessionItemView,
        seek: ContainerSeek,
        observation: ContainerObservation,
    ) -> Result<Option<(ContainerPage, ItemViewDelta)>, ItemViewError> {
        let Some(key) = self.ordinary_page_container(seek.view_id) else {
            return Ok(None);
        };
        let Some(mut view) = self
            .observed_view(key, &observation)
            .filter(|view| view.browse.is_none() && seek.page_size <= view.capacity)
        else {
            return Ok(None);
        };
        let total = u16::try_from(view.entries.len()).map_err(|_| ItemViewError::Encode)?;
        if seek.offset != 0 && seek.offset >= total {
            return Ok(None);
        }
        view.page = Some((seek.offset, seek.page_size));
        if self.house_capacity_v2
            && usize::from(seek.page_size) == MAX_CONTAINER_VIEW_ENTRIES
            && total > u16::from(seek.page_size)
            && total <= u16::from(view.capacity)
        {
            let start = usize::from(seek.offset);
            let end = (start + usize::from(seek.page_size)).min(view.entries.len());
            if seek.offset == 0 {
                view.scanned_rows.extend_from_slice(&view.entries[..end]);
            } else if let Some(previous) = self.views.get(&seek.view_id)
                && previous.page == Some((seek.offset - u16::from(seek.page_size), seek.page_size))
                && !previous.scanned_rows.is_empty()
            {
                if previous.scanned_rows != view.entries[..start] {
                    return Ok(None);
                }
                view.scanned_rows.extend_from_slice(&view.entries[..end]);
            }
        }
        let mut next = self.views.clone();
        next.insert(seek.view_id, view);
        let page = ContainerPage {
            offset: seek.offset,
            total,
            page_size: seek.page_size,
        };
        Ok(self.commit(item_view, next)?.map(|delta| (page, delta)))
    }

    /// The first step of one command 21: a close is decided here; an open or up names the
    /// container to observe.
    pub fn plan(
        &mut self,
        item_view: &mut SessionItemView,
        intent: ContainerViewIntent,
    ) -> Result<ContainerPlan, ItemViewError> {
        let stale = Ok(ContainerPlan::Decided(ContainerViewOutcome::Stale, None));
        match intent {
            ContainerViewIntent::Open {
                handle,
                replace_view,
            } => {
                let Some(key) = item_view.resolve(handle) else {
                    return stale;
                };
                let slot = match replace_view {
                    Some(id) if self.views.contains_key(&id) => Slot::View(id),
                    Some(_) => return stale,
                    None => Slot::New,
                };
                Ok(ContainerPlan::Observe(PendingOpen { key, slot }))
            }
            ContainerViewIntent::Close { view_id } => {
                let mut next = self.views.clone();
                if next.remove(&view_id).is_none() {
                    return stale;
                }
                Ok(match self.commit(item_view, next)? {
                    Some(delta) => {
                        ContainerPlan::Decided(ContainerViewOutcome::Closed, Some(delta))
                    }
                    None => ContainerPlan::Decided(ContainerViewOutcome::Stale, None),
                })
            }
            ContainerViewIntent::Up { view_id } => {
                let parent = self
                    .views
                    .get(&view_id)
                    .and_then(|view| view.parent)
                    .filter(|parent| item_view.table().handle(parent).is_some());
                match parent {
                    Some(key) => Ok(ContainerPlan::Observe(PendingOpen {
                        key,
                        slot: Slot::View(view_id),
                    })),
                    None => stale,
                }
            }
        }
    }

    /// The second step of an open, up or container `USE`, on the Channel owner's observation
    /// (`None` when it cannot be observed: `STALE`). An ordinary container shows in one view
    /// only. Browse fields can share their tile across IDs, each retaining its own page.
    /// Views that would not encode leave everything unchanged and are `STALE`.
    pub fn apply(
        &mut self,
        item_view: &mut SessionItemView,
        pending: PendingOpen,
        observation: Option<ContainerObservation>,
    ) -> Result<(ContainerViewOutcome, Option<ItemViewDelta>), ItemViewError> {
        match &observation {
            None | Some(ContainerObservation::Gone) => {
                return Ok((ContainerViewOutcome::Stale, None));
            }
            Some(ContainerObservation::NotAContainer) => {
                return Ok((ContainerViewOutcome::NotAContainer, None));
            }
            Some(ContainerObservation::TooFar) => return Ok((ContainerViewOutcome::TooFar, None)),
            Some(
                ContainerObservation::Container { .. } | ContainerObservation::BrowseField { .. },
            ) => {}
        };
        let Some(mut opened) = observation
            .as_ref()
            .and_then(|o| self.observed_view(pending.key, o))
        else {
            return Ok((ContainerViewOutcome::Stale, None));
        };
        if let Some(previous) = self
            .views
            .values()
            .find(|view| view.container == pending.key && view.browse.is_some())
        {
            // Production observations carry the shared cache order. Unleased observations
            // use the existing alias as that same ordering authority.
            opened.keep_browse_order(previous);
        }
        let mut next = self.views.clone();
        if opened.browse.is_some() {
            // Crystal addContainer changes only the requested ID. Other IDs retain their
            // pages, but all must publish the same current tile contents and total.
            for alias in next
                .values_mut()
                .filter(|view| view.container == pending.key && view.browse.is_some())
            {
                let mut refreshed = opened.clone();
                if let (Some(previous), Some(page)) = (alias.browse, refreshed.browse.as_mut()) {
                    page.index = browse_rules::refresh_index(previous.index, page.total);
                }
                *alias = refreshed;
            }
        }
        let shown = if opened.browse.is_none() {
            next.iter()
                .find(|(_, view)| view.container == pending.key)
                .map(|(id, _)| *id)
        } else {
            None
        };
        let id = match (pending.slot, shown) {
            (Slot::Browse, _) => {
                let Some(page) = opened.browse else {
                    return Ok((ContainerViewOutcome::Stale, None));
                };
                let (Ok(x), Ok(y)) = (
                    u16::try_from(page.position.x),
                    u16::try_from(page.position.y),
                ) else {
                    return Ok((ContainerViewOutcome::Stale, None));
                };
                let id = browse_rules::dummy_view_id(x, y);
                if let Some(occupant) = next.remove(&id) {
                    // Crystal game.cpp:5077-5078 / player.cpp:11773-11782 closes every
                    // visible alias of the occupant. Approved snapshot adaptation
                    // (PR #2765, ANSWER6543254285): retire those bindings as well,
                    // without retaining the donor's hidden aliases and later reopen effects.
                    next.retain(|_, view| view.container != occupant.container);
                    return Ok(match self.commit(item_view, next)? {
                        Some(delta) => (ContainerViewOutcome::Closed, Some(delta)),
                        None => (ContainerViewOutcome::Stale, None),
                    });
                }
                id
            }
            (Slot::Seek(id, index), _) => {
                let Some(page) = opened.browse.as_mut() else {
                    return Ok((ContainerViewOutcome::Stale, None));
                };
                if !browse_rules::valid_seek(index, page.total) {
                    return Ok((ContainerViewOutcome::Stale, None));
                }
                page.index = index;
                id
            }
            (Slot::View(id), _) | (Slot::New, Some(id)) => id,
            (Slot::New, None) => {
                match (0..MAX_CONTAINER_VIEWS as u8).find(|id| !next.contains_key(id)) {
                    Some(id) => id,
                    None => return Ok((ContainerViewOutcome::TooManyViews, None)),
                }
            }
        };
        if let Some(other) = shown.filter(|other| *other != id) {
            next.remove(&other);
        }
        next.insert(id, opened);
        Ok(match self.commit(item_view, next)? {
            Some(delta) => (ContainerViewOutcome::Opened, Some(delta)),
            None => (ContainerViewOutcome::Stale, None),
        })
    }

    /// Makes `next` the open views and returns the domain 14 delta, or `None` (nothing changed)
    /// when its handles are over the bound or it does not encode.
    fn commit(
        &mut self,
        item_view: &mut SessionItemView,
        next: BTreeMap<u8, OpenView>,
    ) -> Result<Option<ItemViewDelta>, ItemViewError> {
        let keys: Vec<ItemKey> = next
            .values()
            .flat_map(|view| {
                iter::once(view.container)
                    .chain(
                        view.parent
                            .filter(|p| matches!(p, ItemKey::BrowseField { .. } | ItemKey::Inbox)),
                    )
                    .chain(view.page_entries().iter().map(|e| e.key))
                    .chain(view.scanned_rows.iter().map(|e| e.key))
            })
            .collect();
        let appearances = item_view.appearances();
        let encode = |table: &ItemHandleTable| {
            let views = next
                .iter()
                .map(|(id, view)| encode_view(table, *id, view))
                .collect::<Result<_, _>>()?;
            encode_container_views_with_appearances(
                &ContainerViews { views },
                self.browse_field,
                self.house_capacity_v2,
                appearances,
            )
            .map_err(|_| ItemViewError::Encode)
        };
        match item_view.tree_delta(&keys, encode) {
            Ok(delta) => {
                self.views = next;
                Ok(Some(delta))
            }
            Err(ItemViewError::Encode | ItemViewError::LimitExceeded) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn encode_view(
    table: &ItemHandleTable,
    view_id: u8,
    view: &OpenView,
) -> Result<ContainerView, ItemViewError> {
    Ok(ContainerView {
        view_id,
        container_handle: table.handle(&view.container).ok_or(ItemViewError::Encode)?,
        parent_handle: view.parent.and_then(|parent| table.handle(&parent)),
        capacity: view.capacity,
        browse: view.browse,
        entries: view
            .page_entries()
            .iter()
            .map(|item| {
                Ok(ItemEntry {
                    appearance_id: item.appearance_id,
                    handle: table.handle(&item.key).ok_or(ItemViewError::Encode)?,
                    item_definition_ref: item.item_definition_ref,
                    count: item.count,
                    sub_type: item.sub_type,
                })
            })
            .collect::<Result<_, ItemViewError>>()?,
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "container_view_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "container_view/browse_tests.rs"]
mod browse_tests;
