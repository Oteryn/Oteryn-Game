use super::super::{TestResult, client_e2e_runtime as support};
use crate::bestiary_postgres_harness::{Harness, debug};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission,
    connection::AdmittedSession,
    kill_reward::DrainOutcome,
};
use oteryn_client_runtime::{
    attack::{ChaseMode, FightMode, FightModes},
    combat::{CombatCommand, EntityRef, run_combat},
    spell::SpellFeedback,
};

use super::super::client_e2e_combat_wait as combat_wait;

#[test]
fn client_e2e_c01_melee_uses_fight_modes_and_awards_one_kill() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::client_melee(stringify!(
        client_e2e_c01_melee_uses_fight_modes_and_awards_one_kill
    ))
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: EntityRef,
    creature: ExactActorRef,
) -> TestResult {
    let session = admitted.game_session_id;
    owner
        .runtime
        .lock()
        .await
        .set_test_creature_health(creature, 1)
        .map_err(debug)?;
    support::play(owner, admitted, async |mut client| {
        let modes = FightModes {
            fight_mode: FightMode::Offensive,
            chase: ChaseMode::Chase,
            ..FightModes::DEFAULT
        };
        let report = run_combat(
            &mut client,
            &mut SpellFeedback::default(),
            CombatCommand::Modes(modes),
        )
        .await?;
        assert_eq!(report.text(), Some("Combat modes updated"));
        assert_eq!(
            client.combat_state().ok_or("combat mode state")?.modes,
            modes
        );
        support::target(&mut client, target).await?;
        // The live combat turn retries weapon observation and drives due swings.
        combat_wait::for_client_state(&mut client, "melee target removal", |client| {
            client
                .world_entities()
                .is_some_and(|view| view.get(&target).is_none())
        })
        .await?;
        assert_eq!(owner.runtime.lock().await.live_creature_health(creature), None);
        Ok(())
    })
    .await?;
    assert!(
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_until(async || owner.drain_kill_rewards(session).await == DrainOutcome::Drained)
            .await,
        "melee kill reward did not drain"
    );
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 1);
    Ok(())
}
