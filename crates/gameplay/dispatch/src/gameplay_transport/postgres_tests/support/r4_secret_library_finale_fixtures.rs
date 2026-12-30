//! Start from the real ten-pad lever. Advance the existing owner timer, never
//! the wing progress, and drain every damage queue before checking the next raid.
use super::{TestResult, fixture::debug};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

async fn tick(owner: &ComposedFreshAdmission<'_, '_, '_>, now: u64) -> Vec<&'static str> {
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    crate::gameplay_transport::encounter_phases::tick(&mut runtime, &states, now)
        .into_iter()
        .map(|(_, line)| line)
        .collect()
}
async fn actors(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> TestResult<Vec<ExactActorRef>> {
    let runtime = owner.runtime.lock().await;
    Ok(runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .filter_map(|(actor, _, _)| {
            runtime
                .matches_live_creature_identity(actor, key.as_bytes())
                .then_some(actor)
        })
        .collect())
}
pub(super) async fn breaches(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &super::fixture::Harness,
) -> TestResult {
    let mut now = owner.owner_now().get() + 30_000_000;
    assert!(
        tick(owner, now)
            .await
            .iter()
            .any(|line| line.starts_with("THE MASTERBOOK"))
    );
    assert!(tick(owner, now).await.is_empty());
    let mut command = 12000;
    for (direction, bosses) in [
        ("NORTH EASTERN", &["the_spellstealer"][..]),
        ("SOUTH EASTERN", &["the_scion_of_havoc"][..]),
        ("SOUTH WESTERN", &["brother_chill", "brother_freeze"][..]),
        ("NORTH WESTERN", &["the_devourer_of_secrets"][..]),
    ] {
        now += 60_000_000;
        assert!(tick(owner, now - 1).await.is_empty());
        assert!(
            tick(owner, now)
                .await
                .iter()
                .any(|line| line.contains(direction))
        );
        assert!(tick(owner, now).await.is_empty());
        if direction == "NORTH WESTERN" {
            assert_eq!(
                actors(owner, "oteryn:creature.the_book_of_secrets")
                    .await?
                    .len(),
                4
            );
        }
        for (i, boss) in bosses.iter().enumerate() {
            let key = format!("oteryn:creature.{boss}");
            let targets = actors(owner, &key).await?;
            assert_eq!(targets.len(), 1);
            super::cwarlock_fixtures::kill(owner, a, targets[0], &key, command).await?;
            command += 1;
            super::creature_death_fixtures::drain_deaths(owner, a, &[]).await?;
            now += 1;
            let lines = tick(owner, now).await;
            assert_eq!(
                lines.iter().any(|line| line.starts_with("After the death")),
                i + 1 == bosses.len()
            );
        }
    }
    let awards = "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/library_liberator'";
    assert_eq!(
        sqlx::query_scalar::<_, i64>(awards)
            .fetch_one(&h.pool)
            .await?,
        0
    );
    now += 60_000_000;
    assert!(
        tick(owner, now)
            .await
            .iter()
            .any(|line| line.starts_with("The Leader"))
    );
    let key = "oteryn:creature.the_scourge_of_oblivion";
    let [target]: [_; 1] = actors(owner, key)
        .await?
        .try_into()
        .map_err(|_| "expected one leader")?;
    assert!(tick(owner, now).await.is_empty());
    now += 20_000_000;
    assert!(
        tick(owner, now)
            .await
            .iter()
            .any(|line| line.contains("reflective shields"))
    );
    now += 8_000_000;
    assert!(
        tick(owner, now)
            .await
            .iter()
            .any(|line| line.contains("devastating attack"))
    );
    now += 8_000_000;
    for (at, expected) in [(now - 1, 0), (now, 1), (now, 0)] {
        tick(owner, at).await;
        let states = owner.states.spell_states.lock().await;
        let mut active = states
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "phase lock")?;
        let mut hits = Vec::new();
        for phase in active.iter_mut() {
            if let oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::Fight::SecretLibrary(fight)=&mut phase.fight{
                hits.extend(fight.take_charge_hits());
            }
        }
        assert_eq!(hits.len(), expected);
        for hit in hits {
            assert_eq!(hit.session, a.game_session_id);
            assert!((8000..=11000).contains(&hit.amount));
        }
    }
    super::cwarlock_fixtures::kill(owner, a, target, key, command).await?;
    super::creature_death_fixtures::drain_deaths(owner, a, &[]).await?;
    assert_eq!(
        tick(owner, now + 1).await,
        [
            "NOOOO! WE HAVE BEEN FOOLED! THE ATTACK WAS A RUSE!",
            "AMIDST THE DISTRACTION THE KNOWLEDGE ABOUT THE GODBREAKER HAS BEEN STOLEN!",
            "COME TO ME! WE HAVE TO TALK!"
        ]
    );
    assert!(tick(owner, now + 1).await.is_empty());
    assert_eq!(
        sqlx::query_scalar::<_, i64>(awards)
            .fetch_one(&h.pool)
            .await?,
        1
    );
    Ok(())
}
