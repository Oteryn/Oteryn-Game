use super::classic_quests_fixtures::{install, progress, talk};
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::quest_state::{QuestTransitionOutcome, npc_program::NpcProgramRequest};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::{
    npc_rules::NpcRuleTrigger,
    world_callbacks::{Offering, Position},
};

const SPECTULUS: &str = "oteryn:npc.spectulus";
const STAGE: &str = "oteryn:quest-progress/quest/u8_54/sea_of_light/questline";
const MISSION: &str = "oteryn:quest-progress/quest/u8_54/sea_of_light/mission1";
const TIMER: &str = "oteryn:quest-progress/quest/u8_54/sea_of_light/study_timer";
const HAND_IN: &str = "oteryn:quest-npc/sea-of-light/spectulus/hand-in";
pub(super) const START: Position = Position {
    x: 33294,
    y: 31677,
    floor: -15,
};

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let [spectulus, beggar] =
        install(owner, admitted, [SPECTULUS, "oteryn:npc.shoddy_beggar"]).await?;
    for (command, text) in [(3000, "hi"), (3001, "mission"), (3002, "yes")] {
        talk(owner, admitted, spectulus, command, text).await?;
    }
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: START,
            item: "oteryn:item.tibia.i3031".into(),
            count: 2,
        },
        600,
        true,
    )
    .await?;
    talk(owner, admitted, spectulus, 3003, "bye").await?;
    for (command, text) in [(3004, "hi"), (3005, "scientist"), (3006, "yes")] {
        talk(owner, admitted, beggar, command, text).await?;
    }
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 2);
    talk(owner, admitted, beggar, 3007, "bye").await?;
    talk(owner, admitted, spectulus, 3008, "hi").await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let experience = || {
        sqlx::query_scalar::<_, i64>(
        "SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).to_vec()).fetch_one(&h.pool)
    };
    let before_xp = experience().await?;
    let now = || {
        sqlx::query_scalar::<_, i64>("SELECT floor(extract(epoch FROM now()))::bigint")
            .fetch_one(&h.pool)
    };
    let before = now().await?;
    talk(owner, admitted, spectulus, 3009, "mission").await?;
    let after = now().await?;
    assert_eq!(progress(owner, admitted, authority, STAGE).await?, 3);
    assert_eq!(progress(owner, admitted, authority, MISSION).await?, 3);
    assert!(
        (before + 1800..=after + 1800)
            .contains(&progress(owner, admitted, authority, TIMER).await?)
    );
    let consumed: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_quest_callback_consumptions WHERE transition_key=$1 AND before_item->>'definition_production_key'='oteryn:item.tibia.i9696'",
    ).bind(HAND_IN).fetch_one(&h.pool).await?;
    assert_eq!(consumed, 1);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert_eq!(experience().await?, before_xp + 400);

    let replay = owner
        .root
        .reconcile_npc_program(
            authority,
            fence.character_id,
            NpcProgramRequest {
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(3009).map_err(debug)?,
                ),
                npc: SPECTULUS.into(),
                trigger: NpcRuleTrigger::Say,
                message: "mission".into(),
                topic: 0,
                transition_key: HAND_IN.into(),
            },
        )
        .await
        .map_err(debug)?
        .ok_or("missing hand-in receipt")?;
    assert!(matches!(
        replay.transition,
        QuestTransitionOutcome::AlreadyCommitted(_)
    ));
    let pending = talk(owner, admitted, spectulus, 3010, "mission").await?;
    assert!(pending.iter().any(|line| line.contains("still working")));
    assert_eq!(experience().await?, before_xp + 400);
    Ok(())
}
