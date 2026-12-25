use super::cyclopedia_fixtures::support::exchange_frame;
use super::fixture::{Harness, debug};
use super::highscores_world_fixtures::snapshot;
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{FoundationProtocolError, MessageType, decode_wire_envelope};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS, fresh_capability_selection,
    serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_client_ui::highscores::{self as ui, Action, HighscoresPanel};
use oteryn_protocol_oteryn::highscores::{
    CAPABILITY_HIGHSCORES_V1, COMMAND_TYPE_HIGHSCORES_QUERY_V1, decode_highscores_query,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, decode_command_result, decode_protocol_error, encode_client_command,
};
use oteryn_session::{CommandStatus, GatedCommandResult};
use std::time::Duration;

#[test]
fn lost_highscores_page_replays_across_resume_and_refresh_uses_the_new_snapshot() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_s11_reconnect", true, false).await?;
        let evidence = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let mut admitted = deps.admitted;
        let (current, _) = store.current_session_at(admitted.game_session_id).await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let supported = [CAPABILITY_HIGHSCORES_V1];
        admitted.continuity.selected_capabilities = fresh_capability_selection(&owner, &supported)
            .await
            .ok_or("select Highscores")?;
        owner.states.command_ingress.admit(admitted.game_session_id);

        let world = admitted.world_id;
        let old = snapshot(
            &h.pool,
            world,
            1,
            current.commit().character_id().as_bytes(),
            51,
        )
        .await?;
        let mut panel = HighscoresPanel::default();
        panel.selected = true;
        let refresh = ui::request(&mut panel, Action::Refresh).ok_or("initial refresh")?;
        let first = exchange_frame(
            &owner,
            &mut admitted,
            1,
            refresh.command_type,
            &refresh.payload,
        )
        .await?;
        ui::apply_result(&mut panel, &captured_result(&first)?);
        let first_page = panel.reply.as_ref().ok_or("first page")?;
        assert_eq!(
            (
                first_page.snapshot_id,
                first_page.rows.len(),
                panel.own_page()
            ),
            (old, 50, Some(2))
        );
        assert_eq!(first_page.own_row.as_ref().ok_or("own row")?.value, 500);

        let show_me = ui::request(&mut panel, Action::ShowMe).ok_or("show-me command")?;
        let query = decode_highscores_query(&show_me.payload).map_err(debug)?;
        assert_eq!((query.page, query.snapshot_id), (2, old));
        let lost = exchange_frame(
            &owner,
            &mut admitted,
            2,
            show_me.command_type,
            &show_me.payload,
        )
        .await?;
        let lost = captured_result(&lost)?;
        assert_eq!(lost.status, CommandStatus::Accepted);
        // The recorder saw the page, but the panel disconnects before applying it.
        assert_eq!(panel.reply.as_ref().ok_or("applied page")?.page, 1);
        assert!(panel.pending);
        assert_eq!(
            owner
                .lose_control_for_cause(admitted, Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let new = rotate(&h.pool, old).await?;
        let token = RecoverySource::token(7)?;
        let mut resumed =
            resume_same_session(&owner, admitted.game_session_id, &token, 7, &supported).await?;
        assert_eq!(resumed.world_id, world);
        assert_eq!(resumed.game_session_id, admitted.game_session_id);
        assert_eq!(
            resumed.continuity.connection_generation,
            admitted.continuity.connection_generation + 1,
        );

        let replay = exchange_frame(
            &owner,
            &mut resumed,
            2,
            show_me.command_type,
            &show_me.payload,
        )
        .await?;
        assert_eq!(
            decode_wire_envelope(&replay)
                .map_err(debug)?
                .connection_generation(),
            resumed.continuity.connection_generation,
        );
        let replay = captured_result(&replay)?;
        assert_eq!(replay.status, CommandStatus::DuplicateReplay);
        assert!(replay.server_sequence > lost.server_sequence);
        assert_eq!(replay.payload, lost.payload);
        ui::apply_result(&mut panel, &replay);
        let own_page = panel.reply.as_ref().ok_or("restored own page")?;
        assert_eq!(
            (own_page.snapshot_id, own_page.page, own_page.rows.len()),
            (old, 2, 1)
        );
        assert_eq!(own_page.rows[0].name, "Own Knight");
        assert_eq!(own_page.own_row.as_ref(), own_page.rows.first());

        let previous = ui::request(&mut panel, Action::Previous).ok_or("retained previous page")?;
        let pinned = exchange_frame(
            &owner,
            &mut resumed,
            3,
            previous.command_type,
            &previous.payload,
        )
        .await?;
        ui::apply_result(&mut panel, &captured_result(&pinned)?);
        let pinned = panel.reply.as_ref().ok_or("retained first page")?;
        assert_eq!(
            (pinned.snapshot_id, pinned.page, pinned.rows.len()),
            (old, 1, 50)
        );
        assert_eq!(
            pinned.own_row.as_ref().ok_or("retained own row")?.value,
            500
        );

        let refresh = ui::request(&mut panel, Action::Refresh).ok_or("post-resume refresh")?;
        let fresh = exchange_frame(
            &owner,
            &mut resumed,
            4,
            refresh.command_type,
            &refresh.payload,
        )
        .await?;
        ui::apply_result(&mut panel, &captured_result(&fresh)?);
        let fresh = panel.reply.as_ref().ok_or("fresh snapshot")?.clone();
        assert_eq!(
            (fresh.snapshot_id, fresh.page, fresh.rows.len()),
            (new, 1, 50)
        );
        assert_eq!(
            fresh.world.map(|id| *id.as_bytes()),
            Some(*world.as_bytes())
        );
        assert_eq!(fresh.own_row.as_ref().ok_or("fresh own row")?.value, 1000);
        let show_me_new = ui::request(&mut panel, Action::ShowMe).ok_or("fresh show-me command")?;
        let query = decode_highscores_query(&show_me_new.payload).map_err(debug)?;
        assert_eq!((query.page, query.snapshot_id), (2, new));
        let fresh_own = exchange_frame(
            &owner,
            &mut resumed,
            5,
            show_me_new.command_type,
            &show_me_new.payload,
        )
        .await?;
        ui::apply_result(&mut panel, &captured_result(&fresh_own)?);
        let fresh_own = panel.reply.as_ref().ok_or("fresh own page")?.clone();
        assert_eq!(
            (fresh_own.snapshot_id, fresh_own.page, fresh_own.rows.len()),
            (new, 2, 1)
        );
        assert_eq!(fresh_own.rows.first(), fresh.own_row.as_ref());
        ui::apply_result(&mut panel, &lost);
        assert_eq!(panel.reply.as_ref(), Some(&fresh_own));

        let previous_generation = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: 2,
                command_type: COMMAND_TYPE_HIGHSCORES_QUERY_V1,
                payload: &show_me.payload,
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            write_frame(&mut client, &previous_generation).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                assert_ne!(envelope.message_type(), MessageType::CommandResult);
                if envelope.message_type() == MessageType::ProtocolError {
                    assert_eq!(
                        decode_protocol_error(envelope.payload())
                            .map_err(debug)?
                            .error_code,
                        FoundationProtocolError::StaleConnectionGeneration.code(),
                    );
                    break;
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, checked) = tokio::time::timeout(
            Duration::from_secs(30),
            super::fixture::join_two(serving, driving),
        )
        .await?;
        checked?;
        assert!(matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(
                _,
                FoundationProtocolError::StaleConnectionGeneration
            )
        ));

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!(
            "POSTGRES_CASE_COMPLETED lost_highscores_page_replays_across_resume_and_refresh_uses_the_new_snapshot"
        );
        Ok(())
    })
}

fn captured_result(frame: &[u8]) -> TestResult<GatedCommandResult> {
    let envelope = decode_wire_envelope(frame).map_err(debug)?;
    assert_eq!(envelope.message_type(), MessageType::CommandResult);
    let result = decode_command_result(envelope.payload()).map_err(debug)?;
    assert_eq!(result.error_code, 0);
    Ok(GatedCommandResult {
        command_id: result.command_id,
        status: result.status,
        server_sequence: envelope.server_sequence(),
        payload: result.payload.to_vec(),
    })
}

async fn rotate(pool: &sqlx::PgPool, old: u64) -> TestResult<u64> {
    let mut tx = pool.begin().await?;
    let old = i64::try_from(old)?;
    let new: i64 = sqlx::query_scalar(
        "INSERT INTO game_world_highscore_snapshots(world_id,category,computed_at_ms,source_cut,row_count)
         SELECT world_id,category,computed_at_ms+1,source_cut,row_count
         FROM game_world_highscore_snapshots WHERE snapshot_id=$1 RETURNING snapshot_id",
    )
    .bind(old)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_highscore_rows(snapshot_id,filter,position,rank,character_id,name,vocation,level,value_primary,value_progress)
         SELECT $2,filter,position,rank,character_id,name,vocation,level,value_primary*2,value_progress
         FROM game_world_highscore_rows WHERE snapshot_id=$1",
    )
    .bind(old)
    .bind(new)
    .execute(&mut *tx)
    .await?;
    let rows = sqlx::query(
        "UPDATE game_world_highscore_heads SET previous_snapshot_id=$1,current_snapshot_id=$2
         WHERE current_snapshot_id=$1",
    )
    .bind(old)
    .bind(new)
    .execute(&mut *tx)
    .await?;
    assert_eq!(rows.rows_affected(), 1);
    tx.commit().await?;
    Ok(u64::try_from(new)?)
}
