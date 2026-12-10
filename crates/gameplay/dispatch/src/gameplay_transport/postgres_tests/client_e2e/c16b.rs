use super::super::{
    TestResult, client_e2e_runtime as support,
    fixture::{Harness, id},
};
use crate::foundation::GameSessionId;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::world_interaction::Target;
use oteryn_session::EntityRef;

#[test]
fn client_e2e_c16b_paralyze_spends_a_charge_only_after_login_protection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::run_case(
        stringify!(client_e2e_c16b_paralyze_spends_a_charge_only_after_login_protection),
        super::Scenario::ClientPlayer,
    )
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    victim: EntityRef,
    decided_at: i64,
) -> TestResult {
    use super::{
        FreshAdmissionAuthority, assert_durable, debug, login_protection_clock, paralysis,
    };
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let target = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .players
        .into_iter()
        .find(|player| player.actor.placement_identity() == victim.identity)
        .ok_or("target")?
        .actor;
    let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let mut modes = oteryn_protocol_oteryn::pvp_expert::ExpertFightModes::default();
    modes.modes.secure = false;
    modes.expert = oteryn_protocol_oteryn::pvp_expert::ExpertMode::RedFist;
    assert_eq!(
        owner
            .set_expert_fight_modes(actor, session, admitted.continuity.next_command_id, modes)
            .await
            .map_err(debug)?,
        oteryn_session::AttackIntentDisposition::Ok
    );
    support::play(owner, admitted, async |mut client| {
        let entry =
            |client: &oteryn_session::Session<_>| client.inventory()?.entries.first().copied();
        let source = entry(&client).ok_or("Paralyze rune stack")?;
        let position = client
            .world_entities()
            .and_then(|view| view.get(&victim))
            .ok_or("visible victim")?
            .position;
        assert_eq!(source.count.get(), 3);
        assert_eq!(
            support::use_rune(
                &mut client,
                source.handle,
                Target::Creature(victim),
                position,
                false
            )
            .await?,
            "Use with: illegal target or blocked line of sight"
        );
        assert_eq!(entry(&client), Some(source));
        assert_durable(h, (3, 0, 0)).await?;
        assert_eq!(
            paralysis(owner, target, target_session, owner.owner_now().get()).await?,
            None
        );

        let _expired = login_protection_clock::at(decided_at + 10);
        assert_eq!(
            support::use_rune(
                &mut client,
                source.handle,
                Target::Creature(victim),
                position,
                false
            )
            .await?,
            "Use with: completed"
        );
        support::wait_for(&mut client, |client| {
            entry(client).is_some_and(|item| item.count.get() == 2)
        })
        .await?;
        let now = owner.owner_now().get();
        assert_eq!(
            paralysis(owner, target, target_session, now).await?,
            Some((now, 6_000, 40))
        );
        assert_durable(h, (2, 1, 1)).await
    })
    .await
}
