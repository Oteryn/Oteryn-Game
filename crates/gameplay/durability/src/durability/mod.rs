//! PostgreSQL-backed durability and native world adapters.

// Declared before every module so all of them can name it.
/// The `build_binding` column for the build projection aliased `b`: the binding of the receipt
/// `b.last_build_occurrence_id` names, or, when that receipt is an admin correction (which keeps
/// the encoding and binds only its intent digest), of the newest earlier build receipt.
macro_rules! durable_build_binding_column {
    () => {
        "(SELECT mr.command_binding FROM game_character_build_receipts lr \
          CROSS JOIN LATERAL (SELECT er.command_binding FROM game_character_build_receipts er \
            WHERE er.character_id = lr.character_id AND er.cause <> 'admin_correction' \
              AND er.committed_character_revision <= lr.committed_character_revision \
            ORDER BY er.committed_character_revision DESC LIMIT 1) mr \
          WHERE lr.build_occurrence_id = b.last_build_occurrence_id) AS build_binding"
    };
}

include!("core_modules.rs");

// Keep sorted by module name; insert in order, never append.
pub mod adm_g18_character;
mod adm_g18_database;
pub mod admin_action_audit;
pub mod admin_value;
pub mod arena_match;
pub mod bazaar;
pub mod bed_regen;
pub mod bed_sleep;
pub mod boss_difficulty;
pub mod boss_encounter;
pub mod boss_pity;
pub mod cake_event;
pub mod channel_batch;
pub mod channel_switch;
pub mod character_condition_snapshot;
pub mod character_hazard;
pub mod character_home_town;
pub mod character_known_spells;
pub mod chat_public;
pub mod coin_market;
pub mod command_replay;
pub mod creature_source_items;
pub mod daily_boost;
pub mod daily_reward;
pub mod daily_reward_claim;
pub mod daily_reward_delivery;
mod daily_reward_effects;
mod daily_reward_jokers;
mod daily_reward_picked_items;
pub mod dawnport_departure;
pub mod endgame_terminal;
mod event_instances;
pub mod exercise_training;
pub mod experience_gate;
pub mod field_removal;
pub mod guild_chat;
#[cfg(feature = "test-support")]
pub mod guild_chat_fixture;
pub mod guild_emblem;
pub mod highscores_catalogue;
pub mod house_base_decorations;
pub mod house_management;
pub mod house_transfer;
pub mod hunting_stamina;
pub mod hunting_xp;
pub mod inspection;
pub mod inventory_capacity;
pub mod item_rotate;
pub mod journal;
pub mod kill_picture;
pub mod login_entry_state;
pub mod login_position;
pub mod login_reads;
pub mod mail_text_policy;
pub mod monster_turn_facts;
#[allow(dead_code)]
pub mod native_world_items;
#[allow(dead_code)]
pub mod native_world_read;
pub mod online_record;
pub mod party_kill_xp;
pub mod platform_streams;
pub mod player_death_items;
pub mod player_report;
pub mod premium_overview;
pub mod prey;
pub mod private_channel;
pub mod quest_monk_rewards;
mod quest_mount_rewards;
mod quest_unnatural_selection;
pub mod quest_world_callback;
pub mod raid_runner;
pub mod raid_schedule;
pub mod sanction_record;
pub mod server_save_sweep;
pub mod session_end;
pub mod staff;
pub mod stag_beaks;
mod store_hunting_xp;
pub mod support_intake;
pub mod task_board;
pub mod terrain_tool;
pub mod tibiadrome;
pub mod torch_lifecycle;
pub mod tutorial_viola;
pub mod vip;
pub mod vip_presence;
pub mod weapon_proficiency_state;
pub mod worn_item_exchange;
// End sorted module declarations.

#[cfg(test)]
#[test]
fn module_registration_block_is_sorted_and_complete() -> Result<(), &'static str> {
    fn module_name(line: &str) -> Option<&str> {
        let line = line.trim();
        let declaration = if let Some(rest) = line.strip_prefix("pub(") {
            rest.split_once(')')?.1.trim_start()
        } else {
            line.strip_prefix("pub ").unwrap_or(line)
        };
        declaration.strip_prefix("mod ").map(|name| {
            assert!(name.ends_with(';'), "one module declaration per line");
            name.trim_end_matches(';')
        })
    }

    // `core_modules.rs` is reached through `include!`, so rustfmt never formats
    // the modules it declares; they keep their own sorted block there. Outside
    // either block only `#[cfg(test)]` mounts may appear in `core_modules.rs`.
    for (source, test_mounts_outside) in [
        (include_str!("mod.rs"), false),
        (include_str!("core_modules.rs"), true),
    ] {
        let (before, rest) = source
            .split_once("// Keep sorted by module name; insert in order, never append.\n")
            .ok_or("module registration block header")?;
        let (block, after) = rest
            .split_once("// End sorted module declarations.\n")
            .ok_or("module registration block footer")?;
        let mut test_only = false;
        let mut in_attribute = false;
        for line in before.lines().chain(after.lines()) {
            let trimmed = line.trim();
            if in_attribute || trimmed.starts_with("#[") {
                test_only |= trimmed == "#[cfg(test)]";
                in_attribute = !trimmed.ends_with(']');
                continue;
            }
            if module_name(line).is_some() {
                assert!(
                    test_mounts_outside && test_only,
                    "module outside block: {line}"
                );
            }
            if !trimmed.is_empty() && !trimmed.starts_with("//") {
                test_only = false;
            }
        }
        let names: Vec<_> = block.lines().filter_map(module_name).collect();
        assert!(!names.is_empty(), "module registration block is empty");
        for pair in names.windows(2) {
            assert!(pair[0] < pair[1], "modules out of order: {pair:?}");
        }
    }
    Ok(())
}
