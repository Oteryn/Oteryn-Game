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
use crate::gameplay_transport::encounter_phases::{DoorCall, KillCharge};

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
    assert!(states.encounter_phases.kill_debtors(1).is_empty());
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
    let states = owner.states.spell_states.lock().await;
    states.encounter_phases.keep_kill_charge(KillCharge {
        session: deps.admitted.game_session_id,
        boss: PAID,
        creature: "oteryn:creature.debt",
        cooldown_s: COOLDOWN_S,
        replaces: false,
        death,
    });
    Ok(())
}
