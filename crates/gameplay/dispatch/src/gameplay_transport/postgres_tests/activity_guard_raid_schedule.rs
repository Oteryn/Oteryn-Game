use super::*;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS,
    UseCommand, serve_admitted,
};
use crate::gameplay_transport::WorldSpatialObservation;
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, ClientCommandValue, CommandStatus, MessageType,
    boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1, decode_command_result, decode_wire_envelope,
    encode_client_command,
    raid_schedule::{CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_SCHEDULE_QUERY},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

struct Probe<'a, A> {
    owner: &'a A,
    admitted: AdmittedSession,
    queries: Cell<usize>,
    commands: crate::gameplay_transport::session_ingress::SessionCommands,
}

impl<A: FreshAdmissionAuthority> FreshAdmissionAuthority for Probe<'_, A> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        Some(&self.commands)
    }

    async fn admit(&self, _: FreshAdmissionAttempt<'_>) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn activity_transfer_input(
        &self,
        _: AdmittedSession,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.owner.activity_transfer_input(self.admitted).await
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
        })
    }

    async fn raid_schedule(&self, _: UseCommand) -> crate::gameplay_transport::raid_schedule::Reply {
        self.queries.set(self.queries.get() + 1);
        Some(Ok(Vec::new()))
    }
}

#[test]
fn activity_transfer_holder_busy_refuses_raid_schedule_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("activity-guard-raid-schedule", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "activity_guard_raid_schedule", true, false)
                    .await?;
            eprintln!("activity_guard_raid_schedule: database ready");
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let mut admitted = deps.admitted;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?,
    );
    let capabilities = [CAPABILITY_BOSS_ENCOUNTER_V1, CAPABILITY_RAID_SCHEDULE_V1];
    let offered = capabilities.map(|id| OfferedCapability { id, requires: &[] });
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &capabilities).ok_or("guard and query capabilities")?;
    let probe = Probe {
        owner: &owner,
        admitted,
        queries: Cell::new(0),
        commands: Default::default(),
    };
    // Only the activity guard uses the durable scope. Channel transport uses the
    // same production command loop with a positioned fixture and the raid route.
    admitted.continuity.house_input_pending = Some(false);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &probe, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let commands = async {
        expect_message(&mut client, MessageType::SnapshotCommit).await?;
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        let id = admitted.continuity.next_command_id;
        assert_eq!(
            query(&mut client, admitted, id).await?,
            (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL.to_vec()),
        );
        assert_eq!(probe.queries.get(), 0);
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert_eq!(
            query(&mut client, admitted, id).await?,
            (CommandStatus::DuplicateReplay, COMMAND_BUSY_REFUSAL.to_vec()),
        );
        assert_eq!(probe.queries.get(), 0);
        assert_eq!(
            query(&mut client, admitted, id + 1).await?,
            (CommandStatus::Accepted, Vec::new()),
        );
        assert_eq!(
            query(&mut client, admitted, id + 1).await?,
            (CommandStatus::DuplicateReplay, Vec::new()),
        );
        assert_eq!(probe.queries.get(), 1);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::try_join!(async { Ok(serving.await) }, commands)
    })
    .await??;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    Ok(())
}

async fn expect_message(client: &mut DuplexStream, kind: MessageType) -> TestResult<Vec<u8>> {
    loop {
        let size = client.read_u32().await?;
        let mut frame = vec![0; size as usize];
        client.read_exact(&mut frame).await?;
        if decode_wire_envelope(&frame)?.message_type() == kind {
            return Ok(frame);
        }
    }
}

async fn query(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    id: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let bytes = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_RAID_SCHEDULE_QUERY,
            payload: &[],
        },
    )?;
    client.write_u32(bytes.len() as u32).await?;
    client.write_all(&bytes).await?;
    let frame = expect_message(client, MessageType::CommandResult).await?;
    let result = decode_command_result(decode_wire_envelope(&frame)?.payload())?;
    assert_eq!(result.command_id, id);
    Ok((result.status, result.payload.to_vec()))
}
