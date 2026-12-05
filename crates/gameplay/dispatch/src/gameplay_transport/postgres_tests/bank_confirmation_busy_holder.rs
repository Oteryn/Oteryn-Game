//! #3760 r1 item 7 (T7): an NPC bank confirmation whose first holder checkout is refused
//! (`Busy`) is admitted through the real ready-admission loop once the holder is
//! available again, within the admission budget; it is not reported as an unknown outcome.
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

/// The bank writer's ready passes are issued from this file (`issue_ready_semantic_pass`
/// is `#[track_caller]`), so the forced refusal hits the confirmation's own checkout.
const BANK_CHECKOUT_SITE: &str = "durability/bank.rs";

// RED (by trace, not run) on 161607925, the r1 base: `ready_admission.rs` retried only
// `RootNotReady` while `legacy_checkout` mapped a refused checkout to `HolderBusy`, so the
// first refused checkout of `enqueue_npc_bank` returned `BankError::Unavailable` and
// `npc_command.rs` answered `unknown()` instead of "You have deposited 20 gold.".
// GREEN on f296e8b9 already: that commit added the `HolderBusy` arm to the ready loop
// (`ready_admission.rs:58`), so this test does not distinguish f296e8b9 from c16ca5c1.
#[test]
fn bank_confirmation_with_a_busy_first_checkout_is_admitted_when_the_holder_returns()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "bank busy-holder PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED bank_confirmation_busy_holder");
    Ok(())
}

fn scenario() -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "bank_busy_holder", true, false)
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
                            key: "oteryn:npc.eva".to_owned(),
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
        talk(&owner, &deps, npc, 2, "deposit 20").await?;
        // The confirmation's first bank checkout finds the holder busy (another owner keeps
        // it); the holder is available again on the ready loop's next attempt.
        crate::durability::force_checkout_refusals(BANK_CHECKOUT_SITE, 1);
        let started = std::time::Instant::now();
        let confirmation = talk(&owner, &deps, npc, 3, "yes").await?;
        assert_eq!(
            crate::durability::forced_checkout_refusals_left(BANK_CHECKOUT_SITE),
            0,
            "the confirmation never reached the bank checkout"
        );
        assert_eq!(line(&confirmation), "You have deposited 20 gold.");
        assert!(started.elapsed() < crate::durability::ROOT_RECOVERY_WINDOW);
        let balance: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(balance),0)::bigint FROM game_account_bank_balances",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(balance, 20);
        let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_bank_entries")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(entries, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
