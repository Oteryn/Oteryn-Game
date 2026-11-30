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
    let mut id = [0x5A; 16];
    id[..2].copy_from_slice(&n.to_be_bytes());
    ItemKey::Instance(id)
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
    use super::super::super::capabilities::{OfferedCapability, SelectedCapabilities};
    use super::super::super::connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, StepOutcome, UseCommand,
        UseOutcome, serve_admitted,
    };
    use super::super::super::item_view::ItemViewSnapshotDomain;
    use super::super::super::world_spatial::{
        CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail, EntityKind, EntityRef,
        PLACEHOLDER_ACTOR_DIRECTION, PLACEHOLDER_APPEARANCE_REF, PLACEHOLDER_HEALTH_PERCENT,
        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, WorldSpatialEntitiesSnapshot,
        WorldSpatialEntity, WorldSpatialObservation, encode_visibility_snapshot,
    };
    use super::*;
    use crate::foundation::{
        ChannelId, CommandStatus, DomainSnapshot, ExactActorRef, GameSessionId, WorldId,
        encode_command_result, encode_single_chunk_snapshot, encode_state_delta,
    };
    use crate::gameplay_transport::world_spatial::ActorPosition;
    use oteryn_protocol_oteryn::container_tree::{
        CAPABILITY_CONTAINER_TREE_V1, CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
        COMMAND_TYPE_CONTAINER_VIEW_INTENT, encode_container_view_intent,
        encode_container_view_result,
    };
    use oteryn_protocol_oteryn::item_view::{
        CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_EQUIP_DROP_V1_REQUIRES,
        CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
    };
    use oteryn_protocol_oteryn::world_object::{
        COMMAND_TYPE_USE_INTENT, SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
        STATE_DOMAIN_WORLD_OBJECT_OVERLAY, UseDisposition, WorldObjectTarget,
        encode_use_item_intent, encode_use_result,
    };
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::error::Error;
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

    type TestResult = Result<(), Box<dyn Error>>;

    const fn uuid_v7(tag: u8) -> [u8; 16] {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70 | (tag & 0x0f);
        bytes[8] = 0x80 | (tag & 0x3f);
        bytes
    }

    const HERE: ActorPosition = ActorPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    const OFFERED: &[OfferedCapability] = &[
        OfferedCapability {
            id: CAPABILITY_ITEM_VIEW_MOVE_V1,
            requires: CAPABILITY_ITEM_VIEW_MOVE_V1_REQUIRES,
        },
        OfferedCapability {
            id: CAPABILITY_WORLD_SPATIAL_ENTITIES,
            requires: &[],
        },
        OfferedCapability {
            id: CAPABILITY_ITEM_EQUIP_DROP_V1,
            requires: CAPABILITY_ITEM_EQUIP_DROP_V1_REQUIRES,
        },
        OfferedCapability {
            id: CAPABILITY_CONTAINER_TREE_V1,
            requires: CAPABILITY_CONTAINER_TREE_V1_REQUIRES,
        },
        OfferedCapability {
            id: 49,
            requires: &[],
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
            requires: &[14, 49],
        },
        OfferedCapability {
            id: oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1,
            requires: &[4, 14],
        },
        OfferedCapability {
            id: 606,
            requires: &[4, 14],
        },
    ];

    fn select(supported: &[u32]) -> SelectedCapabilities {
        SelectedCapabilities::select(OFFERED, supported).expect("select")
    }

    #[test]
    fn capability_14_is_selected_only_with_4_and_12() {
        assert_eq!(select(&[4, 6, 12, 14]).as_slice(), [4, 6, 12, 14]);
        assert_eq!(select(&[4, 6, 14]).as_slice(), [4, 6]);
        assert_eq!(select(&[6, 12, 14]).as_slice(), [6]);
    }

    /// The Channel owner as the container views see it: the backpack and one observation per
    /// container read.
    struct TreeAuthority {
        containers: RefCell<VecDeque<Option<ContainerObservation>>>,
        container_reads: RefCell<Vec<ItemKey>>,
        observation_delay: std::cell::Cell<Option<std::time::Duration>>,
        delayed_read_started: tokio::sync::Notify,
        closed_sources: RefCell<Vec<ItemKey>>,
        house_capacity_flags: RefCell<Vec<bool>>,
    }

    impl TreeAuthority {
        fn new(containers: Vec<Option<ContainerObservation>>) -> Self {
            Self {
                containers: RefCell::new(containers.into()),
                container_reads: RefCell::new(Vec::new()),
                observation_delay: std::cell::Cell::new(None),
                delayed_read_started: tokio::sync::Notify::new(),
                closed_sources: RefCell::new(Vec::new()),
                house_capacity_flags: RefCell::new(Vec::new()),
            }
        }
    }

    fn observation() -> WorldSpatialObservation {
        WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: HERE,
        }
    }

    impl FreshAdmissionAuthority for TreeAuthority {
        async fn admit(
            &self,
            _attempt: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn observe(&self, _actor: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(observation())
        }

        async fn step(&self, _actor: ExactActorRef, _direction: StepDirection) -> StepOutcome {
            StepOutcome::rejected()
        }

        async fn use_object(
            &self,
            _actor: ExactActorRef,
            _use: UseCommand,
            _target: WorldObjectTarget,
        ) -> UseOutcome {
            UseOutcome::rejected()
        }

        async fn observe_character_inventory(
            &self,
            _actor: ExactActorRef,
            _game_session_id: GameSessionId,
        ) -> Option<InventoryItems> {
            Some(inventory(2))
        }

        /// Capability 14 requires 12: domain 9 shows the (empty) equipment slots.
        async fn observe_character_equipment(
            &self,
            _actor: ExactActorRef,
            _game_session_id: GameSessionId,
        ) -> Option<Vec<(oteryn_protocol_oteryn::item_view::EquipmentSlot, ViewItem)>> {
            Some(Vec::new())
        }

        fn player_trade_source_closed(&self, _: AdmittedSession, source: ItemKey) -> Option<()> {
            self.closed_sources.borrow_mut().push(source);
            Some(())
        }

        async fn observe_container(
            &self,
            _actor: ExactActorRef,
            _fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
            target: ItemKey,
        ) -> Option<ContainerObservation> {
            self.container_reads.borrow_mut().push(target);
            let observation = self.containers.borrow_mut().pop_front().flatten();
            if let Some(delay) = self.observation_delay.take() {
                self.delayed_read_started.notify_one();
                tokio::time::sleep(delay).await;
            }
            observation
        }

        async fn observe_container_with_house_capacity(
            &self,
            actor: ExactActorRef,
            fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
            target: ItemKey,
            house_capacity_v2: bool,
        ) -> Option<ContainerObservation> {
            self.house_capacity_flags
                .borrow_mut()
                .push(house_capacity_v2);
            self.observe_container(actor, fence, target).await
        }
    }

    fn session(supported: &[u32]) -> Result<AdmittedSession, Box<dyn Error>> {
        let world_id = WorldId::decode(&uuid_v7(0x33))?;
        let channel_id = ChannelId::decode(&uuid_v7(0x44))?;
        Ok(AdmittedSession {
            game_session_id: GameSessionId::decode(&uuid_v7(0x22))?,
            world_id,
            channel_id,
            runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity {
                selected_capabilities: select(supported),
                ..SessionContinuity::FRESH
            },
            item_fence: None,
        })
    }

    fn command(id: u64, command_type: u32, payload: &[u8]) -> Result<Vec<u8>, Box<dyn Error>> {
        Ok(encode_client_command(
            1,
            &ClientCommandValue {
                command_id: id,
                command_type,
                payload,
            },
        )?)
    }

    fn view_command(id: u64, intent: ContainerViewIntent) -> Result<Vec<u8>, Box<dyn Error>> {
        command(
            id,
            COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &encode_container_view_intent(&intent).map_err(|error| format!("{error:?}"))?,
        )
    }

    fn result(sequence: u64, id: u64, status: CommandStatus, payload: &[u8]) -> Vec<u8> {
        encode_command_result(1, sequence, id, status, payload).expect("result")
    }

    fn delta_frame(sequence: u64, delta: &ItemViewDelta) -> Vec<u8> {
        encode_state_delta(
            1,
            sequence,
            delta.domain_id,
            delta.from,
            delta.to,
            delta.delta_type,
            &delta.payload,
        )
        .expect("delta")
    }

    async fn serve(
        authority: &TreeAuthority,
        admitted: AdmittedSession,
        frames: &[Vec<u8>],
    ) -> Result<(ConnectionEnd, Vec<Vec<u8>>), Box<dyn Error>> {
        let (mut server, mut client): (DuplexStream, DuplexStream) = tokio::io::duplex(1 << 20);
        for frame in frames {
            let mut framed = (frame.len() as u32).to_be_bytes().to_vec();
            framed.extend_from_slice(frame);
            client.write_all(&framed).await?;
        }
        client.shutdown().await?;
        let end = serve_admitted(&mut server, admitted, authority, IDLE_LIVENESS).await;
        drop(server);
        let mut output = Vec::new();
        client.read_to_end(&mut output).await?;
        let mut frames = Vec::new();
        let mut cursor = 0;
        while cursor < output.len() {
            let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
            frames.push(output[cursor + 4..cursor + 4 + length].to_vec());
            cursor += 4 + length;
        }
        Ok((end, frames))
    }

    fn run(test: impl std::future::Future<Output = TestResult>) -> TestResult {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(test)
    }

    fn ended(end: ConnectionEnd) -> Result<SessionContinuity, Box<dyn Error>> {
        match end {
            ConnectionEnd::AdmittedThenDisconnected(admitted) => Ok(admitted.continuity),
            other => Err(format!("unexpected end {other:?}").into()),
        }
    }

    /// The join snapshot: domain 1 (VIS-3: the own actor, the only entity of the fixture's
    /// Channel), then 9 and 11, then 14 when given.
    fn snapshot(
        items: &[ItemViewSnapshotDomain; 2],
        views: Option<&ItemViewSnapshotDomain>,
    ) -> Vec<Vec<u8>> {
        let world_id = WorldId::decode(&uuid_v7(0x33)).expect("world");
        let channel_id = ChannelId::decode(&uuid_v7(0x44)).expect("channel");
        let own = WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity: EntityRef {
                identity: ExactActorRef::transport_fixture(world_id, channel_id)
                    .placement_identity(),
                generation: ExactActorRef::transport_fixture(world_id, channel_id)
                    .actor_local_generation(),
            },
            position: HERE,
            detail: EntityDetail::Actor {
                direction: PLACEHOLDER_ACTOR_DIRECTION,
                appearance_ref: PLACEHOLDER_APPEARANCE_REF,
                health_percent: PLACEHOLDER_HEALTH_PERCENT,
            },
        };
        let (snapshot_type, spatial) = encode_visibility_snapshot(
            &[
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
            ],
            &WorldSpatialEntitiesSnapshot {
                content_generation: observation().content_generation,
                actor_position: HERE,
                own_identity: own.entity.identity,
                entities: vec![own],
            },
        )
        .expect("spatial");
        let mut domains = vec![DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            revision: 1,
            snapshot_type,
            payload: &spatial,
        }];
        domains.push(DomainSnapshot {
            domain_id: STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            revision: 0,
            snapshot_type: SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
            payload: &[],
        });
        for domain in items.iter().chain(views) {
            domains.push(DomainSnapshot {
                domain_id: domain.domain_id,
                revision: domain.revision,
                snapshot_type: domain.snapshot_type,
                payload: &domain.payload,
            });
        }
        encode_single_chunk_snapshot(1, 1, 0, &domains)
            .expect("snapshot")
            .into()
    }

    /// The server's view after the join snapshot, mirrored.
    fn mirror(tree: bool) -> (SessionItemView, Vec<Vec<u8>>) {
        let mut view = SessionItemView::resume(ItemViewContinuity::default());
        if tree {
            view = view.with_container_tree();
        }
        let items = view.snapshot(inventory(2), None).expect("snapshot");
        let views = tree.then(|| view.views_snapshot().expect("views"));
        let frames = snapshot(&items, views.as_ref());
        (view, frames)
    }

    #[test]
    fn domain_14_and_command_21_need_capability_14() -> TestResult {
        run(async {
            // Capabilities 4 and 12 alone: no domain 14, and command 21 is refused before any
            // authority call.
            let authority = TreeAuthority::new(vec![Some(container(None, &[]))]);
            let close = ContainerViewIntent::Close { view_id: 0 };
            let (_, frames) = serve(
                &authority,
                session(&[4, 6, 12])?,
                &[view_command(1, close)?],
            )
            .await?;
            let (_, mut expected) = mirror(false);
            expected.push(result(1, 1, CommandStatus::Rejected, &[]));
            assert_eq!(frames, expected);
            assert!(authority.container_reads.borrow().is_empty());

            // With capability 14 the join snapshot carries an empty domain 14.
            let authority = TreeAuthority::new(Vec::new());
            let (end, frames) = serve(&authority, session(&[4, 6, 12, 14])?, &[]).await?;
            let (view, expected) = mirror(true);
            assert_eq!(frames, expected);
            assert_eq!(ended(end)?.item_view, view.continuity());
            assert_eq!(view.continuity().views_revision, 1);
            Ok(())
        })
    }

    #[test]
    fn house_capacity_v2_is_forwarded_only_from_authenticated_closed_selection() -> TestResult {
        run(async {
            for (supported, expected) in [
                (vec![4, 6, 12, 14], false),
                (vec![4, 6, 12, 14, 446], false),
                (vec![4, 6, 12, 14, 49, 446], true),
            ] {
                let authority = TreeAuthority::new(vec![Some(container(None, &[]))]);
                let (view, _) = mirror(true);
                let bag = handle_of(&view, instance(1));
                let (end, _) = serve(
                    &authority,
                    session(&supported)?,
                    &[view_command(1, open(bag))?],
                )
                .await?;
                ended(end)?;
                assert_eq!(*authority.house_capacity_flags.borrow(), vec![expected]);
                assert_eq!(*authority.container_reads.borrow(), vec![instance(1)]);
            }
            Ok(())
        })
    }

    fn fence_container_session(admitted: &mut AdmittedSession) -> TestResult {
        admitted.item_fence = Some(
            crate::durability::item_transfer::CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(uuid_v7(0x55))
                    .map_err(|error| format!("{error:?}"))?,
                game_session_id: admitted.game_session_id,
                connection_generation: crate::foundation::ConnectionGeneration::new(1)
                    .map_err(|error| format!("{error:?}"))?,
                character_lease_generation: 1,
                runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(
                    admitted.world_id,
                    admitted.channel_id,
                ),
                scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1)
                    .map_err(|error| format!("{error:?}"))?,
            },
        );
        Ok(())
    }

    #[test]
    fn container_open_permanent_miss_is_observed_once() -> TestResult {
        run(async {
            tokio::time::pause();
            let mut admitted = session(&[4, 6, 12, 14])?;
            fence_container_session(&mut admitted)?;
            let authority = TreeAuthority::new(vec![None]);
            let (view, _) = mirror(true);
            let bag = instance(1);
            let command = view_command(1, open(handle_of(&view, bag)))?;
            let (end, _) = serve(&authority, admitted, &[command]).await?;
            ended(end)?;
            assert_eq!(*authority.container_reads.borrow(), vec![bag]);
            Ok(())
        })
    }

    #[test]
    fn container_open_deadline_bounds_the_in_flight_observation() -> TestResult {
        run(async {
            tokio::time::pause();
            let mut admitted = session(&[4, 6, 12, 14])?;
            fence_container_session(&mut admitted)?;
            let authority = TreeAuthority::new(vec![Some(container(None, &[]))]);
            authority
                .observation_delay
                .set(Some(std::time::Duration::from_secs(10)));
            let (view, _) = mirror(true);
            let command = view_command(1, open(handle_of(&view, instance(1))))?;
            let started = tokio::time::Instant::now();
            let (end, _) = serve(&authority, admitted, &[command]).await?;
            ended(end)?;
            assert!(
                started.elapsed()
                    <= crate::gameplay_transport::COMMAND_HOLDER_WINDOW
                        + std::time::Duration::from_millis(1)
            );
            Ok(())
        })
    }

    #[test]
    fn container_open_retries_a_contended_observation() -> TestResult {
        use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};

        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                run(async {
                    let mut admitted = session(&[4, 6, 12, 14])?;
                    fence_container_session(&mut admitted)?;
                    let authority = TreeAuthority::new(vec![Some(ContainerObservation::Retry), Some(container(None, &[]))]);
                    let (view, _) = mirror(true);
                    let bag = instance(1);
                    let open = view_command(1, open(handle_of(&view, bag)))?;
                    let (_, frames) = serve(&authority, admitted, &[open]).await?;
                    assert_eq!(*authority.container_reads.borrow(), vec![bag, bag]);
                    assert!(frames.iter().any(|frame| {
                        decode_wire_envelope(frame).ok().is_some_and(|envelope| {
                            envelope.message_type() == MessageType::CommandResult
                                && oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                                    .is_ok_and(|reply| reply.status == CommandStatus::Accepted
                                        && oteryn_protocol_oteryn::container_tree::decode_container_view_result(reply.payload)
                                            .is_ok_and(|result| result == ContainerViewOutcome::Opened))
                        })
                    }));
                    Ok(())
                }).map_err(|error| error.to_string())
            })?
            .join().map_err(|_| "container open test thread")??;
        Ok(())
    }

    #[test]
    fn ordinary_container_seek_dispatch_updates_visible_handles_and_requires_selection()
    -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                run(async {
                    use oteryn_protocol_oteryn::{
                        MessageType, decode_command_result, decode_state_delta,
                        decode_wire_envelope,
                    };
                    for selected in [false, true] {
                        let contents = container(None, &[10, 11, 12, 13]);
                        let authority =
                            TreeAuthority::new(vec![Some(contents.clone()), Some(contents)]);
                        let (view, _) = mirror(true);
                        let bag = handle_of(&view, instance(1));
                        let mut caps = vec![4, 6, 12, 14];
                        if selected {
                            caps.push(606);
                        }
                        let frames = [
                            view_command(1, open(bag))?,
                            command(2, 6375, &[0, 2, 0, 2])?,
                        ];
                        let (_, frames) = serve(&authority, session(&caps)?, &frames).await?;
                        let mut response = None;
                        let mut page = None;
                        let mut before_seek = None;
                        for bytes in &frames {
                            let envelope = decode_wire_envelope(bytes)?;
                            if envelope.message_type() == MessageType::CommandResult {
                                let result = decode_command_result(envelope.payload())?;
                                if result.command_id == 2 {
                                    response = Some((result.status, result.payload));
                                }
                            } else if envelope.message_type() == MessageType::StateDelta {
                                let delta = decode_state_delta(envelope.payload())?;
                                if delta.domain_id == 14 {
                                    let decoded = decode_container_views(delta.payload)
                                        .map_err(|e| format!("{e:?}"))?;
                                    before_seek = page.replace(decoded);
                                }
                            }
                        }
                        let (status, payload) = response.ok_or("seek result")?;
                        let last = &page.ok_or("domain 14")?.views[0];
                        if selected {
                            assert_eq!(status, CommandStatus::Accepted);
                            assert_eq!(payload, &[2, 0, 4, 0, 2]);
                            let original = before_seek.ok_or("initial full container")?;
                            assert_eq!(last.entries, original.views[0].entries[2..]);
                            assert_eq!(authority.container_reads.borrow().len(), 2);
                        } else {
                            assert_eq!(status, CommandStatus::Rejected);
                            assert!(payload.is_empty());
                            assert_eq!(last.entries.len(), 4);
                            assert_eq!(authority.container_reads.borrow().len(), 1);
                        }
                    }
                    let overflow = ContainerObservation::Container {
                        parent: None,
                        capacity: 1,
                        entries: vec![item(instance(10)), item(instance(11))],
                    };
                    let authority = TreeAuthority::new(vec![Some(overflow)]);
                    let (view, _) = mirror(true);
                    let (end, frames) = serve(
                        &authority,
                        session(&[4, 6, 12, 14])?,
                        &[view_command(1, open(handle_of(&view, instance(1))))?],
                    )
                    .await?;
                    ended(end)?;
                    let last = decode_wire_envelope(frames.last().ok_or("overflow result")?)?;
                    assert_eq!(last.message_type(), MessageType::CommandResult);
                    let reply = decode_command_result(last.payload())?;
                    let outcome =
                        oteryn_protocol_oteryn::container_tree::decode_container_view_result(
                            reply.payload,
                        )
                        .map_err(|e| format!("{e:?}"))?;
                    assert_eq!(outcome, ContainerViewOutcome::Stale);
                    Ok(())
                })
                .map_err(|e| e.to_string())
            })?
            .join()
            .map_err(|_| "pagination scenario thread panicked")?
            .map_err(Into::into)
    }

    #[test]
    fn command_21_notifies_trade_once_for_a_closed_source() -> Result<(), String> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                run(async {
                    let authority = TreeAuthority::new(vec![Some(container(None, &[1, 2]))]);
                    let (view, _) = mirror(true);
                    let close = ContainerViewIntent::Close { view_id: 0 };
                    let frames = [
                        view_command(1, open(handle_of(&view, instance(0))))?,
                        view_command(2, close)?,
                        view_command(3, close)?,
                    ];
                    let (end, _) = serve(&authority, session(&[4, 6, 12, 14])?, &frames).await?;
                    ended(end)?;
                    assert_eq!(*authority.closed_sources.borrow(), [instance(0)]);
                    Ok(())
                })
                .map_err(|error| error.to_string())
            })
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "container close scenario panicked".to_owned())?
    }

    #[test]
    fn trade_source_removal_by_view_replacement() -> Result<(), String> {
        trade_source_removal(false)
    }

    #[test]
    fn trade_source_removal_by_browse_collision() -> Result<(), String> {
        trade_source_removal(true)
    }

    fn trade_source_removal(browse: bool) -> Result<(), String> {
        use oteryn_protocol_oteryn::browse_field::{
            BrowseFieldIntent, CAPABILITY_BROWSE_FIELD_V1, COMMAND_TYPE_BROWSE_FIELD_INTENT,
            encode_browse_field_intent,
        };

        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                run(async {
                    let (view, _) = mirror(true);
                    let backpack = handle_of(&view, instance(0));
                    let bag = handle_of(&view, instance(1));
                    let mut frames = Vec::new();
                    let mut observations = Vec::new();
                    let position = WorldTilePosition {
                        x: HERE.x + 1,
                        y: HERE.y,
                        floor: HERE.floor,
                    };
                    frames.push(view_command(1, open(backpack))?);
                    observations.push(Some(container(None, &[1, 2])));
                    if browse {
                        // Move the source into a Browse slot using an in-place open.
                        let source_id = browse_rules::dummy_view_id(
                            u16::try_from(position.x)?,
                            u16::try_from(position.y)?,
                        );
                        let payload =
                            encode_browse_field_intent(&BrowseFieldIntent::Open { position })
                                .map_err(|error| format!("{error:?}"))?;
                        frames.push(command(2, COMMAND_TYPE_BROWSE_FIELD_INTENT, &payload)?);
                        observations.push(Some(ContainerObservation::BrowseField {
                            position,
                            entries: Vec::new(),
                            lease: None,
                        }));
                        frames.push(view_command(
                            3,
                            ContainerViewIntent::Open {
                                handle: backpack,
                                replace_view: Some(source_id),
                            },
                        )?);
                        observations.push(Some(container(None, &[1, 2])));
                        frames.push(command(4, COMMAND_TYPE_BROWSE_FIELD_INTENT, &payload)?);
                        observations.push(Some(ContainerObservation::BrowseField {
                            position,
                            entries: Vec::new(),
                            lease: None,
                        }));
                    } else {
                        let replace = ContainerViewIntent::Open {
                            handle: bag,
                            replace_view: Some(0),
                        };
                        frames.push(view_command(2, replace)?);
                        observations.push(Some(ContainerObservation::TooFar));
                        frames.push(view_command(3, replace)?);
                        observations.push(Some(container(Some(instance(0)), &[])));
                    }
                    let authority = TreeAuthority::new(observations);
                    let (end, _) = serve(
                        &authority,
                        session(&[4, 6, 12, 14, CAPABILITY_BROWSE_FIELD_V1])?,
                        &frames,
                    )
                    .await?;
                    ended(end)?;
                    assert_eq!(*authority.closed_sources.borrow(), [instance(0)]);
                    Ok(())
                })
                .map_err(|error| error.to_string())
            })
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "container replacement scenario panicked".to_owned())?
    }

    #[test]
    fn command_21_opens_and_closes_with_whole_view_deltas() -> TestResult {
        run(async {
            let authority = TreeAuthority::new(vec![
                Some(container(Some(instance(0)), &[10])),
                Some(ContainerObservation::TooFar),
            ]);
            let (mut view, mut expected) = mirror(true);
            let bag = handle_of(&view, instance(1));
            let frames = [
                view_command(1, open(bag))?,
                view_command(2, open(handle_of(&view, instance(2))))?,
                view_command(3, ContainerViewIntent::Close { view_id: 0 })?,
                // Malformed: REJECTED with an empty payload.
                command(4, COMMAND_TYPE_CONTAINER_VIEW_INTENT, &[0x22, 0x00])?,
            ];
            let (end, output) = serve(&authority, session(&[4, 6, 12, 14])?, &frames).await?;

            let mut state = ContainerViewState::default();
            let (_, opened) = super::run(
                &mut state,
                &mut view,
                open(bag),
                Some(container(Some(instance(0)), &[10])),
            );
            let opened = opened.expect("delta");
            let (_, closed) = super::run(
                &mut state,
                &mut view,
                ContainerViewIntent::Close { view_id: 0 },
                None,
            );
            let closed = closed.expect("delta");
            let accepted = |outcome| encode_container_view_result(outcome);
            expected.extend([
                result(
                    1,
                    1,
                    CommandStatus::Accepted,
                    &accepted(ContainerViewOutcome::Opened),
                ),
                delta_frame(2, &opened),
                result(
                    3,
                    2,
                    CommandStatus::Accepted,
                    &accepted(ContainerViewOutcome::TooFar),
                ),
                result(
                    4,
                    3,
                    CommandStatus::Accepted,
                    &accepted(ContainerViewOutcome::Closed),
                ),
                delta_frame(5, &closed),
                result(6, 4, CommandStatus::Rejected, &[]),
            ]);
            assert_eq!(output, expected);
            assert_eq!(
                *authority.container_reads.borrow(),
                [instance(1), instance(2)]
            );
            // The session also carries the four view commands in its rate window.
            let carried = ended(end)?.item_view;
            assert_eq!(carried.view_commands.0.iter().flatten().count(), 4);
            assert_eq!(
                ItemViewContinuity {
                    view_commands: ViewCommandWindow::EMPTY,
                    ..carried
                },
                view.continuity()
            );
            Ok(())
        })
    }

    #[test]
    fn view_commands_over_10_per_second_are_rejected_before_decoding() -> TestResult {
        run(async {
            let authority = TreeAuthority::new(Vec::new());
            let close = ContainerViewIntent::Close { view_id: 0 };
            let frames: Vec<Vec<u8>> = (1..=11)
                .map(|id| view_command(id, close))
                .collect::<Result<_, _>>()?;
            let (_, output) = serve(&authority, session(&[4, 6, 12, 14])?, &frames).await?;
            let (_, mut expected) = mirror(true);
            // max = 10 are decided (STALE: no view is open); max + 1 is REJECTED.
            for id in 1..=10 {
                expected.push(result(
                    id,
                    id,
                    CommandStatus::Accepted,
                    &encode_container_view_result(ContainerViewOutcome::Stale),
                ));
            }
            expected.push(result(11, 11, CommandStatus::Rejected, &[]));
            assert_eq!(output, expected);
            Ok(())
        })
    }

    #[test]
    fn the_view_command_rate_is_per_game_session_across_a_reconnect() -> TestResult {
        run(async {
            let authority = TreeAuthority::new(Vec::new());
            let close = ContainerViewIntent::Close { view_id: 0 };
            let frames: Vec<Vec<u8>> = (1..=10)
                .map(|id| view_command(id, close))
                .collect::<Result<_, _>>()?;
            let (end, _) = serve(&authority, session(&[4, 6, 12, 14])?, &frames).await?;
            let carried = ended(end)?;
            // The next connection of the same GameSession inside the second: max + 1 is
            // REJECTED although the connection is new.
            let reconnected = AdmittedSession {
                continuity: carried,
                ..session(&[4, 6, 12, 14])?
            };
            let (_, output) = serve(&authority, reconnected, &[view_command(11, close)?]).await?;
            assert_eq!(
                output.last(),
                Some(&result(11, 11, CommandStatus::Rejected, &[]))
            );
            Ok(())
        })
    }

    #[test]
    fn close_proceeds_after_a_blocked_visibility_container_read() -> TestResult {
        use oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1;
        use oteryn_protocol_oteryn::container_tree::decode_container_view_result;
        use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};
        use std::time::Duration;

        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                run(async {
                    tokio::time::pause();
                    let mut admitted = session(&[4, 6, 12, 14, CAPABILITY_BROWSE_FIELD_V1])?;
                    fence_container_session(&mut admitted)?;
                    let contents = container(None, &[]);
                    let authority =
                        TreeAuthority::new(vec![Some(contents.clone()), Some(contents)]);
                    let (view, _) = mirror(true);
                    let bag = instance(1);
                    let open = view_command(1, open(handle_of(&view, bag)))?;
                    let close = view_command(2, ContainerViewIntent::Close { view_id: 0 })?;
                    let (mut server, mut client) = tokio::io::duplex(1 << 20);
                    let send = async |client: &mut DuplexStream, frame: &[u8]| -> TestResult {
                        client.write_u32(u32::try_from(frame.len())?).await?;
                        client.write_all(frame).await?;
                        Ok(())
                    };
                    let reply =
                        async |client: &mut DuplexStream, command_id, outcome| -> TestResult {
                            loop {
                                let len = client.read_u32().await?;
                                let mut frame = vec![0; usize::try_from(len)?];
                                client.read_exact(&mut frame).await?;
                                let envelope = decode_wire_envelope(&frame)?;
                                if envelope.message_type() == MessageType::CommandResult {
                                    let reply = decode_command_result(envelope.payload())?;
                                    assert_eq!(reply.command_id, command_id);
                                    assert_eq!(reply.status, CommandStatus::Accepted);
                                    assert_eq!(
                                        decode_container_view_result(reply.payload),
                                        Ok(outcome),
                                    );
                                    return Ok(());
                                }
                            }
                        };
                    let client_task = async {
                        send(&mut client, &open).await?;
                        reply(&mut client, 1, ContainerViewOutcome::Opened).await?;
                        authority
                            .observation_delay
                            .set(Some(Duration::from_secs(10)));
                        tokio::time::timeout(
                            Duration::from_secs(2),
                            authority.delayed_read_started.notified(),
                        )
                        .await?;
                        let started = tokio::time::Instant::now();
                        send(&mut client, &close).await?;
                        reply(&mut client, 2, ContainerViewOutcome::Closed).await?;
                        assert!(
                            started.elapsed()
                                <= crate::gameplay_transport::COMMAND_HOLDER_WINDOW
                                    + Duration::from_millis(1)
                        );
                        assert_eq!(*authority.container_reads.borrow(), vec![bag, bag]);
                        client.shutdown().await?;
                        Ok::<_, Box<dyn Error>>(())
                    };
                    let (end, result) = tokio::time::timeout(Duration::from_secs(15), async {
                        tokio::join!(
                            serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS),
                            client_task,
                        )
                    })
                    .await?;
                    ended(end)?;
                    result
                })
                .map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "visibility container test thread")??;
        Ok(())
    }

    #[test]
    fn use_on_a_container_opens_it_in_a_new_view() -> TestResult {
        run(async {
            let authority = TreeAuthority::new(vec![
                Some(container(None, &[10])),
                Some(ContainerObservation::TooFar),
                // Not a container: the corpse path, which observes nothing here (STALE).
                Some(ContainerObservation::NotAContainer),
            ]);
            let (mut view, mut expected) = mirror(true);
            let use_item = |id, key| {
                command(
                    id,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_use_item_intent(handle_of(&view, key)),
                )
            };
            let frames = [
                use_item(1, instance(1))?,
                use_item(2, instance(2))?,
                use_item(3, instance(0))?,
            ];
            let (_, output) = serve(&authority, session(&[4, 6, 12, 14])?, &frames).await?;

            let mut state = ContainerViewState::default();
            let intent = open(handle_of(&view, instance(1)));
            let (_, opened) =
                super::run(&mut state, &mut view, intent, Some(container(None, &[10])));
            let used = |disposition| encode_use_result(disposition).unwrap_or_default();
            expected.extend([
                result(
                    1,
                    1,
                    CommandStatus::Accepted,
                    &used(UseDisposition::Committed),
                ),
                delta_frame(2, &opened.expect("delta")),
                result(3, 2, CommandStatus::Accepted, &used(UseDisposition::TooFar)),
                result(
                    4,
                    3,
                    CommandStatus::Accepted,
                    &used(UseDisposition::StaleState),
                ),
            ]);
            assert_eq!(output, expected);
            Ok(())
        })
    }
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
