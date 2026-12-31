//! Liquid Death from Dedoras to the native lever and private reward chest.
use super::{
    TestResult, m39_bone_journey_fixtures::stage, quest_world_callbacks_fixtures::callback,
    questpc7_ferumbras_fixtures::guardian, the_way_of_the_monk_journey_fixtures as journey,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, Rejected},
    world_spatial::StepDirection::East,
};

fn site(npc: &str) -> TestResult<Position> {
    let p = super::npc_placement_fixtures::published(npc)?.ok_or("NPC")?;
    let c = &p["cell"];
    Ok(Position {
        x: serde_json::from_value(c["x"].clone())?,
        y: serde_json::from_value(c["y"].clone())?,
        floor: -serde_json::from_value::<i8>(c["floor"].clone())?,
    })
}

#[test]
fn brokul_nine_idols_and_book_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let npcs = ["oteryn:npc.dedoras", "oteryn:npc.spectulus"];
    let home = site(npcs[0])?;
    let scholar = site(npcs[1])?;
    let entry = callback("boss-fight-brokul")?;
    let room = entry.effects.encounter.clone().ok_or("room")?;
    let lever = entry.selector.position.ok_or("lever")?;
    let temple = callback("secret-library/liquid-temple-entry")?
        .selector
        .position
        .ok_or("temple")?;
    let plans = callback("secret-library/liquid-plans")?
        .selector
        .native
        .ok_or("book")?;
    let ruins = callback("secret-library/liquid-ruins-entry")?
        .selector
        .position
        .ok_or("ruins")?;
    let mut areas = vec![
        home,
        scholar,
        temple,
        plans.position,
        ruins,
        lever,
        room.monsters[0].position,
        room.players[0].to,
    ];
    let mut idols = Vec::new();
    for n in 1..=9 {
        let idol = callback(&format!("secret-library/idol-{n}"))?
            .selector
            .native
            .ok_or("idol")?;
        areas.push(idol.position);
        idols.push(idol);
    }
    let beside = |p: Position| Position { x: p.x - 1, ..p };
    journey::run(
        "brokul_nine_idols_and_book_postgres",
        "oteryn:quest.the_secret_library_quest",
        areas.iter().map(|p| (p.x, p.y)).collect(),
        async move |j| {
            // Visitor is a prerequisite from the separate Liquid Black quest.
            super::rottin_rewards_fixtures::seed_tracks(
                j.h,
                &j.owner,
                &j.admitted,
                &[(
                    "oteryn:quest-progress/quest/u9_4/liquid_black_quest/visitor",
                    5,
                )],
            )
            .await?;
            super::questpc7_native_deaths_fixtures::prepare_native_hunter(&j.owner, &j.admitted)
                .await?;
            super::questpc8_secret_library_fixtures::raise_level(&j.owner, &j.admitted, 250, 201)
                .await?;
            let [dedoras, spectulus] =
                super::questl2_fixture::install_at(&j.owner, &j.admitted, npcs, [home, scholar])
                    .await?;
            let track =
                "oteryn:quest-progress/quest/u11_80/the_secret_library/liquid_death/questline";
            j.seat(beside(home)).await?;
            j.talk(dedoras, &["hi", "search", "fishmen"]).await?;
            assert_eq!(stage(j.h, track).await?, Some(1));
            j.seat(beside(scholar)).await?;
            j.talk(spectulus, &["hi", "rumours", "yes"]).await?;
            j.seat(beside(temple)).await?;
            j.step(East).await?;
            assert_eq!(stage(j.h, track).await?, Some(2));
            j.seat(beside(plans.position)).await?;
            j.use_at(plans.position, plans.ordinal, Committed).await?;
            assert_eq!(stage(j.h, track).await?, Some(3));
            j.seat(beside(scholar)).await?;
            j.talk(spectulus, &["hi", "njey", "yes", "yes"]).await?;
            assert_eq!(stage(j.h, track).await?, Some(4));
            j.owner
                .refresh_quest_session(j.admitted.game_session_id, true)
                .await;
            j.seat(beside(ruins)).await?;
            j.step(East).await?;
            assert_eq!(stage(j.h, track).await?, Some(5));
            let path = callback("secret-library/brokul-entry")?;
            let passage = path.selector.position.ok_or("passage")?;
            for (i, idol) in idols.iter().enumerate() {
                if i == 8 {
                    j.seat(beside(passage)).await?;
                    j.step(East).await?;
                    assert_eq!(j.position().await?, beside(passage));
                    j.seat(room.players[0].from).await?;
                    j.use_at(lever, 1, Rejected).await?;
                    assert_eq!(j.position().await?, room.players[0].from);
                }
                j.seat(beside(idol.position)).await?;
                j.use_at(idol.position, idol.ordinal, Committed).await?;
            }
            assert_eq!(stage(j.h, track).await?, Some(6));
            j.seat(beside(passage)).await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, path.teleport.ok_or("boss approach")?);
            j.seat(room.players[0].from).await?;
            assert!(
                j.owner
                    .refresh_source_party_presence(
                        j.admitted.runtime_actor.ok_or("hunter")?,
                        j.admitted.game_session_id
                    )
                    .await
            );
            j.use_at(lever, 1, Committed).await?;
            assert_eq!(j.position().await?, room.players[0].to);
            let first = &room.monsters[0];
            let boss = guardian(&j.owner, first.position).await?.ok_or("boss")?;
            super::cwarlock_fixtures::kill(&j.owner, &j.admitted, boss, &first.creature, 7100)
                .await?;
            super::creature_death_fixtures::drain_deaths(&j.owner, &j.admitted, &[]).await?;
            // The owner cycle runs the death script that credits everyone who hurt the boss.
            j.owner.quests().run_due_scripts().await;
            assert!(
                j.owner
                    .settle_script_debts(j.admitted.game_session_id, false)
                    .await
            );
            assert_eq!(stage(j.h, track).await?, Some(7));
            super::creature_death_fixtures::drain_deaths(&j.owner, &j.admitted, &[]).await?;
            let books:i64=sqlx::query_scalar("SELECT count(*) FROM game_boss_reward_items WHERE definition_production_key='oteryn:item.tibia.i28702'").fetch_one(&j.h.pool).await?;
            assert_eq!(books, 1);
            Ok(())
        },
    )
}
