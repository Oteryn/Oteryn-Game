//! The existing fenced World owner serializes contributions and persists the breach.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::counters::{CounterKind, Credit, CreditEvent, CreditOutcome};
use crate::foundation::{CharacterId, ScopeOwnershipGeneration};

#[test]
fn nimmersatt_postgres_two_contributors_replay_and_expire() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime().map_err(fixture::debug)?.block_on(async {
                let h = fixture::Harness::create(admin, "nimmersatt_breach", false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            }).map_err(fixture::debug)
        })?
        .join().map_err(|_| "Nimmersatt PostgreSQL case thread failed")??;
    Ok(())
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let world = scope.world_id();
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let kind = CounterKind::Nimmersatt;
    let mut epoch = 1_u64;
    while oteryn_gameplay_world_change::counter::CounterState::new(kind, epoch, false).stage == 0 {
        epoch += 1;
        assert!(epoch <= 366, "no invasion in the first year");
    }
    let next = epoch + 1;
    for (save, activated) in [(epoch, "2031-06-13T12:00:00Z"), (next, "2031-06-14T12:00:00Z")] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,$4::text::timestamptz,'2031-06')")
            .bind(world.as_bytes().as_slice()).bind(save.to_string()).bind([7u8;32].as_slice()).bind(activated).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric)")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex) SELECT encode($2,'hex')::uuid,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Second Invader',sex FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fixture::id(fixture::CHARACTER).as_slice()).bind(fixture::id(82).as_slice()).execute(&h.pool).await?;

    let day = h.root.world_changes(world, epoch).await?.ok_or("current invasion")?;
    assert_eq!(day.counter_stages[kind.index()], 1);
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(fixture::debug)?;
    let event = |ordinal: u64| -> fixture::TestResult<CreditEvent> {
        let mut occurrence = [78; 16].to_vec();
        occurrence.extend_from_slice(&ordinal.to_be_bytes());
        let character = if ordinal.is_multiple_of(2) { 82 } else { fixture::CHARACTER };
        Ok(CreditEvent {
            source_kind: 2,
            occurrence,
            credits: vec![(kind, Credit::BreachHit)],
            counter_generations: day.counter_generations,
            occurred_at_ms: 0,
            character: Some(CharacterId::decode(&fixture::id(character)).map_err(fixture::debug)?),
        })
    };
    let credit = |event| {
        h.root.credit_world_change_event(&authority, &h.node, scope, generation, epoch, event)
    };
    // Independent receipts for two Characters against one World counter.
    let (one, two) = tokio::join!(credit(event(1)?), credit(event(2)?));
    assert_eq!(one?, CreditOutcome::Applied { phase_changed: false });
    assert_eq!(two?, CreditOutcome::Applied { phase_changed: false });
    assert_eq!(credit(event(1)?).await?, CreditOutcome::AlreadyApplied);
    let partial = h.root.world_changes(world, epoch).await?.ok_or("partial invasion")?;
    assert_eq!(partial.counter_progress[kind.index()][0], 2);

    let mut ordinal = 3;
    loop {
        let outcome = credit(event(ordinal)?).await?;
        if outcome == (CreditOutcome::Applied { phase_changed: true }) {
            break;
        }
        assert_eq!(outcome, CreditOutcome::Applied { phase_changed: false });
        ordinal += 1;
        assert!(ordinal <= 100);
    }
    let cleared = h.root.world_changes(world, epoch).await?.ok_or("breached invasion")?;
    assert_eq!(cleared.counter_progress[kind.index()][0], ordinal);
    assert_eq!(cleared.counter_stages[kind.index()], 2);
    assert_eq!(credit(event(ordinal + 1)?).await?, CreditOutcome::Refused);

    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=encode($1,'hex')::uuid")
        .bind(world.as_bytes().as_slice()).bind(next.to_string()).execute(&h.pool).await?;
    let expired = h.root.world_changes(world, next).await?.ok_or("next save")?;
    assert_eq!(expired.counter_stages[kind.index()], 0);
    assert_eq!(expired.counter_progress[kind.index()], [0; 3]);
    assert_eq!(credit(event(ordinal + 2)?).await?, CreditOutcome::Refused);
    Ok(())
}
