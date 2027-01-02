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
                            Join { policy: IDLE_LIVENESS, integrity: &mut integrity, require_session_binding: false, deadline: None, repaired_io: None, liveness: &mut Liveness::new(IDLE_LIVENESS) },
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MoveExit {
    #[default]
    Moved,
    InputTimeout,
    GuardTimeout,
    GuardBusy,
    ProbeBusy,
    WriterBusy,
    EquipmentProbeBusy,
    LoopProbeBusy,
    ProbeFailed,
    WriterUnknown,
}

#[derive(Default)]
struct CommandAuthority {
    reserved: bool,
    container_busy: bool,
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
    move_exit: MoveExit,
    busy_seen: Cell<bool>,
    framed: bool,
    move_seen: Cell<Option<crate::gameplay_transport::item_move::LoopMove>>,
}

impl CommandAuthority {
    fn first_busy(&self, exit: MoveExit) -> bool {
        self.move_exit == exit && !self.busy_seen.replace(true)
    }
}

impl FreshAdmissionAuthority for CommandAuthority {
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
        self.framed.then_some(&self.commands)
    }

    async fn enter_input(&self, _: GameSessionId) -> Option<InputPermit<'_>> {
        if self.move_exit == MoveExit::InputTimeout {
            std::future::pending().await
        } else {
            Some(InputPermit::ungated())
        }
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;
        match self.move_exit {
            MoveExit::GuardTimeout => std::future::pending().await,
            MoveExit::GuardBusy if self.first_busy(MoveExit::GuardBusy) => {
                Err(DurabilityError::RootNotReady)
            }
            _ => Ok(()),
        }
    }

    async fn committed_house_loop_move(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        _: &[u8],
    ) -> Result<
        Option<crate::gameplay_transport::item_move::LoopMoveReplay>,
        crate::durability::DurabilityError,
    > {
        use crate::durability::DurabilityError;
        match self.move_exit {
            MoveExit::ProbeBusy if self.first_busy(MoveExit::ProbeBusy) => {
                Err(DurabilityError::RootNotReady)
            }
            MoveExit::ProbeFailed => Err(DurabilityError::Unavailable),
            _ => Ok(None),
        }
    }

    async fn probe_equipment_move_receipt(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> Result<
        crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
        crate::gameplay_transport::HolderBusy,
    > {
        if self.first_busy(MoveExit::EquipmentProbeBusy) {
            return Err(crate::gameplay_transport::HolderBusy::for_test());
        }
        Ok(crate::gameplay_transport::ReceiptOutcome::not_issued())
    }

    async fn probe_loop_move_receipt(
        &self,
        _: ExactActorRef,
        _: UseCommand,
    ) -> Result<
        crate::gameplay_transport::ReceiptOutcome<
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
        >,
        crate::gameplay_transport::HolderBusy,
    > {
        if self.first_busy(MoveExit::LoopProbeBusy) {
            return Err(crate::gameplay_transport::HolderBusy::for_test());
        }
        Ok(crate::gameplay_transport::ReceiptOutcome::not_issued())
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

    async fn mana_shield_remaining(&self, _: AdmittedSession) -> Option<(u32, u32)> {
        Some((37, 80))
    }

    fn set_raid_subscription(&self, _: AdmittedSession, subscribed: bool) -> Option<bool> {
        Some(subscribed)
    }

    fn acknowledge_delivered_raid_notice(
        &self,
        _: AdmittedSession,
        revision: Option<u64>,
    ) -> Option<bool> {
        Some(revision == Some(7))
    }

    async fn server_info_query(&self, _: AdmittedSession, payload: &[u8]) -> Option<Vec<u8>> {
        use oteryn_protocol_oteryn::server_info::{Query, Reply};
        assert_eq!(Query::decode(payload), Some(Query::Quests));
        Reply::Quests(vec![(1, "A House quest".into())]).encode()
    }

    async fn mount(
        &self,
        _: ExactActorRef,
        _: UseCommand,
        riding: bool,
    ) -> Result<(), oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
        assert!(riding);
        Ok(())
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

    async fn condition_status_query(&self, _: AdmittedSession, _: u64) -> Option<Vec<u8>> {
        Some(vec![1])
    }

    async fn rest_status_query(&self, _: AdmittedSession, _: u64) -> Option<Vec<u8>> {
        Some(vec![2])
    }

    async fn battle_instinct_status_query(&self, _: AdmittedSession, _: u64) -> Option<Vec<u8>> {
        Some(vec![3])
    }

    async fn observe_container(
        &self,
        _: ExactActorRef,
        _: Option<CurrentCharacterItemFence>,
        _: ItemKey,
    ) -> Option<ContainerObservation> {
        if self.container_busy {
            return None;
        }
        if self.reserved {
            return Some(ContainerObservation::TooFar);
        }
        Some(ContainerObservation::Container {
            carried: false,
            parent: None,
            capacity: 13,
            entries: (10..23)
                .map(|tag| ViewItem {
                    key: ItemKey::Instance([tag; 16]),
                    appearance_id: 0,
                    item_definition_ref: std::num::NonZeroU32::MIN,
                    count: std::num::NonZeroU32::MIN,
                    sub_type: 0,
                })
                .collect(),
        })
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
        use crate::gameplay_transport::item_move::LoopMoveResult;
        match self.move_exit {
            MoveExit::WriterBusy if self.first_busy(MoveExit::WriterBusy) => {
                LoopMoveResult::HolderBusy(crate::gameplay_transport::HolderBusy::for_test())
            }
            MoveExit::WriterUnknown => {
                // Projection can meet a busy holder after the writer issued.
                crate::gameplay_transport::park_command(
                    crate::gameplay_transport::HolderBusy::for_test(),
                );
                LoopMoveResult::Unknown
            }
            _ => LoopMoveResult::Committed,
        }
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
            ..CommandAuthority::default()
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
                Ok(Dispatch::Reply(CommandStatus::Accepted, reply)) if reply == expected));
        }
        Ok(())
    })
}

#[test]
fn house_raid_subscribe_and_ack_reach_the_raid_owner() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::raid_schedule::{
            COMMAND_TYPE_RAID_NOTICE_ACK, COMMAND_TYPE_RAID_SUBSCRIBE,
        };
        // Capability 149 with the capability 92 server-message stream, no hireling service.
        let (mut admitted, actor) = command_fixture(&[92, 149])?;
        let owner = CommandAuthority {
            reserved: false,
            move_seen: Cell::new(None),
            ..CommandAuthority::default()
        };
        let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        let revision = 7_u64.to_be_bytes();
        for (command_type, payload, expected) in [
            (COMMAND_TYPE_RAID_SUBSCRIBE, &[0_u8][..], vec![0]),
            (COMMAND_TYPE_RAID_NOTICE_ACK, &revision[..], vec![1]),
        ] {
            let command = oteryn_protocol_oteryn::ClientCommandView {
                command_type,
                command_id: 1,
                payload,
            };
            assert!(matches!(state.route(&owner, &mut admitted, command).await,
                Ok(Dispatch::Reply(CommandStatus::Accepted, reply)) if reply == expected));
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
            ..CommandAuthority::default()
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
                Ok(Dispatch::Reply(CommandStatus::Accepted, reply)) if reply == expected));
            let invalid = oteryn_protocol_oteryn::ClientCommandView {
                payload: &[0],
                ..command
            };
            assert!(matches!(state.route(&owner, &mut admitted, invalid).await,
                Ok(Dispatch::Reply(CommandStatus::Rejected, reply)) if reply.is_empty()));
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
                ..CommandAuthority::default()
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
                .map_err(|_| "route move")?;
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
            ..CommandAuthority::default()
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
            Dispatch::ItemMove(ItemMoveOutcome::Rejected, _, _)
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
                ..CommandAuthority::default()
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
                    liveness: &mut Liveness::new(IDLE_LIVENESS),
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

struct AppearanceAuthority;

impl FreshAdmissionAuthority for AppearanceAuthority {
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
        DelayedNameAuthority {
            snapshot_observed: Cell::new(false),
        }
        .observe_projected_entities(actor, selected)
        .await
    }

    async fn appearance_observation(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        entities: Vec<oteryn_protocol_oteryn::appearance::EntityRef>,
    ) -> Option<crate::gameplay_transport::appearance_change::observation::Observation> {
        use crate::gameplay_transport::appearance_change::observation::Observation;
        use oteryn_protocol_oteryn::appearance::{Binding, Catalogue, Context, Look, OutfitOption};
        let context = Context {
            content_generation: [1; 32],
            cosmetics_digest: [7; 32],
        };
        Some(Observation {
            content_revision: "house-r1".into(),
            catalogue: Catalogue {
                context,
                root_revision: 1,
                selected: None,
                palette: vec![[0; 3]; 133],
                outfits: vec![OutfitOption {
                    key: "oteryn:outfit.citizen".into(),
                    look_type: 128,
                    permitted_addons: 0,
                }],
                mounts: Vec::new(),
            },
            bindings: entities
                .into_iter()
                .map(|entity| Binding {
                    context,
                    appearance_ref: 1,
                    entity,
                    root_revision: 1,
                    condition_revision: 1,
                    owner_time_us: 1,
                    look: Look::Outfit {
                        look_type: 128,
                        colours: [0; 4],
                        addons: 0,
                    },
                    selection_revision: None,
                    forge_stacks: None,
                })
                .collect(),
            skipped: Vec::new(),
        })
    }
}

#[test]
fn house_join_carries_the_content_revision_only_with_804() -> Result<(), String> {
    use oteryn_protocol_oteryn::appearance::content_revision::{
        CAPABILITY_APPEARANCE_CONTENT_REVISION_V1, ContentRevision,
        STATE_DOMAIN_APPEARANCE_CONTENT_REVISION,
    };
    use oteryn_protocol_oteryn::appearance::{
        CAPABILITY_APPEARANCE_V1, STATE_DOMAIN_APPEARANCE, Snapshot,
    };
    run_command_test(|| async {
        for with_revision in [false, true] {
            let mut ids = vec![CAPABILITY_WORLD_SPATIAL_ENTITIES, CAPABILITY_APPEARANCE_V1];
            if with_revision {
                ids.push(CAPABILITY_APPEARANCE_CONTENT_REVISION_V1);
            }
            let (mut admitted, actor) = command_fixture(&ids)?;
            let (state, _) =
                house_hireling::State::prepare(&AppearanceAuthority, actor, &mut admitted)
                    .await
                    .map_err(|_| "prepare")?;
            let mut domains = Vec::new();
            state.appearance_domain(&mut domains);
            assert_eq!(domains.len(), 1 + usize::from(with_revision));
            assert_eq!(domains[0].domain_id, STATE_DOMAIN_APPEARANCE);
            if with_revision {
                let catalogue = Snapshot::decode(domains[0].payload)
                    .map_err(|e| format!("{e:?}"))?
                    .catalogue;
                assert_eq!(
                    domains[1].domain_id,
                    STATE_DOMAIN_APPEARANCE_CONTENT_REVISION
                );
                assert_eq!(
                    ContentRevision::decode(domains[1].payload).map_err(|e| format!("{e:?}"))?,
                    ContentRevision {
                        context: catalogue.context,
                        content_revision: "house-r1".into(),
                    }
                );
            }
        }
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
                        liveness: &mut Liveness::new(IDLE_LIVENESS),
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
                        .pending_use_receipt(lost.game_session_id, lost.item_fence)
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

#[test]
fn house_receipt_replay_precedes_due_staff_refresh() -> Result<(), String> {
    house_receipt_replay(IDLE_LIVENESS)
}

#[test]
fn house_ready_receipt_wins_liveness_timer_tie() -> Result<(), String> {
    house_receipt_replay(LivenessPolicy {
        interval: VISIBILITY_REFRESH,
        ..IDLE_LIVENESS
    })
}

fn house_receipt_replay(policy: LivenessPolicy) -> Result<(), String> {
    struct LostControl;
    impl FreshAdmissionAuthority for LostControl {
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
            false
        }

        async fn replay_or_fence(
            &self,
            _: AdmittedSession,
            command: oteryn_protocol_oteryn::ClientCommandView<'_>,
        ) -> Result<
            Option<crate::durability::command_replay::CommandReceipt>,
            crate::durability::DurabilityError,
        > {
            assert_eq!(command.payload, b"retained wire bytes");
            Ok(Some(
                crate::durability::command_replay::CommandReceipt::Committed,
            ))
        }
    }

    run_command_test(move || async move {
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
            house_rotation as wire,
        };

        tokio::time::pause();
        let (admitted, _) = command_fixture(&[wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1])?;
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let serving = async {
            let end = serve(
                &mut server,
                admitted,
                &LostControl,
                &LostControl,
                &mut None,
                Join {
                    policy,
                    integrity: &mut integrity::Integrity::default(),
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                    liveness: &mut Liveness::new(policy),
                },
            )
            .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                if decode_wire_envelope(&frame)
                    .map_err(|e| format!("{e:?}"))?
                    .message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            tokio::time::sleep(VISIBILITY_REFRESH).await;
            let frame = encode_client_command(
                1,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: wire::COMMAND,
                    payload: b"retained wire bytes",
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            write_frame(&mut client, &frame)
                .await
                .map_err(|e| e.to_string())?;
            loop {
                let frame = read_frame(&mut client)
                    .await
                    .map_err(|_| "House closed before replay")?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply =
                        decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                    assert_eq!(reply.command_id, 1);
                    assert_eq!(reply.status, crate::foundation::CommandStatus::Accepted);
                    assert_eq!(
                        wire::Reply::decode(reply.payload),
                        Some(wire::Reply::Applied(wire::UseDisposition::Committed))
                    );
                    drop(client);
                    return Ok(());
                }
            }
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(3), async {
            let (reply, end) = tokio::join!(biased; driving, serving);
            (end, reply)
        })
        .await
        .map_err(|e| e.to_string())?;
        result
    })
}

#[test]
fn house_stale_receipt_cancels_due_podium_walk_without_closing_stream() -> Result<(), String> {
    house_receipt_preempts_podium_walk(false)
}

#[test]
fn house_failed_rotation_read_cancels_podium_walk_and_sequences_refusal() -> Result<(), String> {
    house_receipt_preempts_podium_walk(true)
}

fn house_receipt_preempts_podium_walk(read_failed: bool) -> Result<(), String> {
    use crate::durability::{DurabilityError, command_replay::CommandReceipt};
    use crate::gameplay_transport::session_ingress::SessionCommands;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, ClientCommandView, decode_command_result, encode_client_command,
        house_podium as podium_wire, house_rotation as rotation_wire,
    };
    use std::{
        io,
        pin::Pin,
        task::{Context, Poll},
    };
    use tokio::io::{AsyncRead, DuplexStream, ReadBuf, ReadHalf};

    #[derive(Default)]
    struct Authority {
        commands: SessionCommands,
        approach_at: Cell<Option<Instant>>,
        unexpected_rotation: Cell<Option<u64>>,
        read_failed: bool,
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

        fn session_commands(&self) -> Option<&SessionCommands> {
            Some(&self.commands)
        }

        async fn house_podium_approach(&self, _: AdmittedSession, _: [u8; 16]) -> Approach {
            assert!(self.approach_at.replace(Some(Instant::now())).is_none());
            Approach::Walk(vec![StepDirection::North])
        }

        async fn replay_or_fence(
            &self,
            _: AdmittedSession,
            command: ClientCommandView<'_>,
        ) -> Result<Option<CommandReceipt>, DurabilityError> {
            assert_eq!(command.command_type, rotation_wire::COMMAND);
            match command.command_id {
                2 if self.read_failed => Err(DurabilityError::Unavailable),
                2 => Ok(Some(CommandReceipt::Stale)),
                3 => Ok(Some(CommandReceipt::Committed)),
                id => {
                    self.unexpected_rotation.set(Some(id));
                    Err(DurabilityError::InvalidStoredState)
                }
            }
        }
    }

    struct ReadAtLookahead<'a> {
        inner: ReadHalf<DuplexStream>,
        approach_at: &'a Cell<Option<Instant>>,
        skipped_due_read: bool,
    }

    impl AsyncRead for ReadAtLookahead<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            if let Some(approach_at) = self.approach_at.get()
                && !self.skipped_due_read
            {
                // Let the due walk wake the queue, then expose the already
                // written rotation between its read and its receipt lookahead.
                self.skipped_due_read = Instant::now() > approach_at;
                return Poll::Pending;
            }
            Pin::new(&mut self.inner).poll_read(cx, buf)
        }
    }

    run_command_test(move || async move {
        tokio::time::pause();
        let (admitted, _) = command_fixture(&[
            podium_wire::CAPABILITY_HOUSE_PODIUM_V1,
            rotation_wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
        ])?;
        let authority = Authority {
            read_failed,
            ..Authority::default()
        };
        authority.commands.admit(admitted.game_session_id);
        let (server, mut client) = tokio::io::duplex(1 << 16);
        let (reader, writer) = tokio::io::split(server);
        let mut server = tokio::io::join(
            ReadAtLookahead {
                inner: reader,
                approach_at: &authority.approach_at,
                skipped_due_read: false,
            },
            writer,
        );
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
                    liveness: &mut Liveness::new(IDLE_LIVENESS),
                },
            )
            .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                if decode_wire_envelope(&frame)
                    .map_err(|e| format!("{e:?}"))?
                    .message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            // Give the immediate walk deadline a fractional timer tick so its
            // first sleep poll registers a wakeup before it becomes ready.
            tokio::time::advance(Duration::from_micros(500)).await;
            let rotation = rotation_wire::Request::Rotate(rotation_wire::Target::Base(
                oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                    placement: [&[1; 32][..], &1_u64.to_be_bytes()].concat(),
                    expected_revision: 0,
                },
            ))
            .encode()
            .ok_or("base rotation request")?;
            let command = |command_id, command_type, payload| {
                encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id,
                        command_type,
                        payload,
                    },
                )
                .map_err(|e| format!("{e:?}"))
            };
            for (id, kind, payload) in [
                (1, podium_wire::COMMAND_QUERY, &[7; 16][..]),
                (2, rotation_wire::COMMAND, rotation.as_slice()),
            ] {
                write_frame(&mut client, &command(id, kind, payload)?)
                    .await
                    .map_err(|e| e.to_string())?;
            }
            for expected in [1, 2, 3] {
                let frame = read_frame(&mut client).await.map_err(|e| {
                    format!(
                        "House closed before command {expected} received a sequenced reply: {e}"
                    )
                })?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                assert_eq!(envelope.message_type(), MessageType::CommandResult);
                let reply =
                    decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                assert_eq!(reply.command_id, expected);
                match expected {
                    1 => assert_eq!(reply.status, CommandStatus::Rejected),
                    2 => {
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        assert_eq!(
                            rotation_wire::Reply::decode(reply.payload),
                            Some(rotation_wire::Reply::Applied(if read_failed {
                                rotation_wire::UseDisposition::Rejected
                            } else {
                                rotation_wire::UseDisposition::StaleState
                            }))
                        );
                        write_frame(&mut client, &command(3, rotation_wire::COMMAND, &rotation)?)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    _ => {
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        assert_eq!(
                            rotation_wire::Reply::decode(reply.payload),
                            Some(rotation_wire::Reply::Applied(
                                rotation_wire::UseDisposition::Committed
                            ))
                        );
                    }
                }
            }
            drop(client);
            Ok::<(), String>(())
        };
        let (result, end) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(biased; driving, serving)
        })
        .await
        .map_err(|e| e.to_string())?;
        if let Some(id) = authority.unexpected_rotation.get() {
            return Err(format!("unexpected rotation command {id}"));
        }
        result?;
        let Err(end) = end else {
            return Err("the fixture must disconnect after the client closes".into());
        };
        let ConnectionEnd::AdmittedThenDisconnected(lost) = *end else {
            return Err("the fixture must preserve the session".into());
        };
        assert_eq!(lost.continuity.next_command_id, 4);
        assert!(authority.commands.resumable(&lost));
        Ok(())
    })
}

#[test]
fn negotiated_house_move_only_sequences_proven_outcomes() -> Result<(), String> {
    run_command_test(|| async {
        use crate::foundation::{CommandId, CommandRef};
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
            item_view::{
                CAPABILITY_ITEM_VIEW_MOVE_V1, COMMAND_TYPE_ITEM_MOVE_INTENT,
                decode_item_move_result,
            },
            refusal_detail::{
                CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1, CAPABILITY_REFUSAL_DETAIL_V1,
                split_refusal_detail,
            },
            world_object::CAPABILITY_ITEM_USE_V1,
            world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        };
        use tokio::io::AsyncWriteExt;

        tokio::time::pause();
        for (exit, expected) in [
            (MoveExit::ProbeFailed, None),
            (MoveExit::WriterUnknown, None),
            (MoveExit::InputTimeout, Some(ItemMoveOutcome::Rejected)),
            (MoveExit::GuardTimeout, Some(ItemMoveOutcome::Rejected)),
            (MoveExit::GuardBusy, Some(ItemMoveOutcome::Moved)),
            (MoveExit::ProbeBusy, Some(ItemMoveOutcome::Moved)),
            (MoveExit::WriterBusy, Some(ItemMoveOutcome::Moved)),
            (MoveExit::EquipmentProbeBusy, Some(ItemMoveOutcome::Moved)),
            (MoveExit::LoopProbeBusy, Some(ItemMoveOutcome::Moved)),
            (MoveExit::Moved, Some(ItemMoveOutcome::Moved)),
        ] {
            let busy = matches!(
                exit,
                MoveExit::GuardBusy
                    | MoveExit::ProbeBusy
                    | MoveExit::WriterBusy
                    | MoveExit::EquipmentProbeBusy
                    | MoveExit::LoopProbeBusy
            );
            // Item use activates the House item view. Spatial entities is
            // the item-view capability's required prerequisite.
            let negotiated = [
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_ITEM_USE_V1,
                CAPABILITY_REFUSAL_DETAIL_V1,
                CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
            ];
            let legacy = &negotiated[..negotiated.len() - 1];
            let timed_out = matches!(exit, MoveExit::InputTimeout | MoveExit::GuardTimeout);
            let selections: &[&[u32]] = if busy || timed_out {
                &[&negotiated, legacy]
            } else {
                &[&negotiated]
            };
            for selected in selections {
                let expected = if timed_out && *selected == legacy {
                    None
                } else {
                    expected
                };
                let (admitted, _) = command_fixture(selected)?;
                let authority = CommandAuthority {
                    move_exit: exit,
                    framed: true,
                    ..CommandAuthority::default()
                };
                let reference = CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(1).map_err(|err| format!("{err:?}"))?,
                );
                let (mut server, mut client) = tokio::io::duplex(1 << 16);
                let serving = async {
                    let result = serve(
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
                            liveness: &mut Liveness::new(IDLE_LIVENESS),
                        },
                    )
                    .await;
                    drop(server);
                    result
                };
                let driving = async move {
                    loop {
                        let frame = read_frame(&mut client)
                            .await
                            .map_err(|err| err.to_string())?;
                        let envelope =
                            decode_wire_envelope(&frame).map_err(|err| format!("{err:?}"))?;
                        if envelope.message_type() == MessageType::SnapshotCommit {
                            break;
                        }
                    }
                    let frame = encode_client_command(
                        admitted.continuity.connection_generation,
                        &ClientCommandValue {
                            command_id: 1,
                            command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                            payload: &[8, 2, 18, 0],
                        },
                    )
                    .map_err(|err| format!("{err:?}"))?;
                    write_frame(&mut client, &frame)
                        .await
                        .map_err(|err| err.to_string())?;
                    let mut replies = Vec::new();
                    while let Ok(frame) = read_frame(&mut client).await {
                        let envelope =
                            decode_wire_envelope(&frame).map_err(|err| format!("{err:?}"))?;
                        if envelope.message_type() == MessageType::CommandResult {
                            let reply = decode_command_result(envelope.payload())
                                .map_err(|err| format!("{err:?}"))?;
                            assert_eq!(reply.command_id, 1);
                            let (payload, _) = split_refusal_detail(reply.payload)
                                .map_err(|err| format!("{exit:?}: {err:?}"))?;
                            replies.push(
                                decode_item_move_result(payload)
                                    .map_err(|err| format!("{exit:?}: {err:?}"))?,
                            );
                            client.shutdown().await.map_err(|err| err.to_string())?;
                        }
                    }
                    Ok::<_, String>(replies)
                };
                let (end, replies) = tokio::time::timeout(Duration::from_secs(3), async {
                    tokio::join!(serving, driving)
                })
                .await
                .map_err(|err| format!("{exit:?}: {err}"))?;
                let replies = replies?;
                let Err(end) = end else {
                    return Err(format!("{exit:?}: expected House disconnect"));
                };
                let ConnectionEnd::AdmittedThenDisconnected(lost) = *end else {
                    return Err(format!("{exit:?}: unexpected end {end:?}"));
                };
                assert_eq!(
                    replies,
                    expected.into_iter().collect::<Vec<_>>(),
                    "{exit:?}"
                );
                assert_eq!(
                    lost.continuity.next_command_id,
                    if expected.is_some() { 2 } else { 1 }
                );
                assert_eq!(
                    authority.commands.pending_reconciliation(reference),
                    expected.is_none(),
                    "{exit:?}"
                );
                assert_eq!(
                    authority.move_seen.get().is_some(),
                    expected == Some(ItemMoveOutcome::Moved) || exit == MoveExit::WriterUnknown,
                    "{exit:?}"
                );
                assert_eq!(
                    authority.busy_seen.get(),
                    busy,
                    "{exit:?}, caps {selected:?}"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn house_packed_purchase_keeps_the_owner_result_after_a_holder_park() -> Result<(), String> {
    house_packed_purchase(PackedPurchase::Committed)
}

#[test]
fn house_packed_purchase_guard_read_failure_is_a_typed_refusal() -> Result<(), String> {
    house_packed_purchase(PackedPurchase::GuardReadFailed)
}

#[test]
fn house_packed_purchase_leaves_the_issued_unknown_ordinal_pending() -> Result<(), String> {
    house_packed_purchase(PackedPurchase::IssuedUnknown)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PackedPurchase {
    Committed,
    GuardReadFailed,
    IssuedUnknown,
}

fn house_packed_purchase(outcome: PackedPurchase) -> Result<(), String> {
    use oteryn_protocol_oteryn::{
        ClientCommandValue, decode_command_result, encode_client_command,
    };
    use oteryn_protocol_oteryn::{npc_service as wire, world_spatial_entities::EntityRef};
    use tokio::io::AsyncWriteExt;

    struct PackedTrade {
        outcome: PackedPurchase,
        writes: Cell<usize>,
        ledger: crate::gameplay_transport::session_ingress::SessionCommands,
    }

    impl FreshAdmissionAuthority for PackedTrade {
        fn session_commands(
            &self,
        ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
            Some(&self.ledger)
        }

        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
            Ok(Some((1, vec![1])))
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

        async fn activity_transfer_input(
            &self,
            _: AdmittedSession,
        ) -> Result<(), crate::durability::DurabilityError> {
            if self.outcome == PackedPurchase::GuardReadFailed {
                return Err(sqlx::Error::PoolClosed.into());
            }
            Ok(())
        }

        async fn npc_trade_with_delivery(
            &self,
            _: ExactActorRef,
            _: UseCommand,
            _: wire::NpcTradeIntent,
            packed: bool,
        ) -> crate::gameplay_transport::npc_trade_command::NpcTradeStep {
            assert!(packed);
            self.writes.set(self.writes.get() + 1);
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            if self.outcome == PackedPurchase::IssuedUnknown {
                crate::gameplay_transport::npc_trade_command::NpcTradeStep::Unknown
            } else {
                crate::gameplay_transport::npc_trade_command::NpcTradeStep::Traded
            }
        }
    }

    run_command_test(move || async move {
        tokio::time::pause();
        let (admitted, _) = command_fixture(&[
            wire::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::hireling::CAPABILITY_HIRELING_V1,
            oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
        ])?;
        let owner = PackedTrade {
            outcome,
            writes: Cell::new(0),
            ledger: Default::default(),
        };
        let payload = wire::encode_npc_trade_intent_for(
            &wire::NpcTradeIntent {
                npc_actor: EntityRef {
                    identity: [1;
                        oteryn_protocol_oteryn::world_spatial_entities::ENTITY_IDENTITY_BYTES],
                    generation: 1,
                },
                catalogue_revision: 1,
                offer_index: 0,
                side: wire::NpcTradeSide::Buy,
                quantity: 1,
                expected_unit_price: 10,
            },
            true,
        )
        .map_err(|e| format!("{e:?}"))?;
        let (mut server, mut client) = tokio::io::duplex(1 << 16);
        let serving = async {
            let end = serve(
                &mut server,
                admitted,
                &owner,
                &owner,
                &mut None,
                Join {
                    policy: IDLE_LIVENESS,
                    integrity: &mut integrity::Integrity::default(),
                    require_session_binding: false,
                    deadline: None,
                    repaired_io: None,
                    liveness: &mut Liveness::new(IDLE_LIVENESS),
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
                    command_type: wire::COMMAND_TYPE_NPC_TRADE_INTENT,
                    payload: &payload,
                },
            )
            .map_err(|e| format!("{e:?}"))?;
            write_frame(&mut client, &frame)
                .await
                .map_err(|e| e.to_string())?;
            loop {
                let frame = match read_frame(&mut client).await {
                    Ok(frame) => frame,
                    Err(_) if outcome == PackedPurchase::IssuedUnknown => return Ok(()),
                    Err(error) => return Err(error.to_string()),
                };
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::CommandResult {
                    assert!(outcome != PackedPurchase::IssuedUnknown);
                    let reply =
                        decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                    let (status, disposition) = if outcome == PackedPurchase::GuardReadFailed {
                        (
                            CommandStatus::Rejected,
                            wire::NpcIntentDisposition::RateLimited,
                        )
                    } else {
                        (CommandStatus::Accepted, wire::NpcIntentDisposition::Ok)
                    };
                    assert_eq!((reply.command_id, reply.status), (1, status));
                    assert_eq!(
                        wire::decode_npc_intent_result(reply.payload),
                        Ok(disposition)
                    );
                    break;
                }
            }
            client.shutdown().await.map_err(|e| e.to_string())?;
            Ok::<_, String>(())
        };

        let (ended, reply) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(
            |_| "House must publish the packed purchase result after the owner's holder wait",
        )?;
        reply?;
        assert_eq!(
            owner.writes.get(),
            usize::from(outcome != PackedPurchase::GuardReadFailed),
            "unexpected packed purchase issuance"
        );
        if outcome == PackedPurchase::IssuedUnknown {
            assert!(
                matches!(ended, Err(end) if matches!(*end, ConnectionEnd::AdmittedThenDisconnected(_)))
            );
            let (reference, wire, _) = owner
                .ledger
                .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
                .flatten()
                .ok_or("House must retain the original receipt key")?;
            assert_eq!(reference.command_id().get(), 1);
            assert_eq!(wire, payload);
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

            // The turn was selected, but no more storage work can start at the cutoff.
            walk.busy_deadline = Some(tokio::time::Instant::now() + PARK_RESERVE);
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
            assert_eq!(authority.steps.get(), 2);
            Ok::<(), String>(())
        })
        .await
    })
}

#[test]
fn podium_walk_unavailable_approach_finishes_with_a_sequenced_refusal() -> Result<(), String> {
    run_command_test(|| async {
        let (mut admitted, actor) = command_fixture(&[])?;
        let authority = CommandAuthority::default();
        let (mut services, _) = house_hireling::State::prepare(&authority, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        let mut walk = PodiumWalk {
            command_id: 1,
            item: [7; 16],
            steps: Default::default(),
            waiter: None,
            busy_deadline: None,
        };
        assert!(matches!(
            walk.advance(
                &mut tokio::io::sink(),
                &authority,
                &mut services,
                &mut admitted
            )
            .await,
            Ok(PodiumTurn::ReadComplete(Dispatch::Reply(CommandStatus::Rejected, payload)))
                if payload.is_empty()
        ));
        Ok(())
    })
}

#[test]
fn first_podium_step_bounds_input_before_publication() -> Result<(), String> {
    struct WaitingInput;
    impl FreshAdmissionAuthority for WaitingInput {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }
        async fn enter_input(
            &self,
            _: GameSessionId,
        ) -> Option<crate::gameplay_transport::input_gate::InputPermit<'_>> {
            tokio::time::sleep(crate::durability::ROOT_RECOVERY_WINDOW * 2).await;
            Some(crate::gameplay_transport::input_gate::InputPermit::ungated())
        }
    }
    run_command_test(|| async {
        tokio::time::pause();
        let (mut admitted, actor) = command_fixture(&[])?;
        let authority = WaitingInput;
        let (mut services, _) = house_hireling::State::prepare(&authority, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        let mut walk = PodiumWalk {
            command_id: 1,
            item: [7; 16],
            steps: [StepDirection::East].into(),
            waiter: None,
            busy_deadline: None,
        };
        let started = tokio::time::Instant::now();
        let result = walk
            .advance(
                &mut tokio::io::sink(),
                &authority,
                &mut services,
                &mut admitted,
            )
            .await
            .map_err(|_| "advance")?;
        assert!(matches!(
            result,
            PodiumTurn::Finish(Dispatch::Reply(CommandStatus::Rejected, _))
        ));
        assert!(started.elapsed() <= crate::durability::ROOT_RECOVERY_WINDOW);
        Ok(())
    })
}

// Slice B (#3760) B.4: a House STEP parked on a busy holder retries on each Turn and wakes
// Expired once its wait reaches `deadline - PARK_RESERVE`. House input carries
// `WriteState::not_issued()`, so the command is answered Rejected and the connection stays up.
#[derive(Default)]
struct ParkedStepAuthority {
    steps: Cell<u32>,
    item_move: bool,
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

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        Some(crate::gameplay_transport::item_view::InventoryItems {
            main_backpack: None,
            entries: Vec::new(),
            equipment: Vec::new(),
        })
    }

    async fn house_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        if self.item_move {
            self.steps.set(self.steps.get() + 1);
            return Err(crate::durability::DurabilityError::HolderBusy(
                crate::gameplay_transport::HolderBusy::for_test(),
            ));
        }
        Ok(())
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
    expired_house_input_without_write(false)
}

#[test]
fn expired_house_item_move_refuses_without_entering_receipt_replay() -> Result<(), String> {
    expired_house_input_without_write(true)
}

fn expired_house_input_without_write(item_move: bool) -> Result<(), String> {
    run_command_test(move || async move {
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
        };
        use tokio::io::AsyncWriteExt;

        tokio::time::pause();
        let (admitted, _) = command_fixture(if item_move {
            &[
                oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
            ]
        } else {
            &[]
        })?;
        let authority = ParkedStepAuthority {
            item_move,
            ..ParkedStepAuthority::default()
        };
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
                    liveness: &mut Liveness::new(IDLE_LIVENESS),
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
            let payload = if item_move {
                use oteryn_protocol_oteryn::item_view::{
                    ItemMoveDestination, ItemMoveIntent, encode_item_move_intent,
                };
                encode_item_move_intent(&ItemMoveIntent {
                    source: std::num::NonZeroU64::MIN,
                    destination: ItemMoveDestination::MainBackpack,
                })
                .map_err(|e| format!("{e:?}"))?
            } else {
                oteryn_protocol_oteryn::world_spatial::encode_step_intent(StepDirection::East)
                    .to_vec()
            };
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: if item_move {
                        oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
                    } else {
                        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                    },
                    payload: &payload,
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

#[derive(Default)]
struct HouseWakeAuthority {
    gate: crate::gameplay_transport::input_gate::InputGate,
    entered: tokio::sync::Notify,
    first_step: tokio::sync::Notify,
    allow_park: tokio::sync::Notify,
    input_calls: Cell<u32>,
    steps: Cell<u32>,
    park: bool,
}

impl FreshAdmissionAuthority for HouseWakeAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn enter_input(&self, _: GameSessionId) -> Option<InputPermit<'_>> {
        self.input_calls.set(self.input_calls.get() + 1);
        self.entered.notify_one();
        self.gate.enter().await
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        direction: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        use crate::movement::{
            CardinalStep,
            speed::{EngineeringGroundSpeed, player_directional_step_duration},
        };
        self.steps.set(self.steps.get() + 1);
        if self.park && self.steps.get() == 1 {
            self.first_step.notify_one();
            self.allow_park.notified().await;
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            return (StepOutcome::rejected(), None);
        }
        assert_eq!(direction, StepDirection::NorthEast);
        let duration = player_directional_step_duration(
            &EngineeringGroundSpeed,
            crate::content::LogicalCell {
                x: 100,
                y: 100,
                z: 7,
            },
            110,
            CardinalStep::NorthEast,
        );
        assert_eq!(duration, Some(Duration::from_millis(1650)));
        (
            StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: Some(WorldSpatialObservation {
                    content_generation: [1; 32],
                    actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: 100 + self.steps.get() as i32,
                        y: 100,
                        floor: 7,
                    },
                }),
            },
            duration,
        )
    }
}

#[test]
fn house_diagonal_wake_rebases_the_input_deadline() -> Result<(), String> {
    house_wake_runs_through_input_gate(false)
}

#[test]
fn house_park_turn_input_timeout_sequences_rejection() -> Result<(), String> {
    house_wake_runs_through_input_gate(true)
}

fn house_wake_runs_through_input_gate(park: bool) -> Result<(), String> {
    run_command_test(move || async move {
        use oteryn_protocol_oteryn::world_spatial::{
            CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
        };
        use oteryn_protocol_oteryn::{
            ClientCommandValue, decode_command_result, encode_client_command,
        };
        use tokio::io::{AsyncRead, AsyncWriteExt};

        async fn result(
            client: &mut (impl AsyncRead + Unpin),
        ) -> Result<(u64, CommandStatus), String> {
            loop {
                let frame = read_frame(client)
                    .await
                    .map_err(|e| format!("House closed before sequencing the command: {e}"))?;
                let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply =
                        decode_command_result(envelope.payload()).map_err(|e| format!("{e:?}"))?;
                    return Ok((reply.command_id, reply.status));
                }
            }
        }

        tokio::time::pause();
        let (admitted, _) = command_fixture(&[
            CAPABILITY_PACED_MOVEMENT_V1,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ])?;
        let authority = HouseWakeAuthority {
            park,
            ..HouseWakeAuthority::default()
        };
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
                    liveness: &mut Liveness::new(IDLE_LIVENESS),
                },
            )
            .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await.map_err(|e| e.to_string())?;
                if decode_wire_envelope(&frame)
                    .map_err(|e| format!("{e:?}"))?
                    .message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            let step = |command_id| {
                encode_client_command(
                    admitted.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                        payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                            StepDirection::NorthEast,
                        ),
                    },
                )
                .map_err(|e| format!("{e:?}"))
            };
            write_frame(&mut client, &step(1)?)
                .await
                .map_err(|e| e.to_string())?;
            authority.entered.notified().await;
            if park {
                authority.first_step.notified().await;
                tokio::time::advance(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW
                        - PARK_RESERVE
                        - crate::gameplay_transport::HOLDER_RETRY_FLOOR
                        - Duration::from_millis(20),
                )
                .await;
                authority.allow_park.notify_one();
                let blocked = authority.gate.hold_test_writer().await;
                authority.entered.notified().await;
                assert_eq!(
                    authority.input_calls.get(),
                    2,
                    "the Turn must enter the input gate"
                );
                tokio::time::advance(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW + Duration::from_millis(1),
                )
                .await;
                let reply = result(&mut client).await?;
                assert_eq!(reply, (1, CommandStatus::Rejected));
                assert_eq!(authority.steps.get(), 1);
                drop(blocked);
                write_frame(&mut client, &step(2)?)
                    .await
                    .map_err(|e| e.to_string())?;
                assert_eq!(result(&mut client).await?, (2, CommandStatus::Accepted));
            } else {
                assert_eq!(result(&mut client).await?, (1, CommandStatus::Accepted));
                write_frame(&mut client, &step(2)?)
                    .await
                    .map_err(|e| e.to_string())?;
                authority.entered.notified().await;
                let blocked = authority.gate.hold_test_writer().await;
                authority.entered.notified().await;
                assert_eq!(
                    authority.input_calls.get(),
                    3,
                    "the paced wake must enter the input gate"
                );
                tokio::time::advance(Duration::from_millis(1)).await;
                drop(blocked);
                assert_eq!(result(&mut client).await?, (2, CommandStatus::Accepted));
                assert_eq!(authority.steps.get(), 2);
            }
            client.shutdown().await.map_err(|e| e.to_string())?;
            Ok::<_, String>(())
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(serving, driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        result
    })
}

#[test]
fn parked_command_exit_covers_the_shared_guard_registry() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;

    let registry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/protocol-oteryn/v1/registry/command_types");
    let selected = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &BUNDLE_WORLD_OFFERED_CAPABILITIES
            .iter()
            .map(|offer| offer.id)
            .collect::<Vec<_>>(),
    )
    .ok_or("all offered capabilities")?;
    let (mut admitted, _) = command_fixture(selected.as_slice())?;
    admitted.continuity.selected_capabilities = selected;
    let mut ids = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(registry)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let metadata: serde_json::Value = serde_json::from_reader(std::fs::File::open(path)?)?;
        ids.insert(u32::try_from(metadata["id"].as_u64().ok_or("command id")?)?);
    }
    assert_eq!(
        ids.len(),
        247,
        "review the parked exit codec for each new command ID before updating this count"
    );
    use crate::gameplay_transport::WriteState;
    use oteryn_protocol_oteryn::{
        ClientCommandView,
        cyclopedia_character::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
        hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
        house_podium::{COMMAND_PROJECTION, COMMAND_QUERY},
        item_rotate::COMMAND_TYPE_ITEM_ROTATE,
        item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
        quick_loot::{COMMAND_TYPE_QUICK_LOOT, COMMAND_TYPE_QUICK_LOOT_V2},
        weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
        world_object::COMMAND_TYPE_USE_INTENT,
    };
    for required in [
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        COMMAND_TYPE_ITEM_MOVE_INTENT,
        COMMAND_TYPE_HOTKEY_EQUIP,
        COMMAND_TYPE_HOUSE_TRANSFER,
        COMMAND_TYPE_QUICK_LOOT,
        COMMAND_TYPE_QUICK_LOOT_V2,
        oteryn_protocol_oteryn::house_sale::COMMAND,
        oteryn_protocol_oteryn::house_rotation::COMMAND,
        COMMAND_TYPE_ITEM_ROTATE,
        COMMAND_QUERY,
        COMMAND_PROJECTION,
        COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
        u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL),
    ] {
        assert!(
            ids.contains(&required),
            "parkable command {required} is missing from the registry"
        );
    }
    for id in ids {
        let command = ClientCommandView {
            command_id: 1,
            command_type: id,
            payload: &[],
        };
        let dispatch = super::super::wake_exit::resolve(
            &admitted,
            command,
            WriteState::not_issued(),
            false,
            None,
        )
        .map_err(|_| format!("guarded command {id} has no exit"))?;
        let (status, payload) = house_hireling::result(selected, &dispatch)
            .map_err(|_| format!("guarded command {id} has no wire rejection"))?;
        if matches!(
            id,
            COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT
                | COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER
                | COMMAND_TYPE_QUICK_LOOT
                | COMMAND_TYPE_QUICK_LOOT_V2
        ) {
            assert!(
                selected.command_selected(id),
                "command {id} was not negotiated"
            );
            assert!(matches!(
                dispatch,
                Dispatch::Reply(CommandStatus::Rejected, _)
            ));
            assert!(
                payload.is_empty(),
                "command {id} has a Foundation rejection"
            );
        }
        match integrity::refusal(&selected, id) {
            _ if matches!(id, COMMAND_TYPE_USE_INTENT | COMMAND_TYPE_ITEM_ROTATE) => {
                assert_eq!(
                    (status, payload),
                    (
                        CommandStatus::Rejected,
                        encode_use_result(UseDisposition::Rejected)
                            .map_err(|error| format!("{error:?}"))?
                    ),
                    "guarded command {id}"
                );
            }
            Dispatch::Reply(CommandStatus::Accepted, expected)
                if integrity::has_typed_guard_refusal(id) =>
            {
                assert_eq!(
                    (status, payload),
                    (CommandStatus::Accepted, expected),
                    "guarded command {id}"
                );
            }
            _ => assert_eq!(status, CommandStatus::Rejected, "guarded command {id}"),
        }
        if matches!(
            id,
            COMMAND_TYPE_ITEM_MOVE_INTENT | COMMAND_TYPE_HOTKEY_EQUIP
        ) {
            assert!(matches!(
                super::super::wake_exit::resolve(
                    &admitted,
                    command,
                    WriteState::Committed(()),
                    false,
                    None
                ),
                Ok(Dispatch::ItemMove(ItemMoveOutcome::Moved, _, _))
            ));
        }
    }
    Ok(())
}

use oteryn_protocol_oteryn::{house_podium as podium_wire, house_rotation as rotation_wire};

#[derive(Default)]
struct HouseBoundaryOwner {
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
    slow_refresh: bool,
    refresh_started: tokio::sync::Notify,
    release_refresh: tokio::sync::Notify,
    expire_guard: bool,
    guards: Cell<usize>,
    walk: bool,
    approaches: Cell<usize>,
    moves: Cell<usize>,
    busy_rotation: bool,
    final_read: tokio::sync::Notify,
    release_read: tokio::sync::Notify,
    reads: Cell<usize>,
    rotations: Cell<usize>,
}

impl FreshAdmissionAuthority for HouseBoundaryOwner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn staff_refresh(&self, _: AdmittedSession) -> bool {
        if self.slow_refresh && self.moves.get() == 2 {
            self.refresh_started.notify_one();
            self.release_refresh.notified().await;
        }
        true
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        let guards = self.guards.get() + 1;
        self.guards.set(guards);
        if self.expire_guard && guards == 1 {
            std::future::pending().await
        } else {
            Ok(())
        }
    }

    async fn paced_step(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
        _: StepDirection,
    ) -> (StepOutcome, Option<Duration>) {
        let moves = self.moves.get() + 1;
        self.moves.set(moves);
        if self.slow_refresh && moves == 2 {
            tokio::time::sleep(VISIBILITY_REFRESH).await;
        }
        (
            StepOutcome {
                disposition: StepDisposition::Moved,
                moved_to: Some(WorldSpatialObservation {
                    content_generation: [1; 32],
                    actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: 100 + moves as i32,
                        y: 100,
                        floor: 7,
                    },
                }),
            },
            Some(Duration::from_millis(50)),
        )
    }

    async fn house_podium_approach(&self, _: AdmittedSession, _: [u8; 16]) -> Approach {
        let count = self.approaches.get() + 1;
        self.approaches.set(count);
        if self.walk && count == 1 {
            Approach::Walk(vec![StepDirection::East])
        } else {
            Approach::Ready
        }
    }

    async fn house_podium(
        &self,
        _: AdmittedSession,
        request: crate::gameplay_transport::house_podium::Request,
        _: crate::durability::command_replay::ReceiptKey<'_>,
    ) -> Option<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        if self.walk
            && matches!(
                request,
                crate::gameplay_transport::house_podium::Request::Query(_)
            )
        {
            self.final_read.notify_one();
            self.release_read.notified().await;
        }
        podium_wire::Projection::encode(None)
    }

    async fn house_rotation(
        &self,
        _: AdmittedSession,
        _: u64,
        _: rotation_wire::Request,
    ) -> Option<rotation_wire::Reply> {
        let attempts = self.rotations.get() + 1;
        self.rotations.set(attempts);
        if self.busy_rotation && attempts == 1 {
            crate::gameplay_transport::park_command(
                crate::gameplay_transport::HolderBusy::for_test(),
            );
            return None;
        }
        Some(rotation_wire::Reply::Applied(
            rotation_wire::UseDisposition::Committed,
        ))
    }
}

trait BoundaryStream: AsyncRead + AsyncWrite + Unpin {}

impl<S: AsyncRead + AsyncWrite + Unpin> BoundaryStream for S {}

async fn boundary_serve(
    mut stream: impl BoundaryStream,
    admitted: AdmittedSession,
    owner: &HouseBoundaryOwner,
) -> Result<AdmittedSession, Box<ConnectionEnd>> {
    let mut stream: &mut dyn BoundaryStream = &mut stream;
    serve(
        &mut stream,
        admitted,
        owner,
        owner,
        &mut None,
        Join {
            policy: IDLE_LIVENESS,
            integrity: &mut integrity::Integrity::default(),
            require_session_binding: true,
            deadline: None,
            repaired_io: None,
            liveness: &mut Liveness::new(IDLE_LIVENESS),
        },
    )
    .await
}

async fn boundary_send(
    stream: &mut tokio::io::DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> Result<(), String> {
    let frame = boundary_command(admitted, command_id, command_type, payload)?;
    write_frame(stream, &frame).await.map_err(|e| e.to_string())
}

fn boundary_command(
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> Result<Vec<u8>, String> {
    oteryn_protocol_oteryn::encode_client_command_for_session(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
        admitted.game_session_id.as_bytes(),
    )
    .map_err(|e| format!("{e:?}"))
}

async fn boundary_message(
    stream: &mut tokio::io::DuplexStream,
    kind: MessageType,
) -> Result<Vec<u8>, String> {
    loop {
        let frame = read_frame(stream)
            .await
            .map_err(|e| format!("waiting for {kind:?}: {e}"))?;
        if decode_wire_envelope(&frame)
            .map_err(|e| format!("{e:?}"))?
            .message_type()
            == kind
        {
            return Ok(frame);
        }
    }
}

async fn boundary_result(
    stream: &mut tokio::io::DuplexStream,
) -> Result<(u64, CommandStatus, Vec<u8>), String> {
    let frame = boundary_message(stream, MessageType::CommandResult).await?;
    let envelope = decode_wire_envelope(&frame).map_err(|e| format!("{e:?}"))?;
    let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
        .map_err(|e| format!("{e:?}"))?;
    Ok((reply.command_id, reply.status, reply.payload.to_vec()))
}

#[test]
fn house_boundary_held_projection_after_refresh() -> Result<(), String> {
    house_boundary_held_after_refresh(RefreshCommand::Projection)
}

#[test]
fn house_boundary_held_rotation_after_refresh() -> Result<(), String> {
    house_boundary_held_after_refresh(RefreshCommand::Rotation)
}

#[test]
fn house_buffered_attempt_does_not_refresh_its_deadline() -> Result<(), String> {
    house_boundary_held_after_refresh(RefreshCommand::Projection)?;
    house_boundary_held_after_refresh(RefreshCommand::BusyRotation)
}

enum RefreshCommand {
    Projection,
    Rotation,
    BusyRotation,
}

fn house_boundary_held_after_refresh(command: RefreshCommand) -> Result<(), String> {
    run_command_test(move || async move {
        tokio::time::pause();
        let (admitted, _) = command_fixture(&[
            podium_wire::CAPABILITY_HOUSE_PODIUM_V1,
            rotation_wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
        ])?;
        let rotate = !matches!(command, RefreshCommand::Projection);
        let owner = HouseBoundaryOwner {
            slow_refresh: true,
            busy_rotation: matches!(command, RefreshCommand::BusyRotation),
            ..Default::default()
        };
        owner.commands.admit(admitted.game_session_id);
        let (server, client) = tokio::io::duplex(1 << 16);
        let driving = async {
            let mut client = client;
            boundary_message(&mut client, MessageType::SnapshotCommit).await?;
            let step =
                oteryn_protocol_oteryn::world_spatial::encode_step_intent(StepDirection::East);
            for id in [1, 2] {
                boundary_send(
                    &mut client,
                    admitted,
                    id,
                    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    &step,
                )
                .await?;
            }
            let (kind, payload, expected) = if rotate {
                let request = rotation_wire::Request::Rotate(rotation_wire::Target::Base(
                    oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                        placement: [&[1; 32][..], &1_u64.to_be_bytes()].concat(),
                        expected_revision: 0,
                    },
                ))
                .encode()
                .ok_or("rotation request")?;
                // A rotation that only met the busy holder until its deadline says so.
                let reply = if owner.busy_rotation {
                    oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec()
                } else {
                    rotation_wire::Reply::Applied(rotation_wire::UseDisposition::Committed)
                        .encode()
                        .ok_or("rotation reply")?
                };
                (rotation_wire::COMMAND, request, reply)
            } else {
                (podium_wire::COMMAND_PROJECTION, vec![7; 16], vec![0])
            };
            boundary_send(&mut client, admitted, 3, kind, &payload).await?;
            for id in [1, 2] {
                let (ordinal, status, _) = boundary_result(&mut client).await?;
                assert_eq!((ordinal, status), (id, CommandStatus::Accepted));
            }
            owner.refresh_started.notified().await;
            tokio::time::advance(
                crate::gameplay_transport::COMMAND_HOLDER_WINDOW + Duration::from_millis(100),
            )
            .await;
            owner.release_refresh.notify_one();
            let actual = boundary_result(&mut client).await;
            assert_eq!(
                (owner.reads.get(), owner.rotations.get()),
                (usize::from(!rotate), usize::from(rotate)),
                "{actual:?}"
            );
            let status = if owner.busy_rotation {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            };
            assert_eq!(actual?, (3, status, expected));
            Ok::<_, String>(())
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(boundary_serve(server, admitted, &owner), driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        result
    })
}

#[test]
fn house_boundary_final_podium_retained_retry() -> Result<(), String> {
    house_boundary_final_podium_retry(1)
}

#[test]
fn house_boundary_final_podium_pending_retry() -> Result<(), String> {
    house_boundary_final_podium_retry(2)
}

fn house_boundary_final_podium_retry(retry: u64) -> Result<(), String> {
    run_command_test(move || async move {
        tokio::time::pause();
        let (admitted, _) = command_fixture(&[podium_wire::CAPABILITY_HOUSE_PODIUM_V1])?;
        let owner = HouseBoundaryOwner {
            walk: true,
            ..Default::default()
        };
        owner.commands.admit(admitted.game_session_id);
        let (server, mut client) = tokio::io::duplex(1 << 16);
        let driving = async {
            boundary_message(&mut client, MessageType::SnapshotCommit).await?;
            let item = [7; 16];
            boundary_send(
                &mut client,
                admitted,
                1,
                podium_wire::COMMAND_PROJECTION,
                &item,
            )
            .await?;
            assert_eq!(
                boundary_result(&mut client).await?,
                (1, CommandStatus::Accepted, vec![0])
            );
            boundary_send(&mut client, admitted, 2, podium_wire::COMMAND_QUERY, &item).await?;
            boundary_send(&mut client, admitted, 3, rotation_wire::COMMAND, &[]).await?;
            owner.final_read.notified().await;
            for _ in 0..MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP {
                boundary_send(&mut client, admitted, 2, podium_wire::COMMAND_QUERY, &item).await?;
            }
            let kind = if retry == 1 {
                podium_wire::COMMAND_PROJECTION
            } else {
                podium_wire::COMMAND_QUERY
            };
            boundary_send(&mut client, admitted, retry, kind, &item).await?;
            boundary_send(
                &mut client,
                admitted,
                4,
                podium_wire::COMMAND_PROJECTION,
                &item,
            )
            .await?;
            owner.release_read.notify_one();
            if retry == 1 {
                assert_eq!(
                    boundary_result(&mut client).await?,
                    (1, CommandStatus::DuplicateReplay, vec![0])
                );
            }
            assert_eq!(
                boundary_result(&mut client).await?,
                (2, CommandStatus::Accepted, vec![0])
            );
            assert_eq!(
                boundary_result(&mut client).await?,
                (3, CommandStatus::Rejected, Vec::new())
            );
            assert_eq!(
                boundary_result(&mut client).await,
                Ok((4, CommandStatus::Accepted, vec![0]))
            );
            assert_eq!(owner.reads.get(), 3);
            drop(client);
            Ok::<_, String>(())
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(boundary_serve(server, admitted, &owner), driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        result
    })
}

#[test]
fn house_boundary_final_podium_reply_under_pending_retry_flood() -> Result<(), String> {
    house_boundary_final_podium_retry_flood(false)
}

#[test]
fn house_boundary_final_podium_retained_replay_under_retry_flood() -> Result<(), String> {
    house_boundary_final_podium_retry_flood(true)
}

fn house_boundary_final_podium_retry_flood(retained: bool) -> Result<(), String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct RepeatFrame(std::io::Cursor<Vec<u8>>);

    impl AsyncRead for RepeatFrame {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            if self.0.position() == self.0.get_ref().len() as u64 {
                self.0.set_position(0);
            }
            std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
        }
    }

    run_command_test(move || async move {
        tokio::time::pause();
        let (admitted, _) = command_fixture(&[podium_wire::CAPABILITY_HOUSE_PODIUM_V1])?;
        let owner = HouseBoundaryOwner {
            walk: true,
            ..Default::default()
        };
        owner.commands.admit(admitted.game_session_id);
        let item = [7; 16];
        let (server, mut client) = tokio::io::duplex(1 << 16);
        let retry = boundary_command(admitted, 2, podium_wire::COMMAND_QUERY, &item)?;
        let mut framed_retry = (retry.len() as u32).to_be_bytes().to_vec();
        framed_retry.extend_from_slice(&retry);
        let (reader, writer) = tokio::io::split(server);
        let server = tokio::io::join(
            reader.chain(RepeatFrame(std::io::Cursor::new(framed_retry))),
            writer,
        );
        let driving = async {
            boundary_message(&mut client, MessageType::SnapshotCommit).await?;
            boundary_send(
                &mut client,
                admitted,
                1,
                podium_wire::COMMAND_PROJECTION,
                &item,
            )
            .await?;
            assert_eq!(
                boundary_result(&mut client).await?,
                (1, CommandStatus::Accepted, vec![0])
            );
            boundary_send(&mut client, admitted, 2, podium_wire::COMMAND_QUERY, &item).await?;
            boundary_send(&mut client, admitted, 3, rotation_wire::COMMAND, &[]).await?;
            owner.final_read.notified().await;
            if retained {
                for _ in 0..MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP {
                    write_frame(&mut client, &retry)
                        .await
                        .map_err(|e| e.to_string())?;
                }
                boundary_send(
                    &mut client,
                    admitted,
                    1,
                    podium_wire::COMMAND_PROJECTION,
                    &item,
                )
                .await?;
            }
            // The reader switches to an inexhaustible retry stream after the queued prefix.
            client.shutdown().await.map_err(|e| e.to_string())?;
            owner.release_read.notify_one();
            let results = async {
                if retained {
                    assert_eq!(
                        boundary_result(&mut client).await?,
                        (1, CommandStatus::DuplicateReplay, vec![0])
                    );
                }
                assert_eq!(
                    boundary_result(&mut client).await?,
                    (2, CommandStatus::Accepted, vec![0])
                );
                assert_eq!(
                    boundary_result(&mut client).await?,
                    (3, CommandStatus::Rejected, Vec::new())
                );
                Ok::<_, String>(())
            };
            tokio::time::timeout(Duration::from_secs(2), results)
                .await
                .map_err(
                    |_| "completed podium reply or successor refusal starved during retry flood",
                )??;
            assert_eq!(owner.reads.get(), 2);
            Ok::<_, String>(())
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut driving = std::pin::pin!(driving);
            tokio::select! {
                result = driving.as_mut() => result,
                _ = boundary_serve(server, admitted, &owner) => driving.await,
            }
        })
        .await
        .map_err(|e| e.to_string())?
    })
}

#[test]
fn house_boundary_malformed_podium_ready_guard_resumes() -> Result<(), String> {
    house_boundary_malformed_podium(false)
}

#[test]
fn house_boundary_malformed_podium_expired_guard_resumes() -> Result<(), String> {
    house_boundary_malformed_podium(true)
}

fn house_boundary_malformed_podium(expire_guard: bool) -> Result<(), String> {
    run_command_test(move || async move {
        tokio::time::pause();
        let (admitted, _) = command_fixture(&[podium_wire::CAPABILITY_HOUSE_PODIUM_V1])?;
        let owner = HouseBoundaryOwner {
            expire_guard,
            ..Default::default()
        };
        owner.commands.admit(admitted.game_session_id);
        let (server, mut client) = tokio::io::duplex(1 << 16);
        let driving = async {
            boundary_message(&mut client, MessageType::SnapshotCommit).await?;
            boundary_send(&mut client, admitted, 1, podium_wire::COMMAND_QUERY, &[7]).await?;
            while read_frame(&mut client).await.is_ok() {}
            Ok::<_, String>(())
        };
        let (end, sent) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(boundary_serve(server, admitted, &owner), driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        sent?;
        let ConnectionEnd::AdmittedThenClosed(mut lost, FoundationProtocolError::MalformedEnvelope) =
            *end.err().ok_or("malformed query left the House open")?
        else {
            return Err("expected malformed-envelope closure".into());
        };
        assert_eq!(owner.guards.get(), 1);
        assert_eq!(owner.approaches.get(), 0);
        assert_eq!(lost.game_session_id, admitted.game_session_id);
        owner
            .commands
            .recover_trade_continuity(&mut lost)
            .ok_or("recover command continuity")?;
        assert!(
            owner.commands.resumable(&lost),
            "malformed query stranded its reservation"
        );
        lost.continuity.connection_generation += 1;
        let (server, mut client) = tokio::io::duplex(1 << 16);
        let driving = async {
            boundary_message(&mut client, MessageType::SnapshotCommit).await?;
            let id = lost.continuity.next_command_id;
            boundary_send(
                &mut client,
                lost,
                id,
                podium_wire::COMMAND_PROJECTION,
                &[7; 16],
            )
            .await?;
            assert_eq!(
                boundary_result(&mut client).await?,
                (id, CommandStatus::Accepted, vec![0])
            );
            drop(client);
            Ok::<_, String>(())
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(boundary_serve(server, lost, &owner), driving)
        })
        .await
        .map_err(|e| e.to_string())?;
        result
    })
}

#[test]
fn house_mount_rejects_invalid_request_with_negotiated_detail() -> Result<(), String> {
    run_command_test(|| async {
        use oteryn_protocol_oteryn::{
            actor_motion::{COMMAND_TYPE_MOUNT, encode_mount},
            refusal_detail::{
                CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
                append_command_refusal_detail,
            },
        };
        for detailed in [true, false] {
            let mut caps = vec![4, CAPABILITY_REFUSAL_DETAIL_V1, 502];
            if detailed {
                caps.push(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
            }
            let (admitted, _) = command_fixture(&caps)?;
            let owner = CommandAuthority {
                framed: true,
                ..CommandAuthority::default()
            };
            owner.commands.admit(admitted.game_session_id);
            let (mut server, client) = tokio::io::duplex(1 << 16);
            let serving = async {
                let _ = serve(
                    &mut server,
                    admitted,
                    &owner,
                    &owner,
                    &mut None,
                    Join {
                        policy: IDLE_LIVENESS,
                        integrity: &mut integrity::Integrity::default(),
                        require_session_binding: true,
                        deadline: None,
                        repaired_io: None,
                        liveness: &mut Liveness::new(IDLE_LIVENESS),
                    },
                )
                .await;
                drop(server);
            };
            let driving = async move {
                let mut client = client;
                boundary_message(&mut client, MessageType::SnapshotCommit).await?;
                let mut expected = Vec::new();
                append_command_refusal_detail(&mut expected, &caps, RefusalDetail::InvalidRequest);
                for status in [CommandStatus::Rejected, CommandStatus::DuplicateReplay] {
                    boundary_send(&mut client, admitted, 1, COMMAND_TYPE_MOUNT, &[8, 2]).await?;
                    assert_eq!(
                        boundary_result(&mut client).await?,
                        (1, status, expected.clone())
                    );
                }
                boundary_send(
                    &mut client,
                    admitted,
                    2,
                    COMMAND_TYPE_MOUNT,
                    &encode_mount(true),
                )
                .await?;
                assert_eq!(
                    boundary_result(&mut client).await?,
                    (2, CommandStatus::Accepted, Vec::new())
                );
                Ok::<_, String>(())
            };
            let (_, result) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(serving, driving)
            })
            .await
            .map_err(|error| error.to_string())?;
            result?;
        }
        Ok(())
    })
}

#[test]
fn views_regression_house_status_queries_work_without_hirelings() -> Result<(), String> {
    run_command_test(|| async {
        let (mut admitted, actor) = command_fixture(&[276, 277, 278])?;
        let owner = CommandAuthority::default();
        let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        for (kind, byte) in [(492, 1), (493, 2), (494, 3), (492, 1)] {
            let dispatch = state
                .route(
                    &owner,
                    &mut admitted,
                    oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: kind,
                        payload: &[],
                    },
                )
                .await
                .map_err(|_| "status route")?;
            let reply =
                house_hireling::result(admitted.continuity.selected_capabilities, &dispatch)
                    .map_err(|_| "status reply")?;
            assert_eq!(reply, (CommandStatus::Accepted, vec![byte]));
        }
        Ok(())
    })
}

#[test]
fn views_regression_house_container_next_publishes_page() -> Result<(), String> {
    house_container_regression(true)
}

#[test]
fn views_regression_house_step_closes_container_outside_reach() -> Result<(), String> {
    house_container_regression(false)
}

fn house_container_regression(page: bool) -> Result<(), String> {
    run_command_test(move || async move {
        use oteryn_protocol_oteryn::container_tree as wire;
        let (mut admitted, actor) = command_fixture(&[4, 14, 606])?;
        let mut owner = CommandAuthority::default();
        let (mut state, _) = house_hireling::State::prepare(&owner, actor, &mut admitted)
            .await
            .map_err(|_| "prepare")?;
        let handle = state
            .item_handles()
            .and_then(|table| table.handle(&ItemKey::Instance([2; 16])))
            .ok_or("container handle")?;
        let open = wire::encode_container_view_intent(&wire::ContainerViewIntent::Open {
            handle,
            replace_view: None,
        })
        .map_err(|e| format!("{e:?}"))?;
        let dispatch = state
            .route(
                &owner,
                &mut admitted,
                oteryn_protocol_oteryn::ClientCommandView {
                    command_id: 1,
                    command_type: wire::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
                    payload: &open,
                },
            )
            .await
            .map_err(|_| "open")?;
        assert!(matches!(
            dispatch,
            Dispatch::ContainerView(wire::ContainerViewOutcome::Opened, Some(_))
        ));
        let mut sink = tokio::io::sink();
        let before = admitted.continuity.server_sequence;
        if page {
            let seek = wire::ContainerSeek {
                view_id: 0,
                offset: 12,
                page_size: 12,
            }
            .encode()
            .ok_or("seek")?;
            let dispatch = state
                .route(
                    &owner,
                    &mut admitted,
                    oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 2,
                        command_type: wire::COMMAND_TYPE_CONTAINER_VIEW_SEEK,
                        payload: &seek,
                    },
                )
                .await
                .map_err(|_| "page route")?;
            let reply =
                house_hireling::result(admitted.continuity.selected_capabilities, &dispatch)
                    .map_err(|_| "page reply")?;
            assert_eq!(
                reply,
                (
                    CommandStatus::Accepted,
                    wire::ContainerPage {
                        offset: 12,
                        total: 13,
                        page_size: 12,
                    }
                    .encode()
                    .to_vec()
                )
            );
            state
                .effects(&mut sink, &owner, &mut admitted, dispatch)
                .await
                .map_err(|_| "page delta")?;
        } else {
            owner.reserved = true;
            owner.container_busy = true;
            state
                .spatial(
                    &mut sink,
                    &owner,
                    &mut admitted,
                    false,
                    Some(WorldSpatialObservation {
                        content_generation: [1; 32],
                        actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                            x: 103,
                            y: 100,
                            floor: 7,
                        },
                    }),
                )
                .await
                .map_err(|_| "move publication")?;
            assert_eq!(
                state
                    .containers
                    .as_ref()
                    .ok_or("container views")?
                    .containers()
                    .len(),
                1
            );
            assert!(
                state
                    .items
                    .as_ref()
                    .ok_or("item view")?
                    .inventory_refresh_pending,
                "unanswered reach read must schedule a retry"
            );
            owner.container_busy = false;
            state
                .tick(&mut sink, &owner, &mut admitted)
                .await
                .map_err(|_| "container retry")?;
            assert!(
                state
                    .containers
                    .as_ref()
                    .ok_or("container views")?
                    .containers()
                    .is_empty()
            );
        }
        assert_eq!(admitted.continuity.server_sequence, before + 1);
        Ok(())
    })
}
