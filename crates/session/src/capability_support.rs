//! Existing session support allowlist and registry-derived raw routes.
use super::*;

/// The capabilities this client implements and advertises by default: 4 `ITEM_VIEW_MOVE_V1`
/// (domains 9 and 11, command 9, the USE item target and the item handle on domain-1 entities),
/// 6 `WORLD_SPATIAL_ENTITIES` (the domain-1 type 2 snapshot and delta with every visible entity), 7 `CHAT_V1` (command 13 and
/// domain 12), 8 `ACHIEVEMENT_NOTICES_V1` (domain 13 snapshot and `AchievementEarned` deltas),
/// 13 `PACED_MOVEMENT_V1` (the step result `TOO_EARLY`),
/// 16 `QUEST_LOG_V1` (domain 16 and command 22), and 17 `ATTACK_V1` (command
/// types 11 and 12, domain 10; requires 6) and 21 `LOGOUT_V1` (command type 23). Add an ID here only
/// together with its routing, and keep the set closed under the registry's `requires`.
/// 147 edits Exiva settings through command 170. Field runes (91) reuse USE command 2,
/// existing map/entity updates and the rune refusal decoder; 11, 15, 18, 22 and 30
/// complete their prerequisite closure on shipped bundle Worlds.
/// 272 adds live Atelier resource queries to the existing 148 panel. The mechanic panels added
/// by CLIENT-E2E-1 advertise their typed command routes so the shipped session loop and the
/// qualification client negotiate the same feature set. NPC service and staff use the registry
/// raw routes; negotiating staff never grants the signed-envelope authority it requires.
/// 92 consumes ordered server status, warning and advance messages on domain 57.
pub const CLIENT_SUPPORTED_CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
    CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_CHAT_V1,
    CAPABILITY_ACHIEVEMENT_NOTICES_V1,
    highscores::CAPABILITY_HIGHSCORES_V1,
    CAPABILITY_ANALYSER_V1,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
    CAPABILITY_PACED_MOVEMENT_V1,
    CAPABILITY_CONTAINER_TREE_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    quest_log::CAPABILITY_QUEST_LOG_V1,
    CAPABILITY_ATTACK_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::world_clock::CAPABILITY_WORLD_LIGHT_V1,
    oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1,
    logout::CAPABILITY_LOGOUT_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_RUNE_USE_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1,
    oteryn_protocol_oteryn::appearance::CAPABILITY_APPEARANCE_V1,
    oteryn_protocol_oteryn::world_weather::CAPABILITY_WORLD_WEATHER_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_ITEM_LOOK_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
    oteryn_protocol_oteryn::tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    chat::guild_room::CAPABILITY_CHAT_GUILD_ROOM_V1,
    oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1,
    property_services::timed_item::CAPABILITY_TIMED_ITEM_V1,
    guild::CAPABILITY_GUILD_V1,
    party::CAPABILITY_PARTY_V1,
    vip::CAPABILITY_VIP_V1,
    // House is the registry prerequisite for the podium editor.
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_V1,
    oteryn_protocol_oteryn::staff::CAPABILITY_STAFF_V1,
    world_event::CAPABILITY_WORLD_EVENT_V1,
    property_services::loop_training::CAPABILITY_TRAINING_V1,
    property_services::guild_bank::CAPABILITY_GUILD_BANK_V1,
    property_services::cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1,
    oteryn_protocol_oteryn::house_move_out::CAPABILITY_HOUSE_MOVE_OUT_V1,
    player_trade::CAPABILITY_PLAYER_TRADE_V1,
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
    stash::CAPABILITY_STASH_V1,
    market::CAPABILITY_MARKET_V1,
    oteryn_protocol_oteryn::target_move::CAPABILITY_TARGET_MOVE_V1,
    oteryn_protocol_oteryn::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
    property_services::charm_progression::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
    imbuement::CAPABILITY_IMBUE_V1,
    task_board::CAPABILITY_TASK_BOARD_V1,
    oteryn_protocol_oteryn::server_save_countdown::CAPABILITY_SERVER_SAVE_COUNTDOWN_V1,
    property_services::player_report::CAPABILITY_PLAYER_REPORT_V1,
    // CL26s1: private-channel prerequisite of public channels (259); ids stay ascending.
    chat::private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1,
    oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_V1,
    oteryn_protocol_oteryn::creature_push::CAPABILITY_CREATURE_PUSH_V1,
    oteryn_protocol_oteryn::channel_list::CAPABILITY_CHANNEL_LIST_V1,
    oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
    property_services::pvp_expert::CAPABILITY_PVP_EXPERT_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_FIELD_RUNES_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
    oteryn_protocol_oteryn::cyclopedia::CAPABILITY_SUBAREA_V1,
    // CL26s4: boss encounter prerequisite of boss rewards (224).
    property_services::character_info::CAPABILITY_CHARACTER_INFO_V1,
    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_GUILDHALL_V1,
    property_services::guild_war::CAPABILITY_GUILD_WAR_V1,
    oteryn_protocol_oteryn::appearance::CAPABILITY_FORGE_CREATURE_V1,
    property_services::mail::CAPABILITY_MAIL_V1 as u32,
    oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
    oteryn_protocol_oteryn::inspection::CAPABILITY_INSPECTION_V1,
    property_services::party_skull::CAPABILITY_PARTY_SKULL_V1,
    prey::CAPABILITY_PREY_V1,
    oteryn_protocol_oteryn::container_sort::CAPABILITY_CONTAINER_SORT_V1,
    oteryn_protocol_oteryn::exiva::CAPABILITY_EXIVA_SETTINGS_V1,
    wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
    property_services::raid_schedule::CAPABILITY_RAID_SCHEDULE_V1,
    property_services::house_podium::CAPABILITY_HOUSE_PODIUM_V1,
    oteryn_protocol_oteryn::daily_boost::CAPABILITY_DAILY_BOOST_V1,
    oteryn_protocol_oteryn::item_forge::CAPABILITY_ITEM_FORGE_V1,
    oteryn_protocol_oteryn::depot_search::CAPABILITY_DEPOT_SEARCH_V1,
    oteryn_protocol_oteryn::store::CAPABILITY_STORE_V1,
    oteryn_protocol_oteryn::fishing::CAPABILITY_FISHING_V1,
    hireling::CAPABILITY_HIRELING_V1,
    animus_mastery::CAPABILITY_ANIMUS_MASTERY_V1,
    arena::CAPABILITY_ARENA_V1,
    oteryn_protocol_oteryn::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
    // CL26s3: native daily reward wall, query, and claim controls.
    oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
    oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1,
    oteryn_protocol_oteryn::daily_reward::CAPABILITY_DAILY_REWARD_V2,
    oteryn_protocol_oteryn::weapon_proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
    oteryn_protocol_oteryn::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1,
    oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
    // CL26s4: personal boss reward commands.
    oteryn_protocol_oteryn::team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1,
    property_services::house_wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
    boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
    oteryn_protocol_oteryn::boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_V1,
    // CL26s2: native player typing command and CHAT delta support.
    oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1,
    oteryn_protocol_oteryn::team_finder_members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
    player_typing::CAPABILITY_PLAYER_TYPING_V1,
    // CL26s1: public channels.
    chat::party_room::CAPABILITY_CHAT_PARTY_ROOM_V1,
    // Tibia Global's hireling management window, command 470 (requires 165).
    hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1,
    oteryn_protocol_oteryn::vip_presence::CAPABILITY_VIP_PRESENCE_V1,
    chat::public_channels::CAPABILITY_CHAT_PUBLIC_CHANNELS_V1,
    atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
    loyalty_skills::CAPABILITY_LOYALTY_SKILLS_V1,
    oteryn_protocol_oteryn::appearance::CAPABILITY_EMPTY_OUTFIT_V1,
    condition_status::CAPABILITY_CONDITION_STATUS_V1,
    rest_status::CAPABILITY_REST_STATUS_V1,
    battle_instinct_status::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
    skill_progress::CAPABILITY_SKILL_PROGRESS_V1,
    party_effects::CAPABILITY_PARTY_EFFECTS_V1,
    oteryn_protocol_oteryn::store::CAPABILITY_STORE_PURCHASE_HISTORY_V1,
    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CONTROL_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CHAT_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CONSENT_V1,
    oteryn_protocol_oteryn::staff_tools::CAPABILITY_STAFF_TOOLS_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_ITEM_EFFECTS_V1,
    skill_display::CAPABILITY_SKILL_DISPLAY_V1,
    world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_NATIVE_CREATURE_ICONS_V1,
    potion_durations::CAPABILITY_POTION_DURATIONS_V1,
    death_protection::CAPABILITY_DEATH_PROTECTION_V1,
    party::CAPABILITY_PARTY_MEMBER_EFFECTS_V1,
    mechanics_status::CAPABILITY_MECHANICS_STATUS_V1,
    oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1,
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1,
    property_services::house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
    oteryn_protocol_oteryn::imbuement_details::CAPABILITY_IMBUEMENT_DETAILS_V1,
    oteryn_protocol_oteryn::weapon_proficiency_state::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
    spell_catalog::spellbook_details::CAPABILITY_SPELLBOOK_DETAILS_V1,
    oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1,
    oteryn_protocol_oteryn::personal_map_marks::CAPABILITY_PERSONAL_MAP_MARKS_V1,
    party::CAPABILITY_PARTY_LIST_V1,
    oteryn_protocol_oteryn::support_intake::CAPABILITY_SUPPORT_INTAKE_V1,
    oteryn_protocol_oteryn::action_bar_cooldowns::CAPABILITY_ACTION_BAR_COOLDOWNS_V1,
    imbuement::CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1,
    oteryn_protocol_oteryn::task_board::full::CAPABILITY_WEEKLY_RESULTS_V1,
    oteryn_protocol_oteryn::store::cosmetic_tokens::CAPABILITY,
    // WU26-14 spell aim mode and WU26-10 Gem Atelier v2 (requires 148).
    actor_spell::CAPABILITY_SPELL_AIM_MODE_V1,
    atelier::v2::CAPABILITY_GEM_ATELIER_V2,
    // WU26 package 2: tiered hotkey equip, hit attribution, promotion title, death details,
    // podium flags, server modal input and imbuement success chance.
    hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1,
    analyser_transport::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
    cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
    cyclopedia_character::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1,
    property_services::house_podium::CAPABILITY_HOUSE_PODIUM_FLAGS_V1,
    oteryn_protocol_oteryn::server_modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1,
    imbuement::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1,
    // WU26 boss pity tracker in the boss difficulty window (requires 225).
    oteryn_protocol_oteryn::boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_PITY_V1,
    // WU26 chat channels as in Tibia Global (493, 495 and 496 require 7 or 80, 494 requires 80),
    // the own sanction record (497) and the Loyalty highscores category (498, requires 9).
    oteryn_protocol_oteryn::chat::line_extended::CAPABILITY_CHAT_PRIVATE_ECHO_V1,
    oteryn_protocol_oteryn::chat::private_channel_extended::CAPABILITY_CHAT_JOINED_CHANNELS_V1,
    oteryn_protocol_oteryn::chat::private_channel_extended::CAPABILITY_CHAT_CHANNEL_PARTICIPANTS_V1,
    oteryn_protocol_oteryn::chat::line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1,
    oteryn_protocol_oteryn::sanction_record::CAPABILITY_SANCTION_RECORD_V1,
    oteryn_protocol_oteryn::highscores_loyalty::CAPABILITY_HIGHSCORES_LOYALTY_V1,
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_APPEARANCE_V1,
    oteryn_protocol_oteryn::server_info::CAPABILITY_SERVER_INFO_V1,
    oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1,
    oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
    oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::CAPABILITY_BLESSINGS_DIALOG_V1,
    oteryn_protocol_oteryn::tutorial_vocation::CAPABILITY_TUTORIAL_VOCATION_V1,
    oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_DEFAULTS_V1,
    cyclopedia_character::items::filtered::CAPABILITY,
    highscores_catalogue::CAPABILITY,
    oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
    oteryn_protocol_oteryn::guild_emblem::CAPABILITY_GUILD_EMBLEM_V1,
    // Tibia Global's Manual Sort Mode: the slot of a command-9 container destination (requires 14).
    oteryn_protocol_oteryn::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1,
    // The writing window's current item text (requires 4 and 115), command 6246.
    oteryn_protocol_oteryn::item_inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
    // chsw in-game Channel switch (512), commands 6247, 6248 and 6251.
    oteryn_protocol_oteryn::channel_switch::CAPABILITY_CHANNEL_SWITCH_V1,
    // chsw Channel on Party, VIP and Guild rows (513).
    oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1,
    // CORPSE48: domain 11 shows up to 48 corpse entries (requires 4).
    oteryn_protocol_oteryn::item_view::CAPABILITY_CORPSE_CONTAINER_48_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_GUILD_ACL_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_SERVER_MESSAGE_CATEGORY_V1,
    // Party join and leave notices on domain 57 (576, requires 42 and 92).
    party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
    quest_log::CAPABILITY_QUEST_MISSION_TRACKING_V1,
    task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
    oteryn_protocol_oteryn::appearance::familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1,
    daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1,
    oteryn_protocol_oteryn::imbuement_details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
    highscores_catalogue::CAPABILITY_BATTLEYE,
    death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
    property_services::player_report::CAPABILITY_RULE_VIOLATION_V1,
    oteryn_protocol_oteryn::store::browse::CAPABILITY_HOME_V1,
    oteryn_protocol_oteryn::store::CAPABILITY_NAME_INPUT_V1,
    oteryn_protocol_oteryn::market_details::CAPABILITY_MARKET_CATALOGUE_PRESENTATION_V1,
    oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
    player_trade::CAPABILITY_PLAYER_TRADE_ARTWORK_V1,
    stash::CAPABILITY_STASH_ACTIONS_V1,
    party::CAPABILITY_PARTY_REVOKE_V1,
    world_object::CAPABILITY_POTION_UTTERANCE_V1,
    world_object::CAPABILITY_GAMEPLAY_OCCURRENCES_V1,
    death_protection::CAPABILITY_COMBAT_OCCURRENCES_V1,
    oteryn_protocol_oteryn::item_inscription::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
    analyser_party::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
    analyser_party::CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
    analyser_catalogue::CAPABILITY_ANALYSER_NPC_PRICES_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_PLAYER_STATUS_V1,
    oteryn_protocol_oteryn::container_batch::CAPABILITY_STASH_CONTAINER_V1,
    oteryn_protocol_oteryn::container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
    cyclopedia_character::CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1,
    property_services::loop_training::CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
    oteryn_protocol_oteryn::actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_PAGES_V1,
    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
    actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
    property_services::charm_progression::catalogue::quick_loot::CAPABILITY,
    cyclopedia_character::gallery::owned::CAPABILITY,
    account_achievements::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1,
    animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_AUCTION_ORDER_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
    oteryn_protocol_oteryn::cyclopedia::raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1,
    oteryn_protocol_oteryn::depot::CAPABILITY_CROSS_TOWN_DEPOT_V1,
    npc_service::CAPABILITY_NPC_PURCHASE_ATTRIBUTION_V1,
    property_services::house_podium::CAPABILITY_HOUSE_PODIUM_PROJECTION_V2,
    guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1,
    guild::activity::CAPABILITY_GUILD_ACTIVITY_V1,
    oteryn_protocol_oteryn::highscores_loyalty::CAPABILITY_HIGHSCORES_LOYALTY_V2,
    property_services::character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
    vip::CAPABILITY_VIP_UNAVAILABLE_DETAIL_V1,
    property_services::timed_item::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1,
    oteryn_protocol_oteryn::forge_world_open::CAPABILITY_FORGE_WORLD_OPEN_V1,
    death_protection::CAPABILITY_DEATH_OUTCOME_V1,
    oteryn_protocol_oteryn::item_rotate::CAPABILITY_ITEM_ROTATE_V1,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_INBOX_CONTAINER_V1,
    world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1,
    property_services::guild_war::CAPABILITY_GUILD_WAR_ESCROW_V1,
    actor_spell::CAPABILITY_SPELL_SELF_ORIGIN_V1,
    spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_DIRECTION_V1,
    task_board::full::CAPABILITY_TASK_BOARD_MARKERS_V1,
    atelier::v2::CAPABILITY_GEM_RESHAPE_CHOICE,
    spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_TARGET_OR_DIRECTION_V1,
    stash::CAPABILITY_STASH_STACK_MAXIMUM_V1,
    oteryn_protocol_oteryn::weapon_proficiency_receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
    property_services::house_wrap::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1,
    cyclopedia_character::achievements::CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
    premium_refusal::CAPABILITY_PREMIUM_REFUSAL_V1,
    oteryn_protocol_oteryn::refusal_detail::CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
    task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
    actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1,
    oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1,
    oteryn_protocol_oteryn::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
    oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_RECEIPT_V1,
    oteryn_protocol_oteryn::server_modal::CAPABILITY_BED_RECEIPT_V1,
    quick_loot::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_LEADER_MONSTER_KILLED_V1,
    property_services::guild_bank::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1,
    property_services::guild_war::CAPABILITY_GUILD_WAR_STAKES_V1,
    oteryn_protocol_oteryn::depot_search::CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1,
    // Party invitation and disband notices on the same delta (754, requires 576).
    party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V2,
    // Outgoing charm damage names the charm and exact target (755, requires 6 and 10).
    analyser_transport::CAPABILITY_ANALYSER_CHARM_SOURCE_V1,
    // Typed title-selection refusal on command 113 (756, requires 97).
    property_services::character_info::CAPABILITY_TITLE_SELECTION_REFUSAL_V1,
    // Committed corpse count on the quick-loot result (757, requires 98).
    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1,
    // Perfect-shot marker on ValueText field 7 (758, requires 23).
    oteryn_protocol_oteryn::presentation::CAPABILITY_PERFECT_SHOT_PRESENTATION_V1,
    // Guild message of the day text intent (763).
    guild::CAPABILITY_GUILD_TEXT_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_PARTY_LOOT_NOTICE_V1,
    // Guild invitation and chat guest actions by character name (801, requires 36, 40 and 656).
    guild::CAPABILITY_GUILD_BY_NAME_V1,
    // Creatures without a shown name or health bar, and The Monster's shields (803, requires 6).
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_CREATURE_HEALTH_HIDDEN_V1,
    // Content revision that an appearance change must name (804, requires 25).
    property_services::appearance::content_revision::CAPABILITY_APPEARANCE_CONTENT_REVISION_V1,
    oteryn_protocol_oteryn::chat::CAPABILITY_MONSTER_YELL_V1,
    oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_SALE_STOCK_V1,
    oteryn_protocol_oteryn::cyclopedia_character::guide::CAPABILITY_GUIDE_PROGRESS_V1,
    oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_STORE_FURNITURE_V1,
    oteryn_protocol_oteryn::entity_names::CAPABILITY_NPC_SERVICE_ICON_V1,
];

/// Capabilities supported by the raw command/snapshot/delta routes, including opt-in
/// capabilities absent from `CLIENT_SUPPORTED_CAPABILITIES`. Typed routes stay separate.
const CLIENT_GATED_CAPABILITIES: &[u32] = &[
    7,
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_V1,
    daily_reward::CAPABILITY_DAILY_REWARD_V2,
    oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
    oteryn_protocol_oteryn::staff::CAPABILITY_STAFF_V1,
    // CLIENT-E2E-1 adapters use gated_command for their typed exchanges too.
    CAPABILITY_BESTIARY_CHARMS_V1,
    CAPABILITY_ACHIEVEMENT_NOTICES_V1,
    highscores::CAPABILITY_HIGHSCORES_V1,
    CAPABILITY_ANALYSER_V1,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    CAPABILITY_CONTAINER_TREE_V1,
    quest_log::CAPABILITY_QUEST_LOG_V1,
    quest_log::CAPABILITY_QUEST_MISSION_TRACKING_V1,
    CAPABILITY_ATTACK_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::world_clock::CAPABILITY_WORLD_LIGHT_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1,
    oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
    oteryn_protocol_oteryn::appearance::CAPABILITY_APPEARANCE_V1,
    oteryn_protocol_oteryn::world_weather::CAPABILITY_WORLD_WEATHER_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_ITEM_LOOK_V1,
    oteryn_protocol_oteryn::tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1,
    property_services::timed_item::CAPABILITY_TIMED_ITEM_V1,
    guild::CAPABILITY_GUILD_V1,
    party::CAPABILITY_PARTY_V1,
    vip::CAPABILITY_VIP_V1,
    world_event::CAPABILITY_WORLD_EVENT_V1,
    property_services::loop_training::CAPABILITY_TRAINING_V1,
    property_services::guild_bank::CAPABILITY_GUILD_BANK_V1,
    property_services::cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1,
    oteryn_protocol_oteryn::house_move_out::CAPABILITY_HOUSE_MOVE_OUT_V1,
    player_trade::CAPABILITY_PLAYER_TRADE_V1,
    stash::CAPABILITY_STASH_V1,
    market::CAPABILITY_MARKET_V1,
    oteryn_protocol_oteryn::target_move::CAPABILITY_TARGET_MOVE_V1,
    property_services::charm_progression::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
    imbuement::CAPABILITY_IMBUE_V1,
    task_board::CAPABILITY_TASK_BOARD_V1,
    oteryn_protocol_oteryn::server_save_countdown::CAPABILITY_SERVER_SAVE_COUNTDOWN_V1,
    property_services::player_report::CAPABILITY_PLAYER_REPORT_V1,
    oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_V1,
    oteryn_protocol_oteryn::creature_push::CAPABILITY_CREATURE_PUSH_V1,
    oteryn_protocol_oteryn::channel_list::CAPABILITY_CHANNEL_LIST_V1,
    oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
    property_services::pvp_expert::CAPABILITY_PVP_EXPERT_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1,
    oteryn_protocol_oteryn::cyclopedia::CAPABILITY_SUBAREA_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_GUILDHALL_V1,
    property_services::guild_war::CAPABILITY_GUILD_WAR_V1,
    property_services::mail::CAPABILITY_MAIL_V1 as u32,
    oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
    property_services::character_info::CAPABILITY_CHARACTER_INFO_V1,
    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1,
    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
    oteryn_protocol_oteryn::inspection::CAPABILITY_INSPECTION_V1,
    property_services::party_skull::CAPABILITY_PARTY_SKULL_V1,
    prey::CAPABILITY_PREY_V1,
    oteryn_protocol_oteryn::container_sort::CAPABILITY_CONTAINER_SORT_V1,
    oteryn_protocol_oteryn::exiva::CAPABILITY_EXIVA_SETTINGS_V1,
    wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
    property_services::raid_schedule::CAPABILITY_RAID_SCHEDULE_V1,
    property_services::house_podium::CAPABILITY_HOUSE_PODIUM_V1,
    property_services::house_wrap::CAPABILITY_HOUSE_FURNITURE_WRAP_V1,
    property_services::house_rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_HOUSE_CONTAINER_CAPACITY_V2,
    oteryn_protocol_oteryn::daily_boost::CAPABILITY_DAILY_BOOST_V1,
    oteryn_protocol_oteryn::item_forge::CAPABILITY_ITEM_FORGE_V1,
    oteryn_protocol_oteryn::forge_world_open::CAPABILITY_FORGE_WORLD_OPEN_V1,
    oteryn_protocol_oteryn::depot_search::CAPABILITY_DEPOT_SEARCH_V1,
    oteryn_protocol_oteryn::store::CAPABILITY_STORE_V1,
    hireling::CAPABILITY_HIRELING_V1,
    animus_mastery::CAPABILITY_ANIMUS_MASTERY_V1,
    arena::CAPABILITY_ARENA_V1,
    oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
    oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1,
    oteryn_protocol_oteryn::weapon_proficiency::CAPABILITY_WEAPON_PROFICIENCY_V1,
    oteryn_protocol_oteryn::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1,
    oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
    boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
    oteryn_protocol_oteryn::boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_V1,
    oteryn_protocol_oteryn::team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1,
    boss_rewards::CAPABILITY_BOSS_REWARDS_V1,
    oteryn_protocol_oteryn::browse_field::CAPABILITY_BROWSE_FIELD_V1,
    oteryn_protocol_oteryn::team_finder_members::CAPABILITY_TEAM_FINDER_MEMBERS_V1,
    player_typing::CAPABILITY_PLAYER_TYPING_V1,
    hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1,
    atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
    loyalty_skills::CAPABILITY_LOYALTY_SKILLS_V1,
    condition_status::CAPABILITY_CONDITION_STATUS_V1,
    rest_status::CAPABILITY_REST_STATUS_V1,
    battle_instinct_status::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
    skill_progress::CAPABILITY_SKILL_PROGRESS_V1,
    party_effects::CAPABILITY_PARTY_EFFECTS_V1,
    oteryn_protocol_oteryn::store::CAPABILITY_STORE_PURCHASE_HISTORY_V1,
    spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CONTROL_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CHAT_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CONSENT_V1,
    oteryn_protocol_oteryn::staff_tools::CAPABILITY_STAFF_TOOLS_V1,
    oteryn_protocol_oteryn::presentation::CAPABILITY_ITEM_EFFECTS_V1,
    skill_display::CAPABILITY_SKILL_DISPLAY_V1,
    mechanics_status::CAPABILITY_MECHANICS_STATUS_V1,
    oteryn_protocol_oteryn::imbuement_details::CAPABILITY_IMBUEMENT_DETAILS_V1,
    imbuement::CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1,
    potion_durations::CAPABILITY_POTION_DURATIONS_V1,
    death_protection::CAPABILITY_DEATH_PROTECTION_V1,
    party::CAPABILITY_PARTY_MEMBER_EFFECTS_V1,
    oteryn_protocol_oteryn::weapon_proficiency_state::CAPABILITY_WEAPON_PROFICIENCY_STATE_V1,
    spell_catalog::spellbook_details::CAPABILITY_SPELLBOOK_DETAILS_V1,
    oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1,
    oteryn_protocol_oteryn::personal_map_marks::CAPABILITY_PERSONAL_MAP_MARKS_V1,
    oteryn_protocol_oteryn::store::cosmetic_tokens::CAPABILITY,
    oteryn_protocol_oteryn::action_bar_cooldowns::CAPABILITY_ACTION_BAR_COOLDOWNS_V1,
    party::CAPABILITY_PARTY_LIST_V1,
    oteryn_protocol_oteryn::support_intake::CAPABILITY_SUPPORT_INTAKE_V1,
    oteryn_protocol_oteryn::task_board::full::CAPABILITY_WEEKLY_RESULTS_V1,
    atelier::v2::CAPABILITY_GEM_ATELIER_V2,
    atelier::v2::CAPABILITY_GEM_RESHAPE_CHOICE,
    // WU26 own sanction record, command 6240.
    oteryn_protocol_oteryn::sanction_record::CAPABILITY_SANCTION_RECORD_V1,
    highscores_catalogue::CAPABILITY,
    highscores_catalogue::CAPABILITY_BATTLEYE,
    oteryn_protocol_oteryn::tutorial_vocation::CAPABILITY_TUTORIAL_VOCATION_V1,
    oteryn_protocol_oteryn::server_info::CAPABILITY_SERVER_INFO_V1,
    oteryn_protocol_oteryn::item_inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
    oteryn_protocol_oteryn::item_inscription::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
    // chsw in-game Channel switch, commands 6247, 6248 and 6251.
    oteryn_protocol_oteryn::channel_switch::CAPABILITY_CHANNEL_SWITCH_V1,
    // chsw Channel on Party, VIP and Guild rows (513).
    oteryn_protocol_oteryn::channel_switch::CAPABILITY_SOCIAL_CHANNEL_V1,
    animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1,
    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_PLAYER_STATUS_V1,
    oteryn_protocol_oteryn::container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
    oteryn_protocol_oteryn::actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
    analyser_party::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1,
    analyser_party::CAPABILITY_ANALYSER_PARTY_VALUATION_V1,
    analyser_catalogue::CAPABILITY_ANALYSER_NPC_PRICES_V1,
    oteryn_protocol_oteryn::store::browse::CAPABILITY_HOME_V1,
    oteryn_protocol_oteryn::store::CAPABILITY_NAME_INPUT_V1,
    property_services::player_report::CAPABILITY_RULE_VIOLATION_V1,
    death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
    stash::CAPABILITY_STASH_ACTIONS_V1,
    death_protection::CAPABILITY_COMBAT_OCCURRENCES_V1,
    oteryn_protocol_oteryn::container_batch::CAPABILITY_STASH_CONTAINER_V1,
    oteryn_protocol_oteryn::imbuement_details::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1,
    daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1,
    task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
    oteryn_protocol_oteryn::appearance::familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_GUILD_ACL_V1,
    oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_AUCTION_ORDER_V1,
    property_services::house_podium::CAPABILITY_HOUSE_PODIUM_PROJECTION_V2,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_PAGES_V1,
    oteryn_protocol_oteryn::item_rotate::CAPABILITY_ITEM_ROTATE_V1,
    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
    property_services::house_wrap::CAPABILITY_HOUSE_WRAP_CATALOGUE_HANDLES_V1,
    property_services::loop_training::CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
    oteryn_protocol_oteryn::cyclopedia::raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1,
    oteryn_protocol_oteryn::container_tree::CAPABILITY_INBOX_CONTAINER_V1,
    oteryn_protocol_oteryn::weapon_proficiency_receipt::CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1,
    cyclopedia_character::achievements::CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
    guild::CAPABILITY_GUILD_TEXT_V1,
    property_services::appearance::content_revision::CAPABILITY_APPEARANCE_CONTENT_REVISION_V1,
];

pub(super) fn gated_routes() -> impl Iterator<Item = (u32, &'static [u32], &'static [u32])> {
    oteryn_protocol_oteryn::capability_tables::GATED
        .iter()
        .copied()
        .filter(|(capability, _, _)| CLIENT_GATED_CAPABILITIES.contains(capability))
}

// Capability 626 extends an existing map command with a single negotiated selector.
pub(super) fn cyclopedia_raid_warning_query(capability: u32, kind: u32, payload: &[u8]) -> bool {
    use oteryn_protocol_oteryn::cyclopedia::{COMMAND_TYPE_CYCLOPEDIA_QUERY, raid_warnings};

    capability == raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1
        && CLIENT_GATED_CAPABILITIES.contains(&capability)
        && kind == COMMAND_TYPE_CYCLOPEDIA_QUERY
        && payload == raid_warnings::QUERY
}

pub(super) fn capability_of_domain(domain_id: u32) -> Option<u32> {
    gated_routes()
        .find(|(_, _, domains)| domains.contains(&domain_id))
        .map(|(capability, _, _)| capability)
}

#[cfg(test)]
mod target_move_tests {
    use super::*;

    #[test]
    fn target_walk_is_advertised_and_routed_with_its_prerequisites() {
        for capability in [6, 13, 64] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        }
        assert!(gated_routes().any(|(id, commands, _)| id == 64 && commands.contains(&81)));
    }
}

#[cfg(test)]
mod player_report_tests;

#[cfg(test)]
mod creature_push_tests {
    use super::*;

    #[test]
    fn creature_push_is_advertised_and_routed_with_its_prerequisites() {
        for capability in [6, 13, 82] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        }
        assert!(gated_routes().any(|(id, commands, _)| id == 82 && commands.contains(&98)));
    }
}

#[cfg(test)]
mod weapon_proficiency_tests {
    use super::*;

    #[test]
    fn proficiency_receipt_capability_is_advertised_and_owns_query()
    -> Result<(), crate::tests::BoxError> {
        use crate::tests::{admission_with, block_on, join_peer_with, spatial};
        use oteryn_protocol_oteryn::weapon_proficiency_receipt::{
            CAPABILITY_WEAPON_PROFICIENCY_RECEIPT_V1 as CAPABILITY,
            COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT as LOOKUP, Request, Submission,
        };
        use std::num::NonZeroU64;

        assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY));
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                block_on(async {
                    let mut original_session = [0; 16];
                    original_session[6] = 0x70;
                    original_session[8] = 0x80;
                    let request = Request {
                        actor_placement: [42; 16],
                        original_session: GameSessionId::decode(&original_session)?,
                        original_command_id: NonZeroU64::MIN,
                        submission: Submission::Modify,
                    }
                    .encode();
                    for selected in [false, true] {
                        let (client, mut server) = tokio::io::duplex(64 * 1024);
                        let peer = tokio::spawn(async move {
                            join_peer_with(
                                &mut server,
                                CLIENT_SUPPORTED_CAPABILITIES,
                                if selected { &[448, CAPABILITY] } else { &[448] },
                                &[],
                                (1, spatial(0)),
                                &[],
                            )
                            .await?;
                            if selected {
                                let frame = read_frame(&mut server).await?;
                                let envelope =
                                    oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
                                let command = envelope.client_command(1)?;
                                assert_eq!(command.command_type, LOOKUP);
                                assert_eq!(command.payload, request);
                                let reply = oteryn_protocol_oteryn::encode_command_result(
                                    1,
                                    41,
                                    command.command_id,
                                    CommandStatus::Accepted,
                                    &[0],
                                )?;
                                write_frame(&mut server, &reply).await?;
                            }
                            Ok::<_, crate::tests::BoxError>(())
                        });
                        let mut session =
                            Session::admit(client, admission_with(CLIENT_SUPPORTED_CAPABILITIES)?)
                                .await?;
                        assert!(matches!(
                            session.gated_command(448, LOOKUP, &request).await,
                            Err(SessionError::CapabilityNotSelected { capability: 448 })
                        ));
                        let result = session.gated_command(CAPABILITY, LOOKUP, &request).await;
                        if selected {
                            assert_eq!(result?.payload, [0]);
                        } else {
                            assert!(matches!(
                                result,
                                Err(SessionError::CapabilityNotSelected {
                                    capability: CAPABILITY
                                })
                            ));
                        }
                        peer.await??;
                    }
                    Ok(())
                })?
            })?
            .join()
            .map_err(|_| "proficiency receipt capability test thread panicked")?
    }

    #[test]
    fn proficiency_browse_is_advertised_and_routed_with_item_identity() {
        for capability in [4, 195] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        }
        assert!(gated_routes().any(|(id, commands, _)| id == 195 && commands.contains(&641)));
    }
}

#[cfg(test)]
mod hireling_management_tests {
    use super::*;

    #[test]
    fn hireling_management_is_advertised_and_routed_with_its_prerequisite() {
        for capability in [
            hireling::CAPABILITY_HIRELING_V1,
            hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1,
        ] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        }
        assert!(gated_routes().any(|(id, commands, _)| id
            == hireling::management::CAPABILITY_HIRELING_MANAGEMENT_V1
            && commands.contains(&hireling::management::COMMAND_TYPE_HIRELING_MANAGEMENT)));
    }
}

#[cfg(test)]
mod hotkey_equip_tests {
    use super::*;

    #[test]
    fn hotkey_equip_carried_is_advertised_with_its_command_owner() {
        for capability in [179, 180] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        }
        assert!(gated_routes().any(|(id, commands, _)| id == 179 && commands.contains(&348)));
    }
}

#[cfg(test)]
#[path = "capability_support_native_advertisement_tests.rs"]
mod native_advertisement_tests;

#[cfg(test)]
mod house_furniture_tests {
    use super::*;
    #[test]
    fn house_furniture_actions_are_advertised_and_have_real_gated_routes() {
        for capability in [49, 207, 445] {
            assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&capability));
        }
        for (capability, command) in [(207, 402), (445, 730)] {
            assert!(
                gated_routes()
                    .any(|(id, commands, _)| id == capability && commands.contains(&command))
            );
        }
    }
}

#[cfg(test)]
#[test]
fn battle_metadata_uses_existing_attack_capability() -> Result<(), &'static str> {
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_ATTACK_V1));
    assert!(gated_routes().any(
        |(capability, commands, _)| capability == CAPABILITY_ATTACK_V1
            && commands.contains(
                &oteryn_protocol_oteryn::battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY
            )
    ));
    Ok(())
}

#[cfg(test)]
mod action_bar_cooldown_tests;

#[cfg(test)]
#[test]
fn gmotd_is_negotiated_and_gated_as_guild_text() {
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&guild::CAPABILITY_GUILD_TEXT_V1));
    assert!(
        gated_routes().any(|(id, commands, _)| id == guild::CAPABILITY_GUILD_TEXT_V1
            && commands.contains(&guild::COMMAND_TYPE_GUILD_TEXT_INTENT))
    );
}

#[cfg(test)]
#[test]
fn quick_loot_target_handles_have_a_real_gated_route() {
    assert!(gated_routes().any(|(id, commands, _)| id == 799 && commands.contains(&6253)));
}
