use super::ContainerPanel;
use crate::container_tree::pages::PageAction;
use std::time::{Duration, Instant};

use oteryn_client_runtime::container_tree::{
    ContainerPage, ContainerSeek, ContainerView, ContainerViews, ItemHandle,
};

/// Three four-slot rows in the native container window.
const PAGE_SIZE: u8 = 12;
// BAGS0-RL-04: the server admits ten view commands per sliding one-second window.
const VIEW_COMMAND_WINDOW: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageRefresh {
    offset: u16,
    page_size: u8,
    retry_at: Option<Instant>,
    contents: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PageMetadata {
    handle: ItemHandle,
    page: ContainerPage,
    needs_refresh: bool,
    contents: bool,
    refresh: Option<PageRefresh>,
}

impl PageMetadata {
    fn shows_all_rows(&self, view: &ContainerView) -> bool {
        self.page.offset == 0
            && ((self.contents && view.entries.len() < usize::from(self.page.page_size))
                || (self.page.page_size >= view.capacity
                    && self.page.total <= u16::from(self.page.page_size)))
    }

    fn display_page(&self) -> ContainerPage {
        let page = self.page;
        if page.offset == 0 {
            ContainerPage {
                page_size: page.page_size.min(PAGE_SIZE),
                ..page
            }
        } else {
            page
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PageRefreshAttempt {
    offset: u16,
    retried: bool,
    contents: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PageRequest {
    pub(super) seek: ContainerSeek,
    pub(super) handle: ItemHandle,
    pub(super) result: Option<(u64, ContainerPage)>,
    refresh: Option<PageRefreshAttempt>,
}

impl PageRequest {
    /// The most entries one view carries (`MAX_CONTAINER_VIEW_ENTRIES` of the protocol).
    const WIDEST: u8 = 20;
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
        self.same_view_projection = previous == current;
        for view in &current.views {
            if let Some(metadata) = self.pages.get_mut(&view.view_id)
                && let Some(old) = previous.views.iter().find(|old| {
                    old.view_id == view.view_id && old.container_handle == view.container_handle
                })
            {
                if metadata.contents
                    && (view.entries.is_empty()
                        || (metadata.page.offset == u16::from(metadata.page.page_size)
                            && view.entries.len()
                                > usize::from(view.capacity)
                                    .saturating_sub(usize::from(metadata.page.offset))))
                {
                    // The former tail cannot contain these rows. The server clamped to page zero.
                    metadata.page.offset = 0;
                }
                if metadata.shows_all_rows(view) {
                    metadata.page.total = view.entries.len() as u16;
                    metadata.needs_refresh = false;
                    if metadata.refresh.is_some_and(|refresh| !refresh.contents) {
                        metadata.refresh = None;
                    }
                } else if view.capacity != old.capacity
                    || view
                        .entries
                        .iter()
                        .map(|entry| entry.handle)
                        .ne(old.entries.iter().map(|entry| entry.handle))
                {
                    // An ordinary refresh can clamp the offset without sending page metadata.
                    metadata.needs_refresh = true;
                }
            }
        }
    }

    pub fn has_all_contents(&self, view: &ContainerView) -> bool {
        match self
            .pages
            .get(&view.view_id)
            .filter(|metadata| metadata.handle == view.container_handle)
        {
            Some(metadata) => {
                metadata.page.offset == 0
                    && !metadata.needs_refresh
                    && metadata.refresh.is_none()
                    && usize::from(metadata.page.total) == view.entries.len()
            }
            // The inbox opens on its first page without saying so; a full view without a parent
            // may be one.
            None => {
                !self.pages_selected
                    || view.parent_handle.is_some()
                    || view.entries.len() < usize::from(PageRequest::WIDEST)
            }
        }
    }

    /// Raw seek metadata, paired with the current rows for the bulk transfer.
    pub fn contents_page(&self, view: &ContainerView) -> Option<ContainerPage> {
        let metadata = self.pages.get(&view.view_id)?;
        (metadata.contents
            && metadata.handle == view.container_handle
            && !metadata.needs_refresh
            && metadata.refresh.is_none())
        .then_some(metadata.page)
    }

    pub fn contents_retry_pending(&self, view_id: u8) -> bool {
        self.pages
            .get(&view_id)
            .is_some_and(|page| page.refresh.is_some_and(|refresh| refresh.contents))
    }

    pub fn request_contents_page(
        &mut self,
        source: &ContainerView,
        offset: u16,
        page_size: u8,
    ) -> Option<ContainerSeek> {
        if !self.pages_selected
            || self.ended
            || self.pending
            || self.bulk.pending
            || source.browse.is_some()
            || !self
                .views
                .as_ref()
                .is_some_and(|views| views.views.contains(source))
        {
            return None;
        }
        let seek = ContainerSeek {
            view_id: source.view_id,
            offset,
            page_size,
        };
        self.page_request = Some(PageRequest {
            seek,
            handle: source.container_handle,
            result: None,
            refresh: Some(PageRefreshAttempt {
                offset,
                retried: false,
                contents: true,
            }),
        });
        self.pending = true;
        self.feedback = None;
        Some(seek)
    }

    pub fn page(&self, view: &ContainerView) -> Option<ContainerPage> {
        if !self.pages_selected || view.browse.is_some() {
            return None;
        }
        self.pages
            .get(&view.view_id)
            .filter(|metadata| metadata.handle == view.container_handle)
            .map(PageMetadata::display_page)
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
            refresh: None,
        });
        self.pending = true;
        self.feedback = None;
        Some(seek)
    }

    pub fn request_page_refresh(&mut self) -> Option<ContainerSeek> {
        self.request_page_refresh_at(Instant::now())
    }

    pub fn request_page_refresh_at(&mut self, now: Instant) -> Option<ContainerSeek> {
        if !self.pages_selected || self.ended || self.pending || self.bulk.pending {
            return None;
        }
        let (&view_id, metadata) = self.pages.iter_mut().find(|(_, metadata)| {
            metadata
                .refresh
                .is_some_and(|refresh| refresh.retry_at.is_none_or(|at| now >= at))
        })?;
        let view = self
            .views
            .as_ref()?
            .views
            .iter()
            .find(|view| view.view_id == view_id && view.container_handle == metadata.handle)?;
        let refresh = metadata.refresh.take()?;
        // The offset was scheduled in wire-page units. The displayed first page can be narrower.
        let page_size = if refresh.contents {
            refresh.page_size
        } else {
            refresh.page_size.min(view.capacity)
        };
        let width = u16::from(page_size);
        let offset = refresh.offset.checked_div(width)? * width;
        let seek = ContainerSeek {
            view_id: view.view_id,
            offset: if !refresh.contents && metadata.needs_refresh {
                0
            } else {
                offset
            },
            page_size,
        };
        self.page_request = Some(PageRequest {
            seek,
            handle: view.container_handle,
            result: None,
            refresh: Some(PageRefreshAttempt {
                offset: refresh.offset,
                retried: refresh.retry_at.is_some(),
                contents: refresh.contents,
            }),
        });
        self.pending = true;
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

    pub fn apply_page_refusal(&mut self, seek: ContainerSeek, received_at: Instant) {
        // Refusals carry no reason. Background refreshes and bulk loads get one delayed retry.
        let retry = self
            .page_request
            .filter(|request| request.seek == seek)
            .and_then(|request| {
                request
                    .refresh
                    .filter(|refresh| !refresh.retried)
                    .zip(self.pages.get_mut(&seek.view_id))
                    .filter(|(_, metadata)| metadata.handle == request.handle)
            });
        if let Some((refresh, metadata)) = retry {
            metadata.refresh = Some(PageRefresh {
                offset: refresh.offset,
                page_size: seek.page_size,
                retry_at: Some(received_at + VIEW_COMMAND_WINDOW),
                contents: refresh.contents,
            });
            self.page_request = None;
            self.finish(Some(crate::localization::tr(
                "Container page request refused. Retrying…",
            )));
        } else {
            self.apply_page_result(seek, None);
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
            refresh,
        }) = self.page_request
        else {
            self.refresh_after_view_change();
            return;
        };
        if sequence <= result_sequence {
            self.refresh_after_view_change();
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
            let width = u16::from(page.page_size);
            let last = page.total.saturating_sub(1) / width * width;
            let contents = refresh.is_some_and(|attempt| attempt.contents);
            let refresh = refresh
                .filter(|refresh| seek.offset == 0 && !refresh.contents)
                .map(|refresh| PageRefresh {
                    offset: (refresh.offset / width * width).min(last),
                    page_size: page.page_size,
                    retry_at: None,
                    contents: false,
                })
                .filter(|refresh| refresh.offset != page.offset);
            self.pages.insert(
                seek.view_id,
                PageMetadata {
                    handle,
                    page,
                    needs_refresh: false,
                    contents,
                    refresh,
                },
            );
        } else {
            self.refresh_after_view_change();
        }
        self.page_request = None;
        self.finish((!matches).then(|| crate::localization::tr("Container page unavailable")));
    }

    fn refresh_after_view_change(&mut self) {
        let Some(views) = &self.views else {
            return;
        };
        for view in &views.views {
            let Some(metadata) = self.pages.get_mut(&view.view_id) else {
                continue;
            };
            if metadata.shows_all_rows(view) {
                continue;
            }
            // If the entire projection is identical, a hidden row may have been removed.
            // Otherwise a bag with identical visible rows can keep its current page while
            // a seek verifies its bounds.
            metadata.needs_refresh |= self.same_view_projection;
            metadata.refresh.get_or_insert(PageRefresh {
                offset: metadata.page.offset,
                page_size: metadata.page.page_size,
                retry_at: None,
                contents: false,
            });
        }
    }
}
