//! The real server-save writer persists both independent choices in one epoch.
use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::world_event_fixtures::{T94Bootstrap, event_fixture::reset_epochs};
use crate::foundation::{ChannelId, WorldId};
use oteryn_gameplay_world_change::daily::roll_calendar;

#[test]
fn spirit_grounds_postgres_saved_gate_and_population_are_replayed() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("spirit-grounds-reset", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "spirit_grounds_reset", false, false)
                    .await?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            let (_, pin) =
                crate::content::native_gameplay::test_support::activated_with_loot_tables(
                    world,
                    // Reset publication needs a room with proven absent House tiles.
                    Some(include_bytes!(
                        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                    )),
                );
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            h.root
                .t94_initialize(&authority, "oteryn:game:primary", &mut T94Bootstrap)
                .await?;
            h.root
                .t94_start_world(
                    &authority,
                    world,
                    &Default::default(),
                    "oteryn:game:primary",
                )
                .await?;
            let epoch = 2;
            reset_epochs(&h, &authority, pin.qualified_room(), world, channel, epoch).await?;

            let (month, day) = h.root.world_change_calendar(world, epoch).await?;
            let expected = roll_calendar(world.as_bytes(), epoch, month, day);
            let first = h.root.world_change_snapshot(world, epoch).await?;
            let replay = h.root.world_change_snapshot(world, epoch).await?;
            let (_, gate, creature) = first.spirit_grounds_binding().ok_or("saved passage")?;
            assert_eq!(first.spirit_grounds, expected.spirit_grounds);
            assert_eq!(replay.spirit_grounds, first.spirit_grounds);
            assert!(first.layers().contains(&gate.layer.as_str()));
            let saved: serde_json::Value = sqlx::query_scalar(
                "SELECT decision FROM game_world_change_days WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric",
            )
            .bind(world.as_bytes().as_slice())
            .bind(epoch.to_string())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(
                saved["spirit_grounds"],
                serde_json::to_value(first.spirit_grounds)?
            );
            assert!(h.root.world_change_active(world, "spirit_grounds").await?);
            let (recipe, _, active) = replay.spirit_grounds_binding().ok_or("replayed passage")?;
            for creature in &recipe.populations {
                let slug = creature
                    .strip_prefix("oteryn:creature.")
                    .ok_or("creature key")?;
                let key = format!("spirit_grounds_population_{slug}");
                assert_eq!(
                    h.root.world_change_active(world, &key).await?,
                    creature == active
                );
            }

            assert!(
                h.root
                    .world_change_snapshot(world, epoch - 1)
                    .await
                    .is_err()
            );
            eprintln!(
                "POSTGRES_CASE_COMPLETED spirit_grounds_reset gate={} population={creature}",
                gate.layer
            );
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
