//! Applies feature replies that do not need session-loop state.
use super::{
    Outbox,
    routes::{FeatureRoute, PropertyRoute},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::GatedCommandResult;

pub(super) fn apply_feature_result(
    outbox: &Outbox,
    route: FeatureRoute,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    match route {
        FeatureRoute::Guide => outbox.guide_reply(command, result),
        FeatureRoute::Console => outbox.console_result(result),
        FeatureRoute::Analyser => outbox.analyser_result(command, result),
        FeatureRoute::MarketDetails => outbox.market_details_result(command, result),
        FeatureRoute::Soulpit => outbox.soulseal_result(command, result),
        FeatureRoute::TaskBoard => outbox.task_board_feature_result(command, result),
        FeatureRoute::PlayerTradeItems => outbox.player_trade_container_result(result),
        FeatureRoute::Property(
            PropertyRoute::Appearance
            | PropertyRoute::TimedItem
            | PropertyRoute::GuildBank
            | PropertyRoute::HouseMoveOut
            | PropertyRoute::Charms
            | PropertyRoute::PlayerReport
            | PropertyRoute::CharacterInfo
            | PropertyRoute::Guildhall
            | PropertyRoute::GuildWar
            | PropertyRoute::Mail
            | PropertyRoute::PartySkull
            | PropertyRoute::ContainerSort
            | PropertyRoute::RaidSchedule
            | PropertyRoute::HousePodium
            | PropertyRoute::ForgePreview
            | PropertyRoute::HouseFurnitureWrap
            | PropertyRoute::HouseFurnitureRotation
            | PropertyRoute::ImbueDetails,
        ) => outbox.properties_result(command, result),
        FeatureRoute::WorldEvent => outbox.world_event_result(result),
        FeatureRoute::RaidWarnings => outbox.cyclopedia_raid_warnings_result(result),
        FeatureRoute::Premium => outbox.premium_game_result(command, result),
        FeatureRoute::ImbueAffordability => outbox.imbue_details_result(command, result),
        FeatureRoute::BossEncounter => outbox.boss_encounter_result(result),
        FeatureRoute::DailyBoost => outbox.daily_boost_result(result),
        FeatureRoute::DailyRewardDetails => outbox.daily_reward_details_result(result),
        FeatureRoute::TradeInspection => outbox.trade_inspection_result(command, result),
        FeatureRoute::Arena => outbox.arena_result(result),
        FeatureRoute::WheelGems => outbox.gem_presentation_result(command, result),
        FeatureRoute::WheelDiagram => outbox.wheel_presentation_result(command, result),
        FeatureRoute::CyclopediaTracker => outbox.cyclopedia_tracker_result(result),
        FeatureRoute::BossDifficulty => outbox.boss_difficulty_result(result),
        FeatureRoute::Sanctions => outbox.sanction_record_result(result),
        FeatureRoute::TutorialVocation => outbox.tutorial_vocation_result(result),
        FeatureRoute::HirelingManagement => outbox.hireling_management_result(result),
        FeatureRoute::MarketFunds => outbox.market_funds_result(result),
        FeatureRoute::ConditionStatus => outbox.condition_status_result(result),
        FeatureRoute::MechanicsStatus => outbox.mechanics_status_result(result),
        FeatureRoute::RestStatus => outbox.rest_status_result(result),
        FeatureRoute::BattleInstinctStatus => outbox.battle_instinct_status_result(result),
        FeatureRoute::SkillProgress => outbox.skill_progress_result(result),
        FeatureRoute::PartyEffects => outbox.party_effects_result(result),
        FeatureRoute::PotionDurations => outbox.potion_durations_result(result),
        FeatureRoute::DeathProtection => outbox.death_protection_result(result),
        FeatureRoute::DeathReport => outbox.death_report_result(result),
        FeatureRoute::DeathOccurrence => outbox.death_occurrence_result(result),
        FeatureRoute::Familiar => outbox.familiar_result(command, result),
        FeatureRoute::QuickLootDestinations => {
            outbox.quick_loot_destination_result(command.kind, result);
        }
        FeatureRoute::AnimusExperience => outbox.animus_result(result),
        FeatureRoute::BestiaryAnimusExperience => outbox.bestiary_animus_xp_result(command, result),
        #[cfg(bevy_shell)]
        FeatureRoute::StashRow => outbox.stash_row_result(command, result),
        #[cfg(bevy_shell)]
        FeatureRoute::ItemRotate => outbox.item_rotate_result(result),
        #[cfg(bevy_shell)]
        FeatureRoute::StashContainer => outbox.stash_container_result(command, result),
        #[cfg(not(bevy_shell))]
        FeatureRoute::StashRow | FeatureRoute::ItemRotate | FeatureRoute::StashContainer => {}
        // The session loop answers these with state of its own.
        FeatureRoute::PageSeek
        | FeatureRoute::Depot
        | FeatureRoute::Staff
        | FeatureRoute::Cyclopedia
        | FeatureRoute::LiveStatus
        | FeatureRoute::Mount
        | FeatureRoute::PvpExpert
        | FeatureRoute::ItemCooldowns
        | FeatureRoute::Unrouted => {}
    }
}
