use super::*;
use oteryn_protocol_oteryn::chat::ChatLine;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, West};

pub(super) async fn check(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    members: &mut [AdmittedSession],
    lever: &WorldObjectTarget,
) -> TestResult {
    let session = members[0].game_session_id;
    owner
        .states
        .chat
        .admit(session, "Leader", owner.owner_now());
    step(owner, &mut members[3], West).await?;
    let incomplete = refused(owner, &mut members[0], lever).await?;
    step(owner, &mut members[3], East).await?;
    // Exercise the lever independently of the approach door's level check.
    let fourth = members[3];
    async fn set_level(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        fourth: AdmittedSession,
        level: u32,
    ) -> TestResult {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(
                &runtime,
                fourth.runtime_actor.ok_or("fourth actor")?,
                fourth.game_session_id,
            )
            .ok_or("fourth state")?
            .facts
            .level = level;
        Ok(())
    }
    set_level(owner, fourth, 99).await?;
    let underlevel = refused(owner, &mut members[0], lever).await?;
    set_level(owner, fourth, 100).await?;
    assert_eq!(
        (incomplete, underlevel),
        (
            vec![ChatLine::Private {
                speaker_name: "Game".into(),
                text: "Four players are required to start the quest.".into()
            }],
            vec![ChatLine::Private {
                speaker_name: "Game".into(),
                text: "All the players need to be level 100 or higher.".into()
            }],
        )
    );
    Ok(())
}

async fn refused(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    leader: &mut AdmittedSession,
    lever: &WorldObjectTarget,
) -> TestResult<Vec<ChatLine>> {
    assert_eq!(
        use_target(owner, leader, lever).await?,
        UseDisposition::Rejected
    );
    Ok(owner.states.chat.drain(leader.game_session_id))
}
