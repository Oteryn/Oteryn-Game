//! The World's online record is stored, only rises and is told once to the players of a Channel.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, reset};
use crate::durability::online_record::OnlineRecord;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::online_record::KnownRecord;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

#[test]
fn online_record_rises_and_is_told_once_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("online-record", move || {
        run(async |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "online_record", false, false).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            let world = owner.world_id;
            let hub = &owner.states.server_messages;
            let session = GameSessionId::decode(&id(77)).map_err(debug)?;
            assert!(hub.join(session, 1));

            assert_eq!(h.root.read_online_record(world).await?.online, 1);
            sqlx::query("ALTER TABLE game_world_online_records ADD CONSTRAINT reject_record_for_test CHECK (players = 0)")
                .execute(&h.pool)
                .await?;
            let mut pending = KnownRecord::default();
            owner.observe_online_record(&mut pending).await;
            assert_eq!(h.root.read_online_record(world).await?.record, 0);
            sqlx::query(
                "ALTER TABLE game_world_online_records DROP CONSTRAINT reject_record_for_test",
            )
            .execute(&h.pool)
            .await?;
            sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=1,current_transport_ref=NULL,control_loss_epoch=1,predecessor_generation=current_generation,original_grace_deadline=1 WHERE session_state=2")
                .execute(&h.pool)
                .await?;
            assert_eq!(h.root.read_online_record(world).await?.online, 0);
            owner.observe_online_record(&mut pending).await;
            assert_eq!(h.root.read_online_record(world).await?.record, 1);
            assert!(
                hub.take(session, 1).is_some(),
                "the recovered record is announced"
            );

            h.root.raise_online_record(world, 7).await?;
            let mut known = KnownRecord::default();
            owner.observe_online_record(&mut known).await;
            assert!(hub.take(session, 1).is_none(), "an old record is not news");

            // Another Channel reached nine; a lower count that arrives late changes nothing.
            h.root.raise_online_record(world, 9).await?;
            h.root.raise_online_record(world, 8).await?;
            let OnlineRecord { record, .. } = h.root.read_online_record(world).await?;
            assert_eq!(record, 9);
            owner.observe_online_record(&mut known).await;
            assert_eq!(
                hub.take(session, 1),
                Some(ServerMessage::StatusText(
                    "New record: 9 players are logged in.".into()
                ))
            );
            owner.observe_online_record(&mut known).await;
            assert!(hub.take(session, 1).is_none());
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
