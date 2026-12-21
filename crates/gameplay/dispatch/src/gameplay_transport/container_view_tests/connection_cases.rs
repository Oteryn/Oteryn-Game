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
    block_container_read: bool,
    closed_sources: RefCell<Vec<ItemKey>>,
    house_capacity_flags: RefCell<Vec<bool>>,
    inbox_position: Cell<Option<ActorPosition>>,
    locker: Option<(
        crate::map::overlay::ChannelOverlay,
        crate::map::facts::BundleFacts,
    )>,
}

impl TreeAuthority {
    fn new(containers: Vec<Option<ContainerObservation>>) -> Self {
        Self {
            containers: RefCell::new(containers.into()),
            container_reads: RefCell::new(Vec::new()),
            block_container_read: false,
            closed_sources: RefCell::new(Vec::new()),
            house_capacity_flags: RefCell::new(Vec::new()),
            inbox_position: Cell::new(None),
            locker: None,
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
        Some(WorldSpatialObservation {
            actor_position: self.inbox_position.get().unwrap_or(HERE),
            ..observation()
        })
    }

    async fn step(&self, actor: ExactActorRef, direction: StepDirection) -> StepOutcome {
        let Some(mut position) = self.inbox_position.get() else {
            return StepOutcome::rejected();
        };
        assert_eq!(direction, StepDirection::East);
        position.x += 1;
        self.inbox_position.set(Some(position));
        StepOutcome {
            disposition: super::super::super::world_spatial::StepDisposition::Moved,
            moved_to: self.observe(actor).await,
        }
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
        if self.block_container_read {
            return std::future::pending().await;
        }
        if let (Some((overlay, facts)), Some(position)) = (&self.locker, self.inbox_position.get())
        {
            use crate::gameplay_transport::depot::{LOCKER_REACH, locker_in};
            assert_eq!(target, ItemKey::Inbox);
            // Match bundle_map_position's conversion from native floor to bundle floor.
            let bundle_position = ActorPosition {
                floor: -position.floor,
                ..position
            };
            if locker_in(overlay, facts, bundle_position, LOCKER_REACH).is_none() {
                return Some(ContainerObservation::TooFar);
            }
        }
        self.containers.borrow_mut().pop_front().flatten()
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

pub(super) fn inbox_step_and_stale_seek(
    mut items: SessionItemView,
    mut views: ContainerViewState,
    seek: ContainerSeek,
    last_handle: ItemHandle,
) -> TestResult {
    use crate::gameplay_transport::connection::{
        test_container_seek_frame, test_move_with_container_views,
    };
    use crate::gameplay_transport::depot::{LOCKER_REACH, locker_in};
    use crate::map::boot::tests::{bundle, items as item_facts};
    use crate::map::facts::BundleFacts;
    use crate::map::overlay::ChannelOverlay;
    use oteryn_protocol_oteryn::container_tree::COMMAND_TYPE_CONTAINER_VIEW_SEEK;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async {
                let mut admitted = session(&[4, 6, 12, 14, 606])?;
                let (bytes, mut pins) = bundle();
                let mut bundle = oteryn_world_bundle::bundle::read(&bytes)?;
                let tile = bundle
                    .sectors
                    .iter_mut()
                    .flat_map(|sector| &mut sector.tiles)
                    .find(|tile| tile.x == 6)
                    .ok_or("locker tile")?;
                tile.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
                let sector = bundle.sectors.first_mut().ok_or("locker sector")?;
                let mut landing = sector
                    .tiles
                    .iter()
                    .find(|tile| tile.x == 7)
                    .ok_or("start tile")?
                    .clone();
                landing.x = 8;
                landing.items.truncate(1);
                sector.tiles.push(landing);
                let bytes = oteryn_world_bundle::writer::write(
                    &bundle.manifest,
                    &bundle.sectors,
                    &bundle.spawns,
                )?;
                pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
                let base = crate::map::load(&bytes, &pins).map_err(|e| format!("{e:?}"))?;
                let overlay = ChannelOverlay::new(
                    std::sync::Arc::new(base),
                    admitted.world_id,
                    admitted.channel_id,
                );
                let mut facts = BundleFacts::palette(&bundle.manifest, item_facts)
                    .map_err(|e| format!("{e:?}"))?;
                for sector in &bundle.sectors {
                    facts.push(&bundle.manifest, sector, &mut Default::default());
                }
                facts.finish();
                let start = ActorPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                };
                let bundle_start = ActorPosition {
                    floor: -start.floor,
                    ..start
                };
                assert_eq!(
                    locker_in(&overlay, &facts, bundle_start, LOCKER_REACH),
                    Some(0)
                );
                let mut authority = TreeAuthority::new(Vec::new());
                authority.inbox_position.set(Some(start));
                authority.locker = Some((overlay, facts));
                test_move_with_container_views(
                    &authority,
                    &mut admitted,
                    &mut items,
                    &mut views,
                    StepDirection::East,
                )
                .await
                .ok_or("movement refresh")?;
                assert_eq!(
                    authority.inbox_position.get().map(|position| position.x),
                    Some(8)
                );
                assert_eq!(views.open_views(), 0);
                assert!(items.resolve(last_handle).is_none());
                assert!(views.ordinary_page_container(seek.view_id).is_none());
                let frame = command(
                    2,
                    COMMAND_TYPE_CONTAINER_VIEW_SEEK,
                    &seek.encode().ok_or("seek")?,
                )?;
                assert_eq!(
                    test_container_seek_frame(&authority, &mut admitted, &frame, items, views)
                        .await,
                    Some(CommandStatus::Rejected)
                );
                assert_eq!(*authority.container_reads.borrow(), [ItemKey::Inbox]);
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Inbox movement scenario panicked")?
        .map_err(Into::into)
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
            identity: ExactActorRef::transport_fixture(world_id, channel_id).placement_identity(),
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

#[test]
fn ordinary_container_seek_dispatch_updates_visible_handles_and_requires_selection() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                use oteryn_protocol_oteryn::{
                    MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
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
                    carried: false,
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
                let outcome = oteryn_protocol_oteryn::container_tree::decode_container_view_result(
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
fn command_21_bounds_a_container_read_and_observes_a_miss_once() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
                use oteryn_protocol_oteryn::{
                    MessageType, decode_command_result, decode_wire_envelope,
                };

                tokio::time::pause();
                for block_container_read in [false, true] {
                    let mut authority = TreeAuthority::new(vec![None]);
                    authority.block_container_read = block_container_read;
                    let (view, _) = mirror(true);
                    let key = instance(0);
                    let frames = [view_command(1, open(handle_of(&view, key)))?];
                    let (end, output) = tokio::time::timeout(
                        COMMAND_HOLDER_WINDOW * 2,
                        serve(&authority, session(&[4, 6, 12, 14])?, &frames),
                    )
                    .await??;
                    ended(end)?;
                    assert_eq!(*authority.container_reads.borrow(), [key]);
                    let packet = decode_wire_envelope(output.last().ok_or("open result")?)?;
                    assert_eq!(packet.message_type(), MessageType::CommandResult);
                    let reply = decode_command_result(packet.payload())?;
                    assert_eq!(
                        reply.payload,
                        encode_container_view_result(ContainerViewOutcome::Stale),
                    );
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "container deadline scenario panicked".to_owned())?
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
    use super::super::browse_rules;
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
                    let payload = encode_browse_field_intent(&BrowseFieldIntent::Open { position })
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
                last_plain_use: None,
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
        let (_, opened) = super::run(&mut state, &mut view, intent, Some(container(None, &[10])));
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
