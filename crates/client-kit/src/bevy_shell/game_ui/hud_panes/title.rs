//! The buttons between the title of a widget and its minimise button.
use super::*;

/// These actions stay accessible when the list is scrolled or its filters are hidden.
#[derive(Component, Clone, Copy)]
pub enum BattleHeader {
    Menu,
    Filters,
}

/// The two buttons of `setupUIButtons` in modules/game_skills/skills.lua.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SkillsHeader {
    /// Opens the Character page of the Cyclopedia.
    Character,
    Menu,
}

/// The buttons that only this widget has.
pub(super) fn content_buttons(commands: &mut Commands, skins: &Skins, widget: Widget, bar: Entity) {
    match widget {
        Widget::BattleList | Widget::BattleExtra(_) => {
            let list = OfList(widget.battle().unwrap_or_default());
            for (marker, key, text, label) in [
                (BattleHeader::Menu, "battle-sort", "=", "Battle list menu"),
                (
                    BattleHeader::Filters,
                    "battle-fold",
                    "v",
                    "Toggle battle filters",
                ),
            ] {
                button(commands, skins, bar, (marker, list), [key, text, label]);
            }
        }
        Widget::Skills => {
            for (marker, key, text, label) in [
                (
                    SkillsHeader::Character,
                    "control-character-information",
                    "i",
                    "Character",
                ),
                (SkillsHeader::Menu, "widget-menu", "=", "Skills menu"),
            ] {
                button(commands, skins, bar, marker, [key, text, label]);
            }
        }
        _ => {}
    }
}

fn button(
    commands: &mut Commands,
    skins: &Skins,
    bar: Entity,
    marker: impl Bundle,
    [key, text, label]: [&'static str; 3],
) {
    let slot = art::styled(commands, &skins.font, key, text, "widget.title.button");
    commands
        .entity(slot)
        .try_insert((
            marker,
            Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
        ))
        .entry::<bevy::a11y::AccessibilityNode>()
        .and_modify(move |mut node| node.set_label(label));
    commands.entity(bar).add_child(slot);
}
