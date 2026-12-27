//! Selected quest tools retain a live target through the fenced value commit.

pub mod carried_demand;
pub mod corpse_transform;

use crate::foundation::{CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CELESTIAL_CHART_UTC_MS: u64;
}

pub fn matches_carried_site(
    callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
    position: Option<crate::foundation::MovementLocalPosition>,
) -> bool {
    callback
        .survey
        .as_ref()
        .and_then(oteryn_gameplay_quests::quest::reward_callbacks::Survey::constellation_site)
        .is_none_or(|site| position.is_some_and(|at| site.contains(at.x, at.y, at.floor)))
}

pub struct CarriedQuestUseRead<'a> {
    pub command: CommandRef,
    pub encoded: Vec<u8>,
    pub inventory: &'a crate::durability::item_use::ItemUseInventory,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn carried_survey_position(
        &self,
        actor: ExactActorRef,
        candidates: &[&oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback],
    ) -> Result<Option<crate::foundation::MovementLocalPosition>, ()> {
        if candidates.iter().all(|callback| {
            callback
                .survey
                .as_ref()
                .and_then(
                    oteryn_gameplay_quests::quest::reward_callbacks::Survey::constellation_site,
                )
                .is_none()
        }) {
            return Ok(None);
        }
        self.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map(|at| Some(at.position()))
            .map_err(|_| ())
    }

    pub async fn quest_hotkey_source(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        inventory: &crate::durability::item_use::ItemUseInventory,
    ) -> Option<[u8; 16]> {
        let oteryn_protocol_oteryn::world_object::UseTarget::ItemByDefinition(reference) =
            intent.target
        else {
            return None;
        };
        let (runtime, states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        let index =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )?;
        let definition =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(
                index, reference,
            )?;
        let reserved = states
            .item_uses
            .reserved_sources(actor, command.game_session_id);
        match inventory.first_unreserved(&definition, reserved) {
            Err(oteryn_gameplay_items::hotkey_search::HotkeyRefusal::EquipmentSource)
                if definition.production_key == TOOL_BINDINGS.corpse_tool
                    && intent.use_with_map_item.is_some() =>
            {
                inventory
                    .equipment
                    .iter()
                    .find(|item| {
                        item.definition == definition && !reserved.contains(&item.item_instance_id)
                    })
                    .map(|item| item.item_instance_id)
            }
            result => result.ok(),
        }
    }

    /// The authored effects of a corpse that gave something appear at the player.
    pub async fn show_corpse_cues(
        &self,
        actor: ExactActorRef,
        cues: &[oteryn_gameplay_quests::quest::npc_magic::Cue],
    ) {
        let runtime = self.runtime.lock().await;
        if let Some(map) = self.bundle_map()
            && let Ok(position) = runtime.read_actor_position(actor)
            && let Some(tile) =
                oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native(
                    position.position(),
                )
        {
            for effect in cues.iter().filter_map(|cue| cue.effect_id()) {
                map.facts.emit_movement_effect(tile, effect);
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolBindings<'a> {
    pub capture: &'a str,
    pub corpse_tool: &'a str,
    pub night_message: &'a str,
    pub tracking: &'a str,
    pub thermometer: &'a str,
    pub melted: &'a str,
    pub report: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TOOL_BINDINGS: std::sync::LazyLock<ToolBindings<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/tool-bindings.json"
        ))
        .expect("invalid tool-bindings content")
    });

#[test]
pub fn loads_tool_bindings() {
    assert!(TOOL_BINDINGS.corpse_tool != TOOL_BINDINGS.thermometer);
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn survey_allows_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        survey: Option<&oteryn_gameplay_quests::quest::reward_callbacks::Survey>,
    ) -> Result<bool, ()> {
        let Some(survey) = survey else {
            return Ok(true);
        };
        let character = command.item_fence.ok_or(())?.character_id;
        let position = self
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position();
        if let Some(site) = survey.constellation_site() {
            use crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS;
            use crate::world_clock::SUNRISE_START;
            use crate::world_clock::WorldClockSource;
            use crate::world_clock::in_world_time;
            let utc = self.host.world_clock_utc_ms();
            #[cfg(any(test, feature = "test-support"))]
            let utc = CELESTIAL_CHART_UTC_MS.try_with(|clock| *clock).ok().or(utc);
            let night = utc
                .and_then(|now| {
                    WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS).tibian_minute(now)
                })
                .is_some_and(|minute| in_world_time(minute, 18 * 60, SUNRISE_START));
            if !night {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, TOOL_BINDINGS.night_message);
            }
            return Ok(night && site.contains(position.x, position.y, position.floor));
        }
        let reported_at = self
            .states
            .quest_sessions
            .lock()
            .map_err(|_| ())?
            .get(&command.game_session_id)
            .and_then(|session| session.copy.as_ref())
            .ok_or(())?
            .tracks()
            .get(TOOL_BINDINGS.tracking)
            .copied()
            .unwrap_or(0);
        if let Some(clue) = survey.clue(
            character.as_bytes(),
            reported_at,
            oteryn_gameplay_world_change::daily::draw_for_epoch(
                self.world_id.as_bytes(),
                self.reset_epoch,
                "spike.hottest_pool",
            ),
            position.x,
            position.y,
            position.floor,
        ) {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, &clue);
            return Ok(false);
        }
        Ok(true)
    }
}
