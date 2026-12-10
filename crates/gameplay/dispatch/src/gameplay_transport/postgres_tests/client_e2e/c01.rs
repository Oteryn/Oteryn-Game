use super::super::{TestResult, client_e2e_runtime as support};
use crate::bestiary_postgres_harness::{Harness, debug};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    attack::{ChaseMode, FightMode, FightModes},
    combat::{CombatCommand, EntityRef, run_combat},
    spell::SpellFeedback,
};

#[test]
fn client_e2e_c01_melee_uses_fight_modes_and_awards_one_kill() -> TestResult {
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
    let actor = admitted.runtime_actor.ok_or("melee actor")?;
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
        let clock = super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
        let start = owner.owner_now().get();
        for pass in 0..8 {
            clock.set(start + pass * 3_000_000);
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            if owner
                .runtime
                .lock()
                .await
                .live_creature_health(creature)
                .is_none()
            {
                break;
            }
        }
        support::wait_for(&mut client, |client| {
            client
                .world_entities()
                .is_some_and(|view| view.get(&target).is_none())
        })
        .await?;
        Ok(())
    })
    .await?;
    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await
            == crate::gameplay_transport::kill_reward::DrainOutcome::Drained
        {
            break;
        }
    }
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 1);
    Ok(())
}
