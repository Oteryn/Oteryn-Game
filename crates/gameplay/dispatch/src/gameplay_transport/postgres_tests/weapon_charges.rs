//! An enchanted sword loses a charge with each swing, in memory. The saver writes the sum, and the
//! clock of the worn items turns the empty sword into the plain one.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::{Owner, prove};
use super::owner_swing_fixtures::{Fight, swing};
use super::worn_gear_fixtures::remember;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_state::TimedExpiryTarget;
use crate::gameplay_transport::channel_journal::{ChannelJournal, RunEnd, Timing};
use crate::gameplay_transport::item_move::{ItemMoveStep, item_move, observe_inventory};
use crate::gameplay_transport::item_use::from_memory::StoredItems;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
    encode_item_move_intent_for,
};

const RAT: &str = "oteryn:creature.rat";
const SWORD: u8 = 90;
const ENCHANTED: &str = "oteryn:item.tibia.i660";
const PLAIN: &str = "oteryn:item.tibia.i3271";

/// How often the clock of the worn items may pass until it has read the row of the sword.
const CLOCK_PASSES: usize = 8;

#[derive(Clone, Copy)]
enum Case {
    Saved,
    LastCharge,
    Empty,
    Dropped,
    NoList,
    Unequipped,
    UsedUnread,
    Braked,
    Stopped,
    StoppedBraked,
    LeftEmpty,
}

#[test]
fn the_charges_of_a_weapon_are_saved_with_the_round_postgres() -> TestResult {
    run_case("weapon-charges-saved", Case::Saved)
}

#[test]
fn a_weapon_without_a_plain_form_keeps_its_last_charge_postgres() -> TestResult {
    run_case("weapon-charges-last", Case::LastCharge)
}

#[test]
fn an_empty_weapon_turns_into_its_plain_form_postgres() -> TestResult {
    run_case("weapon-charges-empty", Case::Empty)
}

#[test]
fn a_dropped_weapon_has_paid_for_its_swings_postgres() -> TestResult {
    run_case("weapon-charges-dropped", Case::Dropped)
}

#[test]
fn without_a_list_the_charges_are_written_before_they_would_be_lost_postgres() -> TestResult {
    run_case("weapon-charges-no-list", Case::NoList)
}

#[test]
fn an_empty_weapon_is_not_moved_before_it_has_its_plain_form_postgres() -> TestResult {
    run_case("weapon-charges-unequipped", Case::Unequipped)
}

#[test]
fn a_weapon_emptied_before_its_row_was_read_is_not_moved_postgres() -> TestResult {
    run_case("weapon-charges-unread", Case::UsedUnread)
}

#[test]
fn the_end_of_a_session_saves_charges_that_a_brake_refuses_postgres() -> TestResult {
    run_case("weapon-charges-braked", Case::Braked)
}

#[test]
fn a_planned_stop_writes_the_charges_of_a_channel_without_a_list_postgres() -> TestResult {
    run_case("weapon-charges-stop", Case::Stopped)
}

#[test]
fn a_planned_stop_writes_the_charges_that_a_brake_refuses_postgres() -> TestResult {
    run_case("weapon-charges-stop-braked", Case::StoppedBraked)
}

#[test]
fn a_weapon_emptied_before_the_end_of_its_session_is_ended_postgres() -> TestResult {
    run_case("weapon-charges-left-empty", Case::LeftEmpty)
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let stack = scenario_thread::LARGE_STACK_BYTES;
    scenario_thread::run_with_stack(name, stack, move || scenario(case))
}

fn scenario(case: Case) -> TestResult {
    world_scenario!(
        "weapon_charges",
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
            wield(
                &h,
                if matches!(
                    case,
                    Case::Saved
                        | Case::Dropped
                        | Case::NoList
                        | Case::Braked
                        | Case::Stopped
                        | Case::StoppedBraked
                ) {
                    1_000
                } else {
                    2
                },
            )
            .await?;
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
                    .set_test_creature_health(rat, 1_000_000)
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
            let outcome = fight_on(&h, &mut owner, fight, case).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup
        }
    )
}

/// Test-only custody: the enchanted sword in the hand, with `charges` left.
async fn wield(h: &Harness, charges: i32) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(SWORD, ENCHANTED, "definition-r1", 1),
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(id(SWORD).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) \
         VALUES(encode($1,'hex')::uuid,$2,1)",
    )
    .bind(id(SWORD).as_slice())
    .bind(charges)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The charges of the row and how often it was written.
async fn stored(h: &Harness) -> TestResult<(Option<i64>, i64)> {
    Ok(sqlx::query_as(
        "SELECT charges::bigint, state_revision::bigint FROM game_item_timed_states \
          WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(SWORD).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn definition(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT definition_production_key FROM game_item_instances \
          WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1",
    )
    .bind(id(SWORD).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn fight_on(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    fight: Fight,
    case: Case,
) -> TestResult {
    let session = fight.session;
    if matches!(case, Case::NoList) {
        return without_a_list(h, owner, fight).await;
    }
    if matches!(case, Case::Braked) {
        return leave_in_a_brake(h, owner, fight).await;
    }
    if matches!(case, Case::Stopped | Case::StoppedBraked) {
        return stop_with_a_debt(h, owner, fight, matches!(case, Case::StoppedBraked)).await;
    }
    remember(owner, session).await?;
    if matches!(case, Case::UsedUnread) {
        empty_before_the_read(owner, fight).await?;
        return wait_for_the_plain_form(h, owner, fight).await;
    }
    if matches!(case, Case::LeftEmpty) {
        empty_before_the_read(owner, fight).await?;
        return leave_with_an_empty_sword(h, owner, fight).await;
    }
    // The first swing fills the copies. The clock then reads once what the sword has left. A pass
    // of the clock that finds another copy of the worn items reads nothing, and the next one does.
    swing(owner, fight).await?;
    for _ in 0..CLOCK_PASSES {
        assert!(
            owner
                .checkpoint_timed_equipment(fight.actor, session, false)
                .await
        );
        prove(owner).await?;
        if is_known(owner, session) {
            break;
        }
    }
    assert!(is_known(owner, session), "the clock read the row");
    if matches!(case, Case::Empty | Case::Unequipped) {
        turns_into_plain(owner, session);
    }
    let unsaved = |owner: &Owner<'_, '_, '_>| {
        let charges = &owner.states.timed_items.weapon_charges;
        i64::from(charges.unsaved(session, id(SWORD)))
    };
    let before = unsaved(owner);
    for turn in 0..4 {
        let (_, swung) = swing(owner, fight).await?;
        assert_eq!(swung, 0, "swing {turn} writes nothing");
    }
    let spent = unsaved(owner);
    match case {
        Case::Saved | Case::Dropped => {
            assert_eq!(spent, before + 4, "one charge for each swing");
        }
        // Whatever the turns before the read counted, no swing goes below the last charge.
        Case::LastCharge => assert_eq!(spent, 1),
        Case::Empty | Case::Unequipped => {
            assert_eq!(spent, 2, "an empty sword has nothing more to lose")
        }
        Case::NoList
        | Case::UsedUnread
        | Case::Braked
        | Case::Stopped
        | Case::StoppedBraked
        | Case::LeftEmpty => return Err("this case ended above".into()),
    }
    let (charges, writes) = stored(h).await?;
    assert_eq!(writes, 1, "no swing wrote the row");
    if matches!(case, Case::Dropped) {
        let left = charges.map(|charges| charges - spent);
        return drop_the_sword(h, owner, fight, left).await;
    }
    if matches!(case, Case::Unequipped) {
        return wait_for_the_plain_form(h, owner, fight).await;
    }

    let stop = CancellationToken::new();
    stop.cancel();
    assert_eq!(owner.run_list_saver(&stop).await, RunEnd::Saved);
    assert_eq!(unsaved(owner), 0);
    let left = charges.map(|charges| (charges - spent).max(1));
    assert_eq!(stored(h).await?, (left, 2), "one write for one round");

    assert!(
        owner
            .checkpoint_timed_equipment(fight.actor, session, false)
            .await
    );
    let expected = if matches!(case, Case::Empty) {
        PLAIN
    } else {
        ENCHANTED
    };
    assert_eq!(definition(h).await?, expected);
    if matches!(case, Case::Empty) {
        prove(owner).await?;
        let worn = owner
            .worn_equipment(fight.actor, session)
            .await
            .ok_or("worn")?;
        let sword = worn.items.iter().find(|item| item.slot == 6);
        let sword = sword.ok_or("the plain sword stays in the hand")?;
        assert_eq!(sword.definition.production_key, PLAIN);
    }
    Ok(())
}

/// Whether the clock has read the row of the sword.
fn is_known(owner: &Owner<'_, '_, '_>, session: GameSessionId) -> bool {
    let charges = &owner.states.timed_items.weapon_charges;
    charges.is_known(session, id(SWORD))
}

/// The target that the content does not name yet.
fn turns_into_plain(owner: &Owner<'_, '_, '_>, session: GameSessionId) {
    owner.states.timed_items.weapon_charges.turns_into(
        session,
        id(SWORD),
        TimedExpiryTarget {
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: PLAIN.into(),
                revision_ref: "definition-r1".into(),
            },
            full: None,
            lit_continuous: false,
        },
    );
}

/// The row of an empty sword keeps one charge. No command may take the sword away with it, and
/// after the next pass of the clock the sword is the plain one and moves.
async fn wait_for_the_plain_form(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    fight: Fight,
) -> TestResult {
    let journal = owner
        .states
        .journal
        .get()
        .cloned()
        .ok_or("the list is on")?;
    assert_eq!(before_command(owner, &fight).await?, StoredItems::Behind);
    assert_eq!(stored(h).await?, (Some(1), 2), "the count is saved");
    assert!(journal.end_command(fight.session));
    assert!(
        owner
            .checkpoint_timed_equipment(fight.actor, fight.session, false)
            .await
    );
    assert_eq!(definition(h).await?, PLAIN);
    assert_eq!(before_command(owner, &fight).await?, StoredItems::Saved);
    Ok(())
}

/// The sword loses both charges before the clock asks for its row.
async fn empty_before_the_read(owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    swing(owner, fight).await?;
    owner
        .worn_equipment(fight.actor, fight.session)
        .await
        .ok_or("the worn items")?;
    swing(owner, fight).await?;
    turns_into_plain(owner, fight.session);
    let charges = &owner.states.timed_items.weapon_charges;
    while charges.unsaved(fight.session, id(SWORD)) < 2 {
        assert!(
            charges.unsaved(fight.session, id(SWORD)) > 0,
            "a swing counts"
        );
        charges.swing_again(fight.session, id(SWORD));
    }
    Ok(())
}

/// The session ends before any clock read the row of the empty sword. Its last clock still turns
/// the sword into the plain one, and no charge comes back with the next session.
async fn leave_with_an_empty_sword(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    fight: Fight,
) -> TestResult {
    let (actor, session) = (fight.actor, fight.session);
    assert!(!is_known(owner, session), "nobody read the row");
    {
        let never = CancellationToken::new();
        let leaving = tokio::select! {
            end = owner.run_list_saver(&never) => {
                return Err(format!("the saver ended: {end:?}").into());
            }
            leaving = owner.leave_list([fight.fence], Duration::from_secs(20)) => leaving,
        };
        assert!(leaving.is_some(), "the end of the session has to wait");
        assert_eq!(stored(h).await?, (Some(1), 2), "the count is saved");
        assert!(owner.stop_timed_actor(actor, session).await);
    }
    assert_eq!(definition(h).await?, PLAIN);
    Ok(())
}

/// The first swings of a session that no clock of the worn items knows yet.
async fn swing_without_a_clock(owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult<i64> {
    let (actor, session) = (fight.actor, fight.session);
    prove(owner).await?;
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await?;
    swing(owner, fight).await?;
    owner
        .worn_equipment(actor, session)
        .await
        .ok_or("the worn items")?;
    for _ in 0..3 {
        swing(owner, fight).await?;
    }
    let charges = &owner.states.timed_items.weapon_charges;
    Ok(i64::from(charges.unsaved(session, id(SWORD))))
}

/// The Channel stops while the player stands in the fight. Every charge is paid before the list is
/// told to stop, without a list and beside one in a brake, also for a session without a clock.
async fn stop_with_a_debt(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    fight: Fight,
    braked: bool,
) -> TestResult {
    if braked {
        set_a_braked_list(owner).await?;
    } else {
        owner.open_list(false).await.ok_or("no list")?;
    }
    let spent = swing_without_a_clock(owner, fight).await?;
    assert!(spent > 0, "a swing counts");
    let (before, writes) = stored(h).await?;
    assert_eq!(owner.settle_all_charges().await, 0, "somebody still owes");
    let left = before.map(|charges| charges - spent);
    assert_eq!(stored(h).await?, (left, writes + 1), "one write for all");
    assert_eq!(owner.settle_all_charges().await, 0);
    assert_eq!(stored(h).await?, (left, writes + 1), "nothing more is owed");
    Ok(())
}

/// A list that takes no item entry.
async fn set_a_braked_list(owner: &Owner<'_, '_, '_>) -> TestResult {
    let journal = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        let timing = Timing {
            brake: Duration::ZERO,
            hold: Duration::from_secs(600),
            ..Timing::default()
        };
        ChannelJournal::new(
            true,
            binding.runtime_scope(),
            binding.scope_generation(),
            None,
            timing,
        )
    };
    let set = owner.states.journal.set(std::sync::Arc::new(journal));
    set.map_err(|_| "a list is set")?;
    Ok(())
}

/// A list in a brake takes no item entry. The end of the session writes the charges beside it.
async fn leave_in_a_brake(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    let session = fight.session;
    set_a_braked_list(owner).await?;
    let spent = swing_without_a_clock(owner, fight).await?;
    let charges = &owner.states.timed_items.weapon_charges;
    assert!(spent > 0, "a swing counts in a brake too");
    let (before, writes) = stored(h).await?;
    assert_eq!(before_command(owner, &fight).await?, StoredItems::Behind);
    assert_eq!(stored(h).await?, (before, writes), "the list took nothing");

    let never = CancellationToken::new();
    let left = tokio::select! {
        end = owner.run_list_saver(&never) => return Err(format!("the saver ended: {end:?}").into()),
        left = owner.leave_list([fight.fence], Duration::from_secs(20)) => left.is_some(),
    };
    assert!(left, "the end of the session has to wait");
    assert_eq!(charges.unsaved(session, id(SWORD)), 0);
    let left = before.map(|charges| charges - spent);
    assert_eq!(stored(h).await?, (left, writes + 1));
    Ok(())
}

/// `background_save = false`: no swing writes the row. A command on stored items and the end of the
/// session write the count once, each in one transaction.
async fn without_a_list(h: &Harness, owner: &mut Owner<'_, '_, '_>, fight: Fight) -> TestResult {
    let (actor, session) = (fight.actor, fight.session);
    owner.open_list(false).await.ok_or("no list")?;
    let unsaved = |owner: &Owner<'_, '_, '_>| {
        let charges = &owner.states.timed_items.weapon_charges;
        i64::from(charges.unsaved(session, id(SWORD)))
    };
    let spent = swing_without_a_clock(owner, fight).await?;
    assert!(spent > 0, "a swing counts without a list too");
    let (charges, writes) = stored(h).await?;
    assert_eq!(writes, 1, "no swing wrote the row");
    let left = |spent: i64| charges.map(|charges| charges - spent);

    assert_eq!(
        owner.save_before_stored_items(&fight.fence).await,
        StoredItems::NothingRemembered
    );
    assert_eq!(unsaved(owner), 0);
    assert_eq!(stored(h).await?, (left(spent), 2), "one write for them all");
    assert_eq!(
        owner.save_before_stored_items(&fight.fence).await,
        StoredItems::NothingRemembered
    );
    assert_eq!(stored(h).await?, (left(spent), 2), "nothing more is owed");

    // The command may take the sword out of the hand, so its next swing waits for the end of it.
    prove(owner).await?;
    owner
        .worn_equipment(actor, session)
        .await
        .ok_or("the worn items")?;
    assert!(owner.charged_weapon_may_move(session));
    swing(owner, fight).await?;
    assert_eq!(unsaved(owner), 0, "a swing hit during the command");
    owner.end_stored_command(session);
    assert!(!owner.charged_weapon_may_move(session));
    assert_eq!(stored(h).await?, (left(spent), 2), "the row changed");

    // One more use, and the player leaves.
    owner
        .states
        .timed_items
        .weapon_charges
        .swing_again(session, id(SWORD));
    assert!(
        owner
            .checkpoint_timed_equipment(actor, session, false)
            .await
    );
    assert_eq!(stored(h).await?.1, 2, "too soon after the last write");
    let wait = Duration::from_secs(20);
    let left_list = owner.leave_list([fight.fence], wait).await.is_some();
    assert!(left_list, "the end of the session has to wait");
    assert_eq!(stored(h).await?, (left(spent + 1), 3));

    // A death settles it too, before the store draws the lost items.
    owner
        .states
        .timed_items
        .weapon_charges
        .swing_again(session, id(SWORD));
    assert!(owner.settle_charges_before_death(session).await);
    assert_eq!(stored(h).await?, (left(spent + 2), 4));
    Ok(())
}

/// The save before a stored command, with the saver of the Channel beside it. A planned stop would
/// close the list for good.
async fn before_command(owner: &Owner<'_, '_, '_>, fight: &Fight) -> TestResult<StoredItems> {
    let journal = owner.states.journal.get().ok_or("the list is on")?;
    let never = CancellationToken::new();
    tokio::select! {
        end = owner.run_list_saver(&never) => Err(format!("the saver ended: {end:?}").into()),
        stored = async {
            let stored = owner.save_before_stored_items(&fight.fence).await;
            journal.all_saved().await;
            stored
        } => Ok(stored),
    }
}

/// Swing, then drop: the sword on the ground has `left` charges, those that the player saw.
async fn drop_the_sword(
    h: &Harness,
    owner: &mut Owner<'_, '_, '_>,
    fight: Fight,
    left: Option<i64>,
) -> TestResult {
    let (actor, session) = (fight.actor, fight.session);
    let journal = owner
        .states
        .journal
        .get()
        .cloned()
        .ok_or("the list is on")?;
    assert_eq!(before_command(owner, &fight).await?, StoredItems::Saved);
    assert_eq!(stored(h).await?, (left, 2), "saved before the sword moves");

    // The sword does not swing while the command may take it out of the hand.
    assert!(owner.charged_weapon_may_move(session));

    // A blow under way is in no list, so the next command waits until this one is over.
    owner
        .states
        .timed_items
        .weapon_charges
        .swing_again(session, id(SWORD));
    assert_eq!(before_command(owner, &fight).await?, StoredItems::Behind);
    assert_eq!(stored(h).await?, (left, 2));
    assert!(journal.end_command(session));
    assert!(!owner.charged_weapon_may_move(session));
    assert_eq!(before_command(owner, &fight).await?, StoredItems::Saved);
    let left = left.map(|left| left - 1);
    assert_eq!(stored(h).await?, (left, 3));

    let mut view = SessionItemView::resume(ItemViewContinuity::default())
        .with_equip_drop()
        .with_container_tree();
    let inventory = observe_inventory(&*owner, actor, session, &view)
        .await
        .ok_or("inventory")?;
    view.snapshot(inventory, None).map_err(debug)?;
    let source = view
        .table()
        .handle(&ItemKey::Instance(id(SWORD)))
        .ok_or("the sword in the hand")?;
    let selection = ItemMoveSelection {
        equip_drop: true,
        container_tree: true,
        world_interaction: true,
        manual_sort: true,
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: TRADE_CELL.x,
                y: TRADE_CELL.y,
                floor: 7,
            }),
        },
        selection,
    )
    .map_err(debug)?;
    let command = UseCommand {
        game_session_id: session,
        command_id: 1,
        item_fence: Some(fight.fence),
    };
    let moved = item_move(
        &*owner, actor, command, &payload, selection, false, &mut view,
    )
    .await;
    assert!(
        matches!(moved, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
        "{moved:?}"
    );
    journal.end_command(session);
    let on_the_ground: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_ground_locations \
          WHERE item_instance_id=encode($1,'hex')::uuid)",
    )
    .bind(id(SWORD).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(on_the_ground);

    let stop = CancellationToken::new();
    stop.cancel();
    assert_eq!(owner.run_list_saver(&stop).await, RunEnd::Saved);
    assert_eq!(stored(h).await?.0, left, "nothing is owed after the drop");
    assert_eq!(definition(h).await?, ENCHANTED);
    Ok(())
}
