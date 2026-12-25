//! A read without a lock says when a poll of a World occurrence has something to write.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::bank_robbery;
use crate::durability::world_event::creature_cycle::{HORSE_STATION, Look, Observation, RECHECK};
use crate::foundation::ScopeOwnershipGeneration;

#[test]
fn a_look_at_the_world_occurrences_agrees_with_their_polls() -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "world_poll_looks", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "world poll look thread failed")??;
    Ok(())
}

/// What a quiet look shows; an error while a write is due.
fn quiet<P>(look: Look<P>) -> Result<Option<P>, &'static str> {
    match look {
        Look::Due => Err("the look is due"),
        Look::Quiet { shown, next } => {
            assert!(next <= RECHECK, "never quiet for longer than the bound");
            Ok(shown)
        }
    }
}

async fn exercise(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let world = scope.world_id();
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    for epoch in [1_i64, 2] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char(clock_timestamp() AT TIME ZONE 'Europe/Berlin','YYYY-MM'))")
            .bind(world.as_bytes().as_slice()).bind(epoch).bind([7u8;32].as_slice()).execute(&h.pool).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    assert!(h.root.world_changes(world, 1).await?.is_some());

    // Bank robbery: no row, a running hour, an open draw, a claimed draw, a dead robber.
    let look = async |epoch, sites| {
        bank_robbery::with_test_roll(
            "thais",
            h.root
                .look_at_bank_robbery(&authority, &h.node, scope, generation, epoch, sites),
        )
        .await
    };
    let poll = async |sites| {
        bank_robbery::with_test_roll(
            "thais",
            h.root
                .poll_bank_robbery(&authority, &h.node, scope, generation, 1, sites),
        )
        .await
    };
    assert!(matches!(look(1, [true; 4]).await?, Look::Due));
    assert!(quiet(look(2, [true; 4]).await?)?.is_none(), "another epoch");
    assert!(poll([true; 4]).await?.is_none());
    assert!(quiet(look(1, [true; 4]).await?)?.is_none(), "the same hour");
    sqlx::query("UPDATE game_bank_robbery_occurrences SET boot_ms=boot_ms-3600000")
        .execute(&h.pool)
        .await?;
    assert!(
        quiet(look(1, [false; 4]).await?)?.is_none(),
        "the draw stays open for a Channel that has the city"
    );
    assert!(matches!(look(1, [true; 4]).await?, Look::Due));
    let robbery = poll([true; 4]).await?.ok_or("robbery")?;
    let shown = quiet(look(1, [true; 4]).await?)?.ok_or("the claimed robbery")?;
    assert_eq!(shown.firing_id, robbery.firing_id);
    assert_eq!(shown.city.key, robbery.city.key);
    assert!(shown.matches(scope, generation));
    sqlx::query("UPDATE game_bank_robbery_occurrences SET state=2")
        .execute(&h.pool)
        .await?;
    assert!(quiet(look(1, [true; 4]).await?)?.is_none(), "killed");

    // The rows behind the World changes.
    let inputs = || {
        h.root
            .observe_world_change_inputs(&authority, &h.node, scope, generation, 1)
    };
    let before = inputs().await?;

    // Horse station: the first row, the stable herd, a new epoch, a paid return.
    let observed = |reset_epoch, qualifying_return| Observation {
        scope,
        generation,
        reset_epoch,
        qualifying_return,
    };
    let look = |reset_epoch, returned| {
        h.root.look_at_world_creature_cycle(
            &authority,
            &h.node,
            HORSE_STATION,
            observed(reset_epoch, returned),
        )
    };
    let poll = |reset_epoch, returned| {
        h.root.poll_world_creature_cycle(
            &authority,
            &h.node,
            HORSE_STATION,
            observed(reset_epoch, returned),
        )
    };
    assert!(matches!(look(1, None).await?, Look::Due));
    let stable = poll(1, None).await?.ok_or("stable herd")?;
    let shown = quiet(look(1, None).await?)?.ok_or("stable herd")?;
    assert_eq!(
        (shown.cycle_generation, shown.wave),
        (stable.cycle_generation, stable.wave)
    );
    assert_eq!(inputs().await?, before, "another table changed");

    sqlx::query(
        "UPDATE game_world_change_counters SET state=state WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    let counted = inputs().await?;
    assert_ne!(counted, before, "a counter was written");
    sqlx::query("INSERT INTO game_world_change_ordered_use(world_id,change_key,reset_epoch,state) VALUES(encode($1,'hex')::uuid,'the_mummy_s_curse',1,'{}')")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    let used = inputs().await?;
    assert_ne!(used, counted, "a shared object was used");

    sqlx::query(
        "UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=encode($1,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    assert_ne!(inputs().await?, used, "the World has a new epoch");
    assert!(quiet(look(1, None).await?)?.is_none());
    assert!(matches!(look(2, None).await?, Look::Due));
    let escaped = poll(2, None).await?.ok_or("escaped herd")?;
    let shown = quiet(look(2, None).await?)?.ok_or("escaped herd")?;
    assert_eq!(shown.wave, escaped.wave);
    let returned = Some(escaped.cycle_generation);
    assert!(matches!(look(2, returned).await?, Look::Due));
    let restored = poll(2, returned).await?.ok_or("restored herd")?;
    let shown = quiet(look(2, returned).await?)?.ok_or("restored herd")?;
    assert_eq!(shown.cycle_generation, restored.cycle_generation);
    Ok(())
}
