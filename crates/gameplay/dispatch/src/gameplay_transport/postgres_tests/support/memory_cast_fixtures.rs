//! What the scenarios of casts, runes, shots and conjures from memory share.
use super::full_world_support::*;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;

pub(super) type Owner<'a, 'f, 's> = ComposedFreshAdmission<'a, 'f, 's>;

/// The stored Character is the druid of level 25 that is played.
pub(super) async fn store_druid(h: &Harness, magic_level: i16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let build = sqlx::query(
        "INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,\
         fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,\
         distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,\
         fishing_tries,committed_character_revision,last_build_occurrence_id) \
         SELECT character_id,'druid',$3,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,character_revision,\
         encode($2,'hex')::uuid FROM game_character_roots \
         WHERE character_id=encode($1,'hex')::uuid \
         ON CONFLICT(character_id) DO UPDATE SET vocation='druid',magic_level=$3",
    )
    .bind(id(41).as_slice())
    .bind(id(30).as_slice())
    .bind(magic_level)
    .execute(&mut *tx)
    .await?;
    assert_eq!(build.rows_affected(), 1);
    let level = sqlx::query(
        "UPDATE game_character_progression_state SET level=25,total_experience=204800 \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(level.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

/// The proof that the copies are used under, as `run_owner_watch` makes it once per second.
pub(super) async fn prove(owner: &Owner<'_, '_, '_>) -> TestResult {
    let (scope, generation) = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        (binding.runtime_scope(), binding.scope_generation())
    };
    if owner.prove_owner(scope, generation).await.map_err(debug)? {
        return Err("the scope has another owner".into());
    }
    Ok(())
}

/// The copy of the Ground, as the refresh beside the monster turns reads it.
pub(super) async fn read_ground(
    owner: &Owner<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
) -> TestResult {
    let request = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        MonsterTurnFactsRequest::sample(
            &runtime,
            owner.states.loop_ground.epoch(),
            &[player],
            &[],
            states.native_profile_pass.turn_facts().as_deref(),
        )
        .ok_or("facts request")?
    };
    let room = owner.monster_ai_room().ok_or("monster room")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    owner.load_monster_turn_facts(room, native, request).await;
    Ok(())
}

pub(super) async fn receipts(h: &Harness) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts")
        .fetch_one(&h.pool)
        .await
}
