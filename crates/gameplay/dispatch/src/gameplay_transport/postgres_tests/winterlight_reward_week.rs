//! The reset writer pins Winterlight's reward week for Channel boot.
use super::*;
use crate::foundation::{ChannelId, WorldId};
use oteryn_gameplay_world_change::rules::SeasonalRewards;

#[test]
fn winterlight_reward_week_projects_only_during_the_committed_window() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("winterlight-reward-week", || {
        for during_reward_week in [true, false] {
            run(async move |admin| {
                reset();
                let h = Harness::create_with_admission_seed(
                    admin,
                    "winterlight_reward_week",
                    true,
                    false,
                )
                .await?;
                let fixture_clock = if during_reward_week {
                    "CREATE FUNCTION winterlight_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$
                     BEGIN NEW.activated_at=TIMESTAMPTZ '2026-01-10 06:00 Europe/Berlin';
                     NEW.reset_month='2026-01'; RETURN NEW; END $$"
                } else {
                    "CREATE FUNCTION winterlight_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$
                     BEGIN NEW.activated_at=TIMESTAMPTZ '2026-01-17 06:00 Europe/Berlin';
                     NEW.reset_month='2026-01'; RETURN NEW; END $$"
                };
                sqlx::query(fixture_clock).execute(&h.pool).await?;
                sqlx::query("CREATE TRIGGER winterlight_fixture_clock BEFORE INSERT ON game_world_reset_epochs FOR EACH ROW EXECUTE FUNCTION winterlight_fixture_clock()")
                    .execute(&h.pool).await?;
                let world = WorldId::decode(&id(42)).map_err(debug)?;
                let channel = ChannelId::decode(&id(43)).map_err(debug)?;
                let (_controller, pin) =
                    crate::content::native_gameplay::test_support::activated_with_loot_tables(
                        world,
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
                    .t94_initialize(
                        &authority,
                        "oteryn:game:primary",
                        &mut super::world_event_fixtures::T94Bootstrap,
                    )
                    .await?;
                h.root
                    .t94_start_world(
                        &authority,
                        world,
                        &Default::default(),
                        "oteryn:game:primary",
                    )
                    .await?;
                super::world_event_fixtures::event_fixture::reset_epochs(
                    &h,
                    &authority,
                    pin.qualified_room(),
                    world,
                    channel,
                    1,
                )
                .await?;

                let multiplier = if during_reward_week { 2 } else { 1 };
                let expected = SeasonalRewards {
                    respawn_multiplier: multiplier,
                    regeneration_multiplier: multiplier,
                };
                for _ in 0..2 {
                    let (month, day) = h.root.world_change_calendar(world, 1).await?;
                    let daily = h.root.world_changes(world, 1).await?.ok_or("missing reset")?;
                    let catalogue = oteryn_gameplay_world_change::rules::Catalogue::embedded().map_err(debug)?;
                    assert_eq!(catalogue.seasonal_rewards(world.as_bytes(), 1, month, day, &daily), expected);
                }
                assert_eq!(
                    h.root
                        .world_change_active(world, "winterlight_solstice")
                        .await?,
                    during_reward_week
                );
                Ok(())
            })?;
        }
        Ok(())
    })
}
