use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{FreshAdmissionAuthority, UseCommand},
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;

const CONVERTER: &str = "oteryn:item.tibia.i23722";
const MAGIC: &str = "oteryn:item.tibia.i28525";
const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const CRYSTAL: &str = "oteryn:item.tibia.i3043";
const RUBY: &str = "oteryn:item.tibia.i3030";

fn postgres_case(
    name: &'static str,
    scenario: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "converter PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn inventory(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
         ORDER BY i.definition_production_key, i.quantity",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

async fn charges(h: &Harness) -> TestResult<Option<i32>> {
    Ok(sqlx::query_scalar::<_, i32>(
        "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_optional(&h.pool)
    .await?)
}

fn with_converter(
    name: &str,
    entries: &[(&str, i64)],
    examine: impl AsyncFnOnce(
        &Harness,
        &Dependencies,
        &ComposedFreshAdmission<'_, '_, '_>,
        UseCommand,
    ) -> TestResult,
) -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        super::item_look_fixtures::seed_main_backpack(&h, entries).await?;
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;

        let session = deps.admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?
            .item_fence();
        examine(
            &h,
            &deps,
            &owner,
            UseCommand {
                game_session_id: session,
                command_id: 1,
                item_fence: Some(fence),
            },
        )
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

#[test]
fn automatic_conversion_spends_charges_only_on_exact_stacks_in_carried_order() -> TestResult {
    const NAME: &str = "automatic_conversion_spends_charges_only_on_exact_stacks_in_carried_order";
    postgres_case(NAME, || {
        with_converter(
            NAME,
            &[(MAGIC, 1), (GOLD, 99), (GOLD, 101), (PLATINUM, 99)],
            async |h, deps, owner, command| {
                // Crystal 201189f8 data/scripts/actions/items/magic_gold_converter.lua:13-27.
                // Current Tibia documents exact stacks and 500 charges:
                // https://tibia.fandom.com/wiki/Magic_Gold_Converter
                let toggled = owner
                    .use_item_completion(deps.actor, command, ItemKey::Instance(id(71)))
                    .await
                    .ok_or("magic toggle")?;
                assert_eq!(toggled.disposition, UseDisposition::Committed);
                let before = inventory(h).await?;
                let session = command.game_session_id;
                assert!(owner.tick_magic_converter(session).await);
                assert_eq!(inventory(h).await?, before);
                assert_eq!(charges(h).await?, Some(500));

                sqlx::query("UPDATE game_item_instances SET quantity=100 WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
            .bind(id(72).as_slice()).bind(id(74).as_slice()).execute(&h.pool).await?;
                assert!(owner.tick_magic_converter(session).await);
                assert_eq!(charges(h).await?, Some(499));
                let active = "oteryn:item.tibia.i28526";
                assert_eq!(
                    inventory(h).await?,
                    [
                        (active.to_owned(), 1),
                        (GOLD.to_owned(), 100),
                        (GOLD.to_owned(), 101),
                        (CRYSTAL.to_owned(), 1)
                    ]
                );
                assert!(owner.tick_magic_converter(session).await);
                assert_eq!(charges(h).await?, Some(498));
                assert_eq!(
                    inventory(h).await?,
                    [
                        (active.to_owned(), 1),
                        (GOLD.to_owned(), 101),
                        (PLATINUM.to_owned(), 1),
                        (CRYSTAL.to_owned(), 1)
                    ]
                );
                assert!(owner.tick_magic_converter(session).await);
                assert_eq!(charges(h).await?, Some(498));
                Ok(())
            },
        )
    })
}

#[test]
fn converter_refuses_full_change_destination_and_falls_through_for_missing_or_wrong_items()
-> TestResult {
    const NAME: &str =
        "converter_refuses_full_change_destination_and_falls_through_for_missing_or_wrong_items";
    postgres_case(NAME, || {
        // A platinum downgrade consumes just one coin from its source stack.
        // A full ordinary backpack has no destination for the new gold stack.
        let mut entries = vec![(CONVERTER, 1), (PLATINUM, 2)];
        entries.extend([(RUBY, 1); 18]);
        with_converter(NAME, &entries, async |h, deps, owner, command| {
            let before = inventory(h).await?;
            let attempt = |command_id, source, target| {
                owner.use_coin_converter(
                    deps.actor,
                    UseCommand {
                        command_id,
                        ..command
                    },
                    ItemKey::Instance(id(source)),
                    ItemKey::Instance(id(target)),
                )
            };
            let full = attempt(1, 71, 72)
                .await
                .map_err(|()| "uncertain full-destination outcome")?
                .ok_or("full destination response")?;
            assert_eq!(full.disposition, UseDisposition::NotPossible);
            let reason: i16 = sqlx::query_scalar(
                "SELECT result FROM game_coin_exchange_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=1",
            ).bind(command.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(reason, 4, "durable no-room disposition");

            assert!(
                attempt(2, 254, 72)
                    .await
                    .map_err(|()| "uncertain stale-source outcome")?
                    .is_none()
            );
            assert!(
                attempt(3, 71, 73)
                    .await
                    .map_err(|()| "uncertain wrong-target outcome")?
                    .is_none()
            );
            assert_eq!(inventory(h).await?, before);
            assert_eq!(charges(h).await?, None);
            Ok(())
        })
    })
}

#[test]
fn exhausted_converter_cannot_spend_again_but_original_intent_replays() -> TestResult {
    const NAME: &str = "exhausted_converter_cannot_spend_again_but_original_intent_replays";
    postgres_case(NAME, || {
        with_converter(
            NAME,
            &[("oteryn:item.tibia.i25719", 1), (GOLD, 100), (GOLD, 100)],
            async |h, deps, owner, command| {
                let mut seed = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *seed)
                    .await?;
                sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,1,1)")
                .bind(id(71).as_slice()).execute(&mut *seed).await?;
                seed.commit().await?;
                let attempt = |command_id, target| {
                    owner.use_coin_converter(
                        deps.actor,
                        UseCommand {
                            command_id,
                            ..command
                        },
                        ItemKey::Instance(id(71)),
                        ItemKey::Instance(id(target)),
                    )
                };
                let converted = attempt(1, 72)
                    .await
                    .map_err(|()| "uncertain last charge")?
                    .ok_or("last charge response")?;
                assert_eq!(converted.disposition, UseDisposition::Committed);
                let before = inventory(h).await?;
                assert_eq!(before, [(GOLD.to_owned(), 100), (PLATINUM.to_owned(), 1)]);
                let replay = attempt(1, 72)
                    .await
                    .map_err(|()| "uncertain replay")?
                    .ok_or("replay response")?;
                assert_eq!(replay.disposition, UseDisposition::Committed);
                assert!(
                    attempt(2, 73)
                        .await
                        .map_err(|()| "uncertain exhausted tool")?
                        .is_none()
                );
                assert_eq!(inventory(h).await?, before);
                let spends: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=encode($1,'hex')::uuid",
            ).bind(id(71).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(spends, 1);
                Ok(())
            },
        )
    })
}

#[test]
fn magic_converter_tick_schedules_the_next_scan_after_300_milliseconds() -> TestResult {
    const NAME: &str = "magic_converter_tick_schedules_the_next_scan_after_300_milliseconds";
    postgres_case(NAME, || {
        with_converter(
            NAME,
            &[(MAGIC, 1), (GOLD, 100)],
            async |_h, deps, owner, command| {
                // Crystal 201189f8 data/scripts/actions/items/magic_gold_converter.lua:35-47.
                let toggled = owner
                    .use_item_completion(deps.actor, command, ItemKey::Instance(id(71)))
                    .await
                    .ok_or("magic toggle")?;
                assert_eq!(toggled.disposition, UseDisposition::Committed);
                let before = owner.clock_origin.elapsed().as_millis();
                {
                    let runtime = deps.runtime.lock().await;
                    let mut tick = std::pin::pin!(owner.tick_timed_items());
                    let poll = std::future::poll_fn(|cx| {
                        std::task::Poll::Ready(std::future::Future::poll(tick.as_mut(), cx))
                    })
                    .await;
                    assert!(
                        poll.is_pending(),
                        "the actual owner must park on the runtime census"
                    );
                    let after = owner.clock_origin.elapsed().as_millis();
                    let next = u128::from(
                        owner
                            .states
                            .timed_items
                            .next_tick_ms
                            .load(std::sync::atomic::Ordering::Relaxed),
                    );
                    assert!(
                        (before + 300..=after + 300).contains(&next),
                        "expected 300 ms, observed {}..={} ms",
                        next.saturating_sub(after),
                        next.saturating_sub(before)
                    );
                    drop(runtime);
                    tick.await;
                }
                Ok(())
            },
        )
    })
}
