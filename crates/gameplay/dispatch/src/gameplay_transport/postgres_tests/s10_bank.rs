//! Source-bound bank population through NPC_TALK and the fenced bank writer.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;
use std::time::Duration;

#[test]
fn s10_eva_postgres_bank_deposit_and_withdraw() -> TestResult {
    run_bank_case("eva")
}

#[test]
fn crystal_adrian_postgres_bank_deposit_and_withdraw() -> TestResult {
    run_bank_case("adrian")
}

#[test]
fn crystal_flavius_postgres_bank_deposit_and_withdraw() -> TestResult {
    run_bank_case("flavius")
}

#[test]
fn bank_confirmation_yields_trade_lane_and_retries_first_busy_checkout() -> TestResult {
    run_bank("eva", true)
}

fn run_bank_case(stem: &'static str) -> TestResult {
    run_bank(stem, false)
}

fn run_bank(stem: &'static str, check_busy: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(stem, check_busy).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "S10 bank PostgreSQL thread panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {stem}_bank duration={:?}",
        started.elapsed()
    );
    Ok(())
}

fn scenario(stem: &str, check_busy: bool) -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, &format!("s10_{stem}_bank"), true, false)
                .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        let deps = Dependencies::with_content(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                pin.qualified_room().map_revision_digest(),
                (2, 0, 7),
            ),
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        owner
            .states
            .chat
            .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let at = runtime
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            let placed = runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: format!("oteryn:npc.{stem}"),
                            placements: vec![NpcPlacement {
                                x: u16::try_from(at.x + 1)?,
                                y: u16::try_from(at.y)?,
                                floor: -i8::try_from(at.floor)?,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            EntityRef {
                identity: placed.actors[0].placement_identity(),
                generation: placed.actors[0].actor_local_generation(),
            }
        };
        super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3031", 100)])
            .await?;
        use super::npc_paid_travel_fixtures::{line, talk};
        talk(&owner, &deps, npc, 1, "hi").await?;
        if check_busy {
            use crate::gameplay_transport::{HOLDER_TICKET_REGISTERED, fixture_checkout};
            use crate::gameplay_transport::npc_command::BANK_CONFIRMATION_ENQUEUE;
            use tokio::sync::Notify;
            talk(&owner, &deps, npc, 2, "deposit 20").await?;
            let entered = Arc::new(Notify::new());
            let resume = Arc::new(Notify::new());
            let queued = Arc::new(Notify::new());
            let confirmation = BANK_CONFIRMATION_ENQUEUE.scope(
                (Arc::clone(&entered), Arc::clone(&resume)),
                HOLDER_TICKET_REGISTERED.scope(Arc::clone(&queued), talk(&owner, &deps, npc, 3, "yes")),
            );
            let contention = async {
                entered.notified().await;
                let held = fixture_checkout(h.root.checkout_semantic_pass())?;
                resume.notify_one();
                queued.notified().await;
                assert!(owner.spell_lane.try_acquire().is_some(), "Bank queued with the spell lane held");
                held.run(|_, _| Box::pin(async { Ok(()) })).await
            };
            let (result, returned) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(confirmation, contention)
            }).await?;
            returned?;
            assert_eq!(line(&result?), "You have deposited 20 gold.");
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_npc_bank_confirmations WHERE completed")
                .fetch_one(&h.pool).await?;
            assert_eq!(count, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if stem == "eva" {
            talk(&owner, &deps, npc, 2, "deposit 20").await?;
            let mut blocker = h.pool.begin().await?;
            let blocker_pid: i32 = sqlx::query_scalar(
                "SELECT pg_backend_pid() FROM game_character_roots
                 WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
            )
            .bind(id(41).as_slice())
            .fetch_one(&mut *blocker)
            .await?;
            let waiting = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                         WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
                         AND query LIKE 'SELECT account_id::text, world_id::text FROM game_character_roots%')",
                    )
                    .bind(blocker_pid)
                    .fetch_one(&h.pool)
                    .await?;
                    if blocked {
                        return Ok::<(), sqlx::Error>(());
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            let confirmation = talk(&owner, &deps, npc, 3, "yes");
            tokio::pin!(confirmation);
            tokio::select! {
                result = &mut confirmation => {
                    return Err(format!("confirmation finished before the row-lock wait: {}", line(&result?)).into());
                }
                result = waiting => result??,
            }
            let runtime_available = deps.runtime.try_lock().is_ok();
            blocker.rollback().await?;
            assert_eq!(line(&confirmation.await?), "You have deposited 20 gold.");
            assert!(
                runtime_available,
                "enqueue held the channel runtime during the Character row-lock wait"
            );
        } else {
            for (command, text, expected) in [
                (2, "deposit 0", "You do not have enough gold."),
                (3, "deposit", "How much gold would you like to deposit?"),
                (4, "0", "You do not have enough gold."),
                (5, "20", "Do you want to deposit 20 gold?"),
                (6, "yes", "You have deposited 20 gold."),
            ] {
                owner.clock_origin -= Duration::from_secs(1);
                assert_eq!(
                    line(&talk(&owner, &deps, npc, command, text).await?),
                    expected,
                    "{text}"
                );
            }
        }
        let balance = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT COALESCE(sum(balance),0)::bigint FROM game_account_bank_balances",
            )
            .fetch_one(&h.pool)
            .await
        };
        assert_eq!(balance().await?, 20);
        if stem != "eva" {
            owner.clock_origin -= Duration::from_secs(1);
            assert_eq!(
                line(&talk(&owner, &deps, npc, 7, "withdraw 0").await?),
                "There is not enough gold on your account."
            );
        }
        owner.clock_origin -= Duration::from_secs(1);
        assert_eq!(
            line(&talk(&owner, &deps, npc, 8, "withdraw").await?),
            "How much gold would you like to withdraw?"
        );
        if stem != "eva" {
            assert_eq!(
                line(&talk(&owner, &deps, npc, 9, "0").await?),
                "There is not enough gold on your account."
            );
        }
        assert_eq!(
            line(&talk(&owner, &deps, npc, 10, "5").await?),
            "Do you want to withdraw 5 gold?"
        );
        assert_eq!(balance().await?, 20);
        owner.clock_origin -= Duration::from_secs(1);
        talk(&owner, &deps, npc, 11, "yes").await?;
        assert_eq!(balance().await?, 15);
        let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_bank_entries")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(entries, 2);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
