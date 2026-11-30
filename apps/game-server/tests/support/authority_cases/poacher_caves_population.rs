//! The committed World population gates the Game journal checkpoint.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::{
    callbacks, counters::{self, CounterKind, Credit, CreditEvent, CreditOutcome},
};
use crate::foundation::{CharacterId, RuntimeScopeRefV1, ScopeOwnershipGeneration};

#[test]
fn poacher_caves_credits_once_and_admits_game_checkpoint_only_after_save() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime().map_err(fixture::debug)?.block_on(async {
                let h = fixture::Harness::create(admin, "poacher_caves", false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            }).map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "Poacher Caves PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let RuntimeScopeRefV1::Channel { world_id: world, channel_id } = scope else {
        return Err("channel fixture".into());
    };
    for epoch in 1..=3_i64 {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z','2031-06')")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    let day = h.root.world_changes(world, 1).await?.ok_or("initial population")?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(fixture::debug)?;
    let character = CharacterId::decode(&fixture::id(fixture::CHARACTER)).map_err(fixture::debug)?;
    let kind = CounterKind::PoacherCaves;
    let goal = counters::bindings()?.parameters.poacher_caves.kills_to_advance[0];
    let checkpoint = "oteryn:quest-callback/worldchg-m31/poacher_caves/observe-game";
    for seed in 1..=u32::try_from(goal)? {
        let mut occurrence = Vec::new();
        occurrence.extend_from_slice(world.as_bytes());
        occurrence.extend_from_slice(channel_id.as_bytes());
        occurrence.extend_from_slice(&generation.get().to_be_bytes());
        occurrence.extend_from_slice(&seed.to_be_bytes());
        occurrence.extend_from_slice(&1_u64.to_be_bytes());
        let event = CreditEvent {
            source_kind: 1,
            occurrence,
            credits: vec![(kind, Credit::Kill(0))],
            counter_generations: day.counter_generations,
            occurred_at_ms: 100,
            character: Some(character),
        };
        assert_eq!(
            h.root.credit_world_change_event(&authority, &h.node, scope, generation, 1, event.clone()).await?,
            CreditOutcome::Applied { phase_changed: false }
        );
        assert_eq!(
            h.root.credit_world_change_event(&authority, &h.node, scope, generation, 1, event).await?,
            CreditOutcome::AlreadyApplied
        );
    }
    let day = h.root.world_changes(world, 1).await?.ok_or("credited population")?;
    assert_eq!(day.counter_progress[kind.index()][0], goal);
    for (epoch, stage, admits_checkpoint) in [(1_i64, 1, false), (2, 2, true), (3, 3, false)] {
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2 WHERE world_id=encode($1,'hex')::uuid")
            .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
        let epoch = u64::try_from(epoch)?;
        let day = h.root.world_changes(world, epoch).await?.ok_or("current population")?;
        assert_eq!(day.counter_stages[kind.index()], stage);
        let mut tx = h.pool.begin().await?;
        assert_eq!(callbacks::require(&mut tx, world, epoch, checkpoint).await?, admits_checkpoint);
        tx.rollback().await?;
    }
    Ok(())
}
