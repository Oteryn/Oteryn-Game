//! Which panel owns a raw command. The reply and an undelivered command both follow this
//! table, and both match it without a wildcard, so a new route cannot forget either of them.
use crate::play::{
    feature_0014_container_tree::protocol::is_page_seek,
    feature_0037_depot::protocol::{is_depot_request, is_inbox_request},
    feature_0199_cyclopedia_character::input::is_cyclopedia_command,
    feature_0579_familiar_appearance::protocol::CAPABILITY as CAPABILITY_FAMILIAR,
    feature_0605_actor_live_state::protocol::handles as is_live_status,
};
use oteryn_client_runtime::{
    coin_market,
    cui3::store::{self, browse::CAPABILITY_HOME_V1},
    cyclopedia_map::raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1,
    imbuement_details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
    pvp_expert::CAPABILITY_PVP_EXPERT_V1,
    raw_feature::{FeatureCommand, house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1},
    server_mechanic::ServerMechanicCommand,
    server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION,
    task_board::task_board::soulpit,
    world_interaction::world_object::COMMAND_TYPE_USE_INTENT,
};
use oteryn_session::{
    analyser_catalogue::CAPABILITY_ANALYSER_NPC_PRICES_V1,
    analyser_party::{
        CAPABILITY_ANALYSER_PARTY_INTERVAL_V1, CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
    },
    animus_mastery::{CAPABILITY_ANIMUS_MASTERY_XP_V1, COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY},
    battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY,
    container_batch::CAPABILITY_STASH_CONTAINER_V1,
    daily_reward::{CAPABILITY_DAILY_REWARD_ACCESS_V1, details::COMMAND_TYPE_WITH_RESET},
    death_protection::{COMMAND_TYPE_DEATH_OCCURRENCE, COMMAND_TYPE_DEATH_REPORT_QUERY},
    item_rotate::CAPABILITY_ITEM_ROTATE_V1,
    quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
    stash::CAPABILITY_STASH_ACTIONS_V1,
    task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
};

/// The panels that share the property-service state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum PropertyRoute {
    Appearance,
    TimedItem,
    GuildBank,
    HouseMoveOut,
    Charms,
    PlayerReport,
    CharacterInfo,
    Guildhall,
    GuildWar,
    Mail,
    PartySkull,
    ContainerSort,
    RaidSchedule,
    HousePodium,
    ForgePreview,
    HouseFurnitureWrap,
    HouseFurnitureRotation,
    ImbueDetails,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum FeatureRoute {
    Property(PropertyRoute),
    Staff,
    PageSeek,
    Depot,
    Cyclopedia,
    Guide,
    LiveStatus,
    Console,
    Analyser,
    PlayerTradeItems,
    WorldEvent,
    MarketDetails,
    MarketFunds,
    TradeInspection,
    Soulpit,
    TaskBoard,
    PvpExpert,
    Premium,
    BossEncounter,
    BossDifficulty,
    WheelGems,
    WheelDiagram,
    DailyBoost,
    DailyRewardDetails,
    Arena,
    CyclopediaTracker,
    HirelingManagement,
    ConditionStatus,
    MechanicsStatus,
    RestStatus,
    BattleInstinctStatus,
    SkillProgress,
    PartyEffects,
    PotionDurations,
    DeathProtection,
    DeathReport,
    DeathOccurrence,
    ItemCooldowns,
    Sanctions,
    Mount,
    TutorialVocation,
    Familiar,
    ImbueAffordability,
    StashRow,
    StashContainer,
    QuickLootDestinations,
    AnimusExperience,
    BestiaryAnimusExperience,
    RaidWarnings,
    ItemRotate,
    /// Registered exchanges own these, or no panel waits for them.
    Unrouted,
}

impl FeatureRoute {
    pub(in crate::play) fn of(command: &FeatureCommand) -> Self {
        use PropertyRoute as Property;
        if is_page_seek(command) {
            return Self::PageSeek;
        }
        if is_depot_request(command) || is_inbox_request(command) {
            return Self::Depot;
        }
        if is_cyclopedia_command(command) {
            return Self::Cyclopedia;
        }
        if is_live_status(command) {
            return Self::LiveStatus;
        }
        match command.capability {
            7 => Self::Console,
            10
            | CAPABILITY_ANALYSER_PARTY_INTERVAL_V1
            | CAPABILITY_ANALYSER_PARTY_VALUATION_V1
            | CAPABILITY_ANALYSER_NPC_PRICES_V1 => Self::Analyser,
            14 => Self::PlayerTradeItems,
            25 => Self::Property(Property::Appearance),
            39 => Self::Property(Property::TimedItem),
            51 | 330 => Self::Staff,
            53 => Self::WorldEvent,
            55 => Self::Property(Property::GuildBank),
            59 => Self::Property(Property::HouseMoveOut),
            63 => Self::MarketDetails,
            67 => Self::Property(Property::Charms),
            72 if command.kind == soulpit::COMMAND_TYPE => Self::Soulpit,
            72 | 474 | CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1 => Self::TaskBoard,
            76 | 585 => Self::Property(Property::PlayerReport),
            CAPABILITY_PVP_EXPERT_V1 => Self::PvpExpert,
            97 if command.kind == 113 && command.payload == [5] => Self::Premium,
            97 => Self::Property(Property::CharacterInfo),
            99 => Self::Property(Property::Guildhall),
            103 => Self::Property(Property::GuildWar),
            115 | 511 | 596 => Self::Property(Property::Mail),
            117 => Self::BossEncounter,
            132 => Self::TradeInspection,
            134 => Self::Property(Property::PartySkull),
            146 => Self::Property(Property::ContainerSort),
            148 if command.kind == 6121 => Self::WheelGems,
            148 => Self::WheelDiagram,
            149 => Self::Property(Property::RaidSchedule),
            150 => Self::Property(Property::HousePodium),
            151 => Self::DailyBoost,
            152 => Self::Property(Property::ForgePreview),
            170 => Self::Arena,
            182 if command.kind == 738 => Self::DailyRewardDetails,
            CAPABILITY_DAILY_REWARD_ACCESS_V1 if command.kind == COMMAND_TYPE_WITH_RESET => {
                Self::DailyRewardDetails
            }
            197 => Self::CyclopediaTracker,
            199 => Self::Guide,
            207 => Self::Property(Property::HouseFurnitureWrap),
            225 => Self::BossDifficulty,
            250 => Self::HirelingManagement,
            272 => Self::MarketFunds,
            276 => Self::ConditionStatus,
            277 => Self::RestStatus,
            278 => Self::BattleInstinctStatus,
            279 | 370 => Self::SkillProgress,
            280 => Self::PartyEffects,
            381 => Self::PotionDurations,
            382 => Self::DeathProtection,
            384 => Self::MechanicsStatus,
            CAPABILITY_HOUSE_FURNITURE_ROTATION_V1 => {
                Self::Property(Property::HouseFurnitureRotation)
            }
            447 => Self::Property(Property::ImbueDetails),
            463 => Self::ItemCooldowns,
            497 => Self::Sanctions,
            502 => Self::Mount,
            504 => Self::TutorialVocation,
            CAPABILITY_FAMILIAR => Self::Familiar,
            CAPABILITY_IMBUEMENT_AFFORDABILITY_V1 => Self::ImbueAffordability,
            584 if command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY => Self::DeathReport,
            CAPABILITY_STASH_ACTIONS_V1 => Self::StashRow,
            595 if command.kind == COMMAND_TYPE_DEATH_OCCURRENCE => Self::DeathOccurrence,
            CAPABILITY_STASH_CONTAINER_V1 => Self::StashContainer,
            CAPABILITY_QUICK_LOOT_DESTINATIONS_V1 => Self::QuickLootDestinations,
            CAPABILITY_ANIMUS_MASTERY_XP_V1
                if command.kind == COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY =>
            {
                Self::AnimusExperience
            }
            CAPABILITY_ANIMUS_MASTERY_XP_V1 => Self::BestiaryAnimusExperience,
            CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1 => Self::RaidWarnings,
            CAPABILITY_ITEM_ROTATE_V1 => Self::ItemRotate,
            _ => Self::Unrouted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum MechanicRoute {
    BrowseField,
    StoreLamp,
    BattleMetadata,
    CoinMarket,
    TargetMove,
    CreaturePush,
    QuickLoot,
    Inspection,
    ItemForge,
    DepotSearch,
    Store,
    StoreExtension,
    HotkeyEquip,
    TeamLeader,
    TeamFinder,
    PurchaseHistory,
    CastControl,
    CastChat,
    CastConsent,
    /// No panel waits for these.
    Unrouted,
}

impl MechanicRoute {
    pub(in crate::play) fn of(command: &ServerMechanicCommand) -> Self {
        match command.capability {
            14 | 230 => Self::BrowseField,
            15 if command.command_type == COMMAND_TYPE_USE_INTENT => Self::StoreLamp,
            17 if command.command_type == COMMAND_TYPE_BATTLE_METADATA_QUERY => {
                Self::BattleMetadata
            }
            63 if command.command_type == coin_market::COMMAND => Self::CoinMarket,
            64 => Self::TargetMove,
            82 => Self::CreaturePush,
            98 | 799 => Self::QuickLoot,
            132 => Self::Inspection,
            152 => Self::ItemForge,
            153 => Self::DepotSearch,
            154 | 479 => Self::Store,
            179 => Self::HotkeyEquip,
            200 => Self::TeamLeader,
            232 => Self::TeamFinder,
            285 => Self::PurchaseHistory,
            290 if command.command_type == 505 => Self::CastChat,
            290 => Self::CastControl,
            291 => Self::CastChat,
            292 => Self::CastConsent,
            450 if command.command_type == COMMAND_TYPE_HIRELING_STORE_SELECTION => Self::Store,
            CAPABILITY_HOME_V1 | store::CAPABILITY_NAME_INPUT_V1 => Self::StoreExtension,
            _ => Self::Unrouted,
        }
    }
}
