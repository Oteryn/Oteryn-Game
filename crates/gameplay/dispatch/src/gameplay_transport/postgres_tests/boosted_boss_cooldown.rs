use super::TestResult;
use super::activity_runtime_fixtures::prepare_activity_fixture;
use super::fixture::{Harness, debug, id, run};
use crate::durability::activity_handoff::{
    ActivityEnterOutcome, ActivityHandoffOwner, ActivityRefusal,
};

#[test]
fn boosted_boss_admission_resets_only_older_cooldowns_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("BOOSTED_BOSS_COOLDOWN POSTGRES_CASE_SKIPPED: no admin URL");
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("boosted-boss-cooldown", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "boosted_cooldown", true, false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    const ROOM: &str = "oteryn:boss.boosted_cooldown";
    const BOSS: &str = "oteryn:creature.boosted_cooldown";
    let (evidence, mut request) = prepare_activity_fixture(h).await?;
    request.activity_key = ROOM.into();
    let p = &request.participants[0];
    let character = p.source.character_id.as_bytes().as_slice();
    let world = p.source.runtime_scope.world_id();
    let world = world.as_bytes().as_slice();
    let pin = request.destination_content;
    let time_limit_seconds = i64::try_from(request.time_limit_ms / 1000)?;
    let cell = |c: crate::durability::character_last_position::LastPositionCell| serde_json::json!({"x":c.x,"y":c.y,"floor":c.floor});
    sqlx::query("INSERT INTO game_boss_room_catalogue(boss_key,content_revision,boss_creature_key,minimum_players,maximum_players,minimum_level,cooldown_seconds,time_limit_seconds,lever_positions,room_template_key,reward_key,enabled,template_revision,entry_positions,exit_position,boss_position,after_kill_seconds) VALUES($1,$2,$3,1,1,0,$4,$4,$5,'fixture:boost_room','fixture:reward',true,$6,$7,$8,$9,1)")
        .bind(ROOM).bind(&request.content_revision).bind(BOSS).bind(time_limit_seconds)
        .bind(serde_json::json!([cell(p.source_position.cell)])).bind(&request.template_revision)
        .bind(serde_json::json!([cell(p.destination_cell)])).bind(cell(p.exit_position.cell))
        .bind(cell(p.destination_cell)).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) SELECT encode($1,'hex')::uuid,epoch,$2,'boosted-cooldown-fixture',$2,$3,$4,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char((statement_timestamp() AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM') FROM generate_series(0,1) AS epoch")
        .bind(world).bind(pin.server_artifact_digest.as_slice())
        .bind([0x44_u8;32].as_slice()).bind(pin.coordinate_frame_digest.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world)
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_character_boss_cooldowns VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,0)")
        .bind(character).bind(ROOM).bind(i64::MAX).bind(id(91).as_slice()).execute(&h.pool).await?;

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let owner = ActivityHandoffOwner::new(h.root.clone());
    let account: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(character).fetch_one(&h.pool).await?;
    for selected in [false, true] {
        if selected {
            sqlx::query("INSERT INTO game_world_daily_boosts(world_id,reset_epoch,creature_key,boss_key) VALUES(encode($1,'hex')::uuid,1,'fixture:boosted_creature',$2)")
                .bind(world).bind(BOSS).execute(&h.pool).await?;
            sqlx::query("UPDATE game_character_boss_cooldowns SET reset_epoch=1 WHERE boss_key=$1")
                .bind(ROOM)
                .execute(&h.pool)
                .await?;
        }
        evidence
            .evidence
            .refresh_account(&h.root, &h.node, &account)
            .await
            .map_err(debug)?;
        assert_eq!(
            owner
                .enter_boss_room(&authority, &h.node, request.clone())
                .await?,
            ActivityEnterOutcome::Refused(ActivityRefusal::Cooldown),
            "selected={selected}"
        );
    }

    sqlx::query("UPDATE game_character_boss_cooldowns SET reset_epoch=0 WHERE boss_key=$1")
        .bind(ROOM)
        .execute(&h.pool)
        .await?;
    evidence
        .evidence
        .refresh_account(&h.root, &h.node, &account)
        .await
        .map_err(debug)?;
    let outcome = owner
        .enter_boss_room(&authority, &h.node, request.clone())
        .await?;
    assert!(
        matches!(outcome, ActivityEnterOutcome::Entered(_)),
        "{outcome:?}"
    );
    let stored: (String, i64) = sqlx::query_as("SELECT c.reset_epoch::text,c.available_at-a.opened_at FROM game_character_boss_cooldowns c JOIN game_boss_room_activities a USING (admission,boss_key) WHERE c.character_id=encode($1,'hex')::uuid AND c.boss_key=$2")
        .bind(character).bind(ROOM).fetch_one(&h.pool).await?;
    assert_eq!(stored, ("1".into(), i64::try_from(request.time_limit_ms)?));
    Ok(())
}
