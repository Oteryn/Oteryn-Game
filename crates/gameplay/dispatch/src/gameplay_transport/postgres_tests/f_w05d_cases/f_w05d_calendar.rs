use super::{
    Dependencies, FreshAdmissionStore, Harness, ReconciledCharacterAuthority, TestResult, debug,
    fresh_fixture, id, planned_world_reset_fixtures, run,
};
use crate::foundation::{ChannelId, WorldId};
use crate::gameplay_transport::connection::UseCommand;
use oteryn_protocol_oteryn::world_event::decode_world_event_state;

#[allow(
    clippy::duplicate_mod,
    reason = "The existing private reset fixture is shared without changing its original mount."
)]
#[path = "../support/world_event/reset_fixture.rs"]
mod reset_fixture;

#[test]
fn f_w05d_reset_commits_seasonal_boundaries_and_rejects_invalid_query() -> TestResult {
    run_calendar(false)
}

#[test]
fn june_world_event_reports_flower_month() -> TestResult {
    run_calendar(true)
}

fn run_calendar(june: bool) -> TestResult {
    let name = if june {
        "june_world_event_reports_flower_month"
    } else {
        "f_w05d_reset_commits_seasonal_boundaries_and_rejects_invalid_query"
    };
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("POSTGRES_CASE_COMPLETED {name} route_less=true");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "w05d_calendar", true, false)
                    .await?;
                let result = exercise(&h, june).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "seasonal reset thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(h: &Harness, june: bool) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (_controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    // Crystal 201189f8 data-global/scripts/lib/a_piece_of_cake_config.lua:121-124,547-553,
    // https://www.tibia.com/news/?subtopic=eventcalendar (Halloween),
    // https://www.tibiawiki.com.br/index.php?oldid=431702 (Christmas).
    // The accepted calendar binds these dates to 06:00 Europe/Berlin.
    let mut saves = vec![
        ("2025-02-20 06:00 Europe/Berlin", None),
        ("2025-02-21 06:00 Europe/Berlin", Some("piece_of_cake")),
        ("2025-02-26 06:00 Europe/Berlin", Some("piece_of_cake")),
        ("2025-02-27 06:00 Europe/Berlin", None),
        ("2025-10-30 06:00 Europe/Berlin", None),
        ("2025-10-31 06:00 Europe/Berlin", Some("halloween")),
        ("2025-11-02 06:00 Europe/Berlin", Some("halloween")),
        ("2025-11-03 06:00 Europe/Berlin", None),
        ("2025-12-11 06:00 Europe/Berlin", None),
        ("2025-12-12 06:00 Europe/Berlin", Some("christmas")),
        ("2025-12-30 06:00 Europe/Berlin", Some("christmas")),
        ("2025-12-31 06:00 Europe/Berlin", None),
    ];
    if june {
        saves.push(("2026-06-15 06:00 Europe/Berlin", None));
    }
    // Only the clock is supplied by the fixture. The reset writer decides and
    // persists the seasonal keys in its own transaction.
    sqlx::query("CREATE TABLE fixture_seasonal_saves(epoch numeric PRIMARY KEY, saved_at timestamptz NOT NULL)")
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO fixture_seasonal_saves VALUES (0, '2025-02-19 06:00 Europe/Berlin')")
        .execute(&h.pool)
        .await?;
    for (index, (instant, _)) in saves.iter().enumerate() {
        sqlx::query("INSERT INTO fixture_seasonal_saves VALUES ($1::int, $2::text::timestamptz)")
            .bind(i32::try_from(index + 1)?)
            .bind(instant)
            .execute(&h.pool)
            .await?;
    }
    sqlx::query("CREATE FUNCTION fixture_seasonal_clock() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            SELECT saved_at INTO STRICT NEW.activated_at FROM fixture_seasonal_saves WHERE epoch=NEW.reset_epoch;
            NEW.reset_month=to_char(NEW.activated_at AT TIME ZONE 'Europe/Berlin','YYYY-MM');
            RETURN NEW;
        END $$")
        .execute(&h.pool)
        .await?;
    sqlx::query(
        "CREATE TRIGGER fixture_seasonal_clock BEFORE INSERT ON game_world_reset_epochs
        FOR EACH ROW EXECUTE FUNCTION fixture_seasonal_clock()",
    )
    .execute(&h.pool)
    .await?;
    let epochs = u64::try_from(saves.len())?;
    reset_fixture::reset_epochs(h, &authority, pin.qualified_room(), world, channel, epochs)
        .await
        .map_err(|error| format!("finalize fixture resets: {error}"))?;
    let decisions: Vec<Vec<String>> = sqlx::query_scalar(
        "SELECT seasonal_event_keys FROM game_world_event_epochs ORDER BY reset_epoch",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        decisions,
        saves
            .into_iter()
            .map(|(_, key)| key.into_iter().collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );

    reset_fixture::admit(h, epochs + 1)
        .await
        .map_err(|error| format!("admit after calendar reset: {error}"))?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = epochs;
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    let command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: crate::gameplay_transport::item_fence_of(current),
    };
    assert!(command.item_fence.is_some());
    let dispatch = crate::gameplay_transport::world_event::dispatch;
    assert_eq!(dispatch(&owner, command, &[0]).await, Some(Err(())));
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_event_query_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 0);
    let payload = dispatch(&owner, command, &[])
        .await
        .ok_or("query reply")?
        .map_err(|()| "valid seasonal query was refused")?;
    let state = decode_world_event_state(&payload).map_err(debug)?;
    assert_eq!(state.reset_epoch, epochs);
    assert_eq!(state.announcement.contains("Flower Month"), june);
    assert!(!state.announcement.contains("Christmas"));
    let stored: Vec<u8> = sqlx::query_scalar("SELECT result FROM game_world_event_query_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(stored, payload);
    Ok(())
}
