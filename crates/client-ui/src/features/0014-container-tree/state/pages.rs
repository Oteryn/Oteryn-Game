use super::ContainerPanel;
use crate::container_tree::pages::PageAction;

use oteryn_client_runtime::container_tree::{
    ContainerPage, ContainerSeek, ContainerView, ContainerViews, ItemHandle,
};

/// Three four-slot rows in the native container window.
const PAGE_SIZE: u8 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PageMetadata {
    handle: ItemHandle,
    page: ContainerPage,
    needs_refresh: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PageRequest {
    pub(super) seek: ContainerSeek,
    pub(super) handle: ItemHandle,
    pub(super) result: Option<(u64, ContainerPage)>,
}

impl ContainerPanel {
    pub fn same_pages(&self, other: &Self) -> bool {
        self.pages_selected == other.pages_selected && self.pages == other.pages
    }

    pub fn page_needs_refresh(&self, view_id: u8) -> bool {
        self.pages
            .get(&view_id)
            .is_some_and(|page| page.needs_refresh)
    }

    pub(super) fn invalidate_changed_pages(&mut self, views: Option<&ContainerViews>) {
        let Some((previous, current)) = self.views.as_ref().zip(views) else {
            return;
        };
        for view in &current.views {
            if let Some(metadata) = self.pages.get_mut(&view.view_id)
                && let Some(old) = previous.views.iter().find(|old| {
                    old.view_id == view.view_id && old.container_handle == view.container_handle
                })
                && (view.capacity != old.capacity
                    || view
                        .entries
                        .iter()
                        .map(|entry| entry.handle)
                        .ne(old.entries.iter().map(|entry| entry.handle)))
            {
                // Ordinary refreshes can clamp the offset without sending page metadata.
                metadata.needs_refresh = true;
            }
        }
    }

    pub fn page(&self, view: &ContainerView) -> Option<ContainerPage> {
        if !self.pages_selected || view.browse.is_some() {
            return None;
        }
        self.pages
            .get(&view.view_id)
            .filter(|metadata| metadata.handle == view.container_handle)
            .map(|metadata| metadata.page)
            .or_else(|| {
                // An ordinary view supplies all its entries until its first seek.
                let total = u16::try_from(view.entries.len()).ok()?;
                (total > u16::from(PAGE_SIZE)).then_some(ContainerPage {
                    offset: 0,
                    total,
                    page_size: PAGE_SIZE,
                })
            })
    }

    pub fn request_page(
        &mut self,
        view_id: u8,
        handle: ItemHandle,
        current: ContainerPage,
        action: PageAction,
    ) -> Option<ContainerSeek> {
        if self.ended || self.pending || self.bulk.pending {
            return None;
        }
        let view = self
            .views
            .as_ref()?
            .views
            .iter()
            .find(|view| view.view_id == view_id && view.container_handle == handle)?;
        let page = self.page(view).filter(|page| *page == current)?;
        let width = u16::from(page.page_size);
        let offset = match (self.page_needs_refresh(view_id), action) {
            (true, PageAction::First) => 0,
            (false, PageAction::Previous) => page.offset.checked_sub(width)?,
            (false, PageAction::Next) => page
                .offset
                .checked_add(width)
                .filter(|offset| *offset < page.total)?,
            _ => return None,
        };
        let seek = ContainerSeek {
            view_id,
            offset,
            page_size: page.page_size.min(view.capacity),
        };
        self.page_request = Some(PageRequest {
            seek,
            handle,
            result: None,
        });
        self.pending = true;
        self.feedback = None;
        Some(seek)
    }

    pub fn page_request_matches(&self, seek: ContainerSeek) -> bool {
        self.page_request
            .is_some_and(|pending| pending.seek == seek)
    }

    pub fn apply_page_result(&mut self, seek: ContainerSeek, result: Option<(u64, ContainerPage)>) {
        let Some(request) = self
            .page_request
            .as_mut()
            .filter(|request| request.seek == seek)
        else {
            return;
        };
        if let Some(result) = result {
            request.result = Some(result);
        } else {
            self.page_request = None;
            self.finish(Some(crate::localization::tr(
                "Container page request refused",
            )));
        }
    }

    pub(super) fn retain_pages(&mut self) {
        let visible = |id, handle| {
            self.views.as_ref().is_some_and(|views| {
                views.views.iter().any(|view| {
                    view.view_id == id && view.container_handle == handle && view.browse.is_none()
                })
            })
        };
        self.pages
            .retain(|id, metadata| visible(*id, metadata.handle));
        if self
            .page_request
            .is_some_and(|pending| !visible(pending.seek.view_id, pending.handle))
        {
            self.page_request = None;
            self.finish(None);
        }
    }

    pub fn apply_page_projection(&mut self, sequence: u64) {
        let Some(PageRequest {
            seek,
            handle,
            result: Some((result_sequence, page)),
        }) = self.page_request
        else {
            return;
        };
        if sequence <= result_sequence {
            return;
        }
        let rows = usize::from(
            page.total
                .saturating_sub(page.offset)
                .min(u16::from(page.page_size)),
        );
        let matches = result_sequence.checked_add(1) == Some(sequence)
            && self.views.as_ref().is_some_and(|views| {
                views.views.iter().any(|view| {
                    view.view_id == seek.view_id
                        && view.container_handle == handle
                        && view.browse.is_none()
                        && view.entries.len() == rows
                })
            });
        if matches {
            self.pages.insert(
                seek.view_id,
                PageMetadata {
                    handle,
                    page,
                    needs_refresh: false,
                },
            );
        }
        self.page_request = None;
        self.finish((!matches).then(|| crate::localization::tr("Container page unavailable")));
    }
}
