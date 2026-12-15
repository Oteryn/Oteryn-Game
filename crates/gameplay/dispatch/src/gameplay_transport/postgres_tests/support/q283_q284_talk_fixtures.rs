use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    let tarun = name == "qengine-rewards-q283-tarun";
    let key = if tarun {
        "oteryn:quest.within_the_tides_quest"
    } else {
        "oteryn:quest.authored.20_years_a_cook_quest"
    };
    let stage = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.authored_bindings())
        .and_then(|bindings| bindings.quests.iter().find(|quest| quest.quest == key))
        .and_then(|quest| quest.stages.iter().find(|stage| stage.key == "s1"))
        .ok_or("production assignment binding")?;
    let Trigger::NpcDialogue { callback, .. } = &stage.trigger else {
        return Err("expected production TALK binding".into());
    };
    assert!(!stage.completes);
    let callback = callback.as_ref().clone();
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 4, 6, 11, 15, 18, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );

    let npc_key = if tarun {
        "oteryn:npc.tarun"
    } else {
        "oteryn:npc.cheaty"
    };
    assert_eq!(callback.npc, npc_key);
    let [npc] = super::classic_quests_fixtures::install(owner, admitted, [npc_key]).await?;
    use super::qengine_rewards_fixtures::wire_reward;
    let result = wire_reward(owner, admitted, npc, &callback, false).await?.0;
    assert_eq!(result, if tarun { Rejected } else { Accepted });
    if !tarun {
        assert_eq!(
            wire_reward(owner, admitted, npc, &callback, false).await?.0,
            Rejected
        );
    }

    let receipts: (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE completes) FROM game_character_quest_receipts WHERE quest_key=$1",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, (if tarun { 0 } else { 1 }, 0));
    Ok(())
}
