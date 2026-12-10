use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::item_forge_fixtures::pair_wire::inventory;
use super::item_forge_fixtures::support::{
    balances, gain_dust, request, seed_dust, send_command, together,
};
use super::item_forge_fusion_fixtures::fee;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, prepare_current_session};
use crate::durability::character_forge_dust::ForgeCommitPhase;
use crate::durability::{DB_PASS_DEADLINE, DurabilityRoot};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
use oteryn_protocol_oteryn::{CommandStatus, MessageType, item_forge as wire};
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn forge_postgres_holder_wake_recovers_effects_after_live_cutoff() -> TestResult {
    run(ForgeCommitPhase::Effects)
}

#[test]
fn forge_postgres_holder_wake_completes_prepared_fusion_after_live_cutoff() -> TestResult {
    run(ForgeCommitPhase::Reservation)
}

fn run(phase: ForgeCommitPhase) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "forge_receipt_deadline", true, false)
            .await?;
        let result = exercise(&h, phase).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, phase: ForgeCommitPhase) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let generation = controller.active().ok_or("active generation")?;
    let room = pin.qualified_room().clone();
    let frame_digest = pin.frame_binding().digest();
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let (channel_pin, cells) = super::item_forge_fixtures::support::forge_world(&pin, native)?;
    let deps = Dependencies::with_content(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                crate::foundation::MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12, 14, 152])
            .ok_or("forge capabilities")?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice())
        .execute(&h.pool).await?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let (mut request, bank_before) = if phase == ForgeCommitPhase::Reservation {
        seed_dust(h, 1000, 1000).await?;
        let (request, bank_before) = fee::prepare(h).await?;
        (request, Some(bank_before))
    } else {
        gain_dust(h, admitted, 100).await?;
        assert_eq!(balances(h).await?, (100, 100, 0, 0));
        (request(wire::Operation::DustToSlivers, 110), None)
    };

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let (committed, ack) = tokio::sync::oneshot::channel();
    let serving = async {
        let outcome = DurabilityRoot::with_late_forge_ack(
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
            phase,
            committed,
        )
        .await;
        drop(server);
        outcome
    };
    let driving = async {
        if bank_before.is_some() {
            let shown = inventory(&mut client).await?;
            // Newest first: three coin stacks, donor, then receiver.
            request.first_item = Some(shown.entries.get(4).ok_or("shown receiver")?.handle);
            request.second_item = Some(shown.entries.get(3).ok_or("shown donor")?.handle);
        } else {
            loop {
                let frame = super::item_look_fixtures::read_frame(&mut client).await?;
                if crate::foundation::decode_wire_envelope(&frame)
                    .map_err(debug)?
                    .message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
        }
        let payload = request.encode().ok_or("forge request")?;
        h.root.maintain_ready_once().await.map_err(debug)?;
        let mut holder =
            crate::gameplay_transport::fixture_checkout(h.root.checkout_ready()).map_err(debug)?;
        let command = async move {
            send_command(
                &mut client,
                admitted.continuity.connection_generation,
                admitted.continuity.next_command_id,
                wire::COMMAND_TYPE_ITEM_FORGE,
                &payload,
            )
            .await
        };
        let contend = async {
            // Wait for the serve path to observe the busy holder before returning it.
            while !h.root.has_ready_demand() {
                tokio::task::yield_now().await;
            }
            holder
                .return_to_pool_observed_until(std::time::Instant::now() + DB_PASS_DEADLINE)
                .await;
            let cutoff = ack.await?;
            assert!(
                Instant::now() < cutoff,
                "{phase:?} committed under the live issuance window"
            );
            let mut receipt_lock = h.pool.begin().await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:forge:' || encode($1::bytea,'hex') || ':' || encode($2::bytea,'hex'),0))")
                .bind(id(41).as_slice()).bind(request.occurrence.as_slice())
                .execute(&mut *receipt_lock).await?;
            assert!(
                Instant::now() < cutoff,
                "the receipt is locked before the acknowledgement is lost"
            );
            tokio::time::sleep_until(cutoff + Duration::from_millis(75)).await;
            receipt_lock.rollback().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (reply, ()) = tokio::try_join!(async { Ok(command.await) }, contend)?;
        Ok::<_, Box<dyn std::error::Error>>((request, reply))
    };
    let ((end, lost_ack), reply) =
        tokio::time::timeout(Duration::from_secs(15), together(serving, driving)).await?;
    let (request, reply) = reply?;
    assert!(lost_ack, "the {phase:?} acknowledgement was lost after cutoff");
    if let Some(bank_before) = bank_before {
        let (status, bytes) = reply?;
        assert_eq!(
            status,
            CommandStatus::Accepted,
            "original Forge reply: {bytes:?}"
        );
        let reply = serde_json::from_slice(&bytes)?;
        fee::assert_charge(h, request, bank_before, &reply).await?;
        eprintln!(
            "FORGE POSTGRES_CASE_COMPLETED holder_wake_prepared_fusion status={status:?} operations=1 fee_burns=1 bank_debits=1"
        );
        return Ok(());
    }
    assert_eq!(
        balances(h).await?,
        (40, 100, 3, 0),
        "exactly one conversion"
    );
    let effects: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_forge_operations WHERE applied")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(effects, 1);
    let (status, bytes) = reply.map_err(|error| {
        format!(
            "one effect committed, but the original Forge ordinal had no reply ({end:?}): {error}"
        )
    })?;
    assert_eq!(status, CommandStatus::Accepted);
    let reply: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(reply["applied"], true);
    assert_eq!(reply["result"]["slivers_created"], 3);
    eprintln!("FORGE POSTGRES_CASE_COMPLETED holder_wake status={status:?} effects={effects}");
    Ok(())
}
