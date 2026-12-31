//! The channel's copies on the STEP path: a warm step reads nothing, and every kind of writer
//! reaches the next step.
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::timed_worn_ring_fixtures::seed_custody;
use super::{AdmittedSession, Dependencies, TestResult};
use crate::durability::observe_passes;
use crate::foundation::{ChannelContentPin, ChannelId, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::owner_copy::{Part, Whose};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{self, East, West};
use std::time::Duration;

const LIFE_RING: u32 = 3052;

#[derive(Clone, Copy)]
enum Case {
    Warm,
    Writers,
    WriteDuringRead,
    UnknownOutcome,
    HangingProof,
    ReplacedOwner,
}

#[test]
fn owner_copy_warm_steps_make_no_pass_postgres() -> TestResult {
    run_case("owner_copy_warm", Case::Warm)
}

#[test]
fn owner_copy_writers_reach_the_next_step_postgres() -> TestResult {
    run_case("owner_copy_writers", Case::Writers)
}

#[test]
fn owner_copy_write_during_a_read_repeats_the_read_postgres() -> TestResult {
    run_case("owner_copy_race", Case::WriteDuringRead)
}

#[test]
fn owner_copy_unknown_outcome_drops_the_copy_postgres() -> TestResult {
    run_case("owner_copy_unknown", Case::UnknownOutcome)
}

#[test]
fn owner_copy_hanging_proof_holds_steps_after_ten_seconds_postgres() -> TestResult {
    run_case("owner_copy_hanging", Case::HangingProof)
}

#[test]
fn owner_copy_replaced_owner_takes_no_step_postgres() -> TestResult {
    run_case("owner_copy_replaced", Case::ReplacedOwner)
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        eprintln!("POSTGRES_STARTED {name}");
        let result = exercise(&h, case).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)
    })
}

/// One Character on the plain row (2..=5, 0, 8), wearing a life ring.
async fn exercise(h: &Harness, case: Case) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .ok_or("native gameplay")?
        .item_index()
        .ok_or("item index")?;
    let (map_bytes, map_pins) = teleport_bundle();
    let map = crate::map::boot::boot(
        &map_bytes,
        &floor_pins(map_pins),
        world,
        channel,
        floor_items,
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    let deps = Dependencies::with_content(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame,
            map.map_revision_digest(),
            (3, 0, 8),
        ),
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("current fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    owner.states.command_ingress.admit(session);

    let ring = format!("oteryn:item.tibia.i{LIFE_RING}");
    let ring_revision = index.revision(&ring).ok_or("ring revision")?;
    let backpack = "oteryn:item.tibia.i2854";
    seed_custody(
        h,
        &[
            (
                backpack,
                index.revision(backpack).ok_or("backpack revision")?,
            ),
            (&ring, ring_revision),
            (&ring, ring_revision),
        ],
        None,
    )
    .await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    deps.initialize(&owner).await;
    let equipped = move_equipment(
        &owner,
        actor,
        UseCommand {
            game_session_id: session,
            command_id: 1,
            item_fence: admitted.item_fence,
        },
        EquipmentMove::Equip {
            item: ItemKey::Instance(id(90)),
            to: EquipmentSlot::Ring,
        },
    )
    .await;
    assert_eq!(equipped, EquipmentMoveResult::Committed);

    // Without a proof nothing is copied: the cold control of every zero below.
    let (moved, unproven) = step(&mut owner, &deps, East).await;
    assert!(moved && unproven > 0);
    assert!(owner.states.owner_copies.worn(session).is_none());
    assert!(!prove(&owner).await.map_err(debug)?);
    // The first sight of the session comes before its copies are read, or it drops them.
    let _ = owner.states.owner_copies.note(session);
    assert!(!prove(&owner).await.map_err(debug)?);
    let (moved, cold) = step(&mut owner, &deps, West).await;
    assert!(moved && cold > 0, "the first proven step fills the copies");

    match case {
        Case::Warm => warm(&mut owner, &deps).await?,
        Case::Writers => writers(h, &mut owner, &deps, admitted).await?,
        Case::WriteDuringRead => write_during_read(h, &mut owner, &deps).await?,
        Case::UnknownOutcome => unknown_outcome(h, &mut owner, &deps).await?,
        Case::HangingProof => hanging_proof(h, &mut owner, &deps).await?,
        Case::ReplacedOwner => replaced_owner(h, &mut owner, &deps).await?,
    }
    eprintln!("POSTGRES_COMPLETED owner copy steps");
    Ok(())
}

/// One proof read, as the Channel makes once per second.
async fn prove(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> Result<bool, crate::durability::DurabilityError> {
    let (scope, generation) = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        (binding.runtime_scope(), binding.scope_generation())
    };
    owner.prove_owner(scope, generation).await
}

/// One step after the pace of the last one, with the root passes it made.
async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    direction: StepDirection,
) -> (bool, u64) {
    owner.clock_origin -= Duration::from_secs(3);
    paced(owner, deps, direction).await
}

async fn paced(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    direction: StepDirection,
) -> (bool, u64) {
    let ((outcome, _), passes) = observe_passes(owner.ordinary_paced_step(
        deps.actor,
        deps.admitted.game_session_id,
        direction,
        None,
        None,
    ))
    .await;
    (outcome.moved_to.is_some(), passes)
}

/// One step on the pacing clock the connection claims before it steps, with its root passes.
async fn connection_step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    direction: StepDirection,
) -> (bool, u64) {
    let holder = std::sync::Arc::new(());
    observe_passes(async {
        if owner
            .begin_actor_step_now(deps.actor, &holder)
            .await
            .is_some()
        {
            return false;
        }
        let (outcome, duration) = owner
            .ordinary_paced_step(
                deps.actor,
                deps.admitted.game_session_id,
                direction,
                None,
                None,
            )
            .await;
        let due = duration.map(|duration| tokio::time::Instant::now() + duration);
        owner
            .record_actor_step_deadline_now(deps.actor, &holder, due)
            .await;
        outcome.moved_to.is_some()
    })
    .await
}

/// The remaining time of the worn ring in the channel's copy.
fn copied_wear(owner: &ComposedFreshAdmission<'_, '_, '_>, deps: &Dependencies) -> Option<u64> {
    owner
        .states
        .owner_copies
        .worn(deps.admitted.game_session_id)?
        .equipment()
        .items
        .iter()
        .find_map(|item| item.wear?.stored_remaining_ms?)
}

async fn stored_wear(h: &Harness) -> TestResult<u64> {
    let stored: i64 = sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(90).as_slice()).fetch_one(&h.pool).await?;
    Ok(u64::try_from(stored)?)
}

async fn warm(owner: &mut ComposedFreshAdmission<'_, '_, '_>, deps: &Dependencies) -> TestResult {
    assert_eq!(step(owner, deps, East).await, (true, 0));
    assert_eq!(step(owner, deps, East).await, (true, 0));
    // (6, 0) does not exist.
    assert_eq!(step(owner, deps, East).await, (false, 0));
    // The stored rows are unchanged, so a proof read keeps every copy.
    assert!(!prove(owner).await.map_err(debug)?);
    owner.clock_origin -= Duration::from_secs(3);
    assert_eq!(connection_step(owner, deps, West).await, (true, 0));
    // Too early after the last step.
    assert_eq!(connection_step(owner, deps, West).await, (false, 0));

    // A USE that moves the actor, such as a ladder, takes the PvP copy too, so a busy holder
    // does not refuse it.
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    owner.root.await_ready().await.map_err(debug)?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    assert_eq!(
        observe_passes(owner.refresh_pvp_locks_for_use(actor, session)).await,
        (true, 0)
    );
    drop(held);
    owner.root.await_ready().await.map_err(debug)?;
    // Without the copy it reads the stored row.
    owner
        .states
        .owner_copies
        .drop_part(Whose::Session(session), Part::Pvp);
    let (refreshed, passes) = observe_passes(owner.refresh_pvp_locks_for_use(actor, session)).await;
    assert!(refreshed && passes > 0);
    Ok(())
}

async fn writers(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    mut admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use oteryn_protocol_oteryn::condition_status::{
        CAPABILITY_CONDITION_STATUS_V1, COMMAND_TYPE_CONDITION_STATUS_QUERY,
    };
    let (actor, session) = (deps.actor, admitted.game_session_id);

    // The timed item clock.
    let before = copied_wear(owner, deps).ok_or("the ring is in the copy")?;
    owner.clock_origin -= Duration::from_secs(60);
    owner.tick_timed_items().await;
    assert!(owner.states.owner_copies.worn(session).is_none());
    let (moved, passes) = step(owner, deps, East).await;
    assert!(moved && passes > 0);
    let after = copied_wear(owner, deps).ok_or("the step read the ring again")?;
    assert_eq!(after, stored_wear(h).await?);
    assert!(after < before);
    assert_eq!(step(owner, deps, West).await, (true, 0));

    // The World's PvP expiry worker.
    // Historical input: only a contributor's death transaction raises a skull (0142).
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_pvp_state SET skull=1,skull_until=clock_timestamp()-interval '1 second'")
        .execute(&mut *tx).await?;
    tx.commit().await?;
    let cleaned = owner.drain_source_pvp_expiry().await.ok_or("expiry")?;
    assert_eq!(cleaned.skulls, 1);
    assert!(owner.states.owner_copies.pvp(session).is_none());
    let (moved, passes) = step(owner, deps, East).await;
    assert!(moved && passes > 0);

    // A writer outside this Channel: the next proof read finds the other revision.
    sqlx::query("UPDATE game_character_pvp_state SET pz_block_until=clock_timestamp()+interval '1 minute',revision=revision+1")
        .execute(&h.pool).await?;
    assert_eq!(step(owner, deps, West).await, (true, 0));
    assert!(!pz_locked(owner, deps).await);
    assert!(!prove(owner).await.map_err(debug)?);
    let (moved, passes) = step(owner, deps, East).await;
    assert!(moved && passes > 0);
    assert!(pz_locked(owner, deps).await);

    // An equipment move that no command of the connection made.
    let removed = move_equipment(
        owner,
        actor,
        UseCommand {
            game_session_id: session,
            command_id: 2,
            item_fence: admitted.item_fence,
        },
        EquipmentMove::Unequip {
            item: ItemKey::Instance(id(90)),
            from: EquipmentSlot::Ring,
        },
    )
    .await;
    assert_eq!(removed, EquipmentMoveResult::Committed);
    assert!(!prove(owner).await.map_err(debug)?);
    // The move read the bare slots after its commit and kept them.
    assert_eq!(step(owner, deps, West).await, (true, 0));
    let worn = owner
        .states
        .owner_copies
        .worn(session)
        .ok_or("the bare slots are a copy too")?;
    assert!(worn.equipment().items.is_empty());

    // Every command of the Character's own connection other than a step. Last: the exchange
    // ends its connection.
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[OfferedCapability {
            id: CAPABILITY_CONDITION_STATUS_V1,
            requires: &[],
        }],
        &[CAPABILITY_CONDITION_STATUS_V1],
    )
    .ok_or("condition-status capability")?;
    let command_id = admitted.continuity.next_command_id;
    super::cyclopedia_fixtures::support::exchange(
        owner,
        &mut admitted,
        command_id,
        COMMAND_TYPE_CONDITION_STATUS_QUERY,
        &[],
    )
    .await?;
    assert!(owner.states.owner_copies.worn(session).is_none());
    Ok(())
}

async fn pz_locked(owner: &ComposedFreshAdmission<'_, '_, '_>, deps: &Dependencies) -> bool {
    let _runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    crate::gameplay_transport::pvp_live::pz_blocked(
        &states,
        deps.actor,
        deps.admitted.game_session_id,
        owner.owner_now(),
    )
}

async fn write_during_read(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let copies = &owner.states.owner_copies;
    copies.drop_part(Whose::Session(session), Part::Pvp);
    let (moved, one_read) = step(owner, deps, East).await;
    assert!(moved && one_read > 0);

    owner
        .states
        .owner_copies
        .drop_part(Whose::Session(session), Part::Pvp);
    owner.clock_origin -= Duration::from_secs(3);
    let owner = &*owner;
    let mut writer = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_pvp_state IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *writer)
        .await?;
    // The step's read is open and waits for the row; then the write commits and drops.
    let write = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE relation='game_character_pvp_state'::regclass AND NOT granted)",
            )
            .fetch_one(&h.pool)
            .await?;
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
        sqlx::query("UPDATE game_character_pvp_state SET pz_block_until=clock_timestamp()+interval '1 minute',revision=revision+1")
            .execute(&mut *writer)
            .await?;
        owner
            .states
            .owner_copies
            .drop_part(Whose::Session(session), Part::Pvp);
        writer.commit().await
    };
    let (written, (moved, passes)) = tokio::join!(write, paced(owner, deps, West));
    written?;
    assert!(moved);
    assert_eq!(passes, one_read * 2, "the moved read is made once more");
    assert!(pz_locked(owner, deps).await);
    let stored: String = sqlx::query_scalar("SELECT revision::text FROM game_character_pvp_state")
        .fetch_one(&h.pool)
        .await?;
    let copied = owner
        .states
        .owner_copies
        .pvp(session)
        .and_then(|copy| copy.locks)
        .ok_or("the repeated read is the copy")?;
    assert_eq!(copied.revision.to_string(), stored);
    Ok(())
}

async fn unknown_outcome(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    assert!(owner.states.owner_copies.worn(session).is_some());
    sqlx::raw_sql(
        "CREATE FUNCTION reject_ring_debit() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'ring debit failure'; END $$;
         CREATE TRIGGER reject_ring_debit BEFORE INSERT ON game_item_timed_state_writes
         FOR EACH ROW EXECUTE FUNCTION reject_ring_debit();",
    )
    .execute(&h.pool)
    .await?;
    owner.clock_origin -= Duration::from_secs(60);
    owner.tick_timed_items().await;
    assert!(
        owner.states.timed_items.sessions.lock().await[&session].items[&id(90)]
            .pending
            .is_some(),
        "the owner does not know the outcome of the debit"
    );
    assert!(owner.states.owner_copies.worn(session).is_none());
    let (moved, passes) = step(owner, deps, East).await;
    assert!(moved && passes > 0);
    assert_eq!(
        copied_wear(owner, deps).ok_or("the step read the ring again")?,
        stored_wear(h).await?
    );
    Ok(())
}

async fn hanging_proof(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let mut holder = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_pvp_state IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *holder)
        .await?;
    owner.clock_origin -= Duration::from_secs(3);
    {
        let owner = &*owner;
        let (proof, stepped) = tokio::join!(prove(owner), paced(owner, deps, East));
        assert!(proof.is_err(), "a hanging proof read ends at its deadline");
        assert_eq!(stepped, (true, 0), "a hanging proof read delays no step");
        assert!(!owner.states.owner_copies.holds());
    }
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(10)).await;
    tokio::time::resume();
    assert!(owner.states.owner_copies.holds());
    assert_eq!(step(owner, deps, West).await, (false, 0));
    holder.rollback().await?;
    assert!(!prove(owner).await.map_err(debug)?);
    assert_eq!(step(owner, deps, West).await, (true, 0));
    Ok(())
}

async fn replaced_owner(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    // Negative stale-state fixture only: a successor's assignment, without its history.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_runtime_scope_assignments SET ownership_generation=ownership_generation+1",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    assert_eq!(step(owner, deps, East).await, (true, 0));
    assert!(prove(owner).await.map_err(debug)?);
    assert!(owner.states.owner_copies.holds());
    assert_eq!(step(owner, deps, West).await, (false, 0));
    assert!(
        owner
            .states
            .owner_copies
            .worn(deps.admitted.game_session_id)
            .is_none()
    );
    Ok(())
}
