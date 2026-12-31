use super::*;
use oteryn_client_runtime::container_tree::{
    ContainerView, ContainerViewIntent, ContainerViewOutcome, ContainerViews, ItemEntry, ItemHandle,
};
use oteryn_client_runtime::inventory::{ItemMoveDestination, ItemMoveOutcome, MoveResponse};
use std::num::{NonZeroU32, NonZeroU64};

fn handle(value: u64) -> ItemHandle {
    NonZeroU64::new(value).unwrap_or(NonZeroU64::MIN)
}
fn entry(value: u64) -> ItemEntry {
    ItemEntry {
        appearance_id: 0,
        handle: handle(value),
        item_definition_ref: NonZeroU32::MIN,
        count: NonZeroU32::MIN,
        sub_type: 0,
    }
}
fn view(view_id: u8, container: u64, entries: &[u64]) -> ContainerView {
    ContainerView {
        view_id,
        container_handle: handle(container),
        parent_handle: None,
        capacity: 20,
        entries: entries.iter().map(|v| entry(*v)).collect(),
        browse: None,
    }
}
fn panel() -> ContainerPanel {
    let mut panel = ContainerPanel::default();
    panel.apply(Some(ContainerViews {
        views: vec![view(0, 100, &[1, 2, 3]), view(1, 200, &[])],
    }));
    panel
}
fn moved() -> Option<MoveResponse> {
    Some(MoveResponse {
        outcome: ItemMoveOutcome::Moved,
        detail: None,
    })
}

#[test]
fn t038_managed_containers_menu_switches_views_selects_rows_and_opens_the_selection() {
    let mut panel = panel();
    assert_eq!(panel.current().map(|v| v.view_id), Some(0));
    assert_eq!(panel.rows().len(), 3);
    assert!(panel.activate(1));
    assert!(panel.rows().is_empty());
    assert!(!panel.activate(9));
    assert!(panel.activate(0));
    assert!(!panel.select(handle(77)));
    assert!(panel.select(handle(2)));
    assert_eq!(
        panel.open_selected(),
        Some(ContainerViewIntent::Open {
            handle: handle(2),
            replace_view: Some(0)
        })
    );
    assert!(panel.pending);
    assert!(panel.open_selected().is_none());
    assert!(panel_text_of(&panel).contains("Waiting for server"));
}

fn panel_text_of(panel: &ContainerPanel) -> String {
    view::panel_text(panel)
}

#[test]
fn t038_move_all_contents_snapshots_every_direct_entry_into_the_destination_in_order() {
    let mut panel = panel();
    let requests = panel.move_all(1).unwrap_or_default();
    assert_eq!(requests.len(), 3);
    for (request, source) in requests.iter().zip([1, 2, 3]) {
        assert_eq!(request.source, handle(source));
        assert_eq!(
            request.destination,
            ItemMoveDestination::Container(handle(200), None)
        );
        assert_eq!(request.count, None);
    }
    assert!(panel.bulk.pending);
    assert!(panel.move_all(1).is_none());
    assert!(panel.open_selected().is_none());
    assert!(panel.bulk_result(moved()));
    assert!(panel.bulk_result(moved()));
    assert!(!panel.bulk_result(moved()));
    assert_eq!((panel.bulk.completed, panel.bulk.total), (3, 3));
    assert!(view::panel_text(&panel).contains("3 / 3 moved"));
}

#[test]
fn t038_move_all_refuses_self_unknown_empty_and_stops_at_the_first_refusal() {
    let mut panel = panel();
    assert!(panel.move_all(0).is_none());
    assert!(panel.move_all(9).is_none());
    assert!(panel.activate(1));
    assert!(panel.move_all(0).is_none());
    assert!(panel.activate(0));
    assert!(panel.move_all(1).is_some());
    assert!(panel.bulk_result(moved()));
    assert!(!panel.bulk_result(Some(MoveResponse {
        outcome: ItemMoveOutcome::NoRoom,
        detail: None,
    })));
    assert_eq!((panel.bulk.completed, panel.bulk.total), (1, 3));
    assert!(!panel.bulk.pending);
    assert!(panel.bulk.feedback.is_some());
}

#[test]
fn container_tree_pages_match_the_command_and_view_identity() -> Result<(), &'static str> {
    use super::pages::PageAction;
    use oteryn_client_runtime::container_tree::ContainerPage;

    let mut panel = ContainerPanel::default();
    panel.pages_selected = true;
    let items: Vec<_> = (1..=13).collect();
    let initial = view(4, 100, &items);
    panel.apply(Some(ContainerViews {
        views: vec![initial.clone()],
    }));
    let first = panel.page(&initial).ok_or("missing first page")?;
    let seek = panel
        .request_page(4, handle(100), first, PageAction::Next)
        .ok_or("missing seek request")?;
    let second = ContainerPage {
        offset: seek.offset,
        ..first
    };
    panel.apply_page_result(seek, Some((20, second)));
    assert_eq!(panel.page(&initial), Some(first));
    assert!(panel.pending);

    let latest = view(4, 100, &[13]);
    panel.apply(Some(ContainerViews {
        views: vec![latest.clone()],
    }));
    panel.apply_page_projection(21);
    assert_eq!(panel.page(&latest), Some(second));
    assert!(!panel.pending);
    assert!(
        panel
            .request_page(4, handle(100), first, PageAction::Next)
            .is_none()
    );

    // A server refresh can clamp the current offset after removing the last item.
    panel.apply(Some(ContainerViews {
        views: vec![view(4, 100, &items[..12])],
    }));
    assert!(panel.page_needs_refresh(4));
    assert!(
        panel
            .request_page(4, handle(100), second, PageAction::Previous)
            .is_none()
    );
    let reset = panel
        .request_page(4, handle(100), second, PageAction::First)
        .ok_or("missing explicit resync after clamped projection")?;
    assert_eq!(reset.offset, 0);

    let replacement = view(4, 200, &items);
    panel.apply(Some(ContainerViews {
        views: vec![replacement.clone()],
    }));
    assert_eq!(panel.page(&replacement), Some(first));
    assert!(!panel.page_needs_refresh(4));
    assert!(!panel.pending);
    assert!(
        panel
            .request_page(4, handle(100), first, PageAction::Next)
            .is_none()
    );
    Ok(())
}

#[test]
fn container_page_refresh_clamps_to_the_last_remaining_page() -> Result<(), &'static str> {
    use super::pages::PageAction;
    use oteryn_client_runtime::container_tree::ContainerPage;

    let mut panel = ContainerPanel::default();
    panel.pages_selected = true;
    let items: Vec<_> = (1..=25).collect();
    let project = |panel: &mut ContainerPanel, range, sequence| {
        let mut container = view(4, 100, &items[range]);
        container.capacity = 25;
        panel.apply(Some(ContainerViews {
            views: vec![container],
        }));
        panel.apply_page_projection(sequence);
    };
    project(&mut panel, 0..25, 1);
    for (offset, end, sequence) in [(12, 24, 2), (24, 25, 4)] {
        let current = panel
            .current()
            .and_then(|view| panel.page(view))
            .ok_or("page")?;
        let seek = panel
            .request_page(4, handle(100), current, PageAction::Next)
            .ok_or("next")?;
        assert_eq!(seek.offset, offset);
        panel.apply_page_result(seek, Some((sequence, ContainerPage { offset, ..current })));
        project(&mut panel, usize::from(offset)..end, sequence + 1);
    }

    project(&mut panel, 12..24, 6);
    let probe = panel.request_page_refresh().ok_or("probe page zero")?;
    assert_eq!(probe.offset, 0);
    let first = ContainerPage {
        offset: 0,
        total: 24,
        page_size: probe.page_size,
    };
    panel.apply_page_result(probe, Some((7, first)));
    project(&mut panel, 0..12, 8);
    let restore = panel
        .request_page_refresh()
        .ok_or("restore last remaining page")?;
    assert_eq!(restore.offset, 12);
    let last = ContainerPage {
        offset: 12,
        ..first
    };
    panel.apply_page_result(restore, Some((9, last)));
    project(&mut panel, 12..24, 10);
    assert_eq!(
        panel.current().and_then(|view| panel.page(view)),
        Some(last)
    );
    assert!(panel.request_page_refresh().is_none());
    Ok(())
}

#[test]
fn container_tree_corpse_dismiss_does_not_close_a_tree_view() {
    use oteryn_client_runtime::container_tree::OpenContainer;

    let mut panel = panel();
    let corpse = OpenContainer {
        container_handle: Some(handle(100)),
        entries: vec![entry(4)],
    };
    panel.apply_corpse(corpse.clone());
    panel.dismiss_corpse(handle(200));
    assert_eq!(panel.corpse(), Some(&corpse));

    panel.dismiss_corpse(handle(100));
    assert_eq!(panel.corpse(), None);
    assert_eq!(
        panel.current().map(|view| view.container_handle),
        Some(handle(100))
    );
    assert_eq!(panel.rows(), [entry(1), entry(2), entry(3)]);
    panel.apply_corpse(corpse.clone());
    assert_eq!(panel.corpse(), Some(&corpse));

    panel.apply(None);
    assert!(panel.corpse().is_none());
    assert!(panel.current().is_none());
}

/// Up and Close name only the view, so they wait while the view is about to show another bag.
#[test]
fn up_and_close_wait_for_a_bag_that_replaces_the_view() {
    let shows = |container: u64, parent: u64| {
        Some(ContainerViews {
            views: vec![ContainerView {
                parent_handle: Some(handle(parent)),
                ..view(0, container, &[1, 2, 3])
            }],
        })
    };
    let mut panel = ContainerPanel::default();
    panel.apply(shows(100, 50));
    assert!(panel.open(handle(2), Some(0)).is_some());
    assert_eq!(panel.up(), None, "Up would leave the bag being opened");
    assert_eq!(
        panel.close(),
        None,
        "Close would close the bag being opened"
    );
    // The answer comes before the new content.
    protocol::apply_result(&mut panel, Some(ContainerViewOutcome::Opened));
    assert!(panel.view_changes(0));
    assert_eq!(panel.up(), None);
    assert_eq!(panel.close(), None);
    panel.apply(shows(2, 100));
    assert_eq!(panel.up(), Some(ContainerViewIntent::Up { view_id: 0 }));
}

#[test]
fn the_answer_to_one_opening_leaves_the_next_one_waiting() {
    for first in [ContainerViewOutcome::Opened, ContainerViewOutcome::Stale] {
        let mut panel = panel();
        assert!(panel.open(handle(2), None).is_some());
        assert!(panel.open(handle(3), None).is_some());
        protocol::apply_result(&mut panel, Some(first));
        assert!(panel.pending, "{first:?}: the second bag still opens");
        assert_eq!(
            panel.open(handle(3), None),
            None,
            "{first:?}: it is not opened twice"
        );
        protocol::apply_result(&mut panel, Some(ContainerViewOutcome::Opened));
        assert!(!panel.pending);
        panel.apply(Some(ContainerViews {
            views: vec![view(0, 100, &[1, 2, 3]), view(2, 3, &[])],
        }));
        assert_eq!(panel.active, Some(2), "{first:?}: the second bag is shown");
    }
}

#[test]
fn a_bag_that_already_opens_is_not_opened_again_after_another_one() {
    let mut panel = panel();
    assert!(panel.open(handle(2), None).is_some());
    assert!(panel.open(handle(3), None).is_some());
    assert_eq!(panel.open(handle(2), None), None);
    for _ in 0..2 {
        protocol::apply_result(&mut panel, Some(ContainerViewOutcome::Opened));
    }
    assert!(!panel.pending);
}

/// The inbox shows its first 20 letters without saying that more follow; a full bag inside
/// another one has no more to show.
#[test]
fn a_full_view_without_a_parent_may_be_a_first_page() {
    let letters: Vec<u64> = (1..=20).collect();
    let mut panel = panel();
    panel.pages_selected = true;
    let mut full = view(0, 100, &letters);
    assert!(!panel.has_all_contents(&full));
    assert!(panel.has_all_contents(&view(0, 100, &letters[..19])));
    full.parent_handle = Some(handle(300));
    assert!(panel.has_all_contents(&full));
}
