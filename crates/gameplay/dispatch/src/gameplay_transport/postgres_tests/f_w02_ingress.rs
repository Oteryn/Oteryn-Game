use super::boss_encounter_fixtures::exchange_kind;
use super::fixture::{Harness, debug};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::CommandStatus;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_fence_of;
use oteryn_protocol_oteryn::boss_encounter as wire;

#[test]
fn f_w02_lever_rejects_malformed_intents_and_disabled_rooms_without_writes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, "f_w02_ingress", true, false).await?;
        super::prepare_current_session(&h).await?;
        let deps = Dependencies::new()?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0,
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[wire::CAPABILITY_BOSS_ENCOUNTER_V1],
        )
        .ok_or("boss encounter capability")?;

        let boss = "oteryn:boss.native_activity";
        sqlx::query(
            "INSERT INTO game_boss_room_catalogue
             (boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,
              minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,
              room_template_key,reward_key,enabled,template_revision,entry_positions,
              exit_position,boss_position,after_kill_seconds)
             VALUES($1,'content-1','oteryn:creature.magma_bubble',1,1,1,20,900,
              jsonb_build_array($2::jsonb),'oteryn:room.native_activity_fixture',
              'fixture:reward',true,'fixture-r1',jsonb_build_array($2::jsonb),$2,$2,1)",
        )
        .bind(boss)
        .bind(serde_json::json!({"x": 1, "y": 1, "floor": 7}))
        .execute(&h.pool)
        .await?;

        let key = wire::encode_boss_key(boss).map_err(debug)?;
        for (label, kind, payload, refusal) in [
            (
                "truncated boss key",
                wire::COMMAND_TYPE_BOSS_LEVER,
                &key[..key.len() - 1],
                None,
            ),
            ("unsupported command", u32::MAX, key.as_slice(), None),
            (
                "mismatched creature pin",
                wire::COMMAND_TYPE_BOSS_LEVER,
                key.as_slice(),
                Some(wire::BossActivityRefusal::ContentChanged),
            ),
            (
                "disabled encounter",
                wire::COMMAND_TYPE_BOSS_LEVER,
                key.as_slice(),
                Some(wire::BossActivityRefusal::ContentUnavailable),
            ),
        ] {
            if refusal == Some(wire::BossActivityRefusal::ContentUnavailable) {
                let changed = sqlx::query(
                    "UPDATE game_boss_room_catalogue SET enabled=false WHERE boss_key=$1",
                )
                .bind(boss)
                .execute(&h.pool)
                .await?;
                assert_eq!(changed.rows_affected(), 1);
            }
            let expected = refusal
                .map(|reason| {
                    wire::encode_boss_activity_reply(&wire::BossActivityReply::Refused(reason))
                        .map_err(debug)
                })
                .transpose()?
                .unwrap_or_default();
            let id = admitted.continuity.next_command_id;
            let reply = exchange_kind(&owner, &mut admitted, id, kind, payload).await?;
            assert_eq!(
                (reply.0, reply.1.as_slice()),
                (CommandStatus::Rejected, expected.as_slice()),
                "{label}"
            );
            let writes: (i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_activity_handoff_groups),
                        (SELECT count(*) FROM game_boss_room_activities),
                        (SELECT count(*) FROM game_character_boss_cooldowns)",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(writes, (0, 0, 0), "{label}");
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED f_w02_lever_rejects_malformed_intents_and_disabled_rooms_without_writes"
    );
    Ok(())
}

#[path = "f_w02_ingress/f_w02_durable_refusals.rs"]
mod f_w02_durable_refusals;
#[path = "f_w02_ingress/f_w02_outburst_parity.rs"]
mod f_w02_outburst_parity;
