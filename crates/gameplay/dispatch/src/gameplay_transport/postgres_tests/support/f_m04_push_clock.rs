use std::time::Duration;

pub(super) async fn with_frozen_push_clock<T>(exercise: impl std::future::Future<Output = T>) -> T {
    let (release, receiver) = std::sync::mpsc::channel::<()>();
    let worker = tokio::task::spawn_blocking(move || {
        let _ = receiver.recv_timeout(Duration::from_secs(30));
    });
    tokio::time::pause();
    let outcome = exercise.await;
    tokio::time::resume();
    drop(release);
    let _ = worker.await;
    outcome
}

pub(super) async fn prepare_push_policy(
    harness: &super::fixture::Harness,
    scope: crate::foundation::RuntimeScopeRefV1,
    room: &crate::content::QualifiedNativeEntryRoom,
) -> super::TestResult {
    use crate::durability::admission_authority_guards::AdmissionGuardStore;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
    };
    let row = AdmissionGuardStore::from_root(harness.root.clone())
        .load(&[AdmissionAuthorityGuardKeyV1::Runtime(scope)])
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or("push runtime guard")?;
    let AdmissionAuthorityGuardStateV1::Runtime {
        ready: true,
        world_policy_revision,
        ..
    } = row.state
    else {
        return Err("push requires a ready runtime guard".into());
    };
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("push channel")?;
    let world = world.as_bytes().as_slice();
    let channel = channel.as_bytes().as_slice();
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(world)
        .bind(&world_policy_revision)
        .execute(&harness.pool)
        .await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'m04-push-fixture')")
        .bind(world)
        .bind(&world_policy_revision)
        .execute(&harness.pool)
        .await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world)
        .bind(channel)
        .execute(&harness.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world)
        .bind(channel)
        .bind(room.compiled().server_digest().as_slice())
        .bind(room.compiled().client_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice())
        .execute(&harness.pool)
        .await?;
    // A live push reads the target's current equipment, including an empty
    // loadout. Both admitted actors can be the target in these fixtures.
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)          VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)",
    )
    .bind(super::fixture::id(41).as_slice())
    .bind(super::fixture::id(101).as_slice())
    .execute(&harness.pool)
    .await?;
    Ok(())
}
