use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use super::*;

use crate::foundation::{
    ChannelId, MessageType, ScopeOwnershipGeneration, WorldId, decode_wire_envelope,
};

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use crate::gameplay_transport::connection::{
    ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};

use oteryn_protocol_oteryn::world_event as wire;

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};

#[path = "world_event/reset_fixture.rs"]
pub(super) mod event_fixture;

pub(super) fn scenario_with_consumers(epochs: u64, consumers: bool) -> TestResult {
    scenario_run(epochs, None, consumers, None)
}

pub(super) fn scenario_with_native_deaths(epochs: u64, creature: &'static str, active: bool) -> TestResult {
    scenario_run(epochs, None, false, Some((creature, active)))
}

pub(super) fn scenario_run(epochs: u64, seasonal: Option<&str>, consumers: bool, native_deaths: Option<(&'static str, bool)>) -> TestResult {
    scenario_run_inner(epochs, seasonal, consumers, native_deaths, None, None)
}

pub(super) fn scenario_client(clock: &'static str, announcement: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new().stack_size(256 << 20)
        .spawn(move || scenario_run_inner(2, Some(clock), false, None, Some(announcement), None).map_err(|error| error.to_string()))?
        .join().map_err(|_| "world event client E2E panicked")??;
    Ok(())
}

struct AnnouncementLimits<'a> {
    date: (u8, u8),
    refused: &'a mut Vec<u8>,
}

pub(super) fn announcement_limits(epochs: u64, date: (u8, u8)) -> TestResult<Vec<u8>> {
    let mut refused = Vec::new();
    scenario_run_inner(epochs, None, false, None, None, Some(AnnouncementLimits {
        date, refused: &mut refused,
    }))?;
    Ok(refused)
}

fn scenario_run_inner(epochs: u64, seasonal: Option<&str>, consumers: bool, native_deaths: Option<(&'static str, bool)>, client: Option<&str>, limits: Option<AnnouncementLimits<'_>>) -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "world_event_dispatch", !(consumers || native_deaths.is_some()), false).await?;
        let clock = seasonal.or_else(|| native_deaths.and_then(|(creature, active)| {
            (creature == "werewolf").then_some(if active { "QworldGrimvaleActive" } else { "QworldGrimvaleInactive" })
        }));
        if let Some(limits) = limits.as_ref() {
            let (month, day) = limits.date;
            // Only the fixture's typed calendar date enters the trigger definition.
            let clock_sql = format!("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2024-{month:02}-{day:02} 10:00 Europe/Berlin'; NEW.reset_month=to_char(NEW.activated_at AT TIME ZONE 'Europe/Berlin','YYYY-MM'); RETURN NEW; END $$");
            sqlx::query(sqlx::AssertSqlSafe(clock_sql)).execute(&h.pool).await?;
            sqlx::query("CREATE TRIGGER seasonal_fixture_clock BEFORE INSERT ON game_world_reset_epochs FOR EACH ROW EXECUTE FUNCTION seasonal_fixture_clock()")
                .execute(&h.pool).await?;
        } else if clock.is_some() {
            // Fixture clock set before the real reset writer creates its epoch;
            // admission, publication and mutation guards remain enabled.
            if clock == Some("Flower Month") {
                sqlx::query(
                    "CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$
                     BEGIN
                         NEW.activated_at=game_server_save_at(DATE '2026-06-29' + NEW.reset_epoch::integer);
                         NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM');
                         RETURN NEW;
                     END $$",
                )
                .execute(&h.pool)
                .await?;
            } else if clock == Some("A Piece of Cake") {
                // Business clock matches the historical epoch fixture. T94's
                // actual observation clock remains current: terminal native
                // evidence must not claim a future decision (native.rs:483-484).
                sqlx::query("CREATE OR REPLACE FUNCTION game_cake_now_ms() RETURNS bigint LANGUAGE sql STABLE AS $$ SELECT floor(extract(epoch FROM TIMESTAMPTZ '2026-02-21 10:00 Europe/Berlin')*1000)::bigint $$")
                    .execute(&h.pool).await?;
                sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2026-02-21 10:00 Europe/Berlin'; NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$")
                    .execute(&h.pool).await?;
            } else if matches!(clock, Some("QworldGrimvaleActive" | "QworldGrimvaleInactive")) {
                let clock_sql = if clock == Some("QworldGrimvaleActive") {
                    "CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2026-10-13 10:00 Europe/Berlin'; NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$"
                } else {
                    "CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2026-10-12 10:00 Europe/Berlin'; NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$"
                };
                sqlx::query(clock_sql).execute(&h.pool).await?;
            } else if matches!(clock, Some("The Lightbearer" | "Fafnar")) {
                sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2025-11-11 10:00 Europe/Berlin'; NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$")
                    .execute(&h.pool).await?;
            } else if clock == Some("Christmas with three changes") {
                sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2025-12-13 10:00 Europe/Berlin'; NEW.reset_month='2025-12'; RETURN NEW; END $$")
                    .execute(&h.pool).await?;
            } else if clock == Some("Q115PirateLighthouse") {
                sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=CASE WHEN NEW.reset_epoch=1 THEN TIMESTAMPTZ '2026-12-18 06:00 Europe/Berlin' ELSE TIMESTAMPTZ '2026-12-19 06:00 Europe/Berlin' END; NEW.reset_month=to_char((NEW.activated_at AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM'); RETURN NEW; END $$")
                    .execute(&h.pool).await?;
            } else if clock == Some("Christmas") {
                sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2025-12-12 10:00 Europe/Berlin'; NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$")
                    .execute(&h.pool).await?;
            } else {
                sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN NEW.activated_at=TIMESTAMPTZ '2026-10-31 10:00 Europe/Berlin'; NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$")
                    .execute(&h.pool).await?;
            }
            sqlx::query("CREATE TRIGGER seasonal_fixture_clock BEFORE INSERT ON game_world_reset_epochs FOR EACH ROW EXECUTE FUNCTION seasonal_fixture_clock()")
                .execute(&h.pool).await?;
        }
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let channel = ChannelId::decode(&id(43)).map_err(debug)?;
        assert_eq!(h.root.active_world_event_epoch(world).await?, None);
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            );
        let room = pin.qualified_room();
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        h.root
            .t94_initialize(&authority, "oteryn:game:primary", &mut T94Bootstrap)
            .await?;
        h.root
            .t94_start_world(
                &authority,
                world,
                &Default::default(),
                "oteryn:game:primary",
            )
            .await?;
        event_fixture::reset_epochs(&h, &authority, room, world, channel, epochs).await?;
        if matches!(seasonal, Some("The Lightbearer" | "Fafnar")) {
            use oteryn_gameplay_quests::quest::lightbearer::{BASINS, EVENT};
            let (start, end, deadlines): (i64, i64, Vec<i64>) = sqlx::query_as(
                "SELECT starts_at_ms, ends_at_ms, deadlines_ms FROM game_world_timed_objects
                 WHERE world_id=encode($1,'hex')::uuid AND event_key=$2",
            ).bind(world.as_bytes().as_slice()).bind(EVENT).fetch_one(&h.pool).await?;
            assert_eq!((end-start, deadlines.len()), (96*3_600_000, BASINS));
            assert!(deadlines.iter().all(|&deadline| deadline - start == 3*3_600_000));
            // Shift the persisted event into the live database clock without sleeping.
            sqlx::query("WITH shift AS (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint-$3-60_000 AS delta)
                 UPDATE game_world_timed_objects SET starts_at_ms=starts_at_ms+delta,
                 ends_at_ms=ends_at_ms+delta, rewards_until_ms=rewards_until_ms+delta,
                 deadlines_ms=ARRAY(SELECT deadline+delta FROM unnest(deadlines_ms) AS d(deadline))
                 FROM shift WHERE world_id=encode($1,'hex')::uuid AND event_key=$2")
                .bind(world.as_bytes().as_slice()).bind(EVENT).bind(start).execute(&h.pool).await?;
            if seasonal == Some("Fafnar") {
                // All deadlines cover the end. Keep the successful interval open.
                sqlx::query("UPDATE game_world_timed_objects
                     SET ends_at_ms=starts_at_ms+30_000,
                         deadlines_ms=array_fill(starts_at_ms+30_000,ARRAY[cardinality(deadlines_ms)])
                     WHERE world_id=encode($1,'hex')::uuid AND event_key=$2")
                    .bind(world.as_bytes().as_slice()).bind(EVENT).execute(&h.pool).await?;
            }
        }
        if clock == Some("Q115PirateLighthouse") {
            let rows: Vec<(bool, i64)> = sqlx::query_as(
                "SELECT active,counter FROM game_world_change_states WHERE world_id=encode($1,'hex')::uuid AND change_key='pirate_lighthouse' ORDER BY reset_epoch LIMIT 3",
            ).bind(world.as_bytes().as_slice()).fetch_all(&h.pool).await?;
            assert_eq!(rows, [(true, 0), (false, 0)]);
            assert!(!h.root.world_change_active(world, "pirate_lighthouse").await?);
            return Ok(());
        }
        // The reset decision owns the calendar across every Channel and restart.
        let calendar = h.root.world_change_calendar(world, epochs).await?;
        assert_eq!(h.root.world_change_calendar(world, epochs).await?, calendar);
        assert!(h.root.world_change_calendar(world, epochs + 1).await.is_err());
        let changes = oteryn_gameplay_world_change::daily::roll_calendar(world.as_bytes(), epochs, calendar.0, calendar.1);
        for (key, expected) in [("grimvale", changes.grimvale_full_moon), ("their_masters_voice", changes.their_masters_voice), ("fury_gates", changes.fury_gates.is_some())] {
            assert_eq!(h.root.world_change_active(world, key).await?, expected);
        }
        for _ in 0..16 {
            h.root
                .t94_start_world(
                    &authority,
                    world,
                    &Default::default(),
                    "oteryn:game:primary",
                )
                .await?;
            h.root.t94_produce(&authority).await?;
        }
        let source_count:i64=sqlx::query_scalar("SELECT count(*) FROM game_t94_native_receipts WHERE kind IN('WORLD_CHANGE','DAILY_WORLD_GATE')").fetch_one(&h.pool).await?;
        assert_eq!(source_count, 2 * i64::try_from(epochs)?);
        let publication = h
            .root
            .t94_next(&authority, "world_event_outcome")
            .await?
            .ok_or("T94 native reset publication")?;
        let snapshot = crate::native_admission_source::world_event_outcomes::Snapshot::decode(
            &publication.wire,
        )?;
        let crate::native_admission_source::world_event_outcomes::Snapshot::Event(snapshot) =
            snapshot
        else {
            return Err("T94 family".into());
        };
        assert!(matches!(
            snapshot.event[0].state.as_str(),
            "VOID" | "CLOSED"
        ));
        assert!(snapshot.event[0].outcome.is_empty());
        assert!(!publication.audit.is_empty());
        event_fixture::admit(&h, epochs + 1).await?;
        let mut deps = Dependencies::new()?;
        deps.room = room.clone();
        if consumers || native_deaths.is_some() {
            deps.combat_room = Some(room.clone());
            // Ordinary rat deaths retain their actor slots until respawn. Include the player.
            let capacity = if native_deaths.is_some() {
                16
            } else {
                1 + usize::from(super::qworld_fixtures::consumers::RAT_COUNT)
            };
            planned_world_reset_fixtures::reset_fixture::set_runtime_with_capacity(
                &mut deps, world, channel, &pin, epochs + 1, capacity,
            )?;
        } else {
            set_seasonal_runtime(&mut deps, world, channel, &pin, epochs + 1)?;
        }
        let channel_pin = deps.runtime.lock().await.content_pin().clone();
        let actor = {
            let mut runtime = deps.runtime.lock().await;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            runtime.commit_fresh_session(reservation).map_err(debug)?
        };
        deps.actor = actor;
        deps.admitted.runtime_actor = Some(actor);
        deps.admitted.first_entry = FirstEntryOutcome::Positioned;
        let mut item_fence = fence(1)?.item_fence();
        item_fence.character_lease_generation = 2;
        item_fence.scope_ownership_generation =
            ScopeOwnershipGeneration::new(epochs + 1).map_err(debug)?;
        deps.admitted.item_fence = Some(item_fence);
        if consumers || native_deaths.is_some() {
            let mut runtime = deps.runtime.lock().await;
            runtime.initialize_pinned_test_position(actor, crate::foundation::MovementLocalPosition { x: 2, y: 11, floor: -7 }).map_err(debug)?;
            runtime.bind_attacker_lease(actor, deps.admitted.game_session_id,
                crate::foundation::CharacterLease::new(crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?).map_err(debug)?;
        }

        // Match production first-entry admission: inventory services require the
        // runtime actor to carry the same durable Character lease as its fence.
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                deps.admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(item_fence.character_id.as_bytes())
                        .map_err(debug)?,
                    item_fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        // Announcement queries use the shared owner's closed room gates.
        owner.reset_epoch = h
            .root
            .active_world_event_epoch(world)
            .await?
            .ok_or("active epoch")?;
        deps.initialize(&owner).await;
        if consumers {
            super::qworld_fixtures::consumers::qualify(&h, &mut owner, &mut admitted, actor, channel_pin, room, epochs).await?;
        }

        if let Some((creature, active)) = native_deaths {
            // The committed admission is the source of the wire and spell transport generation.
            let current = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|()| "native death session fence")?
                .ok_or("native death live session")?;
            admitted.item_fence = Some(current.item_fence());
            admitted.continuity.connection_generation = current.connection_generation.get();
            owner.states.spell_states.lock().await.replace_cooldown_transport(
                actor, admitted.game_session_id, admitted.continuity.connection_generation,
            );
            if creature == "spider_nest" {
                super::spider_nest_fixtures::exercise(&h, &owner, &mut admitted, active).await?;
            } else {
                super::qworld_native_deaths_fixtures::exercise(&h, &mut owner, &mut admitted, creature, active).await?;
            }
        }
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        if seasonal == Some("Christmas with three changes") {
            let names = [("fury_gates", "Fury Gates"), ("grimvale", "Grimvale"), ("their_masters_voice", "Their Master's Voice")];
            // Exercise every subset through the real query at the same holiday reset.
            // The test admin sets the daily inputs independently of the seeded draw.
            for mask in (0_u8..8).rev() {
                for (index, (key, _)) in names.iter().enumerate() {
                    let write = sqlx::query("UPDATE game_world_change_states SET active=$1 WHERE world_id=encode($2,'hex')::uuid AND reset_epoch=1 AND change_key=$3")
                        .bind(mask & (1 << index) != 0).bind(world.as_bytes().as_slice()).bind(key).execute(&h.pool).await?;
                    assert_eq!(write.rows_affected(), 1, "{key}");
                }
                let command = crate::gameplay_transport::connection::UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: u64::from(mask) + 1,
                    item_fence: Some(item_fence),
                };
                let reply = crate::gameplay_transport::world_event::dispatch(&owner, command, &[]).await;
                assert!(matches!(&reply, Some(Ok(_))), "world-event query reply for mask {mask}: {reply:?}");
                let bytes = reply.ok_or("world-event reply")?.map_err(|()| "world-event refusal")?;
                let state = wire::decode_world_event_state(&bytes).map_err(debug)?;
                assert_eq!((state.reset_epoch, state.active), (1, true));
                assert!(state.announcement.len() <= wire::MAX_ANNOUNCEMENT_BYTES);
                assert!(state.announcement.contains("Christmas"));
                for (index, (_, name)) in names.iter().enumerate() {
                    assert_eq!(state.announcement.contains(name), mask & (1 << index) != 0, "{name}");
                }
                assert_eq!(crate::gameplay_transport::world_event::dispatch(&owner, command, &[]).await, Some(Ok(bytes)));
            }
            assert_eq!(receipt_count(&h).await?, 8);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if let Some(limits) = limits {
            use crate::durability::{DurabilityError, character_progression::CharacterProgressionError};
            let names = [("fury_gates", "Fury Gates"), ("grimvale", "Grimvale"), ("their_masters_voice", "Their Master's Voice")];
            let masks = 1_u8 << names.len();
            for mask in 0..masks {
                for (index, (key, _)) in names.iter().enumerate() {
                    let updated = sqlx::query("UPDATE game_world_change_states SET active=$1 WHERE world_id=encode($2,'hex')::uuid AND reset_epoch=$3::text::numeric AND change_key=$4")
                        .bind(mask & (1 << index) != 0).bind(world.as_bytes().as_slice()).bind(epochs.to_string())
                        .bind(key).execute(&h.pool).await?;
                    assert_eq!(updated.rows_affected(), 1, "{key}");
                }
                let command = u64::from(mask) + 1;
                match h.root.query_world_event(&authority, &h.node, item_fence, command, epochs).await {
                    Ok(bytes) => {
                        assert!(bytes.len() <= wire::MAX_WORLD_EVENT_RESULT_BYTES);
                        let state = wire::decode_world_event_state(&bytes).map_err(debug)?;
                        assert_eq!(state.reset_epoch, epochs);
                        assert!(state.announcement.len() <= wire::MAX_ANNOUNCEMENT_BYTES);
                        for (index, (_, name)) in names.iter().enumerate() {
                            assert_eq!(state.announcement.contains(name), mask & (1 << index) != 0, "{name}");
                        }
                        assert_eq!(
                            h.root.query_world_event(&authority, &h.node, item_fence, command, epochs).await?,
                            bytes
                        );
                    }
                    Err(CharacterProgressionError::Unavailable(DurabilityError::InvalidStoredState)) => {
                        limits.refused.push(mask);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            assert_eq!(receipt_count(&h).await?, i64::from(masks) - i64::try_from(limits.refused.len())?);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if seasonal == Some("Christmas") {
            santa_present_scenario(&h, &owner, actor, admitted.game_session_id, item_fence).await?;
        }
        if seasonal == Some("A Piece of Cake") {
            cake_baker_scenario(&h, &owner, actor, admitted.game_session_id, item_fence).await?;
        }
        let offered = owner.offered_capabilities();
        assert!(
            offered
                .iter()
                .any(|c| c.id == wire::CAPABILITY_WORLD_EVENT_V1)
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(offered, &[6, 11, 53]).ok_or("capability 53")?;
        if let Some(announcement) = client {
            let mut stale = deps.owner(&h, &authority);
            stale.active_generation = controller.active();
            stale.reset_epoch = epochs + 1;
            client_panel(&h, &stale, admitted, None).await?;
            drop(stale);
            assert_eq!(receipt_count(&h).await?, 0);
            client_panel(&h, &owner, admitted, Some((epochs, announcement))).await?;
            assert_eq!(receipt_count(&h).await?, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let fresh = admitted;

        if seasonal == Some("Flower Month") {
            // Both decisions came from reset finalization. Move only the active
            // pointer so the same fenced session can observe both epochs.
            set_flower_month_test_epoch(&h, world, 1).await?;
            owner.reset_epoch = 1;
            assert_eq!(h.root.world_change_calendar(world, 1).await?, (6, 30));
            let june = exchange(&owner, &mut admitted, &[(1, &[])]).await?;
            let june_state = flower_month_state(&june)?;
            assert_eq!(june_state.reset_epoch, 1);
            assert!(june_state.active);
            assert!(june_state.announcement.contains("Flower Month"));

            set_flower_month_test_epoch(&h, world, 2).await?;
            assert_eq!(h.root.world_change_calendar(world, 2).await?, (7, 1));
            drop(owner);
            owner = deps.owner(&h, &authority);
            owner.active_generation = controller.active();
            owner.reset_epoch = 2;
            admitted = fresh;
            assert_eq!(exchange(&owner, &mut admitted, &[(1, &[])]).await?, june);
            let july = exchange(&owner, &mut admitted, &[(2, &[])]).await?;
            let july_state = flower_month_state(&july)?;
            assert_eq!(july_state.reset_epoch, 2);
            assert!(!july_state.announcement.contains("Flower Month"));
            assert_eq!(receipt_count(&h).await?, 2);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // Malformed query never reaches storage. A valid query commits its exact result.
        let results = exchange(&owner, &mut admitted, &[(1, &[0]), (2, &[])]).await?;
        assert_eq!(results.len(), 2);
        assert_eq!(results[0], (CommandStatus::Rejected, Vec::new()));
        assert_eq!(results[1].0, CommandStatus::Accepted);
        let state = wire::decode_world_event_state(&results[1].1).map_err(debug)?;
        assert_eq!(state.reset_epoch, epochs);
        let expected_active = epochs % 2 == 1 || seasonal.is_some() || changes.their_masters_voice || changes.grimvale_full_moon || changes.fury_gates.is_some();
        assert_eq!(state.active, expected_active);
        assert_eq!(state.announcement.is_empty(), !expected_active);
        for (name, active) in [("Their Master's Voice", changes.their_masters_voice), ("Grimvale", changes.grimvale_full_moon), ("Fury Gates", changes.fury_gates.is_some())] {
            assert_eq!(state.announcement.contains(name), active, "wire world-state decision for {name}");
        }
        if let Some(name) = seasonal {
            assert!(state.announcement.contains(name), "the real query must expose its seasonal producer");
        }
        let stored: Vec<u8> = sqlx::query_scalar(
            "SELECT result FROM game_world_event_query_receipts WHERE command_id=2",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, results[1].1);
        assert_eq!(receipt_count(&h).await?, 1);

        // No negotiated capability => no event bytes or receipt, even for a valid query.
        let mut unsupported = admitted;
        unsupported.continuity.selected_capabilities =
            SelectedCapabilities::select(offered, &[6, 11]).ok_or("base capability")?;
        assert_eq!(
            exchange(&owner, &mut unsupported, &[(3, &[])]).await?,
            [(CommandStatus::Rejected, Vec::new())]
        );
        assert_eq!(receipt_count(&h).await?, 1);

        // Fresh DB reads after reconstructing the runtime owner preserve exact bytes.
        drop(owner);
        let mut restarted = deps.owner(&h, &authority);
        restarted.active_generation = controller.active();
        restarted.reset_epoch = h
            .root
            .active_world_event_epoch(world)
            .await?
            .ok_or("restart epoch")?;
        // The reconstructed fixture owner has no retained ingress. Start with fresh
        // admission continuity and reach the durable receipt IDs in stream order.
        admitted = fresh;
        if native_deaths.is_some() {
            restarted.states.spell_states.lock().await.replace_cooldown_transport(
                actor, admitted.game_session_id, admitted.continuity.connection_generation,
            );
        }
        assert_eq!(
            exchange(&restarted, &mut admitted, &[(1, &[0])]).await?,
            [(CommandStatus::Rejected, Vec::new())]
        );
        let replay = exchange(&restarted, &mut admitted, &[(2, &[]), (3, &[])]).await?;
        assert_eq!(
            replay,
            [
                (CommandStatus::Accepted, stored.clone()),
                (CommandStatus::Accepted, stored.clone())
            ]
        );
        assert_eq!(receipt_count(&h).await?, 2);
        // Same-session retries replay retained terminal truth (SESSION-INGRESS-1).
        assert_eq!(
            exchange(&restarted, &mut admitted, &[(3, &[])]).await?,
            [(CommandStatus::DuplicateReplay, stored)]
        );
        assert_eq!(receipt_count(&h).await?, 2);

        if seasonal == Some("The Lightbearer") {
            sqlx::query("UPDATE game_world_timed_objects SET deadlines_ms[1]=starts_at_ms
                        WHERE world_id=encode($1,'hex')::uuid AND event_key=$2")
                .bind(world.as_bytes().as_slice())
                .bind(oteryn_gameplay_quests::quest::lightbearer::EVENT)
                .execute(&h.pool).await?;
            let failed = exchange(&restarted, &mut admitted, &[(4, &[])]).await?;
            assert_eq!(failed[0].0, CommandStatus::Accepted);
            assert!(!wire::decode_world_event_state(&failed[0].1).map_err(debug)?
                .announcement.contains("The Lightbearer"));
            return Ok(());
        }

        if seasonal == Some("Fafnar") {
            sqlx::query("UPDATE game_world_timed_objects SET rewards_until_ms=ends_at_ms+1
                        WHERE world_id=encode($1,'hex')::uuid AND event_key=$2")
                .bind(world.as_bytes().as_slice())
                .bind(oteryn_gameplay_quests::quest::lightbearer::EVENT)
                .execute(&h.pool).await?;
            let closed = exchange(&restarted, &mut admitted, &[(4, &[])]).await?;
            assert_eq!(closed[0].0, CommandStatus::Accepted);
            assert!(!wire::decode_world_event_state(&closed[0].1).map_err(debug)?
                .announcement.contains("Fafnar"));
            return Ok(());
        }

        // Independently stale connection/lease/scope, wrong identity and missing fence.
        // Start at CommandId 1 so generic outstanding-Bank reconciliation does
        // not consume the stale fence before this mechanic's dispatch boundary.
        for which in 0..7 {
            // Each independent negative starts a fresh fixture ingress at ID 1.
            let mut negative = deps.owner(&h, &authority);
            negative.active_generation = controller.active();
            negative.reset_epoch = epochs;
            let mut forged = fresh;
            let f = forged.item_fence.as_mut().ok_or("fence")?;
            match which {
                0 => {
                    f.connection_generation =
                        crate::foundation::ConnectionGeneration::new(2).map_err(debug)?
                }
                1 => f.character_lease_generation += 1,
                2 => {
                    f.scope_ownership_generation =
                        ScopeOwnershipGeneration::new(epochs + 2).map_err(debug)?
                }
                3 => {
                    f.character_id =
                        crate::domain::CharacterId::from_bytes(id(99)).map_err(debug)?
                }
                4 => {
                    f.runtime_scope = crate::foundation::RuntimeScopeRefV1::channel(
                        WorldId::decode(&id(99)).map_err(debug)?,
                        channel,
                    )
                }
                5 => {
                    f.runtime_scope = crate::foundation::RuntimeScopeRefV1::channel(
                        world,
                        ChannelId::decode(&id(99)).map_err(debug)?,
                    )
                }
                _ => forged.item_fence = None,
            }
            if matches!(which, 0 | 4 | 5) {
                // The connection rejects a controller whose generation or scope
                // disagrees with the actor. Exercise the query's own refusal too.
                assert_eq!(
                    crate::gameplay_transport::world_event::query(
                        &negative,
                        crate::gameplay_transport::connection::UseCommand {
                            game_session_id: forged.game_session_id,
                            command_id: 1,
                            item_fence: forged.item_fence,
                        },
                    )
                    .await,
                    Some(Err(())),
                    "negative fence {which} at epoch {epochs}"
                );
                assert!(
                    exchange_with_end(&negative, &mut forged, &[(1, &[])], true)
                        .await?
                        .is_empty(),
                    "invalid controller {which} emitted a result at epoch {epochs}"
                );
            } else {
                assert_eq!(
                    exchange(&negative, &mut forged, &[(1, &[])]).await?,
                    [(CommandStatus::Rejected, Vec::new())],
                    "negative fence {which} at epoch {epochs}"
                );
            }
        }
        // Stale boot epoch and zero CommandId fail closed at their owning boundaries.
        let mut stale_boot = deps.owner(&h, &authority);
        stale_boot.active_generation = controller.active();
        stale_boot.reset_epoch = epochs + 1;
        let mut stale_boot_session = fresh;
        assert_eq!(
            exchange(&stale_boot, &mut stale_boot_session, &[(1, &[])]).await?,
            [(CommandStatus::Rejected, Vec::new())]
        );
        assert!(
            h.root
                .query_world_event(&authority, &h.node, item_fence, 0, epochs)
                .await
                .is_err()
        );
        assert_eq!(receipt_count(&h).await?, 2);
        // Receipt lookup on a replay still requires the current session generation.
        let mut stale = item_fence;
        stale.character_lease_generation += 1;
        assert!(
            h.root
                .query_world_event(&authority, &h.node, stale, 2, epochs)
                .await
                .is_err()
        );
        // A failed query commit emits no terminal result and leaves its original
        // ingress reservation unresolved; a same-session retry must fail closed.
        sqlx::query("CREATE FUNCTION reject_event_query() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'injected query failure' USING ERRCODE='23514'; END $$").execute(&h.pool).await?;
        sqlx::query("CREATE TRIGGER reject_event_query BEFORE INSERT ON game_world_event_query_receipts FOR EACH ROW EXECUTE FUNCTION reject_event_query()").execute(&h.pool).await?;
        assert!(
            exchange(&restarted, &mut admitted, &[(4, &[])])
                .await?
                .is_empty()
        );
        assert_eq!(admitted.continuity.next_command_id, 5);
        assert_eq!(receipt_count(&h).await?, 2);
        sqlx::query("DROP TRIGGER reject_event_query ON game_world_event_query_receipts")
            .execute(&h.pool)
            .await?;
        assert!(
            exchange(&restarted, &mut admitted, &[(4, &[])])
                .await?
                .is_empty()
        );
        assert_eq!(admitted.continuity.next_command_id, 5);
        assert_eq!(receipt_count(&h).await?, 2);
        drop(restarted);
        let mut restarted = deps.owner(&h, &authority);
        restarted.active_generation = controller.active();
        restarted.reset_epoch = epochs;
        // The reconstructed fixture owner starts a new ingress from its initial
        // admission. Replay durable receipt IDs before retrying the failed ID.
        admitted = fresh;
        assert_eq!(
            exchange(&restarted, &mut admitted, &[(1, &[0])]).await?,
            [(CommandStatus::Rejected, Vec::new())]
        );
        assert_eq!(
            exchange(&restarted, &mut admitted, &[(2, &[]), (3, &[])]).await?,
            replay
        );
        assert_eq!(receipt_count(&h).await?, 2);
        let recovered = exchange(&restarted, &mut admitted, &[(4, &[])]).await?;
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].0, CommandStatus::Accepted);
        assert_eq!(
            wire::decode_world_event_state(&recovered[0].1).map_err(debug)?,
            state
        );
        assert_eq!(receipt_count(&h).await?, 3);
        // Corrupt persisted state with just the event binding missing. Neither
        // channel boot nor real dispatch may synthesize a replacement decision. DAILY-1's
        // reset-history trigger needs the injected epoch to activate after the real ones.
        sqlx::query("INSERT INTO game_world_reset_epochs SELECT world_id,99,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,clock_timestamp(),reset_month FROM game_world_reset_epochs WHERE reset_epoch=0").execute(&h.pool).await?;
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=99")
            .execute(&h.pool)
            .await?;
        assert_eq!(h.root.active_world_reset_epoch(world).await?, Some(99));
        assert!(h.root.active_world_event_epoch(world).await.is_err());
        restarted.reset_epoch = 99;
        assert!(
            exchange(&restarted, &mut admitted, &[(5, &[])])
                .await?
                .is_empty()
        );
        assert_eq!(admitted.continuity.next_command_id, 6);
        assert_eq!(receipt_count(&h).await?, 3);
        sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$1::text::numeric")
            .bind(epochs.to_string())
            .execute(&h.pool)
            .await?;
        deps.loss(&h, 60).await?;
        assert!(matches!(h.root.query_world_event(&authority, &h.node, item_fence, 4, epochs).await,
            Err(crate::durability::character_progression::CharacterProgressionError::AuthorityRejected)));
        assert_eq!(receipt_count(&h).await?, 3);
        eprintln!("WORLD-EVENT-PG: real reset epoch={epochs}, wire/receipt/restart/fences passed");
        drop(restarted);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn client_panel(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: Option<(u64, &str)>,
) -> TestResult {
    use oteryn_client_ui::world_event::{WorldEventPanel, apply_result, panel_text, request};
    use oteryn_dev_client::client_runtime::raw_feature;
    super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let mut panel = WorldEventPanel {
            selected: peer.is_selected(wire::CAPABILITY_WORLD_EVENT_V1),
            ..Default::default()
        };
        let command = request(&mut panel).ok_or("world event query")?;
        let result = raw_feature::send(&mut peer, &command).await?;
        apply_result(&mut panel, &result);
        assert!(!panel.pending);
        if let Some((epoch, announcement)) = expected {
            assert_eq!(result.status, CommandStatus::Accepted);
            let rendered = panel_text(&panel);
            assert!(rendered.contains(&format!("Reset epoch: {epoch}")));
            assert!(rendered.contains(announcement), "{rendered}");
            let stored: Vec<u8> = sqlx::query_scalar("SELECT result FROM game_world_event_query_receipts")
                .fetch_one(&h.pool).await?;
            let durable = wire::decode_world_event_state(&stored).map_err(debug)?;
            assert_eq!(panel.state, Some(durable));
        } else {
            assert_eq!(result.status, CommandStatus::Rejected);
            assert_eq!(panel_text(&panel), "The server refused the world-event query");
            assert!(panel.state.is_none());
        }
        Ok(())
    }).await?;
    Ok(())
}

async fn set_flower_month_test_epoch(h: &Harness, world: WorldId, epoch: u64) -> TestResult {
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=encode($1,'hex')::uuid")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&h.pool).await?;
    Ok(())
}

fn flower_month_state(results: &[(CommandStatus, Vec<u8>)]) -> TestResult<wire::WorldEventState> {
    let [(CommandStatus::Accepted, bytes)] = results else {
        return Err(format!("expected one accepted World Event response, got {results:?}").into());
    };
    wire::decode_world_event_state(bytes).map_err(debug)
}

async fn receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_world_event_query_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u64, &[u8])],
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    exchange_with_end(owner, admitted, commands, false).await
}

async fn exchange_with_end(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    commands: &[(u64, &[u8])],
    expect_control_loss: bool,
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    let mut input = Vec::new();
    for (command_id, payload) in commands {
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: *command_id,
                command_type: wire::COMMAND_TYPE_WORLD_EVENT_QUERY,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend_from_slice(&u32::try_from(frame.len())?.to_be_bytes());
        input.extend_from_slice(&frame);
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(&input).await?;
    client.shutdown().await?;
    let end = tokio::time::timeout(
        Duration::from_secs(30),
        serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS),
    )
    .await?;
    match end {
        ConnectionEnd::AdmittedThenControlLost(current) if expect_control_loss => {
            assert_eq!(
                current.continuity.next_command_id,
                admitted.continuity.next_command_id
            );
            *admitted = current;
        }
        ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) if !expect_control_loss => {
            *admitted = current;
        }
        other => return Err(format!("world event connection ended {other:?}").into()),
    }
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut cursor = 0;
    let mut results = Vec::new();
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let envelope =
            decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            results.push((result.status, result.payload.to_vec()));
        }
        cursor += 4 + length;
    }
    Ok(results)
}

pub(super) struct T94Bootstrap;

impl crate::native_admission_source::account_characters::EpochFence for T94Bootstrap {
    fn read(
        &mut self,
    ) -> Result<u64, crate::native_admission_source::account_characters::FenceUnusable> {
        Ok(0)
    }
    fn persist(
        &mut self,
        _: u64,
    ) -> Result<(), crate::native_admission_source::account_characters::FenceUnusable> {
        Ok(())
    }
}

fn set_seasonal_runtime(
    deps: &mut Dependencies,
    world: WorldId,
    channel: ChannelId,
    pin: &crate::content::NativeEntryContentPin,
    generation: u64,
) -> TestResult {
    let room = pin.qualified_room();
    let start = room.entry_start();
    // Native entry maps use -z; ordinary Channel/NPC movement uses legacy z.
    // Match the production bundle pin boundary (node/serve.rs::bundle_channel_pin),
    // rather than negating an already-native player floor at NPC placement.
    let legacy_floor = start
        .floor
        .checked_neg()
        .ok_or("native fixture floor overflow")?;
    assert!(
        (0..=15).contains(&legacy_floor),
        "source-qualified legacy floor"
    );
    let content = ChannelContentPin::from_activation(
        world,
        generation,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, legacy_floor),
    );
    deps.runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            generation,
            generation,
            &format!("runtime-scope-assignment:{generation}"),
            2,
            content,
        )
        .map_err(debug)?,
    );
    Ok(())
}

async fn santa_present_scenario(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    use crate::foundation::{MovementFacing, NpcPlacement};
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
    use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let book = NpcTalkBook::default().with(
        "oteryn:npc.santa_claus",
        NpcTalkEntry::new("Santa Claus", Some("Merry Christmas!")),
    );
    owner
        .states
        .chat
        .install_npc_talk(std::sync::Arc::new(book));
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let npc_actor = {
        let mut runtime = owner.runtime.lock().await;
        let position = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let npc = runtime
            .place_dynamic_npc(
                "oteryn:npc.santa_claus",
                NpcPlacement {
                    x: u16::try_from(position.x + 1)?,
                    y: u16::try_from(position.y)?,
                    floor: -i8::try_from(position.floor)?,
                    direction: MovementFacing::South,
                },
            )
            .map_err(debug)?;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|visible| visible.actor == npc)
            .ok_or("Santa native actor")?;
        EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    let intent = |text: &str| NpcTalkIntent {
        npc_actor,
        text: text.into(),
    };
    assert_eq!(
        owner
            .npc_talk(actor, command(100), intent("hi"))
            .await
            .disposition,
        NpcIntentDisposition::Ok
    );
    // Constrain only the fixture input, using the real deterministic decision
    // domain: both source branches must be exercised for every content digest.
    // The production NPC caller still performs its own original draws.
    let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
        owner
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest(),
    );
    let mut normal_command = None;
    let mut empty_command = None;
    for candidate in 101_u64..10_101 {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"oteryn:santa-present:v1");
        hash.update(session.as_bytes());
        hash.update(candidate.to_be_bytes());
        hash.update(fence.character_id.as_bytes());
        let occurrence = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
            hash.finalize()[..16].try_into().map_err(debug)?,
        );
        let value = oteryn_simulation_determinism::deterministic_decision_u64(
            &root,
            occurrence,
            "santa.present.chance",
            0,
        )
        .map_err(debug)?;
        if value >= u64::MAX - u64::MAX % 100 {
            continue;
        }
        if value % 100 < 90 {
            normal_command.get_or_insert(candidate);
        } else {
            empty_command.get_or_insert(candidate);
        }
        if normal_command.is_some() && empty_command.is_some() {
            break;
        }
    }
    let normal_command = normal_command.ok_or("fixture normal source branch")?;
    let empty_command = empty_command.ok_or("fixture failed source branch")?;
    let failed = owner
        .npc_talk(actor, command(empty_command), intent("present"))
        .await;
    assert!(
        failed.inventory_changed,
        "native Santa present must change inventory: disposition={:?}, unknown={}, conversation={:?}",
        failed.disposition, failed.unknown, failed.conversation
    );
    assert_eq!(failed.disposition, NpcIntentDisposition::Ok);
    assert!(
        failed.conversation.is_none(),
        "the source fails before its Christmas reply"
    );
    let failed_counts: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_reward_claims WHERE claim_production_key='oteryn:reward-claim.santa-claus-present'),(SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i6510'),(SELECT count(*) FROM game_reward_claim_mint_receipts)").fetch_one(&h.pool).await?;
    assert_eq!(
        failed_counts,
        (0, 1, 1),
        "the source creates its bag before failure and sets no permanent Santa flag"
    );
    let empty_replay = owner
        .npc_talk(actor, command(empty_command), intent("present"))
        .await;
    assert!(empty_replay.inventory_changed);
    assert!(empty_replay.conversation.is_none());
    let empty_bags:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i6510'").fetch_one(&h.pool).await?;
    assert_eq!(
        empty_bags, 1,
        "the same failed-script command never mints twice"
    );
    let gift = owner
        .npc_talk(actor, command(normal_command), intent("present"))
        .await;
    assert!(gift.inventory_changed, "native gift must reach MINT");
    assert_eq!(
        gift.conversation.as_ref().ok_or("gift conversation")?.lines,
        ["Merry Christmas!"]
    );
    let counts: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_reward_claims WHERE claim_production_key='oteryn:reward-claim.santa-claus-present'),(SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i6510'),(SELECT count(*) FROM game_reward_claim_mint_receipts)").fetch_one(&h.pool).await?;
    assert_eq!(counts, (1, 2, 2));
    // Four actual talk intents exhausted this source window. Advance the
    // fixture's existing monotonic clock before replay and a fresh request.
    let mut later = (*owner).clone();
    later.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("fixture monotonic clock")?;
    let replay = later
        .npc_talk(actor, command(normal_command), intent("present"))
        .await;
    assert!(replay.inventory_changed);
    let repeated = later
        .npc_talk(actor, command(20_000), intent("present"))
        .await;
    assert!(!repeated.inventory_changed);
    assert_eq!(
        repeated
            .conversation
            .as_ref()
            .ok_or("once conversation")?
            .lines,
        ["You can't get other present."]
    );
    let after: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_reward_claims WHERE claim_production_key='oteryn:reward-claim.santa-claus-present'),(SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i6510'),(SELECT count(*) FROM game_reward_claim_mint_receipts)").fetch_one(&h.pool).await?;
    assert_eq!(after, counts);
    Ok(())
}

async fn cake_baker_scenario(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    use crate::foundation::{MovementFacing, NpcPlacement};
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::npc_talk::{NpcTalkBook, NpcTalkEntry};
    use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let book = NpcTalkBook::default().with(
        "oteryn:npc.biff_the_baker",
        NpcTalkEntry::new("Biff The Baker", Some("Hello!")),
    );
    owner
        .states
        .chat
        .install_npc_talk(std::sync::Arc::new(book));
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let npc_actor = {
        let mut runtime = owner.runtime.lock().await;
        let position = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let npc = runtime
            .place_dynamic_npc(
                "oteryn:npc.biff_the_baker",
                NpcPlacement {
                    x: u16::try_from(position.x + 1)?,
                    y: u16::try_from(position.y)?,
                    floor: -i8::try_from(position.floor)?,
                    direction: MovementFacing::South,
                },
            )
            .map_err(debug)?;
        let npc = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .find(|visible| visible.actor == npc)
            .ok_or("Biff native actor")?;
        EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[
            ("oteryn:item.tibia.i12143", 100),
            ("oteryn:item.tibia.i12143", 100),
            ("oteryn:item.tibia.i12143", 100),
        ],
    )
    .await?;
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    let intent = |text: &str| NpcTalkIntent {
        npc_actor,
        text: text.into(),
    };
    assert_eq!(
        owner
            .npc_talk(actor, command(100), intent("hi"))
            .await
            .disposition,
        NpcIntentDisposition::Ok
    );
    let delivered = owner.npc_talk(actor, command(101), intent("deliver")).await;
    assert!(
        delivered.inventory_changed,
        "native Baker topic must reach the physical burn owner: disposition={:?}, unknown={}, conversation={:?}",
        delivered.disposition, delivered.unknown, delivered.conversation
    );
    assert_eq!(
        delivered
            .conversation
            .as_ref()
            .ok_or("Baker delivery conversation")?
            .lines,
        ["Wonderful, thank you! You delivered 200 substance(s). (200/200 total delivered)"]
    );
    let progress = owner
        .root
        .cake_world_progress(owner.world_id, owner.reset_epoch)
        .await?
        .ok_or("committed Cake occurrence")?;
    assert_eq!((progress.substances, progress.golems), (200, 0));
    let remaining:i64=sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i12143' AND lifecycle=1").fetch_one(&h.pool).await?;
    assert_eq!(remaining, 100);
    let replay = owner.npc_talk(actor, command(101), intent("deliver")).await;
    assert!(replay.inventory_changed);
    assert_eq!(
        replay
            .conversation
            .as_ref()
            .ok_or("Baker replay conversation")?
            .lines,
        delivered
            .conversation
            .as_ref()
            .ok_or("delivery reply")?
            .lines
    );
    let goal = owner.npc_talk(actor, command(102), intent("deliver")).await;
    assert!(!goal.inventory_changed);
    assert_eq!(
        goal.conversation
            .as_ref()
            .ok_or("Baker goal conversation")?
            .lines,
        ["We already have all the substances we need, thank you though!"]
    );
    let after:i64=sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i12143' AND lifecycle=1").fetch_one(&h.pool).await?;
    let receipts:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records WHERE recipe='oteryn:cake.baker-substances'").fetch_one(&h.pool).await?;
    assert_eq!((after, receipts), (remaining, 1));
    Ok(())
}
