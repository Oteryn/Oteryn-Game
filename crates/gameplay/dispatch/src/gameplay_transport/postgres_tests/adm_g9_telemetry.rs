use super::fixture::{Harness, debug, fence, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_death::PublicDeathCause;
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::ConnectionGeneration;
use crate::gameplay_transport::analytics_spool::{AnalyticsSpool, StreamScope};
use crate::gameplay_transport::canonical_uuid;
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use std::sync::Arc;
use tokio::sync::mpsc;

#[test]
fn adm_g9_death_dispatch_only_spools_fresh_fenced_commit_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(check_death_dispatch).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "ADM-G9 dispatch case panicked")?
        .map_err(Into::into)
}

async fn check_death_dispatch(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "adm_g9_death", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let mut owner = dependencies.owner(&h, &authority);
    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    let scope = StreamScope {
        world_id: current.runtime_scope.world_id(),
        channel_id: owner.channel_id,
        node_id: owner.holder.fact().node_id(),
    };
    let (spool, mut drain) = AnalyticsSpool::bounded(scope).ok_or("stream identity")?;
    owner.analytics_spool = Some(Arc::new(spool));
    let request = death_request(90)?;
    let mut stale = current;
    stale.connection_generation =
        ConnectionGeneration::new(current.connection_generation.get() + 1).map_err(debug)?;
    assert!(matches!(
        owner
            .settle_source_player_death(stale, request.clone(), None, None)
            .await,
        Err(CharacterProgressionError::AuthorityRejected)
    ));
    let mut bad = request.clone();
    bad.respawn_position.clear();
    assert!(matches!(
        owner
            .settle_source_player_death(current, bad, None, None)
            .await,
        Err(CharacterProgressionError::InvalidInput)
    ));
    assert_eq!(
        drain.events.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    );

    let committed = owner
        .settle_source_player_death(current, request.clone(), None, None)
        .await
        .map_err(debug)?;
    let retained = h
        .root
        .reconcile_character_death(&authority, committed.occurrence)
        .await
        .map_err(debug)?;
    assert_eq!(retained.as_ref(), Some(&committed));
    let died = serde_json::to_value(drain.events.try_recv()?)?;
    let leveled = serde_json::to_value(drain.events.try_recv()?)?;
    assert_eq!(drain.scope, scope);
    assert_eq!(died["kind"], "PLAYER_DIED");
    assert_eq!(died["actor"]["account_id"], canonical_uuid(&id(40)));
    assert_eq!(
        died["actor"]["character_id"],
        canonical_uuid(committed.character_id.as_bytes())
    );
    assert_eq!(
        died["session"]["game_session_id"],
        canonical_uuid(current.game_session_id.as_bytes())
    );
    assert_eq!(
        died["session"]["generation"],
        current.connection_generation.get().to_string()
    );
    assert_eq!(died["payload"]["cause"], "OTHER");
    assert_eq!(died["payload"]["level"], committed.level_before);
    assert!(committed.level_after < committed.level_before);
    assert_eq!(leveled["kind"], "LEVEL_CHANGED");
    assert_eq!(leveled["payload"]["previous_level"], committed.level_before);
    assert_eq!(leveled["payload"]["level"], committed.level_after);
    assert_eq!(leveled["actor"], died["actor"]);
    assert_eq!(leveled["session"], died["session"]);
    assert_ne!(leveled["event_id"], died["event_id"]);
    assert_eq!(leveled["occurred_at_ms"], died["occurred_at_ms"]);

    let replayed = owner
        .settle_source_player_death(current, request.clone(), None, None)
        .await
        .map_err(debug)?;
    assert_eq!(replayed, committed);
    let mut changed = request;
    changed.public_cause = Some(PublicDeathCause::UnidentifiedCreature);
    assert!(matches!(
        owner
            .settle_source_player_death(current, changed, None, None)
            .await,
        Err(CharacterProgressionError::ConflictingOccurrence)
    ));
    assert_eq!(
        drain.events.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    );

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
