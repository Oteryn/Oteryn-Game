use super::super::{
    TestResult, client_e2e_runtime as support,
    fixture::{Harness, id},
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::combat::EntityRef;

#[test]
fn client_e2e_c02_bow_damages_a_visible_target_and_spends_ammunition() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::client_bow()?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED client_e2e_c02_bow_damages_a_visible_target_and_spends_ammunition"
    );
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: EntityRef,
    ammo: u32,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("archer")?;
    let session = admitted.game_session_id;
    support::play(owner, admitted, async |mut client| {
        support::target(&mut client, target).await?;
        let clock = super::super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
        let start = owner.owner_now().get();
        for pass in 0..30 {
            clock.set(start + pass * 3_000_000);
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            if owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session)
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
    let shots: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_spell_item_receipts WHERE swing_ordinal IS NOT NULL",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(shots > 0);
    let remaining: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(remaining, i64::from(ammo) - shots);
    Ok(())
}
