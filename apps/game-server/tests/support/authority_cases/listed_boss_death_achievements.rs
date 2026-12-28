//! A pending death keeps the achievements Content lists for its creature until they settle.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::account_achievement::{
    BossDeathAchievementRecipient, BossDeathAchievementWork, BossDeathAchievements,
};
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, CreatureDeathOccurrenceKey, NodeId,
};

const BIBBY: &str = "oteryn:achievement/bibby_s_bloodbath";

#[test]
fn a_listed_boss_death_settles_its_achievement_once() -> fixture::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "listed_boss_death", true).await?;
                    let result = settle(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "listed boss death thread failed")??;
    Ok(())
}

async fn make_session_current(h: &fixture::Harness) -> fixture::TestResult {
    sqlx::query("INSERT INTO game_durability_fresh_admission_receipts SELECT '\\x01'::bytea || decode(repeat('00',32),'hex'),game_session_id,account_id,character_id,world_id,runtime_scope_channel_id,character_lease_generation,scope_ownership_generation,1,current_transport_ref,1,'{}',1 FROM game_durability_reconnect_sessions ON CONFLICT DO NOTHING")
        .execute(&h.pool).await?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2,control_loss_epoch=NULL,original_grace_deadline=NULL,predecessor_generation=NULL,fresh_replay_key='\\x01'::bytea || decode(repeat('00',32),'hex')")
        .execute(&h.pool).await?;
    Ok(())
}

fn death() -> fixture::TestResult<CreatureDeathOccurrenceKey> {
    let world = fixture::scope()?.world_id();
    let channel = ChannelId::decode(&fixture::id(fixture::CHANNEL)).map_err(fixture::debug)?;
    let node = NodeId::decode(&fixture::id(1)).map_err(fixture::debug)?;
    let home = (32622, 31826, 7);
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        node,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        ChannelContentPin::from_activation(world, 1, [7; 32], [7; 32], [7; 32], [7; 32], home),
    )
    .map_err(fixture::debug)?;
    runtime
        .begin_activation_spawn_sources(vec![(
            vec![(
                home,
                90_000,
                "oteryn:creature.bibby_bloodbath".to_owned(),
                1200,
                false,
            )],
            5_000,
        )])
        .map_err(fixture::debug)?;
    runtime
        .realize_activation_spawn_window(0)
        .map_err(fixture::debug)?;
    let (_, _, actor) = runtime.spawn_point_creatures()[0];
    let actor = actor.ok_or("native Bibby actor")?;
    runtime
        .commit_monster_lab_damage(actor, b"bibby-lethal", 1200)
        .map_err(fixture::debug)?;
    let mut owner = runtime.borrow_combat_death();
    let receipt = owner
        .committed_lethal_receipt(actor)
        .map_err(fixture::debug)?;
    owner
        .project_committed_lethal(receipt)
        .map_err(fixture::debug)?;
    Ok(owner.projected_death(actor).map_err(fixture::debug)?.0)
}

async fn settle(h: &fixture::Harness) -> fixture::TestResult {
    make_session_current(h).await?;
    let fence = fixture::fence(1)?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let death = death()?;
    let work = BossDeathAchievementWork {
        boss: BossDeathAchievements::Listed(vec![BIBBY.to_owned()]),
        recipients: vec![BossDeathAchievementRecipient {
            character_id: fence.character_id,
            session: fence.game_session_id,
            lease_generation: fence.character_lease_generation,
        }],
    };
    let mut tx = h.pool.begin().await?;
    work.retain(&mut tx, death).await?;
    tx.commit().await?;
    let pending: Vec<(i16, Vec<String>)> =
        sqlx::query_as("SELECT boss,awards FROM game_boss_death_achievement_pending")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(pending, [(4, vec![BIBBY.to_owned()])]);
    // The second call is the retry after a lost commit reply.
    for _ in 0..2 {
        h.root
            .grant_boss_death_achievements(&authority, &h.node, death, work.clone())
            .await?;
        let held: Vec<String> =
            sqlx::query_scalar("SELECT achievement_key FROM game_account_achievements")
                .fetch_all(&h.pool)
                .await?;
        assert_eq!(held, [BIBBY]);
        let left: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_boss_death_achievement_pending")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(left, 0);
    }
    // The proof for a Character sold in between names the achievements of the row.
    let guarded: bool = sqlx::query_scalar(
        "SELECT pg_get_functiondef('game_account_achievement_request_guard()'::regprocedure) LIKE '%ANY(p.awards)%'",
    ).fetch_one(&h.pool).await?;
    assert!(guarded);
    // A listed death without its achievements could never settle, so the table refuses it.
    assert!(
        sqlx::query("INSERT INTO game_boss_death_achievement_pending(scope_key,death,generation,boss,recipients) VALUES(decode(repeat('00',33),'hex'),decode(repeat('00',52),'hex'),1,4,'[]')")
            .execute(&h.pool).await.is_err()
    );
    Ok(())
}
