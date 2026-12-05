use super::*;
use std::cell::Cell;
use std::time::Duration;

struct Authority {
    staff: bool,
    checks: Cell<usize>,
}

impl FreshAdmissionAuthority for Authority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn staff_refresh(&self, _: AdmittedSession) -> bool {
        if self.staff {
            self.checks.set(self.checks.get() + 1);
            return false;
        }
        true
    }

    async fn account_closure_check(&self, _: AdmittedSession) -> bool {
        if !self.staff {
            self.checks.set(self.checks.get() + 1);
            return true;
        }
        false
    }
}

#[test]
fn house_idle_rechecks_staff_and_account_closure() -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    for staff in [false, true] {
                        let authority = Authority { staff, checks: Cell::new(0) };
                        let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
                        let world_id = WorldId::decode(&id).map_err(|e| format!("{e:?}"))?;
                        let channel_id = ChannelId::decode(&id).map_err(|e| format!("{e:?}"))?;
                        let admitted = AdmittedSession {
                            game_session_id: GameSessionId::decode(&id).map_err(|e| format!("{e:?}"))?,
                            world_id, channel_id,
                            runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
                            first_entry: FirstEntryOutcome::Positioned,
                            controller: None, item_fence: None, continuity: SessionContinuity::FRESH,
                        };
                        let (mut server, _client) = tokio::io::duplex(1 << 16);
                        let mut messages = None;
                        let mut integrity = integrity::Integrity::default();
                        let result = tokio::time::timeout(Duration::from_secs(6), serve(
                            &mut server, admitted, &authority, &authority, &mut messages,
                            Join { policy: IDLE_LIVENESS, integrity: &mut integrity, require_session_binding: false, deadline: None, repaired_io: None },
                        )).await;
                        assert!(result.is_ok(), "House failed to recheck authority: staff={staff}");
                        assert!(matches!(result, Ok(Err(end)) if matches!(*end, ConnectionEnd::AdmittedThenDisconnected(_))));
                        assert_eq!(authority.checks.get(), 1);
                    }
                    Ok(())
                })
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "House authority test panicked".to_owned())?
}

struct CommandAuthority {
    reserved: bool,
    move_seen: Cell<Option<crate::gameplay_transport::item_move::LoopMove>>,
}

impl FreshAdmissionAuthority for CommandAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        })
    }

    async fn mana_shield_remaining(&self, _: AdmittedSession) -> Option<u32> {
        Some(37)
    }

    async fn server_info_query(&self, _: AdmittedSession, payload: &[u8]) -> Option<Vec<u8>> {
        use oteryn_protocol_oteryn::server_info::{Query, Reply};
        assert_eq!(Query::decode(payload), Some(Query::Quests));
        Reply::Quests(vec![(1, "A House quest".into())]).encode()
    }

    async fn mount(&self, _: ExactActorRef, _: UseCommand, riding: bool) -> Option<bool> {
        assert!(riding);
        Some(true)
    }

    async fn item_inscription_read(
        &self,
        _: AdmittedSession,
        item: Option<crate::gameplay_transport::item_view::ItemKey>,
        attributed: bool,
    ) -> Option<Vec<u8>> {
        assert_eq!(
            item,
            Some(crate::gameplay_transport::item_view::ItemKey::Instance(
                [2; 16]
            ))
        );
        assert!(!attributed);
        oteryn_protocol_oteryn::item_inscription::Reply {
            text: "Resident letter".into(),
            max_length: 1999,
            writable: true,
            writer_name: None,
            written_at_unix_ms: None,
        }
        .encode()
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        use crate::gameplay_transport::item_view::{InventoryItems, ItemKey, ViewItem};
        let definition = std::num::NonZeroU32::new(1)?;
        let item = |id| ViewItem {
            key: ItemKey::Instance([id; 16]),
            appearance_id: 0,
            item_definition_ref: definition,
            count: definition,
            sub_type: 0,
        };
        Some(InventoryItems {
            main_backpack: Some(item(1)),
            entries: vec![item(2), item(3)],
            equipment: Vec::new(),
        })
    }

    async fn player_trade_item_available(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        item: Option<crate::gameplay_transport::item_view::ItemKey>,
    ) -> Option<bool> {
        assert_eq!(
            item,
            Some(crate::gameplay_transport::item_view::ItemKey::Instance(
                [2; 16]
            ))
        );
        Some(!self.reserved)
    }

    async fn move_loop_item(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        request: crate::gameplay_transport::item_move::LoopMove,
    ) -> crate::gameplay_transport::item_move::LoopMoveResult {
        self.move_seen.set(Some(request));
        crate::gameplay_transport::item_move::LoopMoveResult::Committed
    }
}

fn command_fixture(ids: &[u32]) -> Result<(AdmittedSession, ExactActorRef), String> {
    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let world_id = WorldId::decode(&id).map_err(|e| format!("{e:?}"))?;
    let channel_id = ChannelId::decode(&id).map_err(|e| format!("{e:?}"))?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    let offers = ids
        .iter()
        .map(|&id| crate::gameplay_transport::capabilities::OfferedCapability { id, requires: &[] })
        .collect::<Vec<_>>();
    Ok((
        AdmittedSession {
            game_session_id: GameSessionId::decode(&id).map_err(|e| format!("{e:?}"))?,
            world_id,
            channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            item_fence: None,
            continuity: SessionContinuity {
                selected_capabilities: SelectedCapabilities::select(&offers, ids)
                    .ok_or("capabilities")?,
                ..SessionContinuity::FRESH
            },
        },
        actor,
    ))
}

fn run_command_test<F>(make: impl FnOnce() -> F + Send + 'static) -> Result<(), String>
where
    F: std::future::Future<Output = Result<(), String>>,
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?
                .block_on(make())
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "House command test panicked".to_owned())?
}

#[test]
fn house_query_mount_and_inscription_routes_return_owner_results() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::{actor_motion, item_inscription, server_info};
        let (mut admitted, actor) = command_fixture(&[4, 500, 502, 511])?;
        let owner = CommandAuthority {
            reserved: false,
            move_seen: Cell::new(None),
        };
        let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        let query = server_info::Query::Quests.encode().ok_or("quest query")?;
        let mount = actor_motion::encode_mount(true);
        let read = item_inscription::Request { item_handle: 2 }
            .encode()
            .ok_or("read request")?;
        let expected_quests = server_info::Reply::Quests(vec![(1, "A House quest".into())])
            .encode()
            .ok_or("quest reply")?;
        let expected_text = item_inscription::Reply {
            text: "Resident letter".into(),
            max_length: 1999,
            writable: true,
            writer_name: None,
            written_at_unix_ms: None,
        }
        .encode()
        .ok_or("letter reply")?;
        for (command_type, payload, expected) in [
            (
                server_info::COMMAND_TYPE_SERVER_INFO_QUERY,
                query.as_slice(),
                expected_quests,
            ),
            (
                actor_motion::COMMAND_TYPE_MOUNT,
                mount.as_slice(),
                Vec::new(),
            ),
            (
                item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
                read.as_slice(),
                expected_text,
            ),
        ] {
            let command = oteryn_protocol_oteryn::ClientCommandView {
                command_type,
                command_id: 1,
                payload,
            };
            assert!(matches!(state.route(&owner, &mut admitted, command).await,
                Some(Dispatch::Reply(CommandStatus::Accepted, reply)) if reply == expected));
        }
        Ok(())
    })
}

#[test]
fn house_live_state_reports_own_shield_and_no_follow() -> Result<(), String> {
    run_command_test(|| async {
        let (mut admitted, actor) = command_fixture(&[605])?;
        let owner = CommandAuthority {
            reserved: false,
            move_seen: Cell::new(None),
        };
        let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        for (command_type, expected) in [(6371, vec![]), (6372, 37_u32.to_le_bytes().to_vec())] {
            let command = oteryn_protocol_oteryn::ClientCommandView {
                command_type,
                command_id: 1,
                payload: &[],
            };
            assert!(matches!(state.route(&owner, &mut admitted, command).await,
                Some(Dispatch::Reply(CommandStatus::Accepted, reply)) if reply == expected));
            let invalid = oteryn_protocol_oteryn::ClientCommandView {
                payload: &[0],
                ..command
            };
            assert!(matches!(state.route(&owner, &mut admitted, invalid).await,
                Some(Dispatch::Reply(CommandStatus::Rejected, reply)) if reply.is_empty()));
        }
        Ok(())
    })
}

#[test]
fn house_slotted_move_reaches_owner_with_or_without_hirelings() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::item_view::{self, ItemMoveDestination, ItemMoveIntent};
        for ids in [&[4, 14, 510][..], &[4, 14, 165, 510]] {
            let (mut admitted, actor) = command_fixture(ids)?;
            let owner = CommandAuthority {
                reserved: false,
                move_seen: Cell::new(None),
            };
            let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
                .await
                .map_err(|_| "prepare")?;
            let payload = item_view::encode_item_move_intent_for(
                &ItemMoveIntent {
                    source: std::num::NonZeroU64::new(2).ok_or("source")?,
                    destination: ItemMoveDestination::Container(
                        std::num::NonZeroU64::new(3).ok_or("destination")?,
                        Some(2),
                    ),
                },
                ItemMoveSelection {
                    container_tree: true,
                    manual_sort: true,
                    ..ItemMoveSelection::default()
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            let command = oteryn_protocol_oteryn::ClientCommandView {
                command_type: 9,
                command_id: 1,
                payload: &payload,
            };
            let dispatch = state
                .route(&owner, &mut admitted, command)
                .await
                .ok_or("move dispatch")?;
            assert!(matches!(
                dispatch,
                Dispatch::ItemMove(ItemMoveOutcome::Moved, _, _)
            ));
            assert_eq!(owner.move_seen.get().ok_or("move owner")?.slot, Some(2));
            assert_eq!(
                house_hireling::result(admitted.continuity.selected_capabilities, &dispatch)
                    .map_err(|_| "move reply")?
                    .0,
                CommandStatus::Accepted
            );
        }
        Ok(())
    })
}

#[test]
fn counted_move_checks_trade_reservation_before_reaching_writer() -> Result<(), String> {
    run_command_test(|| async {
        let (mut admitted, actor) = command_fixture(&[4, 60, 61, 501])?;
        let owner = CommandAuthority {
            reserved: true,
            move_seen: Cell::new(None),
        };
        let mut view = SessionItemView::resume(admitted.continuity.item_view);
        let inventory = owner
            .observe_character_inventory(actor, admitted.game_session_id)
            .await
            .ok_or("inventory")?;
        view.snapshot(inventory, None)
            .map_err(|e| format!("{e:?}"))?;
        let selected = admitted.continuity.selected_capabilities;
        let dispatch = routing::item_move::route(
            &owner,
            actor,
            &mut admitted,
            oteryn_protocol_oteryn::ClientCommandView {
                command_type: 9,
                command_id: 1,
                payload: &[8, 2, 18, 0, 48, 1],
            },
            &mut Some(view),
            &mut None,
            selected,
        )
        .await;
        assert!(matches!(
            dispatch,
            Some(Dispatch::ItemMove(ItemMoveOutcome::Rejected, _, _))
        ));
        assert!(owner.move_seen.get().is_none());
        Ok(())
    })
}

struct StoreRetryAuthority {
    inventory: CommandAuthority,
    map_reads: Cell<usize>,
}

impl FreshAdmissionAuthority for StoreRetryAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        self.inventory
            .observe_character_inventory(actor, session)
            .await
    }

    async fn observe_house_map(
        &self,
        _: AdmittedSession,
        _: &mut crate::gameplay_transport::world_map::SessionMapView,
        _: &mut SessionItemView,
    ) -> Option<
        Result<
            Option<crate::gameplay_transport::world_map::MapUpdate>,
            crate::gameplay_transport::world_map::MapViewError,
        >,
    > {
        use crate::gameplay_transport::{item_view::ItemViewSnapshotDomain, world_map::MapUpdate};
        let reads = self.map_reads.get();
        self.map_reads.set(reads + 1);
        (reads == 0).then(|| {
            Ok(Some(MapUpdate::Snapshot(ItemViewSnapshotDomain {
                domain_id: oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: 1,
                snapshot_type: 1,
                payload: vec![1],
            })))
        })
    }

    async fn store_command(
        &self,
        _: AdmittedSession,
        _: u64,
        kind: u32,
        payload: Vec<u8>,
    ) -> (CommandStatus, Vec<u8>) {
        use oteryn_protocol_oteryn::store as wire;
        let reply = match kind {
            wire::COMMAND_TYPE_STORE_INBOX_CLAIM => wire::decode_inbox_claim_request(&payload)
                .and_then(|claim| {
                    wire::encode_claim_receipt(&wire::StoreClaimReceipt {
                        operation_id: [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16],
                        fulfilment_unit_id: claim.fulfilment_unit_id,
                        result: wire::StoreClaimCode::Committed,
                        recovery_generation: 1,
                        decided_at_unix_ms: 1000,
                    })
                }),
            wire::COMMAND_TYPE_STORE_HISTORY_PAGE => Ok(vec![1]),
            _ => return (CommandStatus::Rejected, Vec::new()),
        };
        reply.map_or((CommandStatus::Rejected, Vec::new()), |bytes| {
            (CommandStatus::Accepted, bytes)
        })
    }
}

#[test]
fn house_store_claim_retry_keeps_serving_during_map_read_failure() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command, store as wire,
        };
        let (admitted, _) = command_fixture(&[
            4,
            oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            wire::CAPABILITY_STORE_V1,
        ])?;
        let authority = StoreRetryAuthority {
            inventory: CommandAuthority {
                reserved: false,
                move_seen: Cell::new(None),
            },
            map_reads: Cell::new(0),
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let serving = async {
            let mut messages = None;
            let _ = serve(
                &mut server,
                admitted,
                &authority,
                &authority,
                &mut messages,
                Join {
                    policy: IDLE_LIVENESS,
                    integrity: &mut integrity::Integrity::default(),
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                },
            )
            .await;
            drop(server);
        };
        let driving = async {
            let claim = wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
                fulfilment_unit_id: "00000000-0000-7000-8000-000000000001".into(),
            })
            .map_err(|e| format!("{e:?}"))?;
            let mut received = Vec::new();
            for (command_id, command_type, payload) in [
                (1, wire::COMMAND_TYPE_STORE_INBOX_CLAIM, claim.as_slice()),
                (2, wire::COMMAND_TYPE_STORE_HISTORY_PAGE, &[]),
            ] {
                let frame = encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id,
                        command_type,
                        payload,
                    },
                )
                .map_err(|e| format!("{e:?}"))?;
                // Queue both commands. The committed receipt must not sever House ingress.
                write_frame(&mut client, &frame)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            while let Ok(frame) = read_frame(&mut client).await {
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() != MessageType::CommandResult {
                    continue;
                }
                let result =
                    decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                assert_eq!(result.status, CommandStatus::Accepted);
                if result.command_id == 1 {
                    assert_eq!(
                        wire::decode_claim_receipt(result.payload)
                            .map_err(|e| format!("{e:?}"))?
                            .result,
                        wire::StoreClaimCode::Committed
                    );
                }
                received.push(result.command_id);
                if received.len() == 2 {
                    break;
                }
            }
            assert_eq!(
                received,
                [1, 2],
                "the next House command must succeed after the committed retry"
            );
            drop(client);
            Ok::<(), String>(())
        };
        let ((), result) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        result?;
        assert_eq!(authority.map_reads.get(), 1);
        Ok(())
    })
}

struct DelayedNameAuthority {
    snapshot_observed: Cell<bool>,
}

impl FreshAdmissionAuthority for DelayedNameAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe_projected_entities(
        &self,
        actor: ExactActorRef,
        selected: SelectedCapabilities,
    ) -> Result<crate::gameplay_transport::world_spatial::ChannelEntities, AdmissionRefusal> {
        use crate::gameplay_transport::world_spatial::{
            ChannelEntities, ChannelEntity, VisibleKind,
        };
        use oteryn_protocol_oteryn::entity_names::{
            CAPABILITY_WORLD_SPATIAL_ENTITIES_V2, EntityDisplayName,
        };
        let names = selected.contains(CAPABILITY_WORLD_SPATIAL_ENTITIES_V2);
        if names && self.snapshot_observed.replace(true) {
            std::future::pending::<()>().await;
        }
        let identity = actor.placement_identity();
        Ok(ChannelEntities {
            content_generation: [1; 32],
            observer: identity,
            entities: vec![ChannelEntity {
                identity,
                generation: actor.actor_local_generation(),
                revision: if names { 1 } else { 2 },
                kind: VisibleKind::Player,
                position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
                direction: StepDirection::East,
                health_percent: 100,
                display_name: names
                    .then(|| EntityDisplayName::new("Resident").ok())
                    .flatten(),
                source_icons: Default::default(),
                motion: None,
            }],
            lights: Default::default(),
            observed_at_ms: 0,
        })
    }
}

#[test]
fn committed_house_step_publishes_while_entity_names_are_pending() -> Result<(), String> {
    run_command_test(|| async {
        let (mut admitted, actor) = command_fixture(&[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
        ])?;
        let owner = DelayedNameAuthority {
            snapshot_observed: Cell::new(false),
        };
        let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        let mut sink = tokio::io::sink();
        let moved = WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 101,
                y: 100,
                floor: 7,
            },
        };
        let before = admitted.continuity.spatial_revision;
        {
            let mut publication =
                std::pin::pin!(state.spatial(&mut sink, &owner, &mut admitted, false, Some(moved)));
            let result = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(publication.as_mut(), cx))
            })
            .await;
            assert!(matches!(result, std::task::Poll::Ready(Ok(()))));
        }
        assert_eq!(admitted.continuity.spatial_revision, before + 1);
        Ok(())
    })
}

#[derive(Default)]
struct PendingRotationAuthority {
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
    calls: Cell<u32>,
}

impl FreshAdmissionAuthority for PendingRotationAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn house_rotation(
        &self,
        admitted: AdmittedSession,
        id: u64,
        request: oteryn_protocol_oteryn::house_rotation::Request,
    ) -> Option<oteryn_protocol_oteryn::house_rotation::Reply> {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::session_ingress::{
            ItemMutationReceipt, RotationReply, UseReceipt,
        };
        use oteryn_protocol_oteryn::house_rotation as wire;
        let wire::Request::Rotate(wire::Target::Base(_)) = &request else {
            return None;
        };
        self.calls.set(self.calls.get() + 1);
        let reference = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
        let house = crate::durability::house_scope_handoff::HouseId::new(
            admitted.world_id,
            "oteryn:content.house.house_1",
        )?;
        let mut intent = wire::COMMAND.to_be_bytes().to_vec();
        intent.extend(request.encode()?);
        self.commands.set_use_receipt(
            reference,
            Some(UseReceipt::ItemMutation(std::sync::Arc::new(
                ItemMutationReceipt::HouseBaseDecoration {
                    house,
                    bundle: [1; 32],
                    intent,
                    reply: RotationReply::House,
                },
            ))),
        );
        self.commands.wait_for_use_receipt(reference);
        Some(wire::Reply::Applied(wire::UseDisposition::Rejected))
    }
}

#[test]
fn house_base_rotation_replays_commit_after_lost_acknowledgement() -> Result<(), String> {
    run_command_test(|| async {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::session_ingress::RotationReply;
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
            house_rotation as wire,
        };
        use tokio::io::AsyncWriteExt;

        tokio::time::pause();
        let (mut admitted, _) = command_fixture(&[wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1])?;
        let authority = PendingRotationAuthority::default();
        let reference = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(1).map_err(|e| format!("{e:?}"))?,
        );
        let payload = wire::Request::Rotate(wire::Target::Base(
            oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement: [&[1; 32][..], &1_u64.to_be_bytes()].concat(),
                expected_revision: 0,
            },
        ))
        .encode()
        .ok_or("base rotation request")?;

        for generation in [1, 2] {
            admitted.continuity.connection_generation = generation;
            let (mut server, mut client) = tokio::io::duplex(1 << 16);
            let serving = async {
                let end = serve(
                    &mut server,
                    admitted,
                    &authority,
                    &authority,
                    &mut None,
                    Join {
                        policy: IDLE_LIVENESS,
                        integrity: &mut integrity::Integrity::default(),
                        require_session_binding: false,
                        deadline: None,
                        repaired_io: None,
                    },
                )
                .await;
                drop(server);
                end
            };
            let driving = async {
                loop {
                    let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                    let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                    if envelope.message_type() == MessageType::SnapshotCommit {
                        break;
                    }
                }
                let frame = encode_client_command(
                    generation,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: wire::COMMAND,
                        payload: &payload,
                    },
                )
                .map_err(|e| format!("{e:?}"))?;
                write_frame(&mut client, &frame)
                    .await
                    .map_err(|e| e.to_string())?;
                client.shutdown().await.map_err(|e| e.to_string())?;
                let mut replies = Vec::new();
                while let Ok(frame) = read_frame(&mut client).await {
                    let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload())
                            .map_err(|e| format!("{e:?}"))?;
                        assert_eq!(reply.command_id, 1);
                        replies.push((reply.status, wire::Reply::decode(reply.payload)));
                    }
                }
                Ok::<_, String>(replies)
            };
            let (end, replies) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(serving, driving)
            })
            .await
            .map_err(|e| e.to_string())?;
            let Err(end) = end else {
                return Err("expected a disconnected House stream".into());
            };
            let ConnectionEnd::AdmittedThenDisconnected(mut lost) = *end else {
                return Err("House snapshot was never published".into());
            };
            let replies = replies?;
            assert_eq!(
                authority.calls.get(),
                1,
                "replay must never re-enter the owner"
            );
            if generation == 1 {
                assert!(
                    replies.is_empty(),
                    "the House must withhold the unproven refusal: {replies:?}"
                );
                assert!(authority.commands.pending_reconciliation(reference));
                assert!(!authority.commands.resumable(&lost));
                assert!(
                    authority
                        .commands
                        .pending_use_receipt(lost.game_session_id)
                        .flatten()
                        .is_some()
                );

                // Supply the committed verdict as the durable recovery owner would.
                authority
                    .commands
                    .complete_rotation(
                        reference,
                        wire::UseDisposition::Committed,
                        RotationReply::House,
                    )
                    .ok_or("settle the original rotation reservation")?;
                authority
                    .commands
                    .recover_trade_continuity(&mut lost)
                    .ok_or("restore House continuity")?;
                assert!(authority.commands.resumable(&lost));
                admitted = lost;
            } else {
                assert_eq!(
                    replies,
                    [(
                        CommandStatus::DuplicateReplay,
                        Some(wire::Reply::Applied(wire::UseDisposition::Committed))
                    )]
                );
            }
        }
        Ok(())
    })
}

// Slice B (#3760) B.3: a podium walk stores the authority's busy STEP as a park
// and holds one holder ticket.
struct PodiumWalkAuthority {
    root: crate::durability::DurabilityRoot,
    busy: Cell<bool>,
    steps: Cell<u32>,
}

impl FreshAdmissionAuthority for PodiumWalkAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        self.steps.set(self.steps.get() + 1);
        if self.busy.get() {
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
        }
        (StepOutcome::rejected(), None)
    }

    fn item_move_holder_root(&self) -> Option<&crate::durability::DurabilityRoot> {
        Some(&self.root)
    }
}

#[test]
fn podium_walk_keeps_one_holder_ticket_until_a_non_busy_outcome() -> Result<(), String> {
    run_command_test(|| async {
        use crate::durability::DurabilityRoot;

        let (mut admitted, actor) = command_fixture(&[])?;
        let authority = PodiumWalkAuthority {
            root: DurabilityRoot::connect_test_runtime(
                "postgresql://unused@localhost/unused?host=%2Fproc%2Foteryn-podium-walk",
            )
            .map_err(|e| format!("{e:?}"))?,
            busy: Cell::new(true),
            steps: Cell::new(0),
        };
        let (mut services, _) = house_hireling::State::prepare(&authority, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        DurabilityRoot::with_holder_owner(async {
            let mut sink = tokio::io::sink();
            let mut walk = PodiumWalk {
                command_id: 1,
                item: [7; 16],
                steps: std::collections::VecDeque::from([StepDirection::East]),
                waiter: None,
                busy_deadline: None,
            };
            assert!(!authority.root.has_holder_waiter());

            let first = walk
                .advance(&mut sink, &authority, &mut services, &mut admitted)
                .await
                .map_err(|_| "first podium step")?;
            let deadline = walk
                .busy_deadline
                .ok_or("busy podium step set no deadline")?;
            assert!(
                matches!(first, PodiumTurn::Park { deadline: parked, .. } if parked == deadline)
            );
            assert!(
                walk.waiter.is_some(),
                "a busy podium step must take a holder ticket"
            );
            assert!(authority.root.has_holder_waiter());

            // This owner cannot enqueue again while its ticket is held, so a walk that
            // re-enqueued on every Busy would come back without a ticket here.
            let second = walk
                .advance(&mut sink, &authority, &mut services, &mut admitted)
                .await
                .map_err(|_| "second podium step")?;
            assert!(
                matches!(second, PodiumTurn::Park { deadline: parked, .. } if parked == deadline)
            );
            assert_eq!(walk.busy_deadline, Some(deadline));
            assert!(
                walk.waiter.is_some(),
                "the podium ticket must be held across Busy retries"
            );
            assert!(authority.root.has_holder_waiter());

            authority.busy.set(false);
            let third = walk
                .advance(&mut sink, &authority, &mut services, &mut admitted)
                .await
                .map_err(|_| "third podium step")?;
            assert!(matches!(
                third,
                PodiumTurn::Finish(Dispatch::Reply(CommandStatus::Rejected, _))
            ));
            assert!(walk.waiter.is_none());
            assert_eq!(walk.busy_deadline, None);
            assert!(
                !authority.root.has_holder_waiter(),
                "a non-Busy podium outcome must leave the holder queue"
            );
            assert_eq!(authority.steps.get(), 3);
            Ok::<(), String>(())
        })
        .await
    })
}

// Slice B (#3760) B.4: a House STEP parked on a busy holder retries on each Turn and wakes
// Expired once its wait reaches `deadline - PARK_RESERVE`. House input carries
// `WriteState::Absent`, so the command is answered Rejected and the connection stays up.
#[derive(Default)]
struct ParkedStepAuthority {
    steps: Cell<u32>,
}

impl FreshAdmissionAuthority for ParkedStepAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        self.steps.set(self.steps.get() + 1);
        crate::gameplay_transport::park_command(crate::gameplay_transport::HolderBusy::for_test());
        (StepOutcome::rejected(), None)
    }
}

#[test]
fn expired_house_step_without_write_is_refused_in_sequence() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
        };
        use tokio::io::AsyncWriteExt;

        tokio::time::pause();
        let (admitted, _) = command_fixture(&[])?;
        let authority = ParkedStepAuthority::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let serving = async {
            let end = serve(
                &mut server,
                admitted,
                &authority,
                &authority,
                &mut None,
                Join {
                    policy: IDLE_LIVENESS,
                    integrity: &mut integrity::Integrity::default(),
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                },
            )
            .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                        StepDirection::East,
                    ),
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            let sent = tokio::time::Instant::now();
            write_frame(&mut client, &frame)
                .await
                .map_err(|e| e.to_string())?;
            let reply = loop {
                let frame = read_frame(&mut client)
                    .await
                    .map_err(|e| format!("House closed before answering the expired STEP: {e}"))?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply =
                        decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                    break (reply.command_id, reply.status);
                }
            };
            let waited = tokio::time::Instant::now() - sent;
            client.shutdown().await.map_err(|e| e.to_string())?;
            while read_frame(&mut client).await.is_ok() {}
            Ok::<_, String>((reply, waited))
        };
        let (end, driven) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        let (reply, waited) = driven?;
        assert_eq!(reply, (1, CommandStatus::Rejected));
        assert!(
            authority.steps.get() >= 2,
            "a Turn wake before expiry must retry the parked STEP"
        );
        assert!(waited >= crate::gameplay_transport::COMMAND_HOLDER_WINDOW - PARK_RESERVE);
        assert!(waited < crate::gameplay_transport::COMMAND_HOLDER_WINDOW);
        let Err(end) = end else {
            return Err("expected the client to end the House stream".into());
        };
        let ConnectionEnd::AdmittedThenDisconnected(_) = *end else {
            return Err("House snapshot was never published".into());
        };
        Ok(())
    })
}

// #3760 r1 item 4 (T4): a House ITEM_MOVE_INTENT parked on a busy holder (its input guard
// meets the busy holder on every Turn) issued no write, so once it expires it is answered
// Rejected in sequence and the House connection stays up.
// RED (by trace) on 161607925: the expired original took the buffered-original replay branch
// in `house_transfer.rs:453` (no `!limited` guard) with no input permit and returned
// `ServeEnd::Disconnected` instead of the sequenced refusal.
#[derive(Default)]
struct ParkedItemMoveAuthority {
    guards: Cell<u32>,
}

impl FreshAdmissionAuthority for ParkedItemMoveAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    // Capability 4 publishes domain 9 in the House snapshot, so the inventory is observed.
    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        use crate::gameplay_transport::item_view::{InventoryItems, ItemKey, ViewItem};
        let definition = std::num::NonZeroU32::new(1)?;
        Some(InventoryItems {
            main_backpack: Some(ViewItem {
                key: ItemKey::Instance([1; 16]),
                appearance_id: 0,
                item_definition_ref: definition,
                count: definition,
                sub_type: 0,
            }),
            entries: Vec::new(),
            equipment: Vec::new(),
        })
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.guards.set(self.guards.get() + 1);
        Err(crate::durability::DurabilityError::HolderBusy(
            crate::gameplay_transport::HolderBusy::for_test(),
        ))
    }
}

#[test]
fn expired_house_item_move_without_write_is_refused_in_sequence() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
        };
        use tokio::io::AsyncWriteExt;

        tokio::time::pause();
        // Capability 4 (item-view-move) selects ITEM_MOVE_INTENT.
        let (admitted, _) = command_fixture(&[4])?;
        let authority = ParkedItemMoveAuthority::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let serving = async {
            let end = serve(
                &mut server,
                admitted,
                &authority,
                &authority,
                &mut None,
                Join {
                    policy: IDLE_LIVENESS,
                    integrity: &mut integrity::Integrity::default(),
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                },
            )
            .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            // The guard parks before the payload is decoded; the expired original is never
            // dispatched, so no intent body is needed.
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                    payload: &[],
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            let sent = tokio::time::Instant::now();
            write_frame(&mut client, &frame)
                .await
                .map_err(|e| e.to_string())?;
            let reply = loop {
                let frame = read_frame(&mut client).await.map_err(|e| {
                    format!("House closed before answering the expired ITEM_MOVE: {e}")
                })?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply =
                        decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                    break (reply.command_id, reply.status);
                }
            };
            let waited = tokio::time::Instant::now() - sent;
            client.shutdown().await.map_err(|e| e.to_string())?;
            while read_frame(&mut client).await.is_ok() {}
            Ok::<_, String>((reply, waited))
        };
        let (end, driven) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        let (reply, waited) = driven?;
        assert_eq!(reply, (1, CommandStatus::Rejected));
        assert!(
            authority.guards.get() >= 2,
            "a Turn wake before expiry must retry the parked ITEM_MOVE"
        );
        assert!(waited >= crate::gameplay_transport::COMMAND_HOLDER_WINDOW - PARK_RESERVE);
        assert!(waited < crate::gameplay_transport::COMMAND_HOLDER_WINDOW);
        let Err(end) = end else {
            return Err("expected the client to end the House stream".into());
        };
        let ConnectionEnd::AdmittedThenDisconnected(_) = *end else {
            return Err("House snapshot was never published".into());
        };
        Ok(())
    })
}

// #3760 r1 item 3d (T2): a podium STEP takes the input lane before its limit, then waits on
// a lock past it. It runs under the podium issuance cutoff, so the House step read it tries
// after the limit is refused without a holder, and the walk ends refused with one STEP.
// RED (by trace) on 161607925: `house_transfer.rs:888-938` set no limit on the first attempt
// (`limit = self.busy_deadline.map(..)` was `None`) and ran `services.step` with no issuance
// cutoff, so `issue_cutoff()` in the STEP was `None` and its late read reached the holder
// queue; the Busy return then started a fresh deadline and the second advance issued a
// second STEP.
struct CutoffPodiumAuthority {
    root: crate::durability::DurabilityRoot,
    steps: Cell<u32>,
    cutoff: Cell<Option<tokio::time::Instant>>,
    late_read_refused: Cell<Option<bool>>,
}

impl FreshAdmissionAuthority for CutoffPodiumAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        self.steps.set(self.steps.get() + 1);
        self.cutoff.set(crate::durability::issue_cutoff());
        // The STEP holds the lane and waits on a lock until its podium limit has passed.
        tokio::time::advance(crate::durability::ROOT_RECOVERY_WINDOW).await;
        let late_read = self.root.checkout_ready().checkout_outcome();
        self.late_read_refused.set(Some(matches!(
            late_read,
            crate::durability::CheckoutOutcome::Busy(_)
        )));
        crate::gameplay_transport::park_command(crate::gameplay_transport::HolderBusy::for_test());
        (StepOutcome::rejected(), None)
    }
}

#[test]
fn podium_step_past_its_limit_issues_no_house_step_read() -> Result<(), String> {
    run_command_test(|| async {
        use crate::durability::DurabilityRoot;

        tokio::time::pause();
        let (mut admitted, actor) = command_fixture(&[])?;
        let authority = CutoffPodiumAuthority {
            root: DurabilityRoot::connect_test_runtime(
                "postgresql://unused@localhost/unused?host=%2Fproc%2Foteryn-podium-cutoff",
            )
            .map_err(|e| format!("{e:?}"))?,
            steps: Cell::new(0),
            cutoff: Cell::new(None),
            late_read_refused: Cell::new(None),
        };
        let (mut services, _) = house_hireling::State::prepare(&authority, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        DurabilityRoot::with_holder_owner(async {
            let mut sink = tokio::io::sink();
            let mut walk = PodiumWalk {
                command_id: 1,
                item: [7; 16],
                steps: std::collections::VecDeque::from([StepDirection::East, StepDirection::East]),
                waiter: None,
                busy_deadline: None,
            };
            let started = tokio::time::Instant::now();
            let first = walk
                .advance(&mut sink, &authority, &mut services, &mut admitted)
                .await
                .map_err(|_| "first podium step")?;
            let deadline = walk
                .busy_deadline
                .ok_or("the first podium attempt set no deadline")?;
            assert_eq!(deadline, started + crate::durability::ROOT_RECOVERY_WINDOW);
            assert_eq!(
                authority.cutoff.get(),
                Some(deadline - PARK_RESERVE),
                "the podium STEP must run under its issuance cutoff"
            );
            assert_eq!(
                authority.late_read_refused.get(),
                Some(true),
                "a House step read after the podium limit must be refused without a holder"
            );
            assert!(
                matches!(first, PodiumTurn::Park { deadline: parked, .. } if parked == deadline)
            );

            // The limit has passed: the walk is refused and issues no further STEP.
            let second = walk
                .advance(&mut sink, &authority, &mut services, &mut admitted)
                .await
                .map_err(|_| "second podium step")?;
            assert!(matches!(
                second,
                PodiumTurn::Finish(Dispatch::Reply(CommandStatus::Rejected, _))
            ));
            assert_eq!(authority.steps.get(), 1);
            Ok::<(), String>(())
        })
        .await
    })
}

// #3760 r1 item 3 (T3): a House STEP that meets its actor's held pacing clock is buffered
// until `due` and runs when it wakes, although its session read yields once on that run.
// RED (by trace) on 161607925: `house_transfer.rs` buffered the STEP with
// `queue.buffer(frame, due, received_at, true)`, so its execution deadline was `due` itself;
// at the wake `within_operation(due, services.step(..))` elapsed on the first yield and the
// House connection ended `Disconnected` without running or answering the STEP.
const PACED_HOUSE_STEP_WAIT: Duration = Duration::from_millis(400);

#[derive(Default)]
struct PacedHouseStepAuthority {
    pacing: crate::gameplay_transport::connection::serve::step_pacing_fake::StepPacingFake,
    begins: Cell<u32>,
    steps: Cell<u32>,
    stepped_at: Cell<Option<tokio::time::Instant>>,
}

impl FreshAdmissionAuthority for PacedHouseStepAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    // The client step wins over the chase through a session read that yields once.
    async fn yield_chase_to_client(&self, _: ExactActorRef, _: GameSessionId) {
        tokio::task::yield_now().await;
    }

    async fn begin_actor_step(
        &self,
        actor: ExactActorRef,
        holder: &std::sync::Arc<()>,
    ) -> Option<tokio::time::Instant> {
        self.begins.set(self.begins.get() + 1);
        if self.begins.get() == 1 {
            // Another connection's step of this actor has just ended and holds its clock.
            self.pacing
                .hold_until(actor, tokio::time::Instant::now() + PACED_HOUSE_STEP_WAIT);
        }
        self.pacing.begin_actor_step(actor, holder)
    }

    async fn record_actor_step_deadline(
        &self,
        actor: ExactActorRef,
        holder: &std::sync::Arc<()>,
        due: Option<tokio::time::Instant>,
    ) {
        self.pacing.record_actor_step_deadline(actor, holder, due);
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        self.steps.set(self.steps.get() + 1);
        self.stepped_at.set(Some(tokio::time::Instant::now()));
        (StepOutcome::rejected(), None)
    }
}

#[test]
fn buffered_house_step_runs_when_due_although_its_session_read_yields() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
        };
        use tokio::io::AsyncWriteExt;

        tokio::time::pause();
        let (admitted, _) = command_fixture(&[])?;
        let authority = PacedHouseStepAuthority::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let serving = async {
            let end = serve(
                &mut server,
                admitted,
                &authority,
                &authority,
                &mut None,
                Join {
                    policy: IDLE_LIVENESS,
                    integrity: &mut integrity::Integrity::default(),
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                },
            )
            .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                        StepDirection::East,
                    ),
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            let sent = tokio::time::Instant::now();
            write_frame(&mut client, &frame)
                .await
                .map_err(|e| e.to_string())?;
            let answered = loop {
                let frame = read_frame(&mut client)
                    .await
                    .map_err(|e| format!("House closed before answering the buffered STEP: {e}"))?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply =
                        decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                    break reply.command_id;
                }
            };
            client.shutdown().await.map_err(|e| e.to_string())?;
            while read_frame(&mut client).await.is_ok() {}
            Ok::<_, String>((answered, sent))
        };
        let (end, driven) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        let (answered, sent) = driven?;
        assert_eq!(answered, 1);
        assert_eq!(
            authority.steps.get(),
            1,
            "the buffered STEP must run once when due"
        );
        assert_eq!(authority.begins.get(), 2);
        assert_eq!(
            authority.stepped_at.get(),
            Some(sent + PACED_HOUSE_STEP_WAIT),
            "the buffered STEP runs at its pacing due time"
        );
        let Err(end) = end else {
            return Err("expected the client to end the House stream".into());
        };
        let ConnectionEnd::AdmittedThenDisconnected(_) = *end else {
            return Err("House snapshot was never published".into());
        };
        Ok(())
    })
}
