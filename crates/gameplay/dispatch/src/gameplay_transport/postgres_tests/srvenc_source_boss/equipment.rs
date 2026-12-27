use super::*;
use super::super::fixture::id;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Neither,
    Tick,
    Contended,
    Entry,
    Return,
    LostExpiry,
    Debt,
}

#[test]
fn periodic_activity_equipment_yields_when_admission_is_locked_postgres() -> TestResult {
    scenario_thread(Case::Contended)
}

#[test]
fn activity_entry_settles_partial_equipment_time_postgres() -> TestResult {
    scenario_thread(Case::Entry)
}

#[test]
fn activity_return_settles_partial_equipment_time_postgres() -> TestResult {
    scenario_thread(Case::Return)
}

#[test]
fn lost_activity_participant_can_settle_expiring_equipment_postgres() -> TestResult {
    scenario_thread(Case::LostExpiry)
}

#[test]
fn a_move_between_owners_pays_the_script_debts_first_postgres() -> TestResult {
    scenario_thread(Case::Debt)
}

/// The way back to the Channel ends the session of the Instance. While its debt cannot be
/// paid, the player stays and the debt stays; then it is paid once and he goes.
pub(super) async fn return_pays_the_debt(
    h: &Harness,
    origin: &ComposedFreshAdmission<'_, '_, '_>,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    handoff: [u8; 16],
) -> TestResult {
    use super::super::script_debt_fixtures::{ROW, catalogue, paid, pump};
    use crate::durability::activity_handoff::ActivityReturnReason;
    use crate::gameplay_transport::native_activity::NativeActivityOutcome;
    let actor = admitted.runtime_actor.ok_or("activity actor")?;
    let session = admitted.game_session_id;
    let character = admitted.item_fence.ok_or("activity fence")?.character_id;
    owner.quest_catalogue = Some(catalogue(pump())?);
    let command = CommandRef::new(session, CommandId::new(80_001).map_err(debug)?);
    owner.owe_credit_for_test((actor, session), command, ROW);

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_boss_room_activities SET deadline=opened_at+1 WHERE admission=encode($1,'hex')::uuid")
        .bind(handoff.as_slice()).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_activity_runtime_entries SET deadline=0 WHERE handoff_id=encode($1,'hex')::uuid")
        .bind(handoff.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    // Another write of this character is on its way.
    let slot = owner.revision_sequencer.acquire(character).await;
    let refused = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        owner.return_due_activity(admitted, ActivityReturnReason::Timeout),
    )
    .await?;
    assert_eq!(refused, Err(()), "the move waits for the debt");
    assert_eq!(paid(h, ROW).await?, (0, None));
    assert_eq!(owner.open_script_debts(), 1, "it is still owed");
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    assert!(matches!(
        current.current_runtime_scope(),
        RuntimeScopeRefV1::Instance { .. }
    ));
    drop(slot);

    let outcome = owner
        .return_due_activity(admitted, ActivityReturnReason::Timeout)
        .await
        .map_err(|_| "return after the payment failed")?;
    let NativeActivityOutcome::Committed(commit) = outcome else {
        return Err(format!("return refused: {outcome:?}").into());
    };
    origin
        .publish_activity_commit(&commit)
        .map_err(|_| "publish return")?;
    assert_ne!(
        origin
            .activity_runtimes
            .current_connection(admitted)
            .game_session_id,
        session
    );
    assert_eq!(
        paid(h, ROW).await?,
        (1, Some(1)),
        "paid once, before the session ended"
    );
    assert_eq!(owner.open_script_debts(), 0);
    Ok(())
}

pub(super) async fn settle_lost_expiry(
    h: &Harness,
    origin: &ComposedFreshAdmission<'_, '_, '_>,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    handoff: [u8; 16],
) -> TestResult {
    use crate::durability::activity_handoff::ActivityReturnReason;
    use crate::gameplay_transport::connection::{ControlLossResult, FreshAdmissionAuthority};
    use crate::gameplay_transport::native_activity::NativeActivityOutcome;
    let actor = admitted.runtime_actor.ok_or("activity actor")?;
    let session = admitted.game_session_id;
    let ring = "oteryn:item.tibia.i3088";
    let revision = owner.active_generation.and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index()).and_then(|index| index.revision(ring))
        .ok_or("equipped energy ring definition")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,game_character_uuid_v7())")
        .bind(id(73).as_slice()).bind(id(42).as_slice()).bind(ring).bind(revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id)
        VALUES(encode($1,'hex')::uuid,8,encode($2,'hex')::uuid,encode($3,'hex')::uuid,game_character_uuid_v7())")
        .bind(id(41).as_slice()).bind(id(73).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("activity spell lane")?;
    assert!(owner.checkpoint_timed_equipment(actor, session, true).await);
    drop(permit);
    assert!(mana_spent_by_hit(owner, admitted).await? > 0, "the worn ring shields mana");
    assert_eq!(
        owner.lose_control(admitted, std::time::Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    owner.clock_origin -= std::time::Duration::from_secs(601);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("UPDATE game_boss_room_activities SET deadline=opened_at+1 WHERE admission=encode($1,'hex')::uuid")
        .bind(handoff.as_slice()).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_activity_runtime_entries SET deadline=0 WHERE handoff_id=encode($1,'hex')::uuid")
        .bind(handoff.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let outcome = owner.return_due_activity(admitted, ActivityReturnReason::Timeout)
        .await.map_err(|_| "return with expiring equipment failed")?;
    let NativeActivityOutcome::Committed(commit) = outcome else {
        return Err(format!("offline return refused: {outcome:?}").into());
    };
    origin.publish_activity_commit(&commit).map_err(|_| "publish offline return")?;
    let next = origin.activity_runtimes.current_connection(admitted);
    assert_ne!(next.game_session_id, session);
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(next.game_session_id).await?;
    assert_eq!(current.session_state(), crate::foundation::GameSessionState::Reconnectable);
    assert!(matches!(current.current_runtime_scope(), RuntimeScopeRefV1::Channel { .. }));
    assert_eq!(mana_spent_by_hit(origin, next).await?, 0, "the expired ring cannot shield mana");
    let equipped: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid)")
        .bind(id(73).as_slice()).fetch_one(&h.pool).await?;
    assert!(!equipped, "the durable settlement retired the expired energy ring");
    Ok(())
}

async fn mana_spent_by_hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<u32> {
    use crate::ability::creature_bite::CreatureBiteVitals;
    let actor = admitted.runtime_actor.ok_or("ring holder")?;
    let session = admitted.game_session_id;
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let before = states.get(&runtime, actor, session).ok_or("before hit")?.vitals().mana;
    states.apply_creature_damage(
        &mut runtime, actor, session, 5,
        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(owner.owner_now().get()),
    )
        .ok_or("hit ring holder")?;
    let after = states.get(&runtime, actor, session).ok_or("after hit")?.vitals().mana;
    Ok(before.saturating_sub(after))
}

fn scenario_thread(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("POSTGRES_CASE_SKIPPED {}: OTERYN_TEST_POSTGRES_ADMIN_URL is absent", module_path!());
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "activity equipment scenario panicked")??;
    Ok(())
}

pub(super) async fn activity_equipment_clocks_charge_worn_items(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    let actor = admitted.runtime_actor.ok_or("activity actor")?;
    let equip = owner.move_equipment(actor, UseCommand {
        game_session_id: admitted.game_session_id, command_id: 100,
        item_fence: admitted.item_fence,
    }, EquipmentMove::Equip { item: ItemKey::Instance(id(71)), to: EquipmentSlot::Feet }).await;
    assert!(!matches!(equip, EquipmentMoveResult::Unknown), "{equip:?}");
    let native = owner.active_generation.and_then(|active| active.native_gameplay()).ok_or("native content")?;
    let boots = "oteryn:item.tibia.i6529";
    let revision = native.item_index().and_then(|index| index.revision(boots)).ok_or("boots revision")?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,$2,$3,'r1',1,72000000,game_character_uuid_v7(),game_character_uuid_v7())")
        .bind(id(70).as_slice())
        .bind(if case == Case::LostExpiry { 0_i16 } else { 8_i16 })
        .bind(if case == Case::LostExpiry { "oteryn:imbuement.strike" } else { "oteryn:imbuement.featherweight" })
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,game_character_uuid_v7())")
        .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(boots).bind(revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id)
        VALUES(encode($1,'hex')::uuid,7,encode($2,'hex')::uuid,encode($3,'hex')::uuid,game_character_uuid_v7())")
        .bind(id(41).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("activity spell lane")?;
    assert!(owner.checkpoint_timed_equipment(actor, admitted.game_session_id, true).await);
    drop(permit);
    owner.clock_origin -= std::time::Duration::from_secs(61);
    if case == Case::Contended {
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?.catalogue().clone(),
        ));
        let mut lock = h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_durability_admission_account_guards IN EXCLUSIVE MODE")
            .execute(&mut *lock).await?;
        tokio::time::timeout(std::time::Duration::from_millis(500), async {
            owner.tick_timed_items().await;
            lock.rollback().await?;
            owner.clock_origin -= std::time::Duration::from_secs(1);
            owner.tick_timed_items().await;
            Ok::<_, sqlx::Error>(())
        }).await.map_err(|_| "periodic activity equipment checkpoint or retry timed out")??;
    } else {
        owner.tick_timed_items().await;
    }
    let (boots_remaining, remaining) = remaining_budgets(h).await?;
    if case != Case::LostExpiry {
        assert!(remaining < 72_000_000, "a worn imbuement must tick in an activity");
    }
    assert!(boots_remaining < 14_400_000, "timed equipment must tick in an activity");
    Ok(())
}

pub(super) async fn remaining_budgets(h: &Harness) -> TestResult<(i64, i64)> {
    let remaining: i64 = sqlx::query_scalar("SELECT remaining_ms FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid AND slot=0")
        .bind(id(70).as_slice()).fetch_one(&h.pool).await?;
    let boots_remaining: i64 = sqlx::query_scalar("SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(72).as_slice()).fetch_one(&h.pool).await?;
    Ok((boots_remaining, remaining))
}


pub(super) async fn assert_elapsed(
    h: &Harness,
    before: (i64, i64),
    since: std::time::Instant,
    advanced_ms: i64,
) -> TestResult<(i64, i64)> {
    let remaining = remaining_budgets(h).await?;
    let maximum = advanced_ms + i64::try_from(since.elapsed().as_millis())? + 1;
    let boots_debit = before.0 - remaining.0;
    assert!(
        (advanced_ms..=maximum).contains(&boots_debit),
        "boots charged {boots_debit} ms outside {advanced_ms}..={maximum}",
    );
    // A worn imbuement suspends at its checkpoint interval until the durable debit.
    let interval = i64::try_from(
        oteryn_gameplay_items::imbuement::IMBUEMENT_CHECKPOINT_INTERVAL_MS,
    )?;
    let minimum = advanced_ms.min(interval);
    let maximum = maximum.min(interval);
    let imbuement_debit = before.1 - remaining.1;
    assert!(
        (minimum..=maximum).contains(&imbuement_debit),
        "imbuement charged {imbuement_debit} ms outside {minimum}..={maximum}",
    );
    Ok(remaining)
}

pub(super) async fn tick_successor(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    before: (i64, i64),
    since: std::time::Instant,
) -> TestResult {
    let settled = assert_elapsed(h, before, since, 59_000).await?;
    owner.clock_origin -= std::time::Duration::from_secs(61);
    owner.tick_timed_items().await;
    assert_elapsed(h, settled, since, 61_000).await?;
    Ok(())
}
