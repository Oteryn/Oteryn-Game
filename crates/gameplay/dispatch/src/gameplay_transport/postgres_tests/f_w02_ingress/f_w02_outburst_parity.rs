use super::super::TestResult;
use super::super::boss_activity_fixtures::{exchange, exchange_command, issue_content_and_reset};
use super::super::fixture::{Harness, debug};
use super::super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use crate::content::{LogicalCell, bosses::activity_template::PinnedActivitySourceRoom};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::boss_encounter as wire;

#[test]
fn f_w02_outburst_uses_crystal_pads_cooldown_spawn_and_timeout_return() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        super::super::reset();
        // Crystal 201189f8 data-global/scripts/quests/heart_of_destruction/
        // actions_outburst_lever.lua:2-22,36 pins the pads, arrival, spawns and exit.
        let pad = MovementLocalPosition {
            x: 32207,
            y: 31284,
            floor: 14,
        };
        let arrival = MovementLocalPosition {
            x: 32234,
            y: 31292,
            floor: 14,
        };
        let exit = MovementLocalPosition {
            x: 32218,
            y: 31375,
            floor: 14,
        };
        let boss_cell = MovementLocalPosition {
            x: 32234,
            y: 31284,
            floor: 14,
        };
        let source = PinnedActivitySourceRoom::CallbackOutburst;
        let scene = SourceScene::new(source, pad)?;
        let generation = scene
            .controller
            .active()
            .ok_or("native Outburst generation")?;
        let content_revision = generation
            .native_gameplay()
            .ok_or("native closure")?
            .training_formula()
            .ok_or("training formula")?
            .content_revision();
        let template = generation
            .qualify_outburst_activity_template(&scene.room, content_revision)
            .map_err(debug)?;
        let cells = [31284, 31285, 31286, 31287, 31288].map(|y| LogicalCell { x: 32207, y, z: 14 });
        assert_eq!(template.lever_positions(), &cells);
        assert_eq!(
            template.entry_positions(),
            &[LogicalCell {
                x: arrival.x,
                y: arrival.y,
                z: 14
            }; 5]
        );
        // Crystal data/libs/functions/boss_lever.lua:64-70 and config.lua.dist:658-659.
        // Its default level 0 admits every legal character, whose minimum level is 1 here.
        assert_eq!(
            (
                template.minimum_players(),
                template.maximum_players(),
                template.minimum_level()
            ),
            (1, 5, 1)
        );
        assert_eq!(
            (
                template.cooldown_seconds(),
                template.time_limit_seconds(),
                template.after_kill_seconds()
            ),
            (72_000, 1_200, 60)
        );

        let deps = scene.dependencies()?;
        let h = Harness::create_with_admission_seed(admin, "f_w02_outburst", false, false).await?;
        let evidence = super::super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        install_scene(&mut owner, &scene, source)?;
        issue_content_and_reset(&h, &scene.pin).await?;
        let mut admitted = deps.admitted;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                4,
                6,
                7,
                10,
                11,
                15,
                18,
                23,
                92,
                wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            ],
        )
        .ok_or("native boss capabilities")?;
        prepare_player(&h, &owner, &mut admitted, 2).await?;
        let instance =
            super::super::activity_runtime_fixtures::allocate_ready_instance(&h, 231).await?;
        let source_session = admitted.game_session_id;
        let source_scope = admitted.item_fence.ok_or("source fence")?.runtime_scope;
        let clock: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        h.root.set_test_quest_clock(clock)?;
        let boss = "oteryn:boss.outburst";
        let (_, reply, barrier) = exchange(&owner, &mut admitted, boss, true).await?;
        let wire::BossActivityReply::Accepted {
            handoff,
            deadline_unix_ms,
        } = reply
        else {
            return Err(format!("Outburst admission: {reply:?}").into());
        };
        assert_eq!(deadline_unix_ms, Some(u64::try_from(clock + 1_200)? * 1000));
        let barrier = barrier.ok_or("entry barrier")?;
        assert_eq!(barrier.handoff, handoff);
        assert_eq!(barrier.source_session, *source_session.as_bytes());
        let fence = admitted.item_fence.ok_or("Instance fence")?;
        assert_eq!(fence.runtime_scope, instance);
        let registered = owner
            .activity_runtimes
            .get(instance, fence.scope_ownership_generation.get())
            .ok_or("live Outburst owner")?;
        {
            let runtime = registered.runtime.lock().await;
            let actor = admitted.runtime_actor.ok_or("Instance player")?;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                arrival
            );
            let census = runtime.positioned_actor_census().map_err(debug)?;
            let mut sparks = Vec::new();
            let mut boss_positions = Vec::new();
            for (actor, position, _) in census {
                if runtime.matches_live_creature_identity(actor, b"oteryn:creature.outburst") {
                    boss_positions.push(position.position());
                }
                if runtime
                    .matches_live_creature_identity(actor, b"oteryn:creature.spark_of_destruction")
                {
                    let p = position.position();
                    sparks.push((p.x, p.y, p.floor));
                }
            }
            assert_eq!(boss_positions, vec![boss_cell]);
            sparks.sort_unstable();
            assert_eq!(
                sparks,
                [
                    (32229, 31282, 14),
                    (32230, 31287, 14),
                    (32237, 31287, 14),
                    (32238, 31282, 14)
                ]
            );
        }
        let cooldown: (i64, Vec<u8>) = sqlx::query_as(
            "SELECT available_at, uuid_send(admission) FROM game_character_boss_cooldowns WHERE boss_key=$1",
        ).bind(boss).fetch_one(&h.pool).await?;
        assert_eq!(cooldown, ((clock + 72_000) * 1000, handoff.to_vec()));

        h.root.advance_test_quest_clock(1_199)?;
        let (_, reply, barrier) = exchange_command(
            &owner,
            &mut admitted,
            boss,
            false,
            wire::COMMAND_TYPE_BOSS_TIMEOUT,
        )
        .await?;
        assert_eq!(
            reply,
            wire::BossActivityReply::Refused(wire::BossActivityRefusal::NotDue)
        );
        assert!(barrier.is_none());
        h.root.advance_test_quest_clock(1)?;
        let (_, reply, barrier) = exchange_command(
            &owner,
            &mut admitted,
            boss,
            true,
            wire::COMMAND_TYPE_BOSS_TIMEOUT,
        )
        .await?;
        assert!(matches!(
            reply,
            wire::BossActivityReply::Accepted {
                deadline_unix_ms: None,
                ..
            }
        ));
        assert!(barrier.is_some());
        assert_eq!(
            admitted.item_fence.ok_or("returned fence")?.runtime_scope,
            source_scope
        );
        let actor = admitted.runtime_actor.ok_or("returned actor")?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            exit
        );
        drop(registered);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED f_w02_outburst_uses_crystal_pads_cooldown_spawn_and_timeout_return"
    );
    Ok(())
}
