//! Timed refusals from injected durability reads through the framed connection.
use super::*;
use crate::content::ContentActivationController;
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::{
    DurabilityError,
    item_transfer::{BackpackEntry, InventoryItem},
};
use crate::foundation::{ChannelId, ChannelRuntimeV1, MessageType, NodeId, WorldId};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, UseOutcome, serve_admitted,
    },
    item_view::{InventoryItems, inventory_from_backpack},
    session_ingress::SessionCommands,
    world_spatial::{ActorPosition, WorldSpatialObservation},
};
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_ITEM_USE_V1, COMMAND_TYPE_USE_INTENT, UseDisposition, encode_use_item_intent,
    encode_use_result,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_wire_envelope,
    encode_client_command, item_view::ItemHandle,
};
use std::{cell::Cell, time::Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const STORED_REVISION: u64 = 23;

fn id(tag: u8) -> [u8; 16] {
    let mut id = [tag; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

#[derive(Clone, Copy, Debug)]
enum Read {
    BackpackUnavailable,
    RevisionUnavailable,
    NoRevision,
    StoredRevision,
}

struct Owner<'a> {
    native: &'a NativeGameplayState,
    runtime: TimedRuntime,
    observation: WorldSpatialObservation,
    backpack: CharacterBackpack,
    read: Read,
    server_use: bool,
    backpack_reads: Cell<usize>,
    revision_reads: Cell<usize>,
    commits: Cell<usize>,
    commands: SessionCommands,
}

impl TimedCommandStore for Owner<'_> {
    async fn backpack(&self) -> Result<Option<CharacterBackpack>, ItemTransferError> {
        self.backpack_reads.set(self.backpack_reads.get() + 1);
        match self.read {
            Read::BackpackUnavailable => Err(ItemTransferError::Unavailable(
                DurabilityError::RootNotReady,
            )),
            _ => Ok(Some(self.backpack.clone())),
        }
    }

    async fn equipment(&self) -> Option<EquipmentSnapshot> {
        None
    }

    async fn revision(&self, item: [u8; 16]) -> Result<Option<u64>, TimedWriteError> {
        assert_eq!(item, id(6));
        self.revision_reads.set(self.revision_reads.get() + 1);
        match self.read {
            Read::RevisionUnavailable => {
                Err(TimedWriteError::Unavailable(DurabilityError::RootNotReady))
            }
            Read::StoredRevision => Ok(Some(STORED_REVISION)),
            Read::BackpackUnavailable | Read::NoRevision => Ok(None),
        }
    }

    async fn commit(&self, request: TimedRequest) -> Result<TimedItemResult, TimedWriteError> {
        assert_eq!(request.item, id(6));
        assert_eq!(request.expected_revision, 0);
        assert!(matches!(request.operation, TimedOperation::Use { .. }));
        self.commits.set(self.commits.get() + 1);
        Ok(TimedItemResult {
            revision: STORED_REVISION,
            ..TimedItemResult::refused(TimedDisposition::Stale)
        })
    }
}

impl FreshAdmissionAuthority for Owner<'_> {
    fn session_commands(&self) -> Option<&SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(self.observation)
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        let index = self.native.item_index()?;
        inventory_from_backpack(Some(&self.backpack), |def| {
            index.definition_ref(&def.family, &def.production_key, &def.revision_ref)
        })
    }

    async fn timed_item(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        let Some(ItemKey::Instance(item)) = target else {
            return None;
        };
        assert_eq!(item, id(6));
        let intent = decode_timed_item_intent(payload).ok()?;
        AdmittedTimedCommand {
            native: self.native,
            runtime: &self.runtime,
            clock_origin: Instant::now(),
            command,
            intent,
            item,
            binding: Sha256::digest(payload).into(),
            server_use: false,
            transaction_id: super::super::npc_trade_command::derived(
                b"oteryn:timed-command:v1",
                command.game_session_id,
                command.command_id,
            ),
        }
        .execute(self)
        .await
    }

    async fn use_item_completion(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        key: ItemKey,
    ) -> Option<UseOutcome> {
        let ItemKey::Instance(item) = key else {
            return None;
        };
        assert_eq!(item, id(6));
        let payload = AdmittedTimedCommand {
            native: self.native,
            runtime: &self.runtime,
            clock_origin: Instant::now(),
            command,
            intent: TimedItemIntent {
                action: TimedAction::Use,
                target: ItemHandle::new(1)?,
                expected_revision: 0,
                npc: None,
            },
            item,
            binding: Sha256::new()
                .chain_update(b"oteryn:timed-standard-use:v1")
                .chain_update(item)
                .finalize()
                .into(),
            server_use: true,
            transaction_id: super::super::npc_trade_command::derived(
                b"oteryn:timed-command:v1",
                command.game_session_id,
                command.command_id,
            ),
        }
        .execute(self)
        .await?;
        assert_eq!(
            decode_timed_item_result(&payload).ok(),
            Some(TimedItemResult::refused(TimedDisposition::Rejected))
        );
        Some(UseOutcome::rejected())
    }
}

struct Fixture {
    content: ContentActivationController,
    admitted: AdmittedSession,
    observation: WorldSpatialObservation,
}

impl Fixture {
    fn new() -> TestResult<Self> {
        let world = WorldId::decode(&id(1))?;
        let channel = ChannelId::decode(&id(2))?;
        let session = GameSessionId::decode(&id(3))?;
        let (content, pin) = activated_with_loot_tables(world, None);
        let start = pin.entry_start();
        let observation = WorldSpatialObservation {
            content_generation: pin.identity().client_artifact_digest(),
            actor_position: ActorPosition {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        };
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            NodeId::decode(&id(4))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin.into_channel_pin(),
        )
        .map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let admitted = AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            item_fence: None,
            continuity: SessionContinuity::FRESH,
        };
        Ok(Self {
            content,
            admitted,
            observation,
        })
    }

    fn owner(&self, source: u32, read: Read, server_use: bool) -> TestResult<Owner<'_>> {
        let native = self
            .content
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native gameplay")?;
        let index = native.item_index().ok_or("native item index")?;
        let item = |tag, source| -> TestResult<InventoryItem> {
            let key = format!("oteryn:item.tibia.i{source}");
            let revision_ref = index
                .revision(&key)
                .ok_or_else(|| format!("unadmitted {key}"))?;
            Ok(InventoryItem {
                item_instance_id: id(tag),
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    revision_ref: revision_ref.into(),
                    production_key: key,
                },
                quantity: 1,
            })
        };
        Ok(Owner {
            native,
            runtime: TimedRuntime::default(),
            observation: self.observation,
            backpack: CharacterBackpack {
                backpack: item(5, 2854)?,
                entries: vec![BackpackEntry {
                    item: item(6, source)?,
                    placement_ordinal: 1,
                }],
                fluids: Default::default(),
            },
            read,
            server_use,
            backpack_reads: Cell::new(0),
            revision_reads: Cell::new(0),
            commits: Cell::new(0),
            commands: SessionCommands::default(),
        })
    }

    async fn exchange(
        &self,
        owner: &Owner<'_>,
        action: TimedAction,
        allow_revision: bool,
    ) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
        let mut admitted = self.admitted;
        let mut selected = vec![4, 6, CAPABILITY_ITEM_USE_V1, CAPABILITY_TIMED_ITEM_V1];
        if allow_revision {
            selected.push(CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1);
        }
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &selected)
                .ok_or("timed capability selection")?;
        let target = ItemHandle::new(2).ok_or("backpack entry handle")?;
        let (command_type, payload) = if owner.server_use {
            (COMMAND_TYPE_USE_INTENT, encode_use_item_intent(target))
        } else {
            (
                COMMAND_TYPE_TIMED_ITEM_INTENT,
                encode_timed_item_intent(TimedItemIntent {
                    action,
                    target,
                    expected_revision: 0,
                    npc: None,
                })
                .map_err(debug)?,
            )
        };
        let command = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: 1,
                command_type,
                payload: &payload,
            },
        )?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        client
            .write_all(&u32::try_from(command.len())?.to_be_bytes())
            .await?;
        client.write_all(&command).await?;
        client.shutdown().await?;
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        drop(server);
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).await?;
        let mut frames = bytes.as_slice();
        let mut results = Vec::new();
        while !frames.is_empty() {
            let (length, rest) = frames.split_at(4);
            let (frame, remaining) = rest.split_at(u32::from_be_bytes(length.try_into()?) as usize);
            let envelope = decode_wire_envelope(frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, 1);
                results.push((result.status, result.payload.to_vec()));
            }
            frames = remaining;
        }
        Ok(results)
    }
}

async fn inspect_reads() -> TestResult {
    let fixture = Fixture::new()?;
    let mut reads = Vec::new();
    for (source, allow_revision, read, expected_revision) in [
        (3031, true, Read::NoRevision, 0),
        (3031, false, Read::NoRevision, 0),
        (6530, false, Read::StoredRevision, 0),
        (6530, true, Read::StoredRevision, STORED_REVISION),
        (6530, true, Read::NoRevision, 0),
    ] {
        let owner = fixture.owner(source, read, false)?;
        let results = fixture
            .exchange(&owner, TimedAction::Inspect, allow_revision)
            .await?;
        assert_eq!(
            results,
            [wire_refusal(TimedDisposition::Rejected, expected_revision)?],
            "definition {source}, refusal revisions {allow_revision}, {read:?}",
        );
        assert_eq!(owner.backpack_reads.get(), 1);
        assert_eq!(owner.commits.get(), 0);
        reads.push(owner.revision_reads.get());
    }
    assert_eq!(reads, [0, 0, 0, 1, 1]);
    Ok(())
}

async fn read_failures() -> TestResult {
    let fixture = Fixture::new()?;
    let mut replies = Vec::new();
    let mut expected = Vec::new();
    for allow_revision in [false, true] {
        for (source, action, read, server_use) in [
            (6530, TimedAction::Inspect, Read::RevisionUnavailable, false),
            (6530, TimedAction::Inspect, Read::BackpackUnavailable, false),
            (3081, TimedAction::Use, Read::RevisionUnavailable, true),
        ] {
            let owner = fixture.owner(source, read, server_use)?;
            replies.push(fixture.exchange(&owner, action, allow_revision).await?);
            expected.push(vec![if server_use {
                (
                    CommandStatus::Rejected,
                    encode_use_result(UseDisposition::Rejected).map_err(debug)?,
                )
            } else {
                wire_refusal(TimedDisposition::Rejected, 0)?
            }]);
            assert_eq!(owner.backpack_reads.get(), 1, "{allow_revision}, {read:?}");
            assert_eq!(owner.commits.get(), 0, "{allow_revision}, {read:?}");
            if allow_revision || server_use {
                assert_eq!(
                    owner.revision_reads.get(),
                    usize::from(matches!(read, Read::RevisionUnavailable)),
                    "{allow_revision}, {read:?}",
                );
            }
        }

        // A stale durable USE result still reaches the wire projection with its revision.
        let owner = fixture.owner(3081, Read::StoredRevision, false)?;
        replies.push(
            fixture
                .exchange(&owner, TimedAction::Use, allow_revision)
                .await?,
        );
        expected.push(vec![wire_refusal(
            TimedDisposition::Stale,
            if allow_revision { STORED_REVISION } else { 0 },
        )?]);
        assert_eq!(owner.commits.get(), 1);
    }
    assert_eq!(replies, expected);
    Ok(())
}

fn wire_refusal(
    disposition: TimedDisposition,
    revision: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let result = TimedItemResult {
        revision,
        ..TimedItemResult::refused(disposition)
    };
    let payload = if revision == 0 {
        encode_timed_item_result(result)
    } else {
        encode_timed_item_result_with_refusal_revision(result)
    }
    .map_err(debug)?;
    Ok((CommandStatus::Rejected, payload))
}

fn run(test: impl AsyncFnOnce() -> TestResult + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(test())
        })?
        .join()
        .map_err(|_| "timed item command test thread")?
}

#[test]
fn timed_item_inspect_reads_only_eligible_refusal_revisions() -> TestResult {
    run(inspect_reads)
}

#[test]
fn timed_item_read_failures_emit_refusals_for_both_capability_sets() -> TestResult {
    run(read_failures)
}

#[test]
fn timed_item_inspect_returns_wrapped_kit_revision() -> TestResult {
    run(async || {
        use crate::domain::hireling::catalogue::DECORATION_KIT_ITEM_ID;

        let fixture = Fixture::new()?;
        // Wrapping a timed decoration leaves the same instance in the backpack with a spent row.
        let owner = fixture.owner(DECORATION_KIT_ITEM_ID, Read::StoredRevision, false)?;
        let results = fixture.exchange(&owner, TimedAction::Inspect, true).await?;
        assert_eq!(
            results,
            [wire_refusal(TimedDisposition::Rejected, STORED_REVISION)?]
        );
        assert_eq!(owner.revision_reads.get(), 1);
        assert_eq!(owner.commits.get(), 0);
        Ok(())
    })
}
