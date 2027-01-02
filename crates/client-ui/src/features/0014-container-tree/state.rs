use super::corpse::{self, CorpseWindow};
use oteryn_client_runtime::container_tree::{
    ContainerView, ContainerViewIntent, ContainerViews, ItemEntry, ItemHandle, OpenContainer,
};

use std::collections::{BTreeMap, VecDeque};

#[path = "state/pages.rs"]
mod pages;

/// The view that shows something else, or nothing, after this request.
fn changed_view(intent: ContainerViewIntent) -> Option<u8> {
    match intent {
        ContainerViewIntent::Open { replace_view, .. } => replace_view,
        ContainerViewIntent::Up { view_id } | ContainerViewIntent::Close { view_id } => {
            Some(view_id)
        }
        ContainerViewIntent::OpenDestination { .. } => None,
    }
}

/// The new content of a view comes right after the answer. A view that keeps its content is free
/// again after this time.
const CONTENT_FOLLOWS: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContainerPanel {
    pub bulk: super::BulkMove,
    pub open: bool,
    /// One-shot: a container or corpse was opened and its window is to be shown.
    pub reveal: bool,
    pub house_capacity_v2: bool,
    pub views: Option<ContainerViews>,
    inbox_root: Option<ItemHandle>,
    awaiting_inbox: bool,
    pub pages_selected: bool,
    pages: BTreeMap<u8, pages::PageMetadata>,
    page_request: Option<pages::PageRequest>,
    same_view_projection: bool,
    corpse: CorpseWindow,
    pub active: Option<u8>,
    pub pending: bool,
    /// The requests without an answer, oldest first; the server answers them in this order. With
    /// each one the container its view showed at the click.
    requests: VecDeque<(ContainerViewIntent, Option<ItemHandle>)>,
    /// The views that the server changed, until their new content is here: the answer comes first.
    changed: Vec<(u8, Option<ItemHandle>, std::time::Instant)>,
    pub feedback: Option<&'static str>,
    selected: Option<ItemHandle>,
    focus: Option<ItemHandle>,
    focus_accepted: bool,
    ended: bool,
}

impl ContainerPanel {
    /// The successful 694 open publishes exactly one complete domain-14
    /// projection. Repeated opens can also return the already visible root.
    pub fn inbox_opened(&mut self) {
        self.awaiting_inbox = !self.ended;
    }

    fn update_inbox(&mut self, next: Option<&ContainerViews>) {
        let opening = std::mem::take(&mut self.awaiting_inbox);
        let Some(next) = next else {
            self.inbox_root = None;
            return;
        };
        if opening && let Some(previous) = &self.views {
            let mut added = next.views.iter().filter(|view| {
                !previous.views.iter().any(|old| {
                    old.view_id == view.view_id || old.container_handle == view.container_handle
                })
            });
            if let Some(view) = added.next()
                && added.next().is_none()
                && view.browse.is_none()
                && view.parent_handle.is_none()
                && next.views.len() == previous.views.len() + 1
                && previous.views.iter().all(|old| {
                    next.views.iter().any(|v| {
                        v.view_id == old.view_id && v.container_handle == old.container_handle
                    })
                })
            {
                self.inbox_root = Some(view.container_handle);
            }
        }
        // A parcel can replace its root in the same window. Its server
        // parent handle keeps the lock alive even then.
        self.inbox_root = self.inbox_root.filter(|root| {
            next.views
                .iter()
                .any(|view| view.container_handle == *root || view.parent_handle == Some(*root))
        });
    }

    pub fn insertion_locked(&self, handle: ItemHandle) -> bool {
        self.inbox_root.is_some_and(|root| {
            root == handle
                || self.views.as_ref().is_some_and(|page| {
                    page.views.iter().any(|view| {
                        view.container_handle == handle && view.parent_handle == Some(root)
                    })
                })
        })
    }

    pub fn apply(&mut self, views: Option<ContainerViews>) {
        if self.ended {
            return;
        }
        if views.is_none() {
            self.apply_corpse(OpenContainer::default());
        }
        self.update_inbox(views.as_ref());
        self.invalidate_changed_pages(views.as_ref());
        self.views = views;
        self.changed.clear();
        self.retain_pages();
        self.focus_requested();
        if self.current().is_none() && (self.focus.is_none() || self.focus_accepted) {
            self.active = self
                .views
                .as_ref()
                .and_then(|v| v.views.first())
                .map(|v| v.view_id);
        }
        if self.selected_item().is_none() {
            self.selected = None;
        }
    }
    pub fn apply_corpse(&mut self, corpse: OpenContainer) {
        if !self.ended {
            corpse::apply(&mut self.corpse, corpse);
        }
    }
    pub fn corpse(&self) -> Option<&OpenContainer> {
        corpse::current(&self.corpse)
    }
    pub fn dismiss_corpse(&mut self, handle: ItemHandle) {
        self.corpse.dismiss(handle);
    }
    fn focus_requested(&mut self) {
        if !self.focus_accepted {
            return;
        }
        if let Some(view) = self.views.as_ref().and_then(|v| {
            v.views
                .iter()
                .find(|v| Some(v.container_handle) == self.focus)
        }) {
            self.active = Some(view.view_id);
            self.focus = None;
        }
    }
    pub fn current(&self) -> Option<&ContainerView> {
        self.views
            .as_ref()?
            .views
            .iter()
            .find(|v| Some(v.view_id) == self.active)
    }
    pub fn rows(&self) -> &[ItemEntry] {
        self.current().map_or(&[], |view| self.visible_rows(view))
    }
    pub fn visible_rows<'a>(&self, view: &'a ContainerView) -> &'a [ItemEntry] {
        let page = self
            .page(view)
            .filter(|_| !self.page_needs_refresh(view.view_id));
        let len = page.map_or(view.entries.len(), |page| {
            view.entries.len().min(usize::from(page.page_size))
        });
        &view.entries[..len]
    }
    pub fn activate(&mut self, id: u8) -> bool {
        if !self
            .views
            .as_ref()
            .is_some_and(|v| v.views.iter().any(|v| v.view_id == id))
        {
            return false;
        }
        if self.active != Some(id) {
            self.active = Some(id);
            self.selected = None;
        }
        true
    }
    pub fn select(&mut self, handle: ItemHandle) -> bool {
        if !self.rows().iter().any(|e| e.handle == handle) {
            return false;
        }
        self.selected = Some(handle);
        true
    }
    pub fn selected_item(&self) -> Option<ItemEntry> {
        self.rows()
            .iter()
            .find(|e| Some(e.handle) == self.selected)
            .copied()
    }
    pub fn open(
        &mut self,
        handle: ItemHandle,
        replace_view: Option<u8>,
    ) -> Option<ContainerViewIntent> {
        // The repeat of an opening that waits for its answer would open the container twice.
        if self.requests.iter().any(|(sent, _)| {
            matches!(sent, ContainerViewIntent::Open { handle: opening, .. } if *opening == handle)
        }) {
            self.clear_focus();
            self.focus = Some(handle);
            return None;
        }
        let intent = self.request(ContainerViewIntent::Open {
            handle,
            replace_view,
        })?;
        self.focus = Some(handle);
        Some(intent)
    }
    pub fn open_saved_destination(
        &mut self,
        obtain: bool,
        category: u8,
    ) -> Option<ContainerViewIntent> {
        self.request(ContainerViewIntent::OpenDestination { obtain, category })
    }

    pub fn open_selected(&mut self) -> Option<ContainerViewIntent> {
        self.open(self.selected_item()?.handle, self.active)
    }
    /// Whether a request on its way puts another container into the view, or closes it. Up, Close
    /// and Sort name only the view, so the server would apply them to that other container.
    pub fn view_changes(&self, id: u8) -> bool {
        self.requests
            .iter()
            .any(|(sent, shown)| changed_view(*sent) == Some(id) && *shown == self.shown_in(id))
            || self.changed.iter().any(|(view, shown, at)| {
                *view == id && *shown == self.shown_in(id) && at.elapsed() < CONTENT_FOLLOWS
            })
    }
    fn shown_in(&self, id: u8) -> Option<ItemHandle> {
        self.views
            .as_ref()?
            .views
            .iter()
            .find(|view| view.view_id == id)
            .map(|view| view.container_handle)
    }
    pub fn up(&mut self) -> Option<ContainerViewIntent> {
        self.current()?.parent_handle?;
        if self.active.is_some_and(|id| self.view_changes(id)) {
            return None;
        }
        self.request(ContainerViewIntent::Up {
            view_id: self.active?,
        })
    }
    pub fn close(&mut self) -> Option<ContainerViewIntent> {
        if self.active.is_some_and(|id| self.view_changes(id)) {
            return None;
        }
        self.request(ContainerViewIntent::Close {
            view_id: self.active?,
        })
    }
    fn request(&mut self, intent: ContainerViewIntent) -> Option<ContainerViewIntent> {
        if self.ended || self.views.is_none() || self.bulk.pending {
            return None;
        }
        self.clear_focus();
        self.pending = true;
        let shown = changed_view(intent).and_then(|id| self.shown_in(id));
        self.requests.push_back((intent, shown));
        self.feedback = None;
        Some(intent)
    }
    pub fn accept_focus(&mut self) {
        self.focus_accepted = true;
        self.focus_requested();
    }
    pub fn clear_focus(&mut self) {
        self.focus_accepted = false;
        self.focus = None;
    }
    pub fn finish(&mut self, feedback: Option<&'static str>) {
        self.pending = !self.requests.is_empty();
        self.feedback = feedback;
    }
    /// The server answered the oldest request. The container of a later one still opens.
    pub fn answered(&mut self, opened: bool, feedback: Option<&'static str>) {
        let request = self.requests.pop_front();
        if opened
            && let Some((request, shown)) = request
            && let Some(id) = changed_view(request)
        {
            let now = std::time::Instant::now();
            self.changed.push((id, shown, now));
        }
        let focused = request.is_none_or(|(request, _)| {
            matches!(request, ContainerViewIntent::Open { handle, .. } if self.focus == Some(handle))
        });
        if focused && opened {
            self.accept_focus();
        } else if focused {
            self.clear_focus();
        }
        self.finish(feedback);
    }
    /// The request was dropped, so no answer comes for it.
    pub fn dropped(&mut self, intent: ContainerViewIntent, feedback: &'static str) {
        let Some(index) = self.requests.iter().position(|(sent, _)| *sent == intent) else {
            return;
        };
        self.requests.remove(index);
        if let ContainerViewIntent::Open { handle, .. } = intent
            && self.focus == Some(handle)
        {
            self.clear_focus();
        }
        self.finish(Some(feedback));
    }
    /// No answer comes any more.
    pub fn forget_requests(&mut self) {
        self.requests.clear();
        self.pending = false;
    }
    pub fn end(&mut self) {
        *self = Self {
            ended: true,
            ..Default::default()
        };
    }
}
