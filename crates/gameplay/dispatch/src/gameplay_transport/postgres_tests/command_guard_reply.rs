use super::item_look_fixtures::read_frame;
use super::*;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand,
    UseOutcome, serve_admitted,
};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use crate::gameplay_transport::item_view::{InventoryItems, ItemKey, ViewItem};
use crate::gameplay_transport::world_spatial::{StepDirection, WorldSpatialObservation};
use oteryn_protocol_oteryn::item_view as item;
use oteryn_protocol_oteryn::world_object as use_wire;
use oteryn_protocol_oteryn::world_spatial as step;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_wire_envelope, encode_client_command,
};
use std::num::NonZeroU32;
use tokio::io::{AsyncWriteExt, DuplexStream};

const SOURCE: ItemKey = ItemKey::Instance([2; 16]);

struct CommandOwner<'a, A> {
    durable: &'a A,
    admitted: AdmittedSession,
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
}

impl<A: FreshAdmissionAuthority> FreshAdmissionAuthority for CommandOwner<'_, A> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: step::ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
        })
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.durable.activity_transfer_input(self.admitted).await
    }

    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<InventoryItems> {
        let entry = |key| ViewItem {
            key,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
            appearance_id: 0,
        };
        Some(InventoryItems {
            main_backpack: Some(entry(ItemKey::Instance([1; 16]))),
            entries: vec![entry(SOURCE)],
            equipment: Vec::new(),
        })
    }

    async fn move_loop_item(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
    ) -> LoopMoveResult {
        assert_eq!(command.command_id, 1);
        assert_eq!(request.item, SOURCE);
        LoopMoveResult::Committed
    }

    async fn use_rune(
        &self,
        _: ExactActorRef,
        command: UseCommand,
        intent: use_wire::UseIntent,
        key: Option<ItemKey>,
        _: bool,
        _: bool,
    ) -> Option<UseOutcome> {
        assert_eq!(command.command_id, 5);
        assert_eq!(key, Some(SOURCE));
        assert_eq!(intent.use_with, Some(creature()));
        Some(UseOutcome {
            disposition: use_wire::UseDisposition::TargetIllegal,
            ..UseOutcome::rejected()
        })
    }

    async fn step(
        &self,
        _: ExactActorRef,
        _: StepDirection,
    ) -> crate::gameplay_transport::StepOutcome {
        crate::gameplay_transport::StepOutcome {
            disposition: step::StepDisposition::Blocked,
            moved_to: None,
        }
    }
}

fn creature() -> EntityRef {
    EntityRef {
        identity: [3; 16],
        generation: 1,
    }
}

#[test]
fn first_command_item_handle_gets_typed_reply() -> TestResult {
    exercise("guard_item_first", 1)
}

#[test]
fn illegal_target_returns_target_illegal_keeps_session() -> TestResult {
    exercise("guard_illegal_target", 5)
}

#[test]
fn doll_use_session_drop_is_atomic() -> TestResult {
    super::item_cosmetics_fixtures::run_doll_drop()
}

fn exercise(name: &'static str, command_id: u64) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
            let result = scenario(&h, command_id).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn scenario(h: &Harness, command_id: u64) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let durable = deps.owner(h, &authority);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?,
    );
    admitted.continuity = SessionContinuity::FRESH;
    admitted.continuity.house_input_pending = Some(false);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            4,
            6,
            15,
            22,
            oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
        ],
    )
    .ok_or("command capabilities")?;
    let owner = CommandOwner {
        durable: &durable,
        admitted,
        commands: Default::default(),
    };

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async move { serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await };
    let client_work = async {
        let handle = inventory_handle(&mut client).await?;
        for id in 1..command_id {
            verify_step(&mut client, id).await?;
        }
        let mut blocker = h.pool.begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("LOCK TABLE game_durability_admission_account_guards IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;

        let (kind, payload) = if command_id == 1 {
            (
                item::COMMAND_TYPE_ITEM_MOVE_INTENT,
                item::encode_item_move_intent(&item::ItemMoveIntent {
                    source: handle,
                    destination: item::ItemMoveDestination::MainBackpack,
                })
                .map_err(debug)?,
            )
        } else {
            (
                use_wire::COMMAND_TYPE_USE_INTENT,
                use_wire::encode_item_use_intent(&use_wire::UseIntent {
                    target: use_wire::UseTarget::Item(handle),
                    use_with: Some(creature()),
                    use_with_map_item: None,
                    use_with_position: None,
                })
                .map_err(debug)?,
            )
        };
        send(&mut client, command_id, kind, &payload).await?;
        // Identify the blocked statement. A retry can reuse the same backend.
        tokio::time::timeout(Duration::from_secs(4), async {
            let (pid, started) = loop {
                let statement: Option<(i32, String)> = sqlx::query_as(
                    "SELECT pid, query_start::text FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))",
                ).bind(blocker_pid).fetch_optional(&h.pool).await?;
                if let Some(statement) = statement { break statement; }
            };
            let cancelled: bool = sqlx::query_scalar("SELECT pg_cancel_backend($1)")
                .bind(pid).fetch_one(&h.pool).await?;
            assert!(cancelled);
            while sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE pid=$2 AND query_start::text=$3 AND $1=ANY(pg_blocking_pids(pid)))",
            )
                .bind(blocker_pid).bind(pid).bind(&started).fetch_one(&h.pool).await? {}
            Ok::<(), sqlx::Error>(())
        }).await??;
        blocker.rollback().await?;

        let payload = result(&mut client, command_id).await?;
        if command_id == 1 {
            assert_eq!(
                item::decode_item_move_result(&payload),
                Ok(item::ItemMoveOutcome::Moved)
            );
        } else {
            assert_eq!(
                use_wire::decode_use_result(&payload),
                Ok(use_wire::UseDisposition::TargetIllegal)
            );
        }
        verify_step(&mut client, command_id + 1).await?;
        client.shutdown().await?;
        eprintln!(
            "PG_EXECUTED activity guard cancelled by PostgreSQL command_id={command_id} typed_reply_and_followup"
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(serve, client_work)
    })
    .await?;
    result
}

async fn inventory_handle(client: &mut DuplexStream) -> TestResult<item::ItemHandle> {
    let mut handle = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotCommit => {
                return handle.ok_or_else(|| "issued handle missing".into());
            }
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == item::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            item::decode_character_inventory(domain.payload).map_err(debug)?;
                        handle = inventory.entries.first().map(|entry| entry.handle);
                    }
                }
            }
            _ => {}
        }
    }
}

async fn send(
    client: &mut DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn result(client: &mut DuplexStream, command_id: u64) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_frame(client)
            .await
            .map_err(|error| format!("command {command_id} had no typed reply: {error}"))?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command_id);
            assert_eq!(result.status, CommandStatus::Accepted);
            return Ok(result.payload.to_vec());
        }
    }
}

async fn verify_step(client: &mut DuplexStream, command_id: u64) -> TestResult {
    send(
        client,
        command_id,
        step::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &step::encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(
        step::decode_step_result(&result(client, command_id).await?),
        Ok(step::StepDisposition::Blocked)
    );
    Ok(())
}
