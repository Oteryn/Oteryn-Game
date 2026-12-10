use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::combat::EntityRef;

#[test]
fn client_e2e_c03_perfect_shot_leech_updates_health_and_mana() -> TestResult {
    super::client_leech(stringify!(
        client_e2e_c03_perfect_shot_leech_updates_health_and_mana
    ))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: EntityRef,
) -> TestResult<(u32, u32)> {
    let actor = admitted.runtime_actor.ok_or("leech caster")?;
    let session = admitted.game_session_id;
    support::play(owner, admitted, async |mut client| {
        let before = *client.actor_vitals().ok_or("initial leech vitals")?;
        assert_eq!((before.health, before.mana), (1, 0));
        support::target(&mut client, target).await?;
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        // The worn setup adds 42 perfect-shot damage and leeches half of that hit.
        let paid = ((1 + 21).min(before.max_health), 21.min(before.max_mana));
        support::wait_for(&mut client, |client| {
            client
                .actor_vitals()
                .is_some_and(|v| (v.health, v.mana) == paid)
        })
        .await?;
        Ok(paid)
    })
    .await
}
