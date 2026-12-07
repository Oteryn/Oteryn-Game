#![cfg(unix)]

use super::fixture::{Harness, debug, fence, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_death::PublicDeathCause;
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::ConnectionGeneration;
use crate::gameplay_transport::analytics_spool::Probe;
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;

#[test]
fn adm_g9_death_dispatch_only_spools_fresh_fenced_commit_postgres() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| check_death_dispatch(admin).await).map_err(|error| error.to_string())
        })?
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
    let (spool, mut probe) = Probe::new();
    owner.analytics_spool = Some(spool);

    let mut current = fence(1)?;
    current.character_lease_generation = 2;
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
    assert!(probe.next().is_none());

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
    let died = probe
        .next()
        .ok_or("fresh commit did not reach the analytics spool")?;
    assert_eq!(died["event"], "PLAYER_DIED");
    assert_eq!(died["cause"], "UNKNOWN");
    assert_eq!(died["level"], committed.level_before);
    assert!(committed.level_after < committed.level_before);
    let leveled = probe
        .next()
        .ok_or("committed level decrease did not reach the analytics spool")?;
    assert_eq!(leveled["event"], "LEVEL_CHANGED");
    assert_eq!(leveled["level_before"], committed.level_before);
    assert_eq!(leveled["level_after"], committed.level_after);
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
    assert!(probe.next().is_none());

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
