use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub(super) const NAME: &str = "m01b/q115-rookie-fortress";
pub(super) const CALLBACK: &str = "rookie-fortress-admission";

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_crop};
    let callback = super::quest_world_callbacks_fixtures::callback(CALLBACK)?;
    let entry = callback.selector.position.ok_or("Fortress STEP selector")?;
    let fight = callback
        .effects
        .encounter
        .as_ref()
        .ok_or("Fortress encounter")?;
    let recovery = callback
        .effects
        .encounter_recovery
        .ok_or("Fortress recovery")?;
    let floor = entry.floor.unsigned_abs();
    native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z10-x124-y125.b3"
            )),
            region: (floor, entry.x / 256, entry.y / 256),
            bounds: (
                fight.room_min.x,
                fight.room_min.y.min(recovery.return_to.y),
                recovery.return_to.x + 1,
                fight.room_max.y.max(recovery.return_to.y) + 1,
            ),
            start: (entry.x + 1, entry.y),
            expected: Vec::new(),
        },
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    entry: &Callback,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::{local, wire};
    use oteryn_protocol_oteryn::world_spatial::{
        StepDirection, StepDisposition, decode_step_result, encode_step_intent,
    };

    let gate = entry.storage.first().ok_or("Fortress quest gate")?;
    let character = admitted
        .item_fence
        .ok_or("admitted Item fence")?
        .character_id;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    // A quest track needs a Character past its initial revision.
    sqlx::query(include_str!(
        "../../../../../../../apps/game-server/tests/support/advanced_character_fixture.sql"
    ))
    .bind(character.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_quest_tracks
         (character_id, track_key, quest_key, value, committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&gate.track)
    .bind(&entry.quest)
    .bind(gate.minimum)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;

    let actor = admitted.runtime_actor.ok_or("native actor")?;
    let session = admitted.game_session_id;
    let fight = entry.effects.encounter.as_ref().ok_or("Fortress fight")?;
    let recovery = entry
        .effects
        .encounter_recovery
        .ok_or("Fortress recovery")?;
    let landing = fight.players.first().ok_or("solo admission")?.to;
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("owner clock")?;
    let reply = wire(
        owner,
        admitted,
        1,
        1,
        encode_step_intent(StepDirection::West),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    let baseline = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(landing)
        );
        assert!(
            runtime
                .current_live_creature_census()
                .map_err(debug)?
                .iter()
                .any(|creature| {
                    runtime.companion_snapshot(*creature).is_ok_and(|snapshot| {
                        snapshot.state.policy.definition_key == fight.monsters[0].creature
                    })
                })
        );
        let mut spells = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?;
        let state = spells
            .get_mut(&runtime, actor, session)
            .ok_or("live actor pools")?;
        let maximum = state.vitals().health;
        assert!(maximum > 1);
        state.set_health_for_test(maximum - 1);
        maximum
    };

    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(
        current(owner, actor, session).await?,
        (local(landing), baseline - 1)
    );
    let deadline = owner
        .states
        .quest_callbacks
        .next_encounter_due_us()
        .ok_or("live timeout")?;
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_micros(deadline + 1))
        .ok_or("test deadline")?;
    let blocker = owner
        .runtime
        .lock()
        .await
        .admit_encounter_actor("oteryn:creature.rat", 20, local(recovery.return_to))
        .map_err(debug)?;
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(
        current(owner, actor, session).await?,
        (local(landing), baseline - 1)
    );
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(blocker)
        .map_err(debug)?;
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(
        current(owner, actor, session).await?,
        (local(recovery.return_to), baseline)
    );
    assert!(
        owner
            .states
            .quest_callbacks
            .next_encounter_due_us()
            .is_none()
    );

    {
        let runtime = owner.runtime.lock().await;
        let mut spells = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| "fixture spell state is busy")?;
        spells
            .get_mut(&runtime, actor, session)
            .ok_or("returned actor pools")?
            .set_health_for_test(baseline - 1);
        assert!(
            runtime
                .current_live_creature_census()
                .map_err(debug)?
                .is_empty()
        );
    }
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(
        current(owner, actor, session).await?,
        (local(recovery.return_to), baseline - 1)
    );
    let committed: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&gate.track)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(committed, gate.set);
    Ok(())
}

async fn current(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult<(crate::foundation::MovementLocalPosition, u32)> {
    let runtime = owner.runtime.lock().await;
    let spells = owner
        .states
        .spell_states
        .try_lock()
        .map_err(|_| "fixture spell state is busy")?;
    let before = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let health = spells
        .get(&runtime, actor, session)
        .ok_or("live actor pools")?
        .vitals()
        .health;
    Ok((before, health))
}
