use super::corpse::{self, CorpseWindow};
use oteryn_client_runtime::container_tree::{
    ContainerView, ContainerViewIntent, ContainerViews, ItemEntry, ItemHandle, OpenContainer,
};

use std::collections::BTreeMap;

#[path = "state/pages.rs"]
mod pages;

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
    pub fn up(&mut self) -> Option<ContainerViewIntent> {
        self.current()?.parent_handle?;
        self.request(ContainerViewIntent::Up {
            view_id: self.active?,
        })
    }
    pub fn close(&mut self) -> Option<ContainerViewIntent> {
        self.request(ContainerViewIntent::Close {
            view_id: self.active?,
        })
    }
    fn request(&mut self, intent: ContainerViewIntent) -> Option<ContainerViewIntent> {
        if self.ended || self.views.is_none() || self.pending || self.bulk.pending {
            return None;
        }
        self.clear_focus();
        self.pending = true;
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
        self.pending = false;
        self.feedback = feedback;
    }
    pub fn end(&mut self) {
        *self = Self {
            ended: true,
            ..Default::default()
        };
    }
}
