//! Native tool USE and exact replay observe their existing committed receipt.

use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_quests::quest::authored_bindings::Trigger;

pub async fn after_tool(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: ExactActorRef,
    command: UseCommand,
) -> bool {
    let Some(catalogue) = owner.quest_catalogue.as_ref() else {
        return true;
    };
    let Some(bindings) = catalogue.authored_bindings() else {
        return true;
    };
    if !bindings
        .quests
        .iter()
        .flat_map(|quest| &quest.stages)
        .any(|stage| matches!(stage.trigger, Trigger::TerrainUse { .. }))
    {
        return true;
    }
    let Some(fence) = command.item_fence else {
        return false;
    };
    let Ok(ordinal) = CommandId::new(command.command_id) else {
        return false;
    };
    let observed = owner
        .root
        .read_quest_terrain_use(
            owner.character,
            owner.holder,
            fence,
            CommandRef::new(command.game_session_id, ordinal),
        )
        .await;
    let observation = match observed {
        Ok(Some(observation)) => observation,
        Ok(None) => return true,
        Err(error) => {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "quest_terrain_use_observation_refused reason={error:?}"
            ));
            owner.host.schedule_quest_refresh(command.game_session_id);
            return false;
        }
    };
    let mut keys = {
        let Ok(sessions) = owner.states.quest_sessions.lock() else {
            return false;
        };
        let Some(copy) = sessions
            .get(&command.game_session_id)
            .and_then(|state| state.copy.as_ref())
        else {
            return false;
        };
        bindings.terrain_use_candidates(
            catalogue,
            copy.tracks(),
            &observation.tool,
            &observation.placement,
            observation.result,
        )
    };
    let before = keys.len();
    keys.retain(|key| {
        catalogue.transition(key).is_none_or(|transition| {
            transition.quest != crate::durability::quest_world_callback::dragon_corpse_quest()
        })
    });
    if keys.len() != before {
        owner
            .host
            .refresh_quest_session(command.game_session_id, false)
            .await;
    }
    crate::gameplay_transport::quest_stage_events::commit_keys(owner, actor, command, keys, false)
        .await
}
