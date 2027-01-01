use super::{mailbox::logout::ExchangeSlot, *};

/// Seed spell cooldowns before publishing the admission queue.
pub(super) fn initialize_admission<T: Stepper>(
    session: &T,
    outbox: &Outbox,
) -> Result<(), oteryn_session::SessionError> {
    // A scope handoff already resets chat before draining events for the destination.
    outbox.chat_extras_reset();
    outbox.begin_exchange_admission();
    initialize_scope_state(session, outbox)?;
    outbox.spell_bar_initialize(session.actor_cooldown_snapshot());
    #[cfg(any(test, feature = "test-support"))]
    BEFORE_ADMISSION_INITIALIZED.with(|hook| {
        if let Some(open) = hook.take() {
            open();
        }
    });
    if session.feature_snapshot(99).is_none() {
        outbox.scope_initialized();
    }
    Ok(())
}

pub(super) fn initialize_scope<T: Stepper>(
    session: &T,
    outbox: &Outbox,
) -> Result<(), oteryn_session::SessionError> {
    initialize_scope_state(session, outbox)?;
    outbox.scope_initialized();
    Ok(())
}

fn initialize_scope_state<T: Stepper>(
    session: &T,
    outbox: &Outbox,
) -> Result<(), oteryn_session::SessionError> {
    initialize(session, outbox)?;
    use oteryn_session::quick_loot::{
        CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1, STATE_DOMAIN_QUICK_LOOT,
    };
    if session.feature_selected(CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1) {
        let payload = session.feature_snapshot(STATE_DOMAIN_QUICK_LOOT).ok_or(
            oteryn_session::SessionError::MissingDomain(STATE_DOMAIN_QUICK_LOOT),
        )?;
        outbox.quick_loot_restore_filters(&payload)?;
    }
    outbox.cast_control_initialize(session.server_mechanic_selected(290));
    outbox.cast_consent_initialize(session.server_mechanic_selected(292));
    outbox.cast_chat_initialize(
        session.server_mechanic_selected(290) && session.server_mechanic_selected(291),
    );
    Ok(())
}

pub(super) fn initialize<T: Stepper>(
    session: &T,
    outbox: &Outbox,
) -> Result<(), oteryn_session::SessionError> {
    outbox.initialize_modal_selection(
        session.feature_selected(450),
        session.feature_selected(505),
        session.feature_selected(
            oteryn_session::property_services::server_modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1,
        ),
    );
    outbox.diagonal_initialize(
        session.feature_selected(oteryn_session::CAPABILITY_DIAGONAL_MOVEMENT_V1),
    );
    if session.feature_selected(451) {
        outbox.personal_map_marks_initialize();
    }
    outbox.map_initialize(session.feature_snapshot(17), session.world_position());
    outbox.discovery_initialize(session);
    outbox.hud_stamina_initialize(session.feature_selected(199));
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.capture_observations.personal_boss_events = session.feature_selected(615);
        mailbox.bar_actions.self_origin_selected =
            session.feature_selected(oteryn_session::CAPABILITY_SPELL_SELF_ORIGIN_V1);
        mailbox.rune_use_selected = session.feature_selected(22);
        mailbox.party.typed_feedback = session.feature_selected(617);
    }
    outbox.initialize_exchange_panels(&[ExchangeSlot::House, ExchangeSlot::Training], |staged| {
        staged.properties_initialize(session);
    });
    outbox.subarea_initialize(session.feature_selected(oteryn_session::CAPABILITY_SUBAREA_V1));
    outbox.cyclopedia_raid_warnings_initialize(session.feature_selected(
        oteryn_client_runtime::cyclopedia_map::raid_warnings::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1,
    ));
    outbox.analyser_initialize_for_session(session);
    outbox.spell_catalog_initialize_for_session(
        session.feature_selected(287),
        session.feature_selected(
            oteryn_session::spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_DIRECTION_V1,
        ),
        session.feature_selected(
            oteryn_session::spell_catalog::CAPABILITY_ACTOR_SPELL_CATALOG_TARGET_OR_DIRECTION_V1,
        ),
        session.feature_snapshot(100),
    )?;
    outbox.battle_metadata_initialize(session.server_mechanic_selected(17));
    outbox.live_status_initialize(session);
    outbox.bar_item_cooldowns_initialize(session.feature_selected(463));
    outbox.appearance_initialize(session);
    mailbox::lock(&outbox.0).familiar_appearance.selected =
        session.feature_selected(super::feature_0579_familiar_appearance::protocol::CAPABILITY);
    outbox.actor_motion_initialize(session.feature_selected(502));
    outbox.equipment_initialize(session.equipment_selected());
    outbox.world_context_initialize(session.feature_selected(28), session.feature_selected(11));
    outbox.targeting_initialize(session.feature_selected(15));
    outbox.diagonal_movement_initialize(session.feature_selected(371));
    // Publish sources only after their equipment, movement and targeting routes are ready.
    outbox.inventory_initialize(session.inventory(), session.item_count_selected());
    #[cfg(bevy_shell)]
    outbox.managed_move_initialize(
        session.feature_selected(
            oteryn_session::container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
        ),
    );
    #[cfg(bevy_shell)]
    outbox.item_rotate_initialize(
        session.feature_selected(oteryn_session::item_rotate::CAPABILITY_ITEM_ROTATE_V1),
    );
    outbox.container_manual_sort_initialize(session.feature_selected(510));
    outbox.container_initialize_with_house_capacity(
        session.container_views(),
        session.feature_selected(446),
    );
    outbox.container_windows_initialize(
        session.open_corpse().unwrap_or_default(),
        session.feature_selected(oteryn_session::container_tree::CAPABILITY_CONTAINER_PAGES_V1),
    );
    outbox.target_walk_initialize(session.feature_selected(64));
    outbox.vitals(session.actor_vitals());
    outbox.channel_list_initialize(session.feature_snapshot(48));
    outbox.world_light_initialize(session.feature_snapshot(18));
    outbox.world_weather_initialize(session.feature_snapshot(22));
    outbox.animus_initialize(
        session.animus_selected(),
        session.feature_selected(oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1),
    );
    outbox.wheel_initialize(
        session.wheel_selected(),
        session.feature_selected(oteryn_session::atelier::v2::CAPABILITY_GEM_ATELIER_V2),
        session.feature_selected(oteryn_session::atelier::v2::CAPABILITY_GEM_RESHAPE_CHOICE),
    );
    outbox.gem_presentation_initialize(session.feature_selected(148));
    outbox.wheel_presentation_initialize(session.feature_selected(148));
    outbox.exiva_initialize(session.exiva_selected());
    outbox.loyalty_skills_initialize(session.loyalty_skills_selected());
    let spellbook_selected = session.feature_selected(449);
    outbox.initialize_exchange_panels(&[ExchangeSlot::Spellbook], |staged| {
        staged.spellbook_details_initialize(spellbook_selected);
    });
    outbox.mechanics_status_initialize(session.feature_selected(384));
    outbox.condition_status_initialize(session.feature_selected(276));
    outbox.rest_status_initialize(session.feature_selected(277));
    outbox.battle_instinct_status_initialize(session.feature_selected(278));
    outbox.skill_progress_initialize(session.feature_selected(279));
    outbox.skill_display_initialize(session.feature_selected(370));
    outbox.party_effects_initialize(session.feature_selected(280));
    outbox.potion_durations_initialize(session.feature_selected(381));
    outbox.death_protection_initialize(session.feature_selected(382));
    outbox.death_report_extensions(
        session
            .feature_selected(oteryn_session::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1),
        session
            .feature_selected(oteryn_session::death_protection::CAPABILITY_COMBAT_OCCURRENCES_V1),
        session.feature_selected(oteryn_session::death_protection::CAPABILITY_DEATH_OUTCOME_V1),
    );
    outbox.quest_initialize(session.quest_state());
    let server_info_selected = session.feature_selected(500);
    outbox.initialize_exchange_panels(&[ExchangeSlot::ServerInfo], |staged| {
        staged.server_info_initialize(server_info_selected);
    });
    outbox.task_board_initialize(session.task_board_selected());
    outbox.task_board_markers_initialize(
        session
            .feature_selected(oteryn_session::task_board::full::CAPABILITY_TASK_BOARD_MARKERS_V1),
    );
    outbox.task_board_weekly_results_initialize(session.feature_selected(474));
    outbox.task_board_daily_bounty_initialize(
        session.feature_selected(
            oteryn_session::task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
        ),
        session.feature_selected(
            oteryn_session::task_board::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
        ),
    );
    outbox.stash_initialize(session.stash_selected());
    outbox.dialogue_initialize(session);
    outbox.npc_shop_initialize(session);
    outbox.prey_initialize(session.prey_selected());
    outbox.daily_reward_initialize(
        session.daily_reward_selected(),
        session.feature_selected(oteryn_session::daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1),
    );
    outbox.boss_rewards_initialize(session.boss_rewards_selected());
    outbox.imbue_initialize(session.imbue_selected());
    outbox.player_trade_initialize(
        session.player_trade_selected(),
        session.player_trade_state(),
    );
    outbox.vip_initialize(session.vip_selected());
    outbox.guild_initialize(session.guild_selected());
    // Both extend `GUILD_QUERY`, which capability 40 owns.
    let guild_extension =
        |capability| session.guild_selected() && session.feature_selected(capability);
    outbox.guild_extensions_initialize(
        guild_extension(oteryn_session::guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1),
        guild_extension(
            oteryn_client_runtime::guild::guild::activity::CAPABILITY_GUILD_ACTIVITY_V1,
        ),
        guild_extension(oteryn_client_runtime::guild::guild::CAPABILITY_GUILD_BY_NAME_V1),
    );
    let party_selected = session.party_selected();
    let party_chat_selected = session.feature_selected(oteryn_session::CAPABILITY_CHAT_V1);
    let party_icons_selected = session
        .feature_selected(oteryn_client_runtime::party::party::CAPABILITY_PARTY_REVOKE_V1)
        && session.feature_selected(oteryn_client_runtime::party_skull::CAPABILITY_PARTY_SKULL_V1);
    outbox.initialize_exchange_panels(&[ExchangeSlot::Party], |staged| {
        staged.party_initialize(party_selected, party_chat_selected);
        mailbox::lock(&staged.0).party_icon_enrichment = party_icons_selected;
    });
    outbox.hireling_initialize(session.hireling_selected());
    outbox.hireling_management_initialize(session.feature_selected(250));
    outbox.market_initialize(session.market_selected());
    outbox.market_catalogue_presentation_initialize(session.feature_selected(
        oteryn_client_runtime::market::market_details::CAPABILITY_MARKET_CATALOGUE_PRESENTATION_V1,
    ));
    outbox.chat_with_movement_initialize(session);
    outbox.chat_private_publish(session);
    outbox.chat_extras_publish(session);
    outbox.player_typing_initialize(session.player_typing_selected());
    outbox.arena_initialize(session.feature_selected(170));
    outbox.boss_encounter_initialize(session.feature_selected(117));
    outbox.boss_difficulty_initialize(session.feature_selected(225), session.feature_selected(492));
    outbox.cast_control_initialize(session.server_mechanic_selected(290));
    outbox.cast_consent_initialize(session.server_mechanic_selected(292));
    outbox.cast_chat_initialize(
        session.server_mechanic_selected(290) && session.server_mechanic_selected(291),
    );
    outbox.browse_field_initialize(session.server_mechanic_selected(230));
    if let Some(payload) = session.feature_snapshot(14) {
        outbox.browse_field_views(&payload, session.feature_selected(499));
    }
    if let Some(inventory) = session.inventory() {
        outbox.browse_field_inventory(inventory);
    }
    outbox.guild_chat_publish(session);
    outbox.chat_initialize(session.feature_selected(oteryn_session::CAPABILITY_CHAT_V1));
    outbox.chat_party_room_initialize(session.feature_selected(240));
    outbox.guide_initialize(session.feature_selected(
        oteryn_session::cyclopedia_character::guide::CAPABILITY_GUIDE_PROGRESS_V1,
    ));
    let cyclopedia_selected = session.feature_selected(199);
    let owned_gallery_selected =
        session.feature_selected(oteryn_session::cyclopedia_character::gallery::owned::CAPABILITY);
    let achievement_filter_selected = session.feature_selected(
        oteryn_session::cyclopedia_character::achievements::CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
    );
    outbox.initialize_exchange_panels(&[ExchangeSlot::CharacterAchievements], |staged| {
        staged.cyclopedia_character_initialize_with_capabilities(
            cyclopedia_selected,
            owned_gallery_selected,
            achievement_filter_selected,
        );
    });
    outbox.blessings_details_initialize(session.feature_selected(503));
    outbox.blessing_holdings_initialize(
        session
            .feature_selected(oteryn_session::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1),
    );
    outbox.cyclopedia_character_extensions(
        session.feature_selected(
            oteryn_session::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
        ),
        session.feature_selected(
            oteryn_session::cyclopedia_character::CAPABILITY_CYCLOPEDIA_DEATH_DETAILS_V1,
        ),
    );
    outbox.holdings_initialize(session.feature_selected(506));
    outbox.kill_credits_initialize(
        session
            .feature_selected(oteryn_session::death_protection::CAPABILITY_COMBAT_OCCURRENCES_V1),
    );
    outbox.movement_speed_initialize(session.feature_selected(
        oteryn_session::cyclopedia_character::CAPABILITY_CYCLOPEDIA_MOVEMENT_SPEED_V1,
    ));
    outbox.cyclopedia_tracker_initialize(session.feature_selected(197));
    outbox.world_event_initialize(session.feature_selected(53));
    outbox.daily_boost_initialize(session.feature_selected(151));
    outbox.highscores_initialize(
        session.server_mechanic_selected(9),
        session.feature_selected(498),
        session.feature_selected(667),
    );
    let highscores_selected =
        session.feature_selected(oteryn_session::highscores_catalogue::CAPABILITY);
    let battleye_selected =
        session.feature_selected(oteryn_session::highscores_catalogue::CAPABILITY_BATTLEYE);
    outbox.initialize_exchange_panels(&[ExchangeSlot::Highscores], |staged| {
        staged.highscores_catalogue_initialize(highscores_selected, battleye_selected);
    });
    outbox.tutorial_vocation_initialize(session.feature_selected(504));
    outbox.sanction_initialize(session.feature_selected(497));
    outbox.depot_search_initialize(session.server_mechanic_selected(153));
    outbox.target_move_initialize(session.feature_selected(64));
    outbox.creature_push_initialize(session.feature_selected(82));
    outbox.hotkey_equip_initialize(session.server_mechanic_selected(179));
    outbox.hotkey_equip_smart_mode(session.server_mechanic_selected(180));
    outbox.hotkey_equip_tiered(
        session.feature_selected(
            oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1,
        ),
    );
    outbox.hotkey_equip_items(session.hotkey_equip_items());
    outbox.hotkey_own_actor(session.hotkey_own_actor());
    outbox.item_forge_initialize(session.server_mechanic_selected(152));
    let store_selected = session.server_mechanic_selected(154);
    let store_modal_selected = session.feature_selected(450);
    outbox.store_initialize(store_selected, store_modal_selected);
    outbox.store_hireling_modal_input(session.feature_selected(
        oteryn_client_runtime::server_modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1,
    ));
    {
        use oteryn_client_runtime::cui3::store::{
            CAPABILITY_NAME_INPUT_V1, browse::CAPABILITY_HOME_V1,
        };
        outbox.store_extensions_initialize(
            session.server_mechanic_selected(CAPABILITY_HOME_V1),
            session.server_mechanic_selected(CAPABILITY_NAME_INPUT_V1),
        );
    }
    {
        let mut mailbox = mailbox::lock(&outbox.0);
        mailbox.store.paid_awaiting_delivery_supported = session.feature_selected(753);
        mailbox.store.refusal_reason_supported = session.feature_selected(802);
    }
    outbox.store_tokens_initialize(session.server_mechanic_selected(479));
    outbox.premium_game_initialize(session.feature_selected(97));
    outbox.vip_presence_initialize(session.feature_selected(258), session.feature_selected(513));
    outbox.channel_switch_initialize(
        session
            .feature_selected(oteryn_client_runtime::channel_switch::CAPABILITY_CHANNEL_SWITCH_V1),
    );
    let receipts_selected = session.feature_selected(
        oteryn_session::GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY,
    );
    mailbox::lock(&outbox.0)
        .connection
        .proficiency_receipts_selected = receipts_selected;
    outbox.weapon_proficiency_initialize(session.feature_selected(195));
    outbox.weapon_proficiency_state_initialize(session.feature_selected(448));
    outbox.depot_initialize(session.feature_selected(37));
    let achievement_completion_selected = session.feature_selected(
        oteryn_client_runtime::account_achievements::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1,
    );
    outbox.initialize_exchange_panels(&[ExchangeSlot::AccountAchievements], |staged| {
        staged.achievements_initialize_with_completion(achievement_completion_selected);
    });
    outbox.player_trade_items(session.player_trade_items());
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_self_origin_fixture(&self, selected: bool) {
        mailbox::lock(&self.0).bar_actions.self_origin_selected = selected;
    }
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    pub(super) static BEFORE_ADMISSION_INITIALIZED: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}
