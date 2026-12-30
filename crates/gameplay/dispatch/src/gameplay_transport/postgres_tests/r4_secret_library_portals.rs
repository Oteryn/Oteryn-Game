//! Personal elemental rooms have independent clocks.
use super::{
    TestResult, quest_world_callbacks_fixtures::callback, questpc7_ferumbras_fixtures::guardian,
    the_way_of_the_monk_journey_fixtures as journey,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::North;

#[test]
fn asura_ten_minute_rooms_and_reentry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let mut areas = vec![];
    let mut rooms = vec![];
    for name in ["diamond", "lily", "rose"] {
        let row = callback(&format!("secret-library/asura-{name}"))?;
        let room = row.effects.encounter.clone().ok_or("room")?;
        assert_eq!(room.visit_timeout.ok_or("clock")?.seconds, 600);
        for p in [room.players[0].from, room.players[0].to] {
            areas.push((p.x, p.y));
        }
        rooms.push(room);
    }
    journey::run(
        "asura_ten_minute_rooms_and_reentry_postgres",
        "oteryn:quest.the_secret_library_quest",
        areas,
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
            for room in rooms {
                let start = room.visit_timeout.ok_or("exit")?.exit;
                j.seat(start).await?;
                j.step(North).await?;
                assert_eq!(j.position().await?, room.players[0].to);
                let spawn = room.monsters[0].position;
                let actor = guardian(&j.owner, spawn).await?.ok_or("boss")?;
                j.advance_clock(590)?;
                j.owner.quests().drain_quest_encounter_deadlines().await;
                assert_eq!(j.position().await?, room.players[0].to);
                assert_eq!(guardian(&j.owner, spawn).await?, Some(actor));
                j.advance_clock(11)?;
                j.owner.quests().drain_quest_encounter_deadlines().await;
                assert_eq!(j.position().await?, start);
                assert_eq!(guardian(&j.owner, spawn).await?, None);
                for _ in 0..2 {
                    j.step(North).await?;
                    assert_eq!(j.position().await?, start);
                    assert_eq!(guardian(&j.owner, spawn).await?, None);
                }
            }
            Ok(())
        },
    )
}
