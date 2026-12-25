#![allow(clippy::expect_used)]

use super::super::item_view::{InventoryItems, ItemViewContinuity, View};
use super::*;
use oteryn_protocol_oteryn::container_tree::{
    DELTA_TYPE_CONTAINER_VIEWS_V1, MAX_CONTAINER_VIEW_ENTRIES,
    MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE, STATE_DOMAIN_CONTAINER_VIEWS, decode_container_views,
};
use oteryn_protocol_oteryn::item_view::{ItemHandle, MAX_LIVE_ITEM_HANDLES};
use std::num::NonZeroU32;

fn instance(n: u16) -> ItemKey {
    ItemKey::Instance(instance_bytes(n))
}

fn instance_bytes(n: u16) -> [u8; 16] {
    let mut id = [0x5A; 16];
    id[..2].copy_from_slice(&n.to_be_bytes());
    id
}

fn item(key: ItemKey) -> ViewItem {
    ViewItem {
        appearance_id: 2854,
        key,
        item_definition_ref: NonZeroU32::new(2854).expect("fixture"),
        count: NonZeroU32::new(1).expect("fixture"),
        sub_type: 0,
    }
}

/// The main backpack `instance(0)` holding `instance(1..=entries)`.
fn inventory(entries: u16) -> InventoryItems {
    InventoryItems {
        main_backpack: Some(item(instance(0))),
        entries: (1..=entries).map(|n| item(instance(n))).collect(),
        equipment: Vec::new(),
    }
}

fn container(parent: Option<ItemKey>, entries: &[u16]) -> ContainerObservation {
    ContainerObservation::Container {
        carried: false,
        parent,
        capacity: MAX_CONTAINER_VIEW_ENTRIES as u8,
        entries: entries.iter().map(|n| item(instance(*n))).collect(),
    }
}

/// A capability 14 view after its join snapshot: the backpack and `entries` have handles.
fn session(entries: u16) -> SessionItemView {
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_container_tree();
    view.snapshot(inventory(entries), None).expect("snapshot");
    view.views_snapshot().expect("views snapshot");
    view
}

fn handle_of(view: &SessionItemView, key: ItemKey) -> ItemHandle {
    view.table().handle(&key).expect("live handle")
}

/// Plans and applies one command with the given observation.
fn run(
    state: &mut ContainerViewState,
    view: &mut SessionItemView,
    intent: ContainerViewIntent,
    observation: Option<ContainerObservation>,
) -> (ContainerViewOutcome, Option<ItemViewDelta>) {
    match state.plan(view, intent).expect("plan") {
        ContainerPlan::Decided(outcome, delta) => (outcome, delta),
        ContainerPlan::Observe(pending) => state.apply(view, pending, observation).expect("apply"),
    }
}

fn open(handle: ItemHandle) -> ContainerViewIntent {
    ContainerViewIntent::Open {
        handle,
        replace_view: None,
    }
}

fn shown(delta: &ItemViewDelta) -> ContainerViews {
    assert_eq!(delta.domain_id, STATE_DOMAIN_CONTAINER_VIEWS);
    assert_eq!(delta.delta_type, DELTA_TYPE_CONTAINER_VIEWS_V1);
    assert_eq!(delta.to, delta.from + 1);
    let views = decode_container_views(&delta.payload).expect("domain 14 payload");
    assert!(
        views
            .views
            .iter()
            .flat_map(|view| &view.entries)
            .all(|item| item.appearance_id == 0)
    );
    views
}

#[test]
fn contiguous_rack_seeks_keep_scanned_handles_through_moves() {
    let mut views = ContainerViewState::default().with_house_container_capacity();
    let mut session = session(1).with_house_container_capacity();
    let rack = instance(1);
    let observe = |first| ContainerObservation::Container {
        carried: false,
        parent: None,
        capacity: 25,
        entries: (first..=125).map(|n| item(instance(n))).collect(),
    };
    let handle = handle_of(&session, rack);
    let (opened, _) = run(&mut views, &mut session, open(handle), Some(observe(101)));
    assert_eq!(opened, ContainerViewOutcome::Opened);
    let seek = |offset, page_size| ContainerSeek {
        view_id: 0,
        offset,
        page_size,
    };
    let (_, prefix) = views
        .apply_page(&mut session, seek(0, 20), observe(101))
        .expect("page result")
        .expect("first rack page");
    let first = handle_of(&session, instance(101));
    let (_, tail) = views
        .apply_page(&mut session, seek(20, 20), observe(101))
        .expect("page result")
        .expect("second rack page");
    let last = handle_of(&session, instance(121));
    let decode = |delta: &ItemViewDelta| {
        oteryn_protocol_oteryn::container_tree::decode_container_views_with_house_capacity(
            &delta.payload,
            false,
            true,
        )
        .expect("rack projection")
    };
    assert_eq!(decode(&prefix).views[0].entries.len(), 20);
    assert_eq!(decode(&tail).views[0].entries.len(), 5);
    assert_eq!(session.resolve(first), Some(instance(101)));

    // A committed move removes the first stack. The first stack of the old tail
    // slides off the visible page and still needs to be movable by its own handle.
    views
        .refresh(&mut session, &[(rack, Some(observe(102)))])
        .expect("rack refresh")
        .expect("moved stack delta");
    assert_eq!(session.resolve(first), None);
    assert_eq!(session.resolve(last), Some(instance(121)));
    views
        .apply_page(&mut session, seek(0, 12), observe(102))
        .expect("page result")
        .expect("ordinary seek");
    assert_eq!(session.resolve(last), None);
}

#[test]
fn dr710_inbox_page_at_40_rewinds_after_shrink_and_closes_out_of_reach() -> Result<(), String> {
    let mut view = session(0);
    let mut state = ContainerViewState::default();
    let debug = |error: ItemViewError| format!("{error:?}");
    let width = MAX_CONTAINER_VIEW_ENTRIES as u8;
    let observe = |total| ContainerObservation::Container {
        carried: false,
        parent: None,
        capacity: width,
        entries: (1..=total)
            .map(|id| item(ItemKey::InboxEntry(instance_bytes(id))))
            .collect(),
    };
    let (outcome, delta) = state
        .apply(
            &mut view,
            PendingOpen::new_view(ItemKey::Inbox),
            Some(observe(41)),
        )
        .map_err(debug)?;
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let view_id = shown(&delta.ok_or("open delta")?).views[0].view_id;
    let seek = ContainerSeek {
        view_id,
        offset: 40,
        page_size: width,
    };
    let (before, delta) = state
        .apply_page(&mut view, seek, observe(41))
        .map_err(debug)?
        .ok_or("page 40")?;
    assert_eq!((before.offset, before.total), (40, 41));
    let old = shown(&delta).views[0].entries[0].handle;

    let shrunk = state
        .refresh(&mut view, &[(ItemKey::Inbox, Some(observe(21)))])
        .map_err(debug)?
        .ok_or("shrunk page delta")?;
    assert_eq!(
        state.views.get(&view_id).and_then(|view| view.page),
        Some((20, width))
    );
    let projection = shown(&shrunk);
    let [last] = projection.views[0].entries.as_slice() else {
        return Err("last page must contain exactly the surviving row".into());
    };
    let ContainerObservation::Container { entries, .. } = observe(21) else {
        return Err("locker observation".into());
    };
    assert_eq!(
        view.resolve(last.handle),
        entries.last().map(|item| item.key)
    );
    assert!(view.resolve(old).is_none());
    assert!(
        state
            .apply_page(&mut view, seek, observe(21))
            .map_err(debug)?
            .is_none()
    );

    connection::inbox_step_and_stale_seek(view, state, seek, last.handle)
        .map_err(|error| error.to_string())
}

#[test]
fn the_join_snapshot_has_no_open_view_above_every_seen_revision() {
    let mut view = SessionItemView::resume(ItemViewContinuity {
        views_revision: 6,
        ..ItemViewContinuity::default()
    })
    .with_container_tree();
    let snapshot = view.views_snapshot().expect("snapshot");
    assert_eq!(snapshot.domain_id, STATE_DOMAIN_CONTAINER_VIEWS);
    assert_eq!(snapshot.revision, 7);
    assert!(snapshot.payload.is_empty());
    assert_eq!(view.continuity().views_revision, 7);
    // A channel transfer carries the revision.
    assert_eq!(
        view.continuity().across_channel_transfer().views_revision,
        7
    );
}

#[test]
fn open_close_and_up_show_whole_views_with_inner_handles() {
    let mut view = session(2);
    let mut state = ContainerViewState::default();
    let bag = instance(1);

    // Open the backpack entry `bag`: its entries get handles from the session's table.
    let intent = open(handle_of(&view, bag));
    let (outcome, delta) = run(
        &mut state,
        &mut view,
        intent,
        Some(container(Some(instance(0)), &[10, 11])),
    );
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let views = shown(&delta.expect("delta"));
    assert_eq!(views.views.len(), 1);
    let first = &views.views[0];
    assert_eq!(first.view_id, 0);
    assert_eq!(first.container_handle, handle_of(&view, bag));
    assert_eq!(first.parent_handle, Some(handle_of(&view, instance(0))));
    assert_eq!(
        first
            .entries
            .iter()
            .map(|entry| entry.handle)
            .collect::<Vec<_>>(),
        [
            handle_of(&view, instance(10)),
            handle_of(&view, instance(11))
        ]
    );

    // Open the inner bag `instance(10)` in place of view 0, then go up to `bag` again.
    let inner = handle_of(&view, instance(10));
    let (outcome, delta) = run(
        &mut state,
        &mut view,
        ContainerViewIntent::Open {
            handle: inner,
            replace_view: Some(0),
        },
        Some(container(Some(bag), &[20])),
    );
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let views = shown(&delta.expect("delta"));
    assert_eq!(views.views[0].container_handle, inner);
    assert_eq!(views.views[0].parent_handle, Some(handle_of(&view, bag)));
    let (outcome, delta) = run(
        &mut state,
        &mut view,
        ContainerViewIntent::Up { view_id: 0 },
        Some(container(Some(instance(0)), &[10, 11])),
    );
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let views = shown(&delta.expect("delta"));
    assert_eq!(views.views[0].container_handle, handle_of(&view, bag));
    // `instance(10)` stayed in domain 14 throughout, so it keeps its handle; `instance(20)` left
    // every view and its handle is STALE.
    assert_eq!(views.views[0].entries[0].handle, inner);
    assert_eq!(view.resolve(inner), Some(instance(10)));
    assert_eq!(view.table().handle(&instance(20)), None);

    // Close it: an empty domain 14. A second close is STALE and changes nothing.
    let (outcome, delta) = run(
        &mut state,
        &mut view,
        ContainerViewIntent::Close { view_id: 0 },
        None,
    );
    assert_eq!(outcome, ContainerViewOutcome::Closed);
    assert_eq!(shown(&delta.expect("delta")), ContainerViews::default());
    assert_eq!(state.open_views(), 0);
    let revision = view.continuity().views_revision;
    assert_eq!(
        run(
            &mut state,
            &mut view,
            ContainerViewIntent::Close { view_id: 0 },
            None
        ),
        (ContainerViewOutcome::Stale, None)
    );
    assert_eq!(view.continuity().views_revision, revision);
}

/// ITEM-LOOP-1: after a committed command 9 each open view shows its container's current
/// observation; an item moved between two views keeps its handle, an unchanged tree sends
/// nothing, and a view whose container left the tree or is not observed closes.
#[test]
fn a_committed_move_refreshes_every_open_view_and_closes_the_gone_ones() {
    let mut view = session(2);
    let mut state = ContainerViewState::default();
    let (first, second) = (instance(1), instance(2));
    for (bag, entries) in [(first, &[10_u16, 11][..]), (second, &[12][..])] {
        let intent = open(handle_of(&view, bag));
        let (outcome, _) = run(
            &mut state,
            &mut view,
            intent,
            Some(container(Some(instance(0)), entries)),
        );
        assert_eq!(outcome, ContainerViewOutcome::Opened);
    }
    assert_eq!(state.containers(), [first, second]);
    let moved = handle_of(&view, instance(10));

    // `instance(10)` moved from the first bag into the second.
    let observed = [
        (first, Some(container(Some(instance(0)), &[11]))),
        (second, Some(container(Some(instance(0)), &[10, 12]))),
    ];
    let views = shown(
        &state
            .refresh(&mut view, &observed)
            .expect("refresh")
            .expect("delta"),
    );
    assert_eq!(views.views.len(), 2);
    assert_eq!(views.views[0].entries.len(), 1);
    assert_eq!(views.views[1].entries[0].handle, moved);
    assert_eq!(view.resolve(moved), Some(instance(10)));

    // The same tree again changes nothing.
    let revision = view.continuity().views_revision;
    assert_eq!(state.refresh(&mut view, &observed).expect("refresh"), None);
    assert_eq!(view.continuity().views_revision, revision);

    // The second bag left the carried tree and the first is not observed: both close.
    let gone = [(first, None), (second, Some(ContainerObservation::Gone))];
    let views = shown(
        &state
            .refresh(&mut view, &gone)
            .expect("refresh")
            .expect("delta"),
    );
    assert_eq!(views, ContainerViews::default());
    assert_eq!(state.open_views(), 0);
}

#[test]
fn every_refusal_leaves_the_views_unchanged() {
    let mut view = session(2);
    let mut state = ContainerViewState::default();
    let bag = handle_of(&view, instance(1));
    let revision = view.continuity().views_revision;
    for (intent, observation, outcome) in [
        // A handle that is not live, or a view that is not open.
        (
            open(ItemHandle::new(999).expect("fixture")),
            None,
            ContainerViewOutcome::Stale,
        ),
        (
            ContainerViewIntent::Open {
                handle: bag,
                replace_view: Some(3),
            },
            None,
            ContainerViewOutcome::Stale,
        ),
        (
            ContainerViewIntent::Up { view_id: 0 },
            None,
            ContainerViewOutcome::Stale,
        ),
        // The Channel owner's observation.
        (open(bag), None, ContainerViewOutcome::Stale),
        (
            open(bag),
            Some(ContainerObservation::Gone),
            ContainerViewOutcome::Stale,
        ),
        (
            open(bag),
            Some(ContainerObservation::NotAContainer),
            ContainerViewOutcome::NotAContainer,
        ),
        (
            open(bag),
            Some(ContainerObservation::TooFar),
            ContainerViewOutcome::TooFar,
        ),
        // An observation that does not encode (more entries than its capacity).
        (
            open(bag),
            Some(ContainerObservation::Container {
                carried: false,
                parent: None,
                capacity: 1,
                entries: vec![item(instance(10)), item(instance(11))],
            }),
            ContainerViewOutcome::Stale,
        ),
    ] {
        assert_eq!(
            run(&mut state, &mut view, intent, observation),
            (outcome, None),
            "{intent:?}"
        );
        assert_eq!(state.open_views(), 0);
        assert_eq!(view.continuity().views_revision, revision);
    }

    // Up from a view whose parent is not visible is STALE.
    let (outcome, _) = run(
        &mut state,
        &mut view,
        open(bag),
        Some(container(Some(instance(500)), &[])),
    );
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    assert_eq!(
        run(
            &mut state,
            &mut view,
            ContainerViewIntent::Up { view_id: 0 },
            None
        ),
        (ContainerViewOutcome::Stale, None)
    );
}

#[test]
fn a_container_shows_in_one_view_only() {
    let mut view = session(2);
    let mut state = ContainerViewState::default();
    let (first, second) = (handle_of(&view, instance(1)), handle_of(&view, instance(2)));
    run(
        &mut state,
        &mut view,
        open(first),
        Some(container(None, &[10])),
    );
    run(
        &mut state,
        &mut view,
        open(second),
        Some(container(None, &[20])),
    );
    assert_eq!(state.open_views(), 2);
    // Opening `first` again refreshes view 0 in place.
    let (outcome, delta) = run(
        &mut state,
        &mut view,
        open(first),
        Some(container(None, &[11])),
    );
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let views = shown(&delta.expect("delta"));
    assert_eq!(
        views
            .views
            .iter()
            .map(|view| (view.view_id, view.container_handle))
            .collect::<Vec<_>>(),
        [(0, first), (1, second)]
    );
    // Opening `first` in place of view 1 moves it there and closes view 0.
    let (_, delta) = run(
        &mut state,
        &mut view,
        ContainerViewIntent::Open {
            handle: first,
            replace_view: Some(1),
        },
        Some(container(None, &[11])),
    );
    let views = shown(&delta.expect("delta"));
    assert_eq!(views.views.len(), 1);
    assert_eq!(
        (views.views[0].view_id, views.views[0].container_handle),
        (1, first)
    );
}

#[test]
fn a_seventeenth_open_is_too_many_views() {
    let mut view = session(MAX_CONTAINER_VIEWS as u16 + 1);
    let mut state = ContainerViewState::default();
    // max = 16 views, each with 20 entries.
    for n in 1..=MAX_CONTAINER_VIEWS as u16 {
        let contents: Vec<u16> = (0..MAX_CONTAINER_VIEW_ENTRIES as u16)
            .map(|entry| 1000 + n * 100 + entry)
            .collect();
        let intent = open(handle_of(&view, instance(n)));
        let (outcome, delta) = run(
            &mut state,
            &mut view,
            intent,
            Some(container(None, &contents)),
        );
        assert_eq!(outcome, ContainerViewOutcome::Opened);
        let views = shown(&delta.expect("delta"));
        assert_eq!(views.views.len(), usize::from(n));
        assert_eq!(views.views.last().expect("view").view_id, (n - 1) as u8);
    }
    // max + 1 is refused and changes nothing.
    let revision = view.continuity().views_revision;
    let seventeenth = handle_of(&view, instance(MAX_CONTAINER_VIEWS as u16 + 1));
    assert_eq!(
        run(
            &mut state,
            &mut view,
            open(seventeenth),
            Some(container(None, &[]))
        ),
        (ContainerViewOutcome::TooManyViews, None)
    );
    assert_eq!(state.open_views(), MAX_CONTAINER_VIEWS);
    assert_eq!(view.continuity().views_revision, revision);
    // Closing one frees its id for the next open.
    run(
        &mut state,
        &mut view,
        ContainerViewIntent::Close { view_id: 4 },
        None,
    );
    let (outcome, delta) = run(
        &mut state,
        &mut view,
        open(seventeenth),
        Some(container(None, &[])),
    );
    assert_eq!(outcome, ContainerViewOutcome::Opened);
    let views = shown(&delta.expect("delta"));
    assert_eq!(views.views[4].container_handle, seventeenth);
}

#[test]
fn view_commands_are_limited_to_10_per_second() {
    let mut window = ViewCommandWindow::EMPTY;
    let start = Instant::now();
    // max = 10 within one second.
    for n in 0..MAX_VIEW_COMMANDS_PER_WINDOW as u64 {
        assert!(window.admit(start + Duration::from_millis(n * 10)));
    }
    // max + 1 within the window is refused, up to its last instant.
    assert!(!window.admit(start + Duration::from_millis(100)));
    assert!(!window.admit(start + VIEW_COMMAND_WINDOW - Duration::from_millis(1)));
    // The window slides: the first command leaves it after one second, freeing one place.
    assert!(window.admit(start + VIEW_COMMAND_WINDOW));
    assert!(!window.admit(start + VIEW_COMMAND_WINDOW));
    assert!(window.admit(start + VIEW_COMMAND_WINDOW + Duration::from_millis(10)));
}

#[test]
fn the_view_command_window_is_carried_across_reconnect_and_transfer() {
    let start = Instant::now();
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_container_tree();
    for _ in 0..MAX_VIEW_COMMANDS_PER_WINDOW {
        assert!(view.admit_view_command(start));
    }
    let carried = view.continuity();
    // A reconnect or resume, and a channel transfer, keep the full window.
    for continuity in [carried, carried.across_channel_transfer()] {
        let mut next = SessionItemView::resume(continuity).with_container_tree();
        assert!(!next.admit_view_command(start + Duration::from_millis(10)));
        assert!(next.admit_view_command(start + VIEW_COMMAND_WINDOW));
    }
}

#[test]
fn the_container_tree_bound_holds_651_handles_and_refuses_652() {
    let keys: Vec<ItemKey> = (0..=MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE as u16)
        .map(instance)
        .collect();
    // ITEMV0-RL-03 for the capability 4 views, plus 16 views of a container and 20 entries.
    let (base, tree) = keys.split_at(MAX_LIVE_ITEM_HANDLES);
    let mut table = ItemHandleTable::default().with_container_tree();
    assert_eq!(table.limit(), MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE);
    table.replace(View::Spatial, base).expect("ITEMV0-RL-03");
    let max = &tree[..MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE - MAX_LIVE_ITEM_HANDLES];
    table.replace(View::Tree, max).expect("max = 651");
    assert_eq!(table.live(), MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE);
    assert_eq!(
        table.replace(View::Tree, tree),
        Err(ItemViewError::LimitExceeded)
    );
    assert_eq!(table.live(), MAX_LIVE_ITEM_HANDLES_CONTAINER_TREE);
    // Without capability 14 the bound stays ITEMV0-RL-03.
    assert_eq!(ItemHandleTable::default().limit(), MAX_LIVE_ITEM_HANDLES);
}

mod connection {
    include!("container_view_tests/connection.rs");
    include!("container_view_tests/connection_cases.rs");
}

#[test]
fn container_delta_appearance_encoding_follows_the_item_session_selection() {
    use oteryn_protocol_oteryn::container_tree::decode_container_views_with_appearances;
    for appearances in [false, true] {
        let mut view = session(1);
        if appearances {
            view = view.with_appearances();
        }
        let mut state = ContainerViewState::default();
        let bag = handle_of(&view, instance(1));
        let (outcome, delta) = run(
            &mut state,
            &mut view,
            open(bag),
            Some(container(Some(instance(0)), &[2])),
        );
        assert_eq!(outcome, ContainerViewOutcome::Opened);
        let delta = delta.expect("opened view delta");
        let decoded =
            decode_container_views_with_appearances(&delta.payload, false, false, appearances)
                .expect("selected domain 14 schema");
        assert_eq!(
            decoded.views[0].entries[0].appearance_id,
            if appearances { 2854 } else { 0 }
        );
        if appearances {
            assert!(decode_container_views(&delta.payload).is_err());
        } else {
            assert_eq!(decode_container_views(&delta.payload), Ok(decoded));
        }
    }
}
