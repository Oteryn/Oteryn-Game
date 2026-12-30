use super::{
    TestResult, m39_bone_journey_fixtures::carried, quest_world_callbacks_fixtures::callback,
    the_way_of_the_monk_journey_fixtures as journey,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, Rejected},
    world_spatial::StepDirection::East,
};
#[test]
fn bastion_loot_cracks_and_shortcut_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    journey::run(
        "bastion_loot_cracks_and_shortcut_postgres",
        "oteryn:quest.the_secret_library_quest",
        vec![
            (33364, 31335),
            (33369, 31316),
            (33387, 31285),
            (33328, 31352),
        ],
        async move |j| {
            let beside = |p: Position| Position { x: p.x - 1, ..p };
            for key in [
                "tower-key",
                "debate-i",
                "debate-ii",
                "debate-iii",
                "debate-iv",
                "debate-v",
                "debate-vi",
                "debate-vii",
                "debate-viii",
                "debate-ix",
                "grease",
            ] {
                let s = callback(&format!("secret-library/{key}"))?
                    .selector
                    .native
                    .ok_or("site")?;
                j.seat(beside(s.position)).await?;
                j.use_at(s.position, s.ordinal, Committed).await?;
                j.use_at(s.position, s.ordinal, Rejected).await?;
            }
            for (item, count) in [(2972, 1), (2828, 7), (28483, 1), (642, 1), (28855, 1)] {
                assert_eq!(carried(j.h, item).await?, count);
            }
            let gate = callback("secret-library/gate")?
                .selector
                .native
                .ok_or("gate")?
                .position;
            let fittings = callback("secret-library/fittings")?
                .selector
                .native
                .ok_or("fittings")?;
            j.seat(beside(gate)).await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, beside(gate));
            let grease:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i28855' AND lifecycle=1").fetch_one(&j.h.pool).await?;
            let Position { x, y, floor } = fittings.position;
            assert_eq!(
                super::r4_secret_library_tool_fixtures::use_quest_tool(
                    &mut j.owner,
                    j.admitted,
                    crate::map::overlay::TilePos { x, y, floor },
                    fittings.ordinal,
                    7350,
                    grease.try_into().map_err(|_| "grease instance")?
                )
                .await?,
                Committed
            );
            assert_eq!(carried(j.h, 28855).await?, 0);
            j.step(East).await?;
            assert_eq!(j.position().await?, gate);
            let c = callback("secret-library/crack-33362-31340")?;
            j.seat(beside(c.selector.native.ok_or("crack")?.position))
                .await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, c.teleport.ok_or("below")?);
            let outward = callback("secret-library/falcon-boat-3")?;
            let back = callback("secret-library/falcon-boat-4")?;
            for (c, result) in [(&back, Rejected), (&outward, Committed), (&back, Rejected)] {
                let s = c.selector.native.as_ref().ok_or("boat")?;
                j.seat(beside(s.position)).await?;
                j.use_at(s.position, s.ordinal, result).await?;
            }
            super::rottin_rewards_fixtures::seed_tracks(
                j.h,
                &j.owner,
                &j.admitted,
                &[(
                    "oteryn:quest-progress/quest/u8_54/the_new_frontier/questline",
                    29,
                )],
            )
            .await?;
            let s = back.selector.native.ok_or("boat")?;
            j.use_at(s.position, s.ordinal, Committed).await?;
            assert_eq!(j.position().await?, back.teleport.ok_or("castle")?);
            Ok(())
        },
    )
}
