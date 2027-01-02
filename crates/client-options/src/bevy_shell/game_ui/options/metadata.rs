//! Typed adapters over the retained preferences; no serialized-field editing.
use crate::play::ReferencePreferences as Preferences;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Basic,
    Controls,
    GeneralHotkeys,
    ActionBarHotkeys,
    CustomHotkeys,
    Interface,
    Hud,
    Console,
    GameWindow,
    ActionBars,
    Shortcuts,
    Graphics,
    Effects,
    Sound,
    BattleSounds,
    UiSounds,
    Misc,
    Gameplay,
    Screenshots,
    Help,
    Diagnostics,
}
impl Page {
    pub const BASIC_NAV: [Self; 4] = [
        Self::Basic,
        Self::GeneralHotkeys,
        Self::Shortcuts,
        Self::Help,
    ];
    /// The advanced accordion; the first page of a category is the one its own button opens.
    pub const CATEGORIES: [&'static [Self]; 5] = [
        &[
            Self::Controls,
            Self::GeneralHotkeys,
            Self::ActionBarHotkeys,
            Self::CustomHotkeys,
        ],
        &[
            Self::Interface,
            Self::Hud,
            Self::Console,
            Self::GameWindow,
            Self::ActionBars,
            Self::Shortcuts,
        ],
        &[Self::Graphics, Self::Effects],
        &[Self::Sound, Self::BattleSounds, Self::UiSounds],
        &[
            Self::Misc,
            Self::Gameplay,
            Self::Screenshots,
            Self::Help,
            Self::Diagnostics,
        ],
    ];
    pub const fn label(self, advanced: bool) -> &'static str {
        match self {
            Self::Basic => "Basic Options",
            Self::Controls => "Controls",
            Self::GeneralHotkeys if advanced => "General Hotkeys",
            Self::GeneralHotkeys => "Hotkeys",
            Self::ActionBarHotkeys => "Action Bar Hotkeys",
            Self::CustomHotkeys => "Custom Hotkeys",
            Self::Interface => "Interface",
            Self::Hud => "HUD",
            Self::Console => "Console",
            Self::GameWindow => "Game Window",
            Self::ActionBars => "Action Bars",
            Self::Shortcuts => "Button Bar",
            Self::Graphics => "Graphics",
            Self::Effects => "Effects",
            Self::Sound => "Sound",
            Self::BattleSounds => "Battle Sounds",
            Self::UiSounds => "UI Sounds",
            Self::Misc => "Misc.",
            Self::Gameplay => "Gameplay",
            Self::Screenshots => "Screenshots",
            Self::Help => "Help",
            Self::Diagnostics => "Diagnostics",
        }
    }
    /// The pages that list key bindings.
    pub const fn lists_bindings(self) -> bool {
        matches!(self, Self::GeneralHotkeys | Self::ActionBarHotkeys)
    }
    /// The pages that edit the selected hotkey set.
    pub const fn edits_hotkey_set(self) -> bool {
        self.lists_bindings() || matches!(self, Self::CustomHotkeys)
    }
}
#[derive(Clone, Copy)]
pub enum Editor {
    Check {
        read: fn(&Preferences) -> bool,
        write: fn(&mut Preferences, bool),
    },
    Number {
        read: fn(&Preferences) -> u16,
        write: fn(&mut Preferences, u16),
        min: u16,
        max: u16,
    },
    Choice {
        read: fn(&Preferences) -> usize,
        write: fn(&mut Preferences, usize),
        values: &'static [&'static str],
    },
}
#[derive(Clone, Copy)]
pub struct Row {
    pub id: &'static str,
    pub label: &'static str,
    pub editor: Editor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Check(bool),
    Number(u16),
    Choice(usize),
}
impl Row {
    pub fn enabled(self, p: &Preferences) -> bool {
        match self.id {
            "battle_sound.own_attacks"
            | "battle_sound.own_healing"
            | "battle_sound.own_support" => p.audio.own_spells,
            "battle_sound.other_attacks"
            | "battle_sound.other_healing"
            | "battle_sound.other_support" => p.audio.other_spells,
            "ui_sound.global"
            | "ui_sound.guild"
            | "ui_sound.local_chat"
            | "ui_sound.npc"
            | "ui_sound.party_messages"
            | "ui_sound.private"
            | "ui_sound.private_without_tab"
            | "ui_sound.raid"
            | "ui_sound.system" => p.audio.ui_sounds[3],
            // The arcs are drawn only with the health and mana circles on.
            "hud.health_arc" | "hud.mana_arc" | "hud.experience_arc" | "hud.skill_arc" => {
                p.health_circle
            }
            // Three rows leave no place for the second and third side bars.
            "action_bars.bottom_2"
            | "action_bars.bottom_3"
            | "action_bars.left_2"
            | "action_bars.left_3"
            | "action_bars.right_2"
            | "action_bars.right_3" => !p.action_bar.three_rows,
            _ => true,
        }
    }
    pub fn value(self, p: &Preferences) -> Value {
        match self.editor {
            Editor::Check { read, .. } => Value::Check(self.enabled(p) && read(p)),
            Editor::Number { read, .. } => Value::Number(read(p)),
            Editor::Choice { read, .. } => Value::Choice(read(p)),
        }
    }
    pub fn set(self, p: &mut Preferences, value: Value) -> bool {
        match (self.editor, value) {
            (Editor::Check { write, .. }, Value::Check(v)) => write(p, v),
            (
                Editor::Number {
                    write, min, max, ..
                },
                Value::Number(v),
            ) if (min..=max).contains(&v) => write(p, v),
            (Editor::Choice { write, values, .. }, Value::Choice(v)) if v < values.len() => {
                write(p, v)
            }
            _ => return false,
        }
        true
    }
    /// How far one step of the slider goes. Percents finer than these look the same.
    pub fn step(self) -> u16 {
        match self.id {
            "interface.scale" | "graphics.world_zoom" => 5,
            _ => 1,
        }
    }
    /// The next whole step above or below `value`.
    pub fn stepped(self, value: u16, up: bool) -> u16 {
        let step = self.step();
        if up {
            (value / step + 1).saturating_mul(step)
        } else {
            value.saturating_sub(1) / step * step
        }
    }
    pub fn reset(self, p: &mut Preferences, defaults: &Preferences) {
        // A greyed out box reads as unchecked; reset restores the default itself.
        let value = match self.editor {
            Editor::Check { read, .. } => Value::Check(read(defaults)),
            _ => self.value(defaults),
        };
        self.set(p, value);
        // A map that does not fill its window is part of the zoom, so the reset brings that back.
        if self.id == "graphics.world_zoom" {
            p.graphics.fit_viewport = defaults.graphics.fit_viewport;
        }
    }
}
macro_rules! check {
    ($id:literal,$label:literal,$($field:tt)+) => {
        Row { id:$id,label:$label,editor:Editor::Check {read:|p|p.$($field)+,write:|p,v|{p.$($field)+ = v;}} }
    };
}
macro_rules! number {
    ($id:literal,$label:literal,$min:literal,$max:literal,u16,$($field:tt)+) => {
        Row { id:$id,label:$label,editor:Editor::Number {read:|p|p.$($field)+,
            write:|p,v|{p.$($field)+ = v;},min:$min,max:$max} }
    };
    ($id:literal,$label:literal,$min:literal,$max:literal,u8,$($field:tt)+) => {
        Row { id:$id,label:$label,editor:Editor::Number {read:|p|u16::from(p.$($field)+),
            // Row::set checks the declared 0..=100 range before this bounded conversion.
            write:|p,v|{p.$($field)+ = v as u8;},min:$min,max:$max} }
    };
}

mod controls;
mod diagnostics;
mod graphics;
mod help;
mod hud;
pub mod interface;
mod miscellaneous;
mod sound;
pub use help::help;
pub fn rows(page: Page) -> &'static [Row] {
    match page {
        Page::Basic => &BASIC,
        Page::Controls => &controls::ROWS,
        // Hotkey sets, key bindings and custom hotkeys are list editors (`profiles.rs`,
        // `keys.rs`, `hotkeys.rs`); Shortcuts and Help have no preference rows.
        Page::GeneralHotkeys
        | Page::ActionBarHotkeys
        | Page::CustomHotkeys
        | Page::Shortcuts
        | Page::Help => &[],
        Page::Interface => &interface::MAIN,
        Page::Hud => &hud::HUD,
        Page::Console => &interface::CONSOLE,
        Page::GameWindow => &interface::GAME_WINDOW,
        Page::ActionBars => &interface::ACTION_BARS,
        Page::Graphics => &graphics::MAIN,
        Page::Effects => &graphics::EFFECTS,
        Page::Sound => &sound::MAIN,
        Page::BattleSounds => &sound::BATTLE,
        Page::UiSounds => &sound::UI,
        Page::Misc => &miscellaneous::MAIN,
        Page::Gameplay => &miscellaneous::GAMEPLAY,
        Page::Diagnostics => &diagnostics::ROWS,
        Page::Screenshots => &[
            check!(
                "screenshots.reward_chest",
                "Treasure Found",
                screenshots.reward_chest
            ),
            check!(
                "screenshots.achievement",
                "Capture on Achievement",
                screenshots.on_achievement
            ),
            Row {
                id: "screenshots.automatic",
                label: "Enable automatic screenshots",
                editor: Editor::Check {
                    read: |p| !p.screenshots.automatic_disabled,
                    write: |p, v| p.screenshots.automatic_disabled = !v,
                },
            },
            Row {
                id: "screenshots.backlog",
                label: "Screenshot backlog (seconds, 0 disables)",
                editor: Editor::Number {
                    read: |p| u16::from(p.screenshots.effective().backlog_frames),
                    write: |p, value| {
                        p.screenshots.backlog_frames = 0;
                        p.screenshots.backlog_seconds = value as u8;
                    },
                    min: 0,
                    max: 10,
                },
            },
            check!(
                "screenshots.bestiary-complete",
                "Capture on Bestiary Entry Completed",
                screenshots.on_bestiary_complete
            ),
            check!(
                "screenshots.bestiary-unlock",
                "Capture on Bestiary Entry Unlocked",
                screenshots.on_bestiary_unlock
            ),
            check!(
                "screenshots.boss",
                "Capture on Boss Defeated",
                screenshots.on_boss_defeat
            ),
            check!(
                "screenshots.death",
                "All deaths (overrides PvE/PvP)",
                screenshots.on_death
            ),
            check!(
                "screenshots.kill",
                "Player Kill",
                screenshots.on_player_kill
            ),
            check!(
                "screenshots.assist",
                "Player Kill Assist",
                screenshots.on_player_assist
            ),
            check!("screenshots.pve", "Death PvE", screenshots.on_death_pve),
            check!("screenshots.pvp", "Death PvP", screenshots.on_death_pvp),
            check!(
                "screenshots.gift",
                "Gift of Life Triggered",
                screenshots.on_gift_of_life
            ),
            check!(
                "screenshots.game-only",
                "Capture game area only",
                screenshots.game_only
            ),
            check!(
                "screenshots.level",
                "Capture on Level Up",
                screenshots.on_level
            ),
            check!(
                "screenshots.low-health",
                "Capture on Low Health",
                screenshots.on_low_health
            ),
            check!(
                "screenshots.player-attacking",
                "Player Attacking",
                screenshots.on_player_attacking
            ),
            check!(
                "screenshots.record-damage",
                "Capture on Highest Damage Dealt",
                screenshots.on_record_damage
            ),
            check!(
                "screenshots.record-healing",
                "Capture on Highest Healing Done",
                screenshots.on_record_healing
            ),
            check!(
                "screenshots.skill",
                "Capture on Skill Up",
                screenshots.on_skill
            ),
            check!(
                "screenshots.valuable-loot",
                "Capture on Tracked Loot",
                screenshots.on_valuable_loot
            ),
        ],
    }
}
// Quick access uses the very same adapters and validation as advanced pages.
const BASIC: [Row; 24] = [
    controls::ROWS[5],
    miscellaneous::GAMEPLAY[0],
    miscellaneous::GAMEPLAY[5],
    miscellaneous::GAMEPLAY[6],
    hud::HUD[4],
    hud::HUD[30],
    interface::ACTION_BARS[14],
    interface::ACTION_BARS[15],
    interface::ACTION_BARS[16],
    interface::ACTION_BARS[17],
    interface::ACTION_BARS[18],
    interface::ACTION_BARS[19],
    interface::ACTION_BARS[20],
    interface::ACTION_BARS[21],
    interface::ACTION_BARS[22],
    interface::ACTION_BARS[23],
    interface::ACTION_BARS[24],
    interface::ACTION_BARS[25],
    interface::MAIN[18],
    interface::MAIN[11],
    graphics::MAIN[3],
    graphics::MAIN[7],
    graphics::MAIN[0],
    sound::MAIN[2],
];
const THEME: Row = Row {
    id: "interface.theme",
    label: "Interface Theme",
    editor: Editor::Choice {
        values: &["Oteryn", "Soft", "Classic"],
        read: |p| match p.miscellaneous.interface_theme {
            crate::play::InterfaceTheme::Oteryn => 0,
            crate::play::InterfaceTheme::Soft => 1,
            crate::play::InterfaceTheme::Classic => 2,
        },
        write: |p, i| {
            p.miscellaneous.interface_theme = [
                crate::play::InterfaceTheme::Oteryn,
                crate::play::InterfaceTheme::Soft,
                crate::play::InterfaceTheme::Classic,
            ][i]
        },
    },
};
pub(super) use miscellaneous::LOGIN_CHOICES;
pub fn find(page: Page, id: &str) -> Option<Row> {
    if page == Page::Interface && id == THEME.id {
        return Some(THEME);
    }
    rows(page).iter().find(|row| row.id == id).copied()
}

#[cfg(test)]
#[test]
fn a_page_reset_of_graphics_brings_back_the_fitted_map() -> Result<(), Box<dyn std::error::Error>> {
    let defaults = Preferences::default();
    assert!(defaults.graphics.fit_viewport);
    let mut draft = defaults.clone();
    let zoom = find(Page::Graphics, "graphics.world_zoom").ok_or("zoom")?;
    for percent in [150, 40] {
        assert!(zoom.set(&mut draft, Value::Number(percent)));
        assert!(
            draft.graphics.fit_viewport,
            "a map at {percent} fills its window"
        );
    }
    // As a file of an older client has it.
    draft.graphics.fit_viewport = false;
    for row in rows(Page::Graphics) {
        row.reset(&mut draft, &defaults);
    }
    assert!(draft.graphics.fit_viewport);
    assert_eq!(draft.ui_scale, defaults.ui_scale);
    Ok(())
}

#[cfg(test)]
#[test]
fn an_unknown_choice_of_a_file_shows_what_the_client_uses() -> Result<(), Box<dyn std::error::Error>>
{
    let mut file = Preferences::default();
    file.diagnostics.log_level = 9;
    file.status_bar_style = 9;
    let shown = |page, id| find(page, id).map(|row| row.value(&file)).ok_or("row");
    assert_eq!(shown(Page::Hud, "hud.status_bar_style")?, Value::Choice(0));
    let level = Page::CATEGORIES
        .iter()
        .flat_map(|pages| pages.iter())
        .find_map(|page| find(*page, "diagnostics.log_level"))
        .ok_or("log level")?;
    assert_eq!(level.value(&file), Value::Choice(1));
    Ok(())
}

#[cfg(test)]
#[test]
fn the_basic_page_keeps_its_loot_row_and_each_map_scale_has_a_slider()
-> Result<(), Box<dyn std::error::Error>> {
    assert!(find(Page::Basic, "game_window.loot_style").is_some());
    let mut draft = Preferences::default();
    for (id, percent) in [
        ("interface.creature_scale", 50),
        ("interface.speech_scale", 150),
        ("interface.value_scale", 200),
    ] {
        let row = find(Page::Interface, id).ok_or(id)?;
        assert_eq!(row.value(&draft), Value::Number(100), "{id}");
        assert!(row.set(&mut draft, Value::Number(percent)), "{id}");
    }
    assert_eq!(
        [
            draft.creature_info_scale,
            draft.speech_scale,
            draft.value_scale
        ],
        [50, 150, 200]
    );
    Ok(())
}
