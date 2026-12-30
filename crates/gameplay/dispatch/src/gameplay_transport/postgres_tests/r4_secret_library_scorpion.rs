//! Challenge admission, boss-only victory and refusal on the same personal clock.
use super::{
    TestResult, quest_world_callbacks_fixtures::callback, questpc7_ferumbras_fixtures::guardian,
    the_way_of_the_monk_journey_fixtures as journey,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_spatial::StepDirection::East;

#[test]
fn scorpion_exit_requires_current_boss_death_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let entry = callback("secret-library/furious_scorpion")?;
    let room = entry.effects.encounter.clone().ok_or("solo encounter")?;
    let portal = room.players[0].from;
    let beside = |p: Position| Position { x: p.x - 1, ..p };
    journey::run(
        "scorpion_exit_requires_current_boss_death_postgres",
        "oteryn:quest.the_secret_library_quest",
        vec![(portal.x, portal.y), (33101, 32381)],
        async move |j| {
            super::questpc7_native_deaths_fixtures::prepare_native_hunter(&j.owner, &j.admitted)
                .await?;
            assert!(
                j.owner
                    .refresh_source_party_presence(
                        j.admitted.runtime_actor.ok_or("hunter")?,
                        j.admitted.game_session_id
                    )
                    .await
            );
            super::questpc8_secret_library_fixtures::raise_level(&j.owner, &j.admitted, 250, 201)
                .await?;
            j.seat(beside(portal)).await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, room.players[0].to);
            let (boss, adds) = room.monsters.split_first().ok_or("boss")?;
            for (name, count) in [
                ("oteryn:creature.skeleton_elite_warrior", 4),
                ("oteryn:creature.undead_elite_gladiator", 2),
            ] {
                assert_eq!(adds.iter().filter(|a| a.creature == name).count(), count);
            }
            for spawn in &room.monsters {
                let actor = guardian(&j.owner, spawn.position).await?.ok_or("spawn")?;
                assert!(
                    j.owner
                        .runtime
                        .lock()
                        .await
                        .matches_live_creature_identity(actor, spawn.creature.as_bytes())
                );
            }
            let exit = callback("secret-library-darashia-challenge-return")?;
            let start = beside(exit.selector.position.ok_or("exit tile")?);
            for spawn in [&adds[0], boss] {
                j.seat(start).await?;
                j.step(East).await?;
                assert_eq!(j.position().await?, start);
                let target = guardian(&j.owner, spawn.position).await?.ok_or("target")?;
                // The combat fixture commits owner damage directly. It does not
                // send a client frame or consume the next wire sequence number.
                let id = j
                    .admitted
                    .continuity
                    .next_command_id
                    .checked_add(100)
                    .ok_or("damage id")?;
                super::cwarlock_fixtures::kill(&j.owner, &j.admitted, target, &spawn.creature, id)
                    .await?;
                super::creature_death_fixtures::drain_deaths(&j.owner, &j.admitted, &[]).await?;
            }
            j.step(East).await?;
            assert_eq!(j.position().await?, exit.teleport.ok_or("outside")?);
            j.seat(beside(portal)).await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, beside(portal));
            Ok(())
        },
    )
}
