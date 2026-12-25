//! The channel's copies on the SWING path: a warm swing reads nothing, and a change of each
//! input through its writer is used by the next swing.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove};
use super::owner_swing_fixtures::{
    Case, Fight, SWORD, cold, copied_arrows, health, second_stack, seed_items, stored_arrows, swing,
};
use crate::durability::DurabilityRoot;
use crate::durability::observe_passes;
use crate::gameplay_transport::actor_spell::TrainingSave;
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::fixture_checkout;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue;
use oteryn_gameplay_quests::quest::task_board::{
    self as board,
    full::{BountyBoard, BountyStatus, BountyTask, TaskBoardData},
};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use std::sync::atomic::Ordering::Relaxed;

const RAT: &str = "oteryn:creature.rat";
const RAT_HEALTH: i64 = 1_000_000;

#[test]
fn owner_copy_melee_swings_follow_every_writer_postgres() -> TestResult {
    run_case("owner-copy-melee", Case::Melee)
}

#[test]
fn owner_copy_quiver_shots_follow_the_stored_count_postgres() -> TestResult {
    run_case("owner-copy-quiver", Case::Quiver)
}

#[test]
fn ranged_shots_leave_the_bow_behind_eight_waiting_owners_postgres() -> TestResult {
    run_case("owner-copy-crowded", Case::Crowded)
}

#[test]
fn owner_copy_wand_swings_make_no_pass_postgres() -> TestResult {
    run_case("owner-copy-wand", Case::Wand)
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_with_stack(name, scenario_thread::LARGE_STACK_BYTES, move || {
        scenario(case)
    })
}

fn scenario(case: Case) -> TestResult {
    world_scenario!(
        "owner_copy_swings",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            seed_items(&h, case).await?;
            step_west(&mut owner, actor, session).await?;
            assert_eq!(step_west(&mut owner, actor, session).await?, TRADE_CELL);
            let now = owner.owner_now();
            let rat = {
                let mut runtime = owner.runtime.lock().await;
                let rat = runtime
                    .realize_native_qualification_spawn(pin.clone(), RAT, RAT_CELL)
                    .map_err(debug)?
                    .actor;
                runtime
                    .set_test_creature_health(rat, RAT_HEALTH)
                    .map_err(debug)?;
                let target = EntityRef {
                    identity: rat.placement_identity(),
                    generation: rat.actor_local_generation(),
                };
                assert_eq!(
                    owner.states.attack.lock().await.set_target(
                        &runtime,
                        Some(&room),
                        actor,
                        session,
                        now,
                        Some(target),
                        1,
                    ),
                    AttackIntentDisposition::Ok
                );
                rat
            };
            let fight = Fight {
                actor,
                session,
                rat,
                fence,
            };
            let outcome = match case {
                Case::Melee => melee(&h, &mut owner, fight).await,
                Case::Quiver => quiver(&h, &mut owner, fight).await,
                Case::Crowded => crowded(&h, &mut owner, fight).await,
                Case::Wand => wand(&h, &mut owner, fight).await,
            };
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            let cleanup = h.cleanup().await;
            outcome?;
            eprintln!("POSTGRES_COMPLETED owner copy swings");
            cleanup
        }
    )
}

/// The next proof keeps the copies and eight swings hit without one root pass.
async fn warm(owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    prove(owner).await?;
    let before = health(owner, fight).await?;
    for turn in 0..8 {
        assert_eq!(swing(owner, fight).await?, (0, 0), "warm swing {turn}");
    }
    assert!(health(owner, fight).await? < before, "the warm swings hit");
    Ok(())
}

/// Swings without one weapon refresh: a dropped copy keeps the last weapon, a changed one ends
/// it before the next swing.
async fn held_weapon(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    use crate::gameplay_transport::owner_copy::{Part, Whose};
    let copies = &owner.states.owner_copies;
    let drained = async |owner: &mut Owner<'_, '_, '_>| -> TestResult<u64> {
        let before = health(owner, fight).await?;
        owner.clock_origin -= Duration::from_secs(3);
        owner.drain_auto_attacks_at(owner.owner_now()).await;
        Ok(before.saturating_sub(health(owner, fight).await?))
    };
    copies.drop_part(Whose::Session(fight.session), Part::Commanded);
    let mut dealt = 0;
    for _ in 0..8 {
        dealt += drained(owner).await?;
    }
    assert!(dealt > 0, "swings without a refresh for 24 s");
    // Another writer changes the worn equipment and names nothing.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_equipment_state SET revision=revision+1 WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    prove(owner).await?;
    for _ in 0..8 {
        assert_eq!(drained(owner).await?, 0, "no swing with the old weapon");
    }
    swing(owner, fight).await?;
    warm(owner, fight).await?;
    displays(owner, fight).await
}

/// A look, an inspection, a step requirement and the skill display use the held equipment and
/// its imbuements without a pass, and the stored rows as soon as the copy is dropped.
async fn displays(owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    use crate::gameplay_transport::owner_copy::{Part, Whose};
    let Fight { actor, session, .. } = fight;
    let (held, passes) = observe_passes(owner.worn_equipment(actor, session)).await;
    assert_eq!(passes, 0, "a proven copy needs no pass");
    let (shown, passes) = observe_passes(owner.read_displayed_effects(actor, session)).await;
    assert_eq!(passes, 0, "the skill display uses the same copy");
    let shown = shown.map_err(debug)?.ok_or("displayed effects")?;

    owner
        .states
        .owner_copies
        .drop_part(Whose::Session(session), Part::Worn);
    let (stored, passes) = observe_passes(owner.worn_equipment(actor, session)).await;
    assert!(passes > 0, "a dropped copy is read again");
    let stored = stored.ok_or("stored equipment")?;
    assert!(held.ok_or("held equipment")? == stored);
    let (read, passes) = observe_passes(owner.read_displayed_effects(actor, session)).await;
    assert!(passes > 0, "without a copy the display reads the rows");
    let read = read.map_err(debug)?.ok_or("read effects")?;
    assert!(shown.5 == stored && read.5 == stored);
    assert!(shown.6 == read.6, "the same imbuements");
    Ok(())
}

async fn melee(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    let Fight { actor, session, .. } = fight;
    let catalogue = ProductionProficiencyCatalogue::embedded().ok_or("proficiency catalogue")?;
    owner.proficiency_catalogue = Some(Arc::clone(&catalogue));
    seed_bounty(h, owner, session).await?;
    cold(owner, fight).await?;
    warm(owner, fight).await?;

    // Premium access: every cast and every second refresh it, and only the first one reads.
    assert!(owner.states.owner_copies.access(session).is_none());
    let access = owner.refresh_spell_access(actor, session).await;
    for (turn, reads) in [(0, true), (1, false), (2, false)] {
        let held = owner.states.owner_copies.access(session).is_some();
        let (applied, passes) =
            observe_passes(owner.apply_refreshed_spell_access(actor, session, &access, None, None))
                .await;
        applied.map_err(debug)?;
        assert_eq!(passes > 0, reads && !held, "access refresh {turn}");
        prove(owner).await?;
        assert!(owner.states.owner_copies.access(session).is_some());
    }

    // Party bonuses: the projection of this second says that the player has no party, so the
    // evaluation after it reads nothing.
    assert!(owner.refresh_source_party_presence(actor, session).await);
    let (_, passes) = observe_passes(owner.refresh_source_party_serene(actor, session)).await;
    assert_eq!(passes, 0, "Serene without a party");

    // Worn equipment: a sword from the backpack replaces the bare fists.
    let equipped = move_equipment(
        owner,
        actor,
        UseCommand {
            game_session_id: session,
            command_id: 1,
            item_fence: Some(fight.fence),
        },
        EquipmentMove::Equip {
            item: ItemKey::Instance(id(90)),
            to: EquipmentSlot::RightHand,
        },
    )
    .await;
    assert_eq!(equipped, EquipmentMoveResult::Committed);
    prove(owner).await?;
    assert!(owner.states.owner_copies.swing(session).is_none());
    assert!(swing(owner, fight).await?.0 > 0);
    let copy = owner
        .states
        .owner_copies
        .swing(session)
        .ok_or("sword copy")?;
    assert!(
        copy.worn
            .equipment()
            .items
            .iter()
            .any(|item| item.item_instance_id == id(90))
    );
    warm(owner, fight).await?;
    held_weapon(h, owner, fight).await?;

    // Weapon proficiency: kills train the live track, and the saver stores it.
    {
        let mut sessions = owner
            .states
            .proficiencies
            .lock()
            .map_err(|_| "proficiency states")?;
        let state = sessions.entry(session).or_default();
        let mut track = catalogue.empty_track(SWORD).ok_or("sword track")?;
        track.progress = 100;
        state.install_track(SWORD, track);
        state.pending_progress.insert(SWORD.to_owned(), 100);
        state.dirty_since = Some(0);
    }
    assert_eq!(
        owner.save_weapon_proficiency(actor, session, true).await,
        TrainingSave::Saved
    );
    let kept = owner.states.owner_copies.swing(session);
    assert!(kept.is_none_or(|copy| !copy.proficiency));
    assert!(swing(owner, fight).await?.0 > 0);
    let copy = owner.states.owner_copies.swing(session);
    assert!(copy.is_some_and(|copy| copy.proficiency));
    let progress = owner
        .states
        .proficiencies
        .lock()
        .map_err(|_| "proficiency states")?
        .get(&session)
        .and_then(|state| state.track(SWORD))
        .map(|track| track.progress);
    assert_eq!(progress, Some(100));
    warm(owner, fight).await?;

    // Talisman: one credited kill leaves the elite bounty one kill short of its dust.
    let dust = |owner: &Owner<'_, '_, '_>| {
        owner
            .states
            .owner_copies
            .swing(session)
            .and_then(|copy| copy.talisman)
            .map(|talisman| talisman.completion_dust(RAT))
    };
    assert_eq!(dust(owner), Some(0));
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence read")?
        .ok_or("quest fence")?;
    assert!(owner.credit_task_board_kill(fence, RAT, id(60)).await);
    assert_eq!(dust(owner), None, "the credited kill drops the talisman");
    let (read, swung) = swing(owner, fight).await?;
    assert!(read + swung > 0);
    assert_eq!(dust(owner), Some(7));
    warm(owner, fight).await
}

/// An accepted elite bounty of two rats, as historical input. The credit goes through the
/// production writer.
async fn seed_bounty(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult {
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(board::extend(lowered.catalogue()).map_err(debug)?));
    sqlx::query("SELECT game_world_reset_initialize(world_id,server_artifact_digest,'owner-copy-swings',server_artifact_digest,client_artifact_digest,frame_binding_digest,'TIBIA_SERVER_SAVE_BERLIN_06',1) FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    owner.refresh_quest_session(session, true).await;
    let data = TaskBoardData {
        bounty: BountyBoard {
            state: BountyStatus::Active,
            active: Some(BountyTask {
                content_generation: None,
                rarity_bonus_raised_grade: None,
                elite: true,
                dust: 7,
                race: RAT.into(),
                required: 2,
                current: 0,
                experience: 1850,
                points: 25,
                grade: 0,
                difficulty: 0,
                slot: 0,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let seeded = sqlx::query("INSERT INTO game_character_task_boards(character_id,world_id,body,committed_character_revision,cause_id,cause_ordinal) SELECT character_id,encode($2,'hex')::uuid,$3,character_revision,encode($4,'hex')::uuid,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(serde_json::to_value(data)?)
        .bind(session.as_bytes().as_slice()).execute(&mut *tx).await?;
    assert_eq!(seeded.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn wand(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    cold(owner, fight).await?;
    warm(owner, fight).await?;
    // A writer outside the channel names no row. The next proof, once per second, drops all.
    let mut tx = h.pool.begin().await?;
    let character = crate::foundation::CharacterId::decode(fight.fence.character_id.as_bytes())
        .map_err(debug)?;
    let raised =
        crate::durability::session_end::raise_external_revision(&mut tx, character).await?;
    assert_eq!(raised, 1);
    tx.commit().await?;
    prove(owner).await?;
    assert!(owner.states.owner_copies.swing(fight.session).is_none());
    assert!(
        swing(owner, fight).await?.0 > 0,
        "the copies are read again"
    );
    warm(owner, fight).await
}

async fn quiver(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    let session = fight.session;
    cold(owner, fight).await?;
    assert_eq!(stored_arrows(h).await?, 98, "both swings shot");
    let shown = &owner.states.tutorial_sessions;
    assert!(shown.take_inventory_changed(session));

    // The own shots hand their exact count over: no copy is read again, and each proof agrees.
    for left in [97, 96, 95] {
        assert_eq!(swing(owner, fight).await?.0, 0, "the loadout is not read");
        assert_eq!(stored_arrows(h).await?, left);
        assert!(
            owner
                .states
                .tutorial_sessions
                .take_inventory_changed(session),
            "the client is told of the spent arrow"
        );
        assert_eq!(copied_arrows(owner, session), Some(left));
        prove(owner).await?;
        assert_eq!(copied_arrows(owner, session), Some(left));
    }

    // Another writer takes ten arrows. The payment refuses the old count until a proof sees it.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_instances SET quantity=quantity-10,state_revision=state_revision+1 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(74).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    swing(owner, fight).await?;
    assert_eq!(stored_arrows(h).await?, 85, "a stale count pays no shot");
    prove(owner).await?;
    assert_eq!(copied_arrows(owner, session), None);
    assert!(swing(owner, fight).await?.0 > 0);
    assert_eq!(stored_arrows(h).await?, 84);
    assert_eq!(copied_arrows(owner, session), Some(84));

    // A payment without an answer leaves no copy; the next shot reads the stored count.
    // The paid shot above told the client already; only the receipt can tell it again.
    assert!(
        owner
            .states
            .tutorial_sessions
            .take_inventory_changed(session)
    );
    crate::gameplay_transport::attack::ranged::lose_shot_ack_for(session);
    swing(owner, fight).await?;
    assert_eq!(stored_arrows(h).await?, 83);
    assert_eq!(copied_arrows(owner, session), None);
    match owner.try_spell_lane_permit().await.checkout_outcome() {
        crate::durability::CheckoutOutcome::Acquired(permit) => drop(permit),
        _ => return Err("the unknown payment was not resolved".into()),
    }
    assert!(
        owner
            .states
            .tutorial_sessions
            .take_inventory_changed(session),
        "a payment found by its receipt is told too"
    );
    assert!(swing(owner, fight).await?.0 > 0);
    assert_eq!(stored_arrows(h).await?, 82);
    assert_eq!(copied_arrows(owner, session), Some(82));

    // Every shot, the refused and the unknown one too, named one item: the second stack of the
    // same arrow was never written.
    assert_eq!(second_stack(h).await?, (7, "1".to_owned()));

    // The last arrow ends its stack. The next shot takes one arrow from the other item.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_instances SET quantity=1,state_revision=state_revision+1 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(74).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    prove(owner).await?;
    swing(owner, fight).await?;
    assert_eq!(stored_arrows(h).await?, 0);
    assert_eq!(second_stack(h).await?, (7, "1".to_owned()));
    swing(owner, fight).await?;
    assert_eq!(stored_arrows(h).await?, 0, "an ended stack pays nothing");
    assert_eq!(second_stack(h).await?, (6, "2".to_owned()));

    // A session that comes back starts without copies and pays from the stored item.
    owner.states.owner_copies.forget(session);
    swing(owner, fight).await?;
    assert_eq!(second_stack(h).await?, (5, "3".to_owned()));
    Ok(())
}

/// What the crowd did with the write connection: the passes it ended, and whether one runs now.
#[derive(Default)]
struct Crowd {
    served: std::sync::atomic::AtomicU32,
    holds: std::sync::atomic::AtomicBool,
}

/// One owner that always waits for the write connection with a place in its queue.
async fn keep_busy(root: &DurabilityRoot, crowd: &Crowd) -> TestResult {
    loop {
        let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
        let place = root.holder_waiter_by(deadline).ok_or("a queue place")?;
        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                return Err("a waiting owner was never served".into());
            }
            root.wait_holder_turn(now, deadline).await;
            if let Ok(pass) = fixture_checkout(root.checkout_semantic_pass()) {
                crowd.holds.store(true, Relaxed);
                pass.run(|_, _| {
                    Box::pin(async {
                        tokio::time::sleep(Duration::from_millis(2)).await;
                        Ok(())
                    })
                })
                .await?;
                crowd.holds.store(false, Relaxed);
                crowd.served.fetch_add(1, Relaxed);
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        drop(place);
    }
}

/// Waits until the Channel's own task has paid a shot the combat tick could not make.
async fn paid(h: &Harness, owner: &Owner<'_, '_, '_>, fight: Fight, left: i64) -> TestResult {
    let shot = async {
        while stored_arrows(h).await? != left
            || owner.states.attack.lock().await.shot_in_flight(fight.actor)
        {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        TestResult::Ok(())
    };
    tokio::select! {
        shot = tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, shot) => shot
            .map_err(|_| format!("no shot left the bow, {left} arrows expected"))?,
        () = owner.run_starved_swings() => Err("the scope's swing task ended".into()),
    }
}

/// The combat tick is background work in a player's connection: it returns at once while the
/// write connection is busy. Its shots must still be paid and hit while eight owners with a
/// place in the queue keep the write connection busy without a gap.
async fn crowded(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    cold(owner, fight).await?;
    let stored = stored_arrows(h).await?;
    let before = health(owner, fight).await?;
    prove(owner).await?;
    h.root.await_ready().await.map_err(debug)?;
    let holder = fixture_checkout(h.root.checkout_ready()).map_err(debug)?;
    tokio::time::timeout(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW / 2,
        DurabilityRoot::with_background_holder(swing(owner, fight)),
    )
    .await
    .map_err(|_| "the combat tick waited for the write connection")??;
    assert_eq!(stored_arrows(h).await?, stored, "nothing paid the shot yet");
    drop(holder);
    paid(h, owner, fight, stored - 1).await?;
    let stored = stored - 1;
    let waiting = Crowd::default();
    let busy = || DurabilityRoot::with_holder_owner(keep_busy(&h.root, &waiting));
    let shots = async {
        while waiting.served.load(Relaxed) < 8 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        for shot in 1..=8 {
            // A shot needs one pass now. Each starts while another owner holds the connection, or a
            // tick that comes between two owners pays it at once and proves nothing.
            while !waiting.holds.load(Relaxed) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let others = waiting.served.load(Relaxed);
            DurabilityRoot::with_background_holder(swing(owner, fight)).await?;
            paid(h, owner, fight, stored - shot).await?;
            assert!(
                waiting.served.load(Relaxed) > others,
                "the connection was not contended"
            );
        }
        TestResult::Ok(())
    };
    let crowd = async {
        tokio::try_join!(
            busy(),
            busy(),
            busy(),
            busy(),
            busy(),
            busy(),
            busy(),
            busy()
        )
    };
    tokio::select! {
        shots = shots => shots?,
        ended = crowd => {
            ended?;
            return Err("the waiting owners ended".into());
        }
    }
    assert!(health(owner, fight).await? < before, "the shots hit");
    Ok(())
}
