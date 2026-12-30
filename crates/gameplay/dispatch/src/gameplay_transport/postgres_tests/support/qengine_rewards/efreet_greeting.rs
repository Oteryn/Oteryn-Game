//! A wrong greeting must not engage the general. One admitted utterance
//! installs one delayed condition, including when the result is replayed.
use super::super::super::grizzly_npc_fixtures::wire;
use super::{
    AdmittedSession, ComposedFreshAdmission, EntityRef, NpcIntentDisposition, TestResult, talk,
};
use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement};
use oteryn_gameplay_foundation::foundation::{
    condition::TickFacts, owner_timer::SemanticTimeMicros,
};
use oteryn_simulation_determinism::DecisionOccurrenceId;

async fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<(u64, u32, u32)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(
            &runtime,
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
        )
        .ok_or("live speaker")?;
    let mut fires = state
        .owned_conditions()
        .instances()
        .iter()
        .filter(|instance| instance.provenance().definition_key == "environment.soulfire");
    let fire = fires.next().ok_or("missing soulfire")?;
    assert!(fires.next().is_none());
    assert_eq!(
        fire.definition().values(),
        ConditionValues::DamageOverTime {
            element: DotElement::Fire,
            total_min: 1500,
            total_max: 1500,
            per_tick: 10,
            interval_ms: 5000,
            delayed: true
        }
    );
    Ok((fire.started_at(), fire.sequence(), fire.remaining_total()))
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    let next = admitted.continuity.next_command_id;
    wire::talk(owner, admitted, npc, &[(next, "hi")]).await?;
    let applied = snapshot(owner, admitted).await?;
    assert_eq!(applied.2, 1500);
    wire::talk(owner, admitted, npc, &[(next, "hi")]).await?;
    assert_eq!(snapshot(owner, admitted).await?, applied);
    assert_eq!(
        talk(owner, admitted, npc, 19_120, "mission").await?,
        NpcIntentDisposition::NoConversation
    );
    owner.clock_origin -= std::time::Duration::from_secs(5);
    let actor = admitted.runtime_actor.ok_or("actor")?;
    {
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let tick = states
            .tick_source_player_conditions(
                &mut runtime,
                actor,
                admitted.game_session_id,
                DecisionOccurrenceId::from_bytes([7; 16]),
                TickFacts::default(),
                SemanticTimeMicros::from_micros(applied.0 + 5_000_000),
            )
            .ok_or("delayed fire tick")?;
        assert_eq!(tick.damage, 10);
    }
    assert_eq!(snapshot(owner, admitted).await?.2, 1490);
    Ok(())
}
