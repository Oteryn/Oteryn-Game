//! Tower slice on authored portal cells. Prepare Premium, starter equipment,
//! an open reset day and travel beside each portal. Supply encounter actors
//! through the death fixture. Settled player kills earn the escape threshold and
//! the last kills of the world goal; the kills between them are saved progress.
use super::creature_death_fixtures::death;
use super::engworldchg_journals_fixtures::step;
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{local, world_cells};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_gameplay_world_change::counter::CounterKind;
use oteryn_protocol_oteryn::world_spatial::StepDirection::West;

#[test]

fn mages_tower_credited_deaths_and_escape() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "tower_slice", false, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED tower_slice duration={:?}",
            start.elapsed()
        );
        Ok(())
    })
}

fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .position
        .ok_or_else(|| "callback position".into())
}
fn east(p: Position) -> Position {
    Position { x: p.x + 1, ..p }
}
fn landing(c: &Callback) -> TestResult<Position> {
    c.teleport.ok_or_else(|| "landing".into())
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let callbacks = world_callbacks::load()?;

    let find = |suffix: &str| {
        let key = format!("oteryn:quest-callback/{suffix}");
        callbacks.iter().find(|c| c.key == key).ok_or(key)
    };
    let entry = find("mages-tower-entry")?;
    let exit = find("mages-tower-exit")?;
    assert_eq!(entry.quest, exit.quest);
    let start = east(at(entry)?);
    // callback-routes.json assigns ordinal 2 to the exit. Secondary markers use 1.
    let world = world_cells(
        exit,
        at(exit)?,
        exit.selector.appearance.ok_or("exit")?,
        2,
        &[(at(entry)?, entry.selector.appearance.ok_or("entry")?)],
        &[],
        None,
        &[start, east(start), landing(entry)?],
    )?;
    let origin = local(start);
    let epoch = 1;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    // Premium admission follows engworldchg_journals.rs:192-213.
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);

    owner.reset_epoch = epoch;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    super::world_journey_day::publish(h, wid, epoch).await?;
    let day = h.root.world_changes(wid, epoch).await?.ok_or("day")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    owner
        .runtime
        .lock()
        .await
        .install_world_change_cycles(
            epoch,
            day.counter_cycles()
                .map(|(key, generation)| (key.to_owned(), generation))
                .collect(),
        )
        .map_err(debug)?;

    tower(h, &mut owner, &mut admitted, entry, exit).await
}
async fn seat(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    spot: Position,
) -> TestResult {
    o.runtime
        .lock()
        .await
        .place_admitted_respawn(
            p.runtime_actor.ok_or("actor")?,
            p.game_session_id,
            Some(local(spot)),
            |_| true,
        )
        .map_err(debug)?;
    Ok(())
}
async fn position(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    expected: Position,
) -> TestResult {
    assert_eq!(
        o.runtime
            .lock()
            .await
            .read_actor_position(p.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    Ok(())
}
async fn visit(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    c: &Callback,
) -> TestResult {
    seat(o, p, east(at(c)?)).await?;
    step(o, p, p.continuity.next_command_id, West).await
}
async fn earned(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}
async fn counter(
    h: &Harness,
    kind: CounterKind,
) -> TestResult<oteryn_gameplay_world_change::counter::CounterState> {
    let sqlx::types::Json(state) =
        sqlx::query_scalar("SELECT state FROM game_world_change_counters WHERE change_key=$1")
            .bind(kind.key())
            .fetch_one(&h.pool)
            .await?;
    Ok(state)
}

async fn personal(h: &Harness, kind: CounterKind) -> TestResult<u64> {
    let personal: i64 = sqlx::query_scalar(
        "SELECT counter::bigint FROM game_world_change_personal_counters WHERE change_key=$1",
    )
    .bind(kind.key())
    .fetch_one(&h.pool)
    .await?;

    Ok(u64::try_from(personal)?)
}
/// Saves the world and the personal counter of the tower at `to`, from exactly `from`.
async fn checkpoint(h: &Harness, kind: CounterKind, from: u64, to: u64) -> TestResult {
    let (from, to) = (i64::try_from(from)?, i64::try_from(to)?);
    let world = sqlx::query(
        "UPDATE game_world_change_counters SET state=jsonb_set(state,'{counts,0}',to_jsonb($2::bigint))
         WHERE change_key=$1 AND (state->'counts'->>0)::bigint=$3",
    )
    .bind(kind.key())
    .bind(to)
    .bind(from)
    .execute(&h.pool)
    .await?;
    let personal = sqlx::query(
        "UPDATE game_world_change_personal_counters SET counter=$2 WHERE change_key=$1 AND counter=$3",
    )
    .bind(kind.key())
    .bind(to)
    .bind(from)
    .execute(&h.pool)
    .await?;
    assert_eq!((world.rows_affected(), personal.rows_affected()), (1, 1));
    Ok(())
}
async fn tower(
    h: &Harness,
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    a: &Callback,
    b: &Callback,
) -> TestResult {
    use oteryn_gameplay_world_change::counter::{
        MAGES_TOWER_WORLD_KILLS, MAGESLAYER, MAGESLAYER_GOAL,
    };
    let kind = CounterKind::MagesTower;
    let energized = "oteryn:creature.energized_raging_mage";
    let raging = "oteryn:creature.raging_mage";

    // Before the world goal an energized defeat cannot start the final fight.
    assert_eq!(earned(h, MAGESLAYER).await?, 0);
    assert_eq!(counter(h, kind).await?.stage, 1);
    for n in 1..=MAGESLAYER_GOAL {
        death(o, p, energized, 10 + u64::from(n)).await?;
        let early = counter(h, kind).await?;
        assert_eq!(
            (early.stage, early.counts[0], early.deadline_ms),
            (1, 0, None)
        );
        assert_eq!(
            earned(h, MAGESLAYER).await?,
            i64::from(n == MAGESLAYER_GOAL)
        );
    }

    // Another eligible energized defeat cannot pay Mageslayer twice.
    death(o, p, energized, 50).await?;
    assert_eq!(earned(h, MAGESLAYER).await?, 1);
    let gate = oteryn_gameplay_world_change::counter::PERSONAL_PHASE_GATES
        .iter()
        .find(|gate| gate.kind == kind)
        .ok_or("tower gate")?;

    visit(o, p, a).await?;
    position(o, p, landing(a)?).await?;

    // The first kills pass the personal threshold, the last ones reach the world goal.
    let resumed = MAGES_TOWER_WORLD_KILLS - 10;
    for n in (1..=gate.minimum).chain(resumed + 1..=MAGES_TOWER_WORLD_KILLS) {
        if n == resumed + 1 {
            checkpoint(h, kind, gate.minimum, resumed).await?;
        }
        // Spread deaths across the credited floor, avoiding one pile of corpses.
        let mut at = local(landing(a)?);
        at.x += i32::try_from(n % 32)?;
        at.y += i32::try_from((n / 32) % 32)?;
        let target = super::creature_death_fixtures::queue_death_at(
            o,
            p,
            "oteryn:creature.yielothax",
            100 + n,
            None,
            Some(at),
        )
        .await?;
        // A busy holder requeues the same death (kill_reward.rs:4515-4525).
        // Service ready demand as in engworldchg_journals_fixtures.rs:315-327.
        // Never issue another hit or discard a deferred settlement.
        use crate::gameplay_transport::kill_reward::DrainOutcome;
        for _ in 0..8 {
            if o.drain_kill_rewards(p.game_session_id).await == DrainOutcome::Drained {
                break;
            }
            o.root.maintain_ready_once().await.map_err(debug)?;
        }
        super::creature_death_fixtures::drain_deaths(o, p, &[target]).await?;

        if n == gate.minimum - 1
            || n == gate.minimum
            || n == MAGES_TOWER_WORLD_KILLS - 1
            || n == resumed + 1
        {
            let state = counter(h, kind).await?;
            assert_eq!((state.stage, state.counts[0]), (1, n));
            let count = personal(h, kind).await?;
            assert_eq!(count, n);
            assert_eq!(gate.qualifies(count), n >= gate.minimum);
            eprintln!("settled {n} Yielothax");
        }
    }
    let ready = counter(h, kind).await?;
    assert_eq!((ready.stage, ready.counts[0]), (1, MAGES_TOWER_WORLD_KILLS));

    assert_eq!(personal(h, kind).await?, MAGES_TOWER_WORLD_KILLS);
    visit(o, p, b).await?;
    position(o, p, landing(b)?).await?;
    death(o, p, energized, 3001).await?;
    let converted = counter(h, kind).await?;
    assert_eq!((converted.stage, converted.counts[0]), (2, 0));
    use crate::gameplay_transport::npc_trade_command::unix_ms_now;
    let before = u64::try_from(unix_ms_now())?;
    death(o, p, raging, 3002).await?;
    let after = u64::try_from(unix_ms_now())?;
    let final_state = counter(h, kind).await?;
    assert_eq!(final_state.stage, 3);

    let deadline = final_state.deadline_ms.ok_or("collapse")?;
    let goals: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/counter-goals.json"
    ))?;
    let delay = goals["tower_ms"].as_u64().ok_or("tower_ms")?;
    assert!((before + delay..=after + delay).contains(&deadline));
    assert_eq!(
        final_state.tick(kind, deadline - 1).map_err(debug)?.stage,
        3
    );
    let closed = final_state.tick(kind, deadline).map_err(debug)?;
    assert_eq!((closed.stage, closed.deadline_ms), (4, None));
    // The fixture submits the same lethal occurrence twice. Check the private
    // chest after both drains, including the guaranteed roll from native loot.
    let row = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?
        .reward_table()
        .row(raging)
        .map_err(debug)?;
    let guaranteed = row
        .loot_table
        .entries
        .iter()
        .find(|item| item.probability_ppm == Some(1_000_000))
        .ok_or("guaranteed boss drop")?;
    let (chests, items, issued, guaranteed_count): (i64, i32, i64, i64) = sqlx::query_as(
        "SELECT count(*) OVER (), c.item_count, count(i.item_ordinal),
                coalesce(sum(i.quantity) FILTER (WHERE i.definition_production_key=$2),0)::bigint
         FROM game_character_boss_reward_chests c
         LEFT JOIN game_boss_reward_items i USING (world_id,character_id,death_id)
         WHERE c.boss_key=$1 GROUP BY c.world_id,c.character_id,c.death_id,c.item_count",
    )
    .bind(raging)
    .bind(&guaranteed.item.production_key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((chests, issued), (1, i64::from(items)));
    assert!(
        (i64::from(guaranteed.min_count)..=i64::from(guaranteed.max_count))
            .contains(&guaranteed_count)
    );
    assert_eq!(earned(h, MAGESLAYER).await?, 1);
    // Enter once more during the grace period and escape through the return portal.
    visit(o, p, a).await?;
    position(o, p, landing(a)?).await?;
    visit(o, p, b).await?;
    position(o, p, landing(b)?).await
}
