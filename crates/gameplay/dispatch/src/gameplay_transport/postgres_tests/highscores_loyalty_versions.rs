//! Loyalty compatibility through the admitted connection and the composed durable owner.
use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_protocol_oteryn::highscores::{self, COMMAND_TYPE_HIGHSCORES_QUERY_V1};
use oteryn_protocol_oteryn::highscores_catalogue as catalogue;
use oteryn_protocol_oteryn::highscores_loyalty::CAPABILITY_HIGHSCORES_LOYALTY_V1;
use oteryn_session::CommandStatus;

#[test]
fn loyalty_v1_old_bytes_on_commands_14_and_6245() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "loyalty_v1_wire", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        let character = current.commit().character_id();
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[9, CAPABILITY_HIGHSCORES_LOYALTY_V1, catalogue::CAPABILITY],
        )
        .ok_or("select Loyalty V1 and the catalogue")?;

        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_world_highscore_snapshots(snapshot_id,world_id,category,computed_at_ms,source_cut,row_count) OVERRIDING SYSTEM VALUE VALUES(1,encode($1,'hex')::uuid,13,100,pg_current_snapshot()::text,1)")
            .bind(admitted.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_highscore_rows(snapshot_id,filter,position,rank,character_id,name,vocation,level,value_primary,value_progress) VALUES(1,0,1,1,encode($1,'hex')::uuid,'Own Knight','knight',100,50,0)")
            .bind(character.as_bytes().as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_world_highscore_heads(world_id,category,current_snapshot_id) VALUES(encode($1,'hex')::uuid,13,1)")
            .bind(admitted.world_id.as_bytes().as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let queued: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_public_highscore_outbox \
             WHERE world_id=encode($1,'hex')::uuid AND category=$2)",
        )
        .bind(admitted.world_id.as_bytes().as_slice())
        .bind(i16::try_from(
            oteryn_protocol_oteryn::highscores_loyalty::LOYALTY_CATEGORY,
        )?)
        .fetch_one(&h.pool)
        .await?;
        assert!(!queued);

        // Historical V1 request: category 13, page 1, without World details.
        let request = b"\x08\x0d\x18\x01";
        let typed_request = b"\x00\x08\x0d\x18\x01";
        let expected = b"\x08\x0d\x10\x01\x18\x64\x20\x01\
            \x32\x1a\x08\x01\x12\x0aOwn Knight\x1a\x06knight\x20\x64\x28\x32\
            \x3a\x1a\x08\x01\x12\x0aOwn Knight\x1a\x06knight\x20\x64\x28\x32";
        for (index, (command, payload)) in [
            (COMMAND_TYPE_HIGHSCORES_QUERY_V1, request.as_slice()),
            (catalogue::COMMAND_QUERY, typed_request.as_slice()),
        ]
        .into_iter()
        .enumerate()
        {
            let (status, bytes) =
                exchange(&owner, &mut admitted, index as u64 + 1, command, payload).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(bytes, expected);
            let decoded = highscores::decode_highscores_result(&bytes).map_err(debug)?;
            assert_eq!(decoded.own_row.as_ref(), decoded.rows.first());
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        Ok(())
    })
}
