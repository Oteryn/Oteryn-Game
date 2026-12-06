//! Applies feature replies that do not need session-loop state.
use super::Outbox;
use oteryn_client_runtime::cyclopedia_map::raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1;
use oteryn_client_runtime::raw_feature::{
    FeatureCommand, house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
};
use oteryn_session::GatedCommandResult;

pub(super) fn apply_feature_result(
    outbox: &Outbox,
    command: &FeatureCommand,
    result: &GatedCommandResult,
    statistics_request_id: Option<u64>,
) {
    match command.capability {
        7 => outbox.console_result(result),
        10
        | oteryn_session::analyser_party::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1
        | oteryn_session::analyser_party::CAPABILITY_ANALYSER_PARTY_VALUATION_V1
        | oteryn_session::analyser_catalogue::CAPABILITY_ANALYSER_NPC_PRICES_V1 => {
            outbox.analyser_result(command, result)
        }
        63 => outbox.market_details_result(command, result),
        72 if command.kind
            == oteryn_client_runtime::task_board::task_board::soulpit::COMMAND_TYPE =>
        {
            outbox.soulseal_result(command, result)
        }
        72 | 474 | oteryn_session::task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1 => {
            outbox.task_board_full_result(result)
        }
        14 => outbox.player_trade_container_result(result),
        25 | 67 | 87 | CAPABILITY_HOUSE_FURNITURE_ROTATION_V1 => {
            outbox.properties_result(command, result)
        }
        53 => outbox.world_event_result(result),
        54 | 55 | 115 | 150 | 207 | 511 | 596 => outbox.properties_result(command, result),
        39 | 49 | 57 | 134 | 515 | 614 => outbox.properties_result(command, result),
        CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1 => {
            outbox.cyclopedia_raid_warnings_result(result);
        }
        97 if command.kind == 113 && command.payload == [5] => {
            outbox.premium_game_result(command, result)
        }
        97 | 149 => outbox.properties_result(command, result),
        59 | 86 | 99 => outbox.properties_result(command, result),
        76 | 103 | 146 | 152 | 447 | 585 => outbox.properties_result(command, result),
        oteryn_client_runtime::imbuement_details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1 => {
            outbox.imbue_details_result(command, result)
        }
        117 => outbox.boss_encounter_result(result),
        151 => outbox.daily_boost_result(result),
        182 => match command.kind {
            738 => outbox.daily_reward_details_result(result),
            oteryn_session::daily_reward::returner::QUERY
            | oteryn_session::daily_reward::returner::CLAIM => {
                outbox.daily_reward_returner_result(command.kind, result)
            }
            _ => {}
        },
        132 => outbox.trade_inspection_result(command, result),
        170 => outbox.arena_result(result),
        195 | 448 => outbox.weapon_proficiency_result(result),
        148 if command.kind == 6121 => outbox.gem_presentation_result(command, result),
        148 => outbox.wheel_presentation_result(command, result),
        197 => outbox.cyclopedia_tracker_result(result),
        199 => outbox.cyclopedia_character_result_for_request(statistics_request_id, result),
        225 => outbox.boss_difficulty_result(result),
        497 => outbox.sanction_record_result(result),
        512 => outbox.channel_switch_result(command, result),
        504 => outbox.tutorial_vocation_result(result),
        250 => outbox.hireling_management_result(result),
        272 => outbox.market_funds_result(result),
        276 => outbox.condition_status_result(result),
        384 => outbox.mechanics_status_result(result),
        277 => outbox.rest_status_result(result),
        278 => outbox.battle_instinct_status_result(result),
        279 | 370 => outbox.skill_progress_result(result),
        280 => outbox.party_effects_result(result),
        381 => outbox.potion_durations_result(result),
        382 => outbox.death_protection_result(result),
        crate::play::feature_0579_familiar_appearance::protocol::CAPABILITY => {
            outbox.familiar_result(command, result)
        }
        584 if command.kind
            == oteryn_session::death_protection::COMMAND_TYPE_DEATH_REPORT_QUERY =>
        {
            outbox.death_report_result(result)
        }
        584 => outbox.blessing_holdings_result(result),
        #[cfg(bevy_shell)]
        oteryn_session::stash::CAPABILITY_STASH_ACTIONS_V1 => {
            outbox.stash_row_result(command, result)
        }
        595 if command.kind == oteryn_session::death_protection::COMMAND_TYPE_DEATH_OCCURRENCE => {
            outbox.death_occurrence_result(result)
        }
        595 => outbox.cyclopedia_character_result_for_request(None, result),
        #[cfg(bevy_shell)]
        oteryn_session::container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1 => {
            outbox.managed_move_result(result)
        }
        #[cfg(bevy_shell)]
        oteryn_session::item_rotate::CAPABILITY_ITEM_ROTATE_V1 => outbox.item_rotate_result(result),
        oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1 => {
            outbox.quick_loot_destination_result(command.kind, result);
        }
        #[cfg(bevy_shell)]
        oteryn_session::container_batch::CAPABILITY_STASH_CONTAINER_V1 => {
            outbox.stash_container_result(command, result)
        }
        _ => {}
    }
}
