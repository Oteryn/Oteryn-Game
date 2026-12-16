use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityError;
use crate::foundation::CreatureSelfHealLedger;
use crate::gameplay_transport::monster_profile_cycle::source_heals::execute_tile_ticks;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_encounter_rules::self_heal::tile_tick;

#[test]
fn dark_trails_ravager_heals_on_current_rune_once_per_tick_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "dark_trails_rune", false, false)
                        .await?;
                let result = exercise(&harness).await;
                let cleanup = harness.cleanup().await;
                result?;
                cleanup?;
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Dark Trails rune scenario panicked")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    let rule = tile_tick::rules()
        .iter()
        .find(|rule| rule.creature == "oteryn:creature.the_ravager")
        .ok_or("Ravager rule")?;
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let original = Dependencies::new()?;
    let (controller, pin) = crate::content::native_gameplay::test_support::activated_loop_monster(
        original.admitted.world_id,
        false,
    );
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let (deps, [on_rune, off_rune]) =
        super::creature_field_bundle_fixture::bundle_creature_dependencies(
            original,
            active,
            &pin,
            false,
            Some(rule),
        )?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    let permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
    let mut runtime = deps.runtime.lock().await;
    let objects = deps.door.lock().await;
    let before = i64::try_from(rule.maximum)?;
    runtime
        .set_test_creature_health(on_rune, before)
        .map_err(debug)?;
    runtime
        .set_test_creature_health(off_rune, before)
        .map_err(debug)?;
    let mut context = (
        &mut *runtime,
        &deps.room,
        &*objects,
        native,
        &owner,
        &permit,
    );
    let pass = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()).map_err(debug)?;
    pass.run_with_context(&mut context, |holder, deadline, context| {
        Box::pin(async move {
            use crate::durability::spell_item_transaction::{
                assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
            };
            let (runtime, room, objects, native, owner, permit) = context;
            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
            let binding = runtime.binding();
            let authority = assert_spell_item_scope_in_transaction(
                &mut tx,
                permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
            let mut map =
                CurrentMonsterMap::new(&mut tx, &authority, runtime, room, objects, native);
            let mut ledger = CreatureSelfHealLedger::default();
            let before = before.unsigned_abs();
            let now = rule.interval_us;
            let next = execute_tile_ticks(runtime, &mut ledger, native, room, &mut map, now).await;
            assert_eq!(next, rule.next_tick(now));
            let healed = runtime
                .live_creature_health(on_rune)
                .ok_or(DurabilityError::Unavailable)?;
            assert!((rule.minimum..=rule.maximum).contains(&(healed - before)));
            assert_eq!(runtime.live_creature_health(off_rune), Some(before));
            execute_tile_ticks(runtime, &mut ledger, native, room, &mut map, now).await;
            assert_eq!(runtime.live_creature_health(on_rune), Some(healed));
            execute_tile_ticks(
                runtime,
                &mut ledger,
                native,
                room,
                &mut map,
                now + rule.interval_us,
            )
            .await;
            let repeated = runtime
                .live_creature_health(on_rune)
                .ok_or(DurabilityError::Unavailable)?;
            assert!((rule.minimum..=rule.maximum).contains(&(repeated - healed)));
            assert_eq!(runtime.live_creature_health(off_rune), Some(before));
            drop(map);
            tx.rollback().await?;
            Ok(())
        })
    })
    .await
    .map_err(debug)?;
    Ok(())
}
