//! What a player owes for a boss room when his session ends before it is settled.
use super::fixture::{Harness, debug, run};
use super::source_boss_handoff_fixtures::active_cooldowns;
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::boss_encounter::{
    SourceBossAdmission, SourceBossLever, SourceBossReservation, SourceRoom,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
};
use crate::gameplay_transport::encounter_phases::{ChargeSource, DoorCall, KillCharge};
use crate::gameplay_transport::kill_reward::DrainOutcome;

const PAID: &str = "oteryn:boss.debt_paid";
const OTHER: &str = "oteryn:boss.debt_other";
const COOLDOWN_S: u32 = 3_600;

fn lever(boss: &'static str) -> SourceBossLever {
    SourceBossLever::Room(SourceRoom {
        boss,
        creature: "oteryn:creature.debt",
        cooldown_s: COOLDOWN_S,
        replaces: false,
        at_kill: false,
        max_party: 1,
        gate: None,
    })
}

async fn rows(h: &Harness, boss: &'static str) -> TestResult<usize> {
    Ok(active_cooldowns(h, lever(boss)).await?.len())
}

/// The payment that the call at a door writes.
async fn pay(owner: &ComposedFreshAdmission<'_, '_, '_>, call: &DoorCall) -> TestResult<bool> {
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, call.session).await?;
    let admission = SourceBossReservation {
        id: crate::gameplay_transport::npc_trade_command::derived(
            format!("boss-room-door:{}", call.boss).as_bytes(),
            call.session,
            call.at_us,
        ),
        lever: lever(call.boss),
        party: vec![fence.item_fence()],
    };
    Ok(owner
        .root
        .source_boss_lever_admission(
            owner.character,
            owner.holder,
            admission,
            owner.reset_epoch,
            SourceBossAdmission::Commit,
        )
        .await?)
}

/// Run `drive` with an admitted player who stands in the world.
fn with_player(
    name: &'static str,
    schema: &'static str,
    drive: impl AsyncFnOnce(&Harness, &ComposedFreshAdmission<'_, '_, '_>, &Dependencies) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, schema, true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            track(&owner, &deps)?;
            drive(&h, &owner, &deps).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

#[test]
fn a_paid_entry_that_led_nowhere_comes_back_when_control_is_lost_postgres() -> TestResult {
    with_player("boss-room-door-debt", "boss_door_debt", door_debt)
}

async fn door_debt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let player = (deps.actor, deps.admitted.game_session_id);
    let paid = DoorCall::after_the_fight(player, PAID, COOLDOWN_S);
    let untried = DoorCall::after_the_fight(player, OTHER, COOLDOWN_S);
    assert!(pay(owner, &paid).await?);
    // Another entry pays for the other boss; the open call there never paid.
    let mut earlier = untried.clone();
    earlier.at_us += 1;
    assert!(pay(owner, &earlier).await?);
    assert_eq!((rows(h, PAID).await?, rows(h, OTHER).await?), (1, 1));
    {
        let states = owner.states.spell_states.lock().await;
        let phases = &states.encounter_phases;
        phases.queue_door_calls(vec![paid.clone(), untried], 1);
        // The answer of this payment never came.
        assert!(phases.try_door_call(&paid));
    }
    assert_eq!(
        owner
            .lose_control(deps.admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    assert_eq!(rows(h, PAID).await?, 0, "the unused entry is free again");
    assert_eq!(rows(h, OTHER).await?, 1, "another entry stays paid");
    let states = owner.states.spell_states.lock().await;
    assert!(states.encounter_phases.lease_door_call(player.1).is_none());
    drop(states);
    assert!(!pay(owner, &paid).await?, "one entry pays once");
    assert_eq!(rows(h, PAID).await?, 0);
    Ok(())
}

#[test]
fn a_boss_that_dies_during_the_grace_charges_its_cooldown_postgres() -> TestResult {
    with_player("boss-room-kill-debt", "boss_kill_debt", kill_debt)
}

async fn kill_debt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    owe_in_grace(owner, deps, 7).await?;
    // The pass of the Channel, for a player who has no turn of his own.
    assert!(owner.reconcile_source_boss(None).await);
    assert_eq!(rows(h, PAID).await?, 1);
    let states = owner.states.spell_states.lock().await;
    let phases = &states.encounter_phases;
    assert!(phases.kill_debtors(1).is_empty());

    // A script whose command has the number of a boss is no debt of that death.
    let script = ChargeSource::Script(crate::foundation::CommandId::new(7).map_err(debug)?);
    phases.keep_kill_charge(KillCharge {
        session: deps.admitted.game_session_id,
        boss: OTHER,
        creature: "oteryn:creature.debt",
        cooldown_s: COOLDOWN_S,
        replaces: true,
        source: script,
    });
    assert!(phases.kill_charges_of_death(7).is_empty());
    assert_eq!(phases.open_debts(), 1, "it is still owed");
    Ok(())
}

#[test]
fn the_end_of_the_grace_writes_the_cooldown_of_a_dead_boss_postgres() -> TestResult {
    with_player("boss-room-grace-debt", "boss_grace_debt", grace_debt)
}

async fn grace_debt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    owe_in_grace(owner, deps, 7).await?;
    assert_eq!(
        owner.release_after_grace(deps.admitted).await,
        GraceExpiryResult::Released
    );
    assert_eq!(rows(h, PAID).await?, 1);
    Ok(())
}

#[test]
fn a_reconnect_before_the_write_leaves_the_cooldown_owed_postgres() -> TestResult {
    with_player("boss-room-moved-debt", "boss_moved_debt", moved_debt)
}

/// The fence was read, and then the player came back with another connection.
async fn moved_debt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    use crate::foundation::ConnectionGeneration;
    let session = deps.admitted.game_session_id;
    owe(owner, deps, PAID, 7).await;
    let current = super::death_ml_loss_composed_fixtures::current_fence(owner, session)
        .await?
        .item_fence();
    let mut other = current;
    other.connection_generation =
        ConnectionGeneration::new(current.connection_generation.get() + 1).map_err(debug)?;
    let charge = {
        let states = owner.states.spell_states.lock().await;
        let mut charges = states.encounter_phases.kill_charges_of(session);
        charges.pop().ok_or("the player owes a cooldown")?
    };
    assert!(owner.write_kill_charge(&charge, other).await.is_err());
    assert_eq!(rows(h, PAID).await?, 0);
    let debtors = async || {
        let states = owner.states.spell_states.lock().await;
        states.encounter_phases.kill_debtors(1).len()
    };
    assert_eq!(debtors().await, 1, "a refused fence has paid nothing");
    // The answer of a write is lost: the receipt closes the debt.
    owner.write_kill_charge(&charge, current).await?;
    owe(owner, deps, PAID, 7).await;
    owner.write_kill_charge(&charge, current).await?;
    assert_eq!((rows(h, PAID).await?, debtors().await), (1, 0));
    Ok(())
}

/// The player loses his connection, and then the boss that he fought dies.
async fn owe_in_grace(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    death: u64,
) -> TestResult {
    assert_eq!(
        owner
            .lose_control(deps.admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    owe(owner, deps, PAID, death).await;
    Ok(())
}

async fn owe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    boss: &'static str,
    death: u64,
) {
    let states = owner.states.spell_states.lock().await;
    states.encounter_phases.keep_kill_charge(KillCharge {
        session: deps.admitted.game_session_id,
        boss,
        creature: "oteryn:creature.debt",
        cooldown_s: COOLDOWN_S,
        replaces: false,
        source: ChargeSource::Kill(death),
    });
}

#[test]
fn a_debt_is_written_after_the_turn_of_its_caller_ended_postgres() -> TestResult {
    with_player("boss-room-slow-debt", "boss_slow_debt", slow_debt)
}

/// On a slow store the first read uses up the whole scheduled turn, in every pass again.
async fn slow_debt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    owe_in_grace(owner, deps, 7).await?;
    let pass = owner.root.with_background_operation(async {
        owner
            .current_quest_fence_durable(deps.admitted.game_session_id)
            .await?;
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        Ok::<_, crate::durability::DurabilityError>(owner.reconcile_source_boss(None).await)
    });
    assert!(DurabilityRoot::with_background_holder(pass).await?);
    assert_eq!(rows(h, PAID).await?, 1);
    Ok(())
}

#[test]
fn a_planned_stop_settles_the_debts_before_the_list_ends_postgres() -> TestResult {
    with_player("boss-room-stop-debt", "boss_stop_debt", stop_debt)
}

async fn stop_debt(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    use crate::gameplay_transport::last_position::LastPositionFlush;
    use oteryn_foundation::CancellationToken;
    let player = (deps.actor, deps.admitted.game_session_id);
    let paid = DoorCall::after_the_fight(player, PAID, COOLDOWN_S);
    assert!(pay(owner, &paid).await?);
    {
        let states = owner.states.spell_states.lock().await;
        let phases = &states.encounter_phases;
        phases.queue_door_calls(vec![paid.clone()], 1);
        // The answer of this payment never came.
        assert!(phases.try_door_call(&paid));
    }
    owe(owner, deps, OTHER, 7).await;
    assert_eq!((rows(h, PAID).await?, rows(h, OTHER).await?), (1, 0));

    let flush = LastPositionFlush::default();
    flush.request();
    let (list_stop, list_saved) = (CancellationToken::new(), CancellationToken::new());
    // The place of the list: what it sees at its end.
    let list = async {
        list_stop.cancelled().await;
        let seen = (rows(h, PAID).await, rows(h, OTHER).await);
        list_saved.cancel();
        seen
    };
    let stop = Box::pin(owner.flush_at_stop(&flush, &list_stop, &list_saved));
    let ((), (paid_rows, other_rows)) =
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(stop, list)
        })
        .await?;
    assert_eq!(
        (paid_rows?, other_rows?),
        (0, 1),
        "the entry came back and the kill has its cooldown"
    );
    assert!(owner.stands_still(), "nobody hits after the settlement");
    let states = owner.states.spell_states.lock().await;
    assert_eq!(states.encounter_phases.open_debts(), 0);
    Ok(())
}

#[test]
fn a_reward_waits_for_the_cooldown_of_its_death_postgres() -> TestResult {
    use super::kill_reward_e2e_fixtures::scenario_thread;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "boss_reward_debt", false, false).await?;
        scenario_thread::with_fixture(h, reward_debt).await
    })
}

async fn reward_debt(h: &Harness) -> TestResult {
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&super::id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("native generation")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        active
            .native_gameplay()
            .ok_or("native policies")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let session = deps.admitted.game_session_id;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
    deps.bind_lease(fence.item_fence()).await?;
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    let queue = owner.states.attack.lock().await.kills().clone();
    let target = super::qengine_kill_stories_fixtures::queue_death(
        &owner,
        &deps.admitted,
        "oteryn:creature.rat",
        12,
    )
    .await?;
    super::maintain_ready(owner.root).await?;
    owe(&owner, &deps, PAID, target.actor_local_generation()).await;
    sqlx::raw_sql(
        "CREATE FUNCTION refuse_boss_debt() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             RAISE EXCEPTION 'injected cooldown failure' USING ERRCODE='55P03';
         END $$;
         CREATE TRIGGER refuse_boss_debt BEFORE INSERT ON game_character_boss_cooldowns
             FOR EACH ROW EXECUTE FUNCTION refuse_boss_debt()",
    )
    .execute(&h.pool)
    .await?;
    assert_eq!(
        Box::pin(owner.drain_kill_rewards(session)).await,
        DrainOutcome::Deferred
    );
    assert!(queue.has_session(session), "the death keeps its place");
    assert_eq!((rows(h, PAID).await?, rewards(h).await?), (0, 0));
    sqlx::query("DROP TRIGGER refuse_boss_debt ON game_character_boss_cooldowns")
        .execute(&h.pool)
        .await?;
    for _ in 0..20 {
        super::maintain_ready(owner.root).await?;
        Box::pin(owner.drain_kill_rewards(session)).await;
        if !queue.has_session(session) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!queue.has_session(session), "then the reward is paid");
    assert_eq!((rows(h, PAID).await?, rewards(h).await?), (1, 1));
    Ok(())
}

async fn rewards(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_character_bestiary_kill_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}
