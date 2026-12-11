//! C20d: the live respawn owner and its durable placement boundary.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::{ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    CharacterId, CharacterLease, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::{SessionDeath, actor_spell::PlayerDeath};
use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;

#[derive(Clone, Copy)]
enum Case {
    Unreproducible,
    WrongOccurrence,
    NoReceipt,
    StaleLease,
    StaleConnection,
    LostRefill,
}

#[test]
fn unreproducible_temple_keeps_death_pending_until_placement_can_succeed() -> TestResult {
    on_large_stack(Case::Unreproducible)
}

#[test]
fn wrong_occurrence_cannot_place_consume_or_refill() -> TestResult {
    on_large_stack(Case::WrongOccurrence)
}

#[test]
fn missing_death_receipt_cannot_place_or_refill() -> TestResult {
    on_large_stack(Case::NoReceipt)
}

#[test]
fn obsolete_actor_lease_cannot_place_consume_or_refill() -> TestResult {
    on_large_stack(Case::StaleLease)
}

#[test]
fn superseded_connection_cannot_consume_or_publish_a_respawn() -> TestResult {
    on_large_stack(Case::StaleConnection)
}

#[test]
fn lost_refill_after_durable_placement_retries_without_another_death() -> TestResult {
    on_large_stack(Case::LostRefill)
}

fn on_large_stack(case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| scenario(admin, case).await).map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "temple respawn thread panicked")?
        .map_err(Into::into)
}

async fn pending(h: &Harness) -> TestResult<Vec<(sqlx::types::Uuid, Vec<u8>)>> {
    Ok(sqlx::query_as(
        "SELECT death_occurrence_id, respawn_position FROM game_character_pending_respawns WHERE character_id=$1",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(41)))
    .fetch_all(&h.pool)
    .await?)
}

async fn replace_pending_cell(
    h: &Harness,
    occurrence: sqlx::types::Uuid,
    cell: &[u8],
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_character_pending_respawns SET respawn_position=$1 WHERE death_occurrence_id=$2",
    )
    .bind(cell)
    .bind(occurrence)
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn lethal_hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    cell: MovementLocalPosition,
) -> TestResult<PlayerDeath> {
    let mut runtime = owner.runtime.lock().await;
    runtime
        .place_respawned_player(actor, session, cell)
        .map_err(debug)?;
    let mut states = owner.states.spell_states.lock().await;
    let hit = states
        .apply_creature_damage(
            &mut runtime,
            actor,
            session,
            100_000,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                owner.owner_now().get(),
            ),
        )
        .ok_or("lethal creature hit")?;
    assert_eq!(hit.damage.health_after, 0);
    Ok(states
        .player_death(&runtime, actor, session)
        .ok_or("pending runtime death")?)
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let name = match case {
        Case::Unreproducible => {
            "unreproducible_temple_keeps_death_pending_until_placement_can_succeed"
        }
        Case::WrongOccurrence => "wrong_occurrence_cannot_place_consume_or_refill",
        Case::NoReceipt => "missing_death_receipt_cannot_place_or_refill",
        Case::StaleLease => "obsolete_actor_lease_cannot_place_consume_or_refill",
        Case::StaleConnection => "superseded_connection_cannot_consume_or_publish_a_respawn",
        Case::LostRefill => "lost_refill_after_durable_placement_retries_without_another_death",
    };
    let h = Harness::create_with_admission_seed(admin, "c20d_respawn", false, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (controller, _) = production_generation_with_pin(deps.admitted.world_id, "content-1")?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let mut admitted = deps.admitted;
    if !matches!(case, Case::NoReceipt) {
        owner.admit_progression_session(&mut admitted).await;
        assert!(owner.progression_binding(session).is_some());
    }

    let temple = owner.home_temple(session).await.ok_or("home temple")?;
    let death_cell = MovementLocalPosition {
        x: temple.x + 1,
        ..temple
    };
    let lease_generation = if matches!(case, Case::StaleLease) {
        1
    } else {
        2
    };
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    CharacterId::decode(&id(41)).map_err(debug)?,
                    lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let first_death = lethal_hit(&owner, actor, session, death_cell).await?;
    let (death, old_occurrence) = if matches!(case, Case::WrongOccurrence) {
        owner
            .respawn_after_death(actor, session, first_death)
            .await
            .ok_or("first death settles and refills")?;
        let next = lethal_hit(&owner, actor, session, death_cell).await?;
        assert_ne!(next.occurrence, first_death.occurrence);
        (next, Some(first_death))
    } else {
        (first_death, None)
    };
    let committed = if matches!(case, Case::NoReceipt) {
        None
    } else {
        let (status, committed) = owner.settle_death(actor, session, death, false).await;
        assert!(matches!(status, SessionDeath::Durable));
        Some(committed.ok_or("settled death receipt")?)
    };
    let original = pending(&h).await?;
    assert_eq!(original.len(), usize::from(committed.is_some()));
    if matches!(case, Case::Unreproducible) {
        // Emulate a pending cell that the current map pin cannot reproduce.
        let (occurrence, _) = original.first().ok_or("pending death")?;
        replace_pending_cell(
            &h,
            *occurrence,
            &crate::gameplay_transport::cell_bytes(death_cell),
        )
        .await?;
    }

    let before = pending(&h).await?;
    if let Some(old_death) = old_occurrence {
        assert!(
            !owner
                .place_and_consume_settled_respawn(actor, session, old_death.occurrence)
                .await
        );
        assert!(
            owner
                .respawn_after_death(actor, session, old_death)
                .await
                .is_none()
        );
    }

    if matches!(case, Case::NoReceipt) {
        assert!(
            !owner
                .place_and_consume_settled_respawn(actor, session, death.occurrence)
                .await
        );
    }

    let stale_continuity = if matches!(case, Case::StaleConnection) {
        let current = current_fence(&owner, session).await?;
        let mut stale = admitted.continuity;
        stale.connection_generation = current.connection_generation.get();
        let generation = stale.connection_generation + 1;
        super::set_receipt_replay_generation(&h.pool, current.item_fence(), generation).await?;
        owner
            .states
            .spell_states
            .lock()
            .await
            .replace_cooldown_transport(actor, session, generation);
        assert!(
            owner
                .tick_actor_vitals(actor, session, &stale)
                .await
                .is_none()
        );
        Some(stale)
    } else {
        None
    };

    if matches!(case, Case::LostRefill) {
        assert!(
            owner
                .place_and_consume_settled_respawn(actor, session, death.occurrence)
                .await
        );
        assert!(owner.states.spell_states.lock().await.is_dead(actor));
        assert!(pending(&h).await?.is_empty());
        let current = current_fence(&owner, session).await?;
        let saved = h
            .root
            .read_character_last_position(&authority, &h.node, current)
            .await
            .map_err(debug)?
            .ok_or("durable placement before refill")?;
        assert_eq!(
            (
                saved.record.cell.x,
                saved.record.cell.y,
                saved.record.cell.floor
            ),
            (temple.x, temple.y, temple.floor)
        );
        // Rebuild the admission owner before the original connection can publish
        // a refill. First-entry positioning must select the committed temple.
        let successor = Dependencies::new()?;
        let successor_owner = successor.owner(&h, &authority);
        let position = successor_owner
            .read_admission_position(current)
            .await
            .map_err(|()| "successor reads durable placement")?;
        assert!(matches!(
            position,
            crate::gameplay_transport::last_position::AdmissionPosition::Stored(_)
        ));
        {
            let mut runtime = successor.runtime.lock().await;
            successor_owner
                .initialize_admitted_position(&mut runtime, successor.actor, session, &position)
                .await
                .map_err(debug)?;
            assert_eq!(
                runtime
                    .read_actor_position(successor.actor)
                    .map_err(debug)?
                    .position(),
                temple
            );
        }
        let (_, vitals) = owner
            .respawn_after_death(actor, session, death)
            .await
            .ok_or("retried refill")?;
        assert_eq!(
            (vitals.health, vitals.mana),
            (vitals.max_health, vitals.max_mana)
        );
        assert!(
            owner
                .respawn_after_death(actor, session, death)
                .await
                .is_none()
        );
        let receipt = h
            .root
            .reconcile_character_death(&authority, death.occurrence)
            .await
            .map_err(debug)?
            .ok_or("retained receipt")?;
        assert_eq!(
            receipt.committed_character_revision,
            committed
                .ok_or("initial receipt")?
                .committed_character_revision
        );
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_death_receipts WHERE character_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(41)))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, 1);
    } else {
        if !matches!(case, Case::StaleConnection | Case::WrongOccurrence) {
            assert!(
                owner
                    .respawn_after_death(actor, session, death)
                    .await
                    .is_none()
            );
        }
        assert!(owner.states.spell_states.lock().await.is_dead(actor));
        assert_eq!(pending(&h).await?, before);
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            death_cell
        );
    }
    if let Some(mut successor) = stale_continuity {
        successor.connection_generation += 1;
        let (revision, lethal) = owner
            .tick_actor_vitals(actor, session, &successor)
            .await
            .ok_or("successor lethal delta")?;
        assert_eq!(lethal.health, 0);
        successor.vitals_revision = revision;
        let (_, vitals) = owner
            .tick_actor_vitals(actor, session, &successor)
            .await
            .ok_or("successor refill")?;
        assert_eq!(
            (vitals.health, vitals.mana),
            (vitals.max_health, vitals.max_mana)
        );
        assert!(pending(&h).await?.is_empty());
    }
    if matches!(case, Case::Unreproducible) {
        let (occurrence, cell) = original.first().ok_or("original pending death")?;
        replace_pending_cell(&h, *occurrence, cell).await?;
        // TibiaWiki, Death (https://tibia.fandom.com/wiki/Death): respawn at the
        // home temple with restored pools.
        let (_, vitals) = owner
            .respawn_after_death(actor, session, death)
            .await
            .ok_or("refill after successful placement")?;
        assert_eq!(
            (vitals.health, vitals.mana),
            (vitals.max_health, vitals.max_mana)
        );
        assert!(pending(&h).await?.is_empty());
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            temple
        );
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
