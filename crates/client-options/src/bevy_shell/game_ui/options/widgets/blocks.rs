//! The framed blocks of the pages, in the order of Tibia's own option pages. A row that a page
//! has beyond those follows in a block of its own.
use super::Page;

#[derive(Clone, Copy)]
pub(super) enum Item {
    Row(&'static str),
    /// A row that belongs to the one above it.
    Inner(&'static str),
    Caption(&'static str),
    /// The renderer and its measured frame rate.
    FrameRate,
}
use Item::{Caption, FrameRate, Inner, Row};

pub(super) const fn blocks(page: Page) -> &'static [&'static [Item]] {
    match page {
        Page::Controls => &[
            &[Row("controls.scheme")],
            &[
                Row("controls.default_delay"),
                Inner("controls.keyboard_delay"),
            ],
            &[Row("controls.rotation"), Row("controls.turn_towards_move")],
            &[Row("controls.move_whole_stack")],
        ],
        Page::Interface => &[
            &[Row("interface.highlight_mouse_target")],
            &[Row("interface.system_cursor")],
            &[Row("interface.animated_cursor")],
            &[Row("interface.large_cursor")],
            &[Row("action_bars.cooldown_bar")],
            &[Row("interface.confirm_copy_link")],
            &[
                Row("game_window.loot_style"),
                Row("interface.expiry_inventory"),
                Row("interface.expiry_containers"),
                Row("interface.expiry_unused"),
            ],
            // From here on these are our own rows, the scale of everything first.
            &[
                Row("interface.scale"),
                Row("interface.creature_scale"),
                Row("interface.speech_scale"),
                Row("interface.value_scale"),
            ],
        ],
        Page::Console => &[
            &[Row("console.information")],
            &[Row("console.events")],
            &[Row("console.status")],
            &[Row("console.others_status")],
            &[Row("console.auto_private_tabs")],
            &[Row("console.timestamps")],
            &[Row("console.seconds")],
            &[Row("console.levels")],
        ],
        Page::GameWindow => &[
            &[Row("game_window.values")],
            &[Row("game_window.messages")],
            &[Row("game_window.private_messages")],
            &[Row("game_window.potion_messages")],
            &[Row("game_window.own_spells")],
            &[Row("game_window.other_spells")],
            &[Row("game_window.hotkey_messages")],
            &[Row("game_window.loot")],
            &[Row("game_window.loot_highlight")],
            &[Row("game_window.boosted_messages")],
            &[Row("game_window.offline_training")],
            &[Row("game_window.store_messages")],
            &[Row("game_window.combat_frames")],
            &[Row("game_window.pvp")],
            &[Row("game_window.attack_animation")],
            &[Row("game_window.banner")],
            &[Row("game_window.target")],
        ],
        Page::ActionBars => &[
            &[Row("action_bars.show_hotkey")],
            &[Row("action_bars.amounts")],
            &[Row("action_bars.show_spell_parameters")],
            &[Row("action_bars.graphical_cooldown")],
            &[Row("action_bars.cooldown_numbers")],
            &[Row("action_bars.tooltips")],
            &[Row("action_bars.auto_insert")],
        ],
        Page::Graphics => &[
            &[Row("graphics.engine")],
            &[Row("graphics.antialiasing")],
            &[Row("graphics.fullscreen")],
            &[Row("graphics.integer_scaling")],
            &[
                Row("graphics.vsync"),
                Row("graphics.limit_enabled"),
                Inner("graphics.frame_limit"),
                FrameRate,
            ],
            &[Row("graphics.show_fps")],
        ],
        Page::Effects => &[
            &[
                Row("effects.lights"),
                Inner("graphics.ambient"),
                Inner("graphics.separator"),
                Inner("effects.clouds"),
                Inner("graphics.indoor"),
            ],
            &[Row("effects.weather")],
            &[
                Caption("Spell Effect Opacity"),
                Inner("effects.own_opacity"),
                Inner("effects.other_opacity"),
                Inner("effects.creature_opacity"),
                Inner("hud.boss_opacity"),
            ],
        ],
        Page::Sound => &[
            &[Row("sound.enabled")],
            &[Row("sound.master")],
            &[Row("sound.music"), Row("sound.anthem")],
            &[Row("sound.ambient")],
            &[
                Row("sound.item"),
                Row("ui_sound.eating"),
                Row("ui_sound.move_item"),
            ],
            &[Row("sound.event")],
        ],
        Page::BattleSounds => &[
            &[
                Caption("Own Sounds"),
                Row("battle_sound.own_volume"),
                Row("battle_sound.own_spells"),
                Inner("battle_sound.own_attacks"),
                Inner("battle_sound.own_healing"),
                Inner("battle_sound.own_support"),
                Row("battle_sound.own_weapons"),
            ],
            &[
                Caption("Sounds of Other Players"),
                Row("battle_sound.other_volume"),
                Row("battle_sound.other_spells"),
                Inner("battle_sound.other_attacks"),
                Inner("battle_sound.other_healing"),
                Inner("battle_sound.other_support"),
                Row("battle_sound.other_weapons"),
            ],
            &[
                Caption("Sounds of Creatures"),
                Row("battle_sound.creature_volume"),
                Row("battle_sound.creature_noises"),
                Row("battle_sound.creature_death"),
                Row("battle_sound.creature_attacks"),
                Row("battle_sound.creature_healing"),
                Row("battle_sound.creature_support"),
            ],
        ],
        Page::UiSounds => &[
            &[Row("sound.ui")],
            &[Row("ui_sound.interaction")],
            &[Row("ui_sound.party"), Row("ui_sound.vip")],
            &[
                Row("ui_sound.chat"),
                Inner("ui_sound.local_chat"),
                Inner("ui_sound.private"),
                Inner("ui_sound.private_without_tab"),
                Inner("ui_sound.npc"),
                Inner("ui_sound.global"),
                Inner("ui_sound.party_messages"),
                Inner("ui_sound.guild"),
                Inner("ui_sound.raid"),
                Inner("ui_sound.system"),
            ],
        ],
        Page::Misc => &[
            &[Row("misc.confirm_store_purchase")],
            &[Row("gameplay.confirm_stow")],
            &[Row("gameplay.warn_recursive_sort")],
            &[Row("gameplay.confirm_managed_move")],
            &[Row("misc.stay_logged_in")],
            &[Row("misc.connection")],
            &[Row("misc.quick_login")],
        ],
        Page::Gameplay => &[
            &[Row("gameplay.allow_inspection")],
            &[Row("gameplay.chase")],
            &[Row("gameplay.secondary_loot")],
        ],
        _ => &[],
    }
}

/// The events of the automatic screenshots, in two columns from top to bottom.
pub(super) const EVENTS: [&[&str]; 2] = [
    &[
        "screenshots.level",
        "screenshots.skill",
        "screenshots.achievement",
        "screenshots.bestiary-unlock",
        "screenshots.bestiary-complete",
        "screenshots.reward_chest",
        "screenshots.valuable-loot",
        "screenshots.boss",
    ],
    &[
        "screenshots.pve",
        "screenshots.pvp",
        "screenshots.kill",
        "screenshots.assist",
        "screenshots.player-attacking",
        "screenshots.record-damage",
        "screenshots.record-healing",
        "screenshots.low-health",
        "screenshots.gift",
        // Our own event, which speaks for both kinds of death.
        "screenshots.death",
    ],
];
