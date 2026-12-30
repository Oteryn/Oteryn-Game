//! Toolbar entry points reuse the keyboard owners without routing through editable bindings.
use super::*;

pub(super) fn open(owner: &mut HostOwner, id: &str) -> bool {
    if owner.play.is_none() {
        return false;
    }
    match id {
        "map" => {
            owner.request_toolbar_map();
            return true;
        }
        "houses" => {
            owner.request_toolbar_house();
            return true;
        }
        "bestiary_tracker" | "bosstiary_tracker" => {
            crate::bevy_shell::game_ui::toggle_cyclopedia_tracker(owner, id == "bosstiary_tracker");
            return true;
        }
        "bars" => {
            let mut preferences = owner.settings.preferences.clone();
            preferences.action_bar.visible = !preferences.action_bar.visible;
            owner.settings.apply(preferences);
            return true;
        }
        _ => {}
    }
    let Some(play) = &owner.play else {
        return false;
    };
    let link = &play.link;
    if let Some(opened) = forms::open(link, id) {
        return opened;
    }
    let events: Vec<_> = match id {
        "cyclopedia" => Some("0199-cyclopedia-character-open"),
        "rewards" => Some("0182-daily-reward-open"),
        "forge" => Some("0152-item-forge-open"),
        "outfit" => Some("0025-appearance-open"),
        "proficiency" => Some("0195-weapon-proficiency-open"),
        "wheel" => Some("0148-wheel-allocation-open"),
        "npc" => Some("0003-npc-service-open"),
        _ => None,
    }
    .and_then(oteryn_client_ui::registered_key::press)
    .into_iter()
    .collect();
    match id {
        "cyclopedia" => link.cyclopedia_character_input(&events),
        "rewards" => link.daily_reward_input(&events),
        "forge" => link.item_forge_input(&events),
        "outfit" => link.appearance_input(&events),
        "prey" => {
            link.open_prey();
            true
        }
        "proficiency" => link.weapon_proficiency_input(&events),
        "wheel" => link.wheel_input(&events),
        "npc" => link.npc_dialogue_input(&events, &play.view),
        "highscores" => {
            owner.controls.highscores_generation = Some(owner.generation());
            link.highscores_open();
            true
        }
        "imbuing" => {
            link.open_imbue();
            true
        }
        "stash" => {
            link.open_stash();
            true
        }
        "store" => {
            link.store_toggle_open();
            true
        }
        "tasks" => {
            link.task_board_set_open(true);
            true
        }
        "bug" => {
            link.bug_report_open();
            true
        }
        "report" => {
            link.rule_violation_open("");
            true
        }
        "memorial" => {
            link.memorial_open();
            true
        }
        "premium" => {
            link.premium_overview_open();
            true
        }
        "private" => {
            link.chat_private_open();
            true
        }
        "returner" => {
            link.open_returner_reward();
            true
        }
        "sanctions" => {
            link.sanctions_open();
            true
        }
        _ => false,
    }
}
