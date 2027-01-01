//! What stands on and beside the pictures of the inspection: silhouettes, tier and imbuements.
use super::*;
use crate::bevy_shell::game_ui::{
    art,
    parts::{self, HoverText, imbuements},
};
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui_bevy as source;

/// The side of one imbuement beside the name of the item.
const MARK: f32 = 34.;

/// The silhouette of a slot on the body, by the slot's number.
fn silhouette(slot: u8) -> Option<&'static str> {
    Some(match slot {
        1 => "slot-head",
        2 => "slot-necklace",
        3 => "slot-armor",
        4 => "slot-left-hand",
        5 => "slot-right-hand",
        6 => "slot-legs",
        7 => "slot-feet",
        8 => "slot-ring",
        9 => "slot-ammo",
        10 => "slot-backpack",
        _ => return None,
    })
}

pub(super) fn empty_slot(commands: &mut Commands, skin: &Skins, cell: Entity, slot: u8) {
    if let Some(key) = silhouette(slot) {
        let picture = art::fixed(commands, &skin.font, key, Vec2::splat(32.));
        commands.entity(cell).add_child(picture);
    }
}

/// The tier at the top right of an item's picture.
pub(super) fn tier(commands: &mut Commands, skin: &Skins, cell: Entity, item: &InspectedItem) {
    if item.tier > 0 {
        commands
            .spawn(source::text(
                format!("T{}", item.tier),
                source::font(skin.font.clone(), false),
            ))
            .try_insert((
                sheet::text_color("inspect.tier"),
                sheet::styled(
                    "inspect.tier",
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ),
                ZIndex(3),
                Pickable::IGNORE,
                ChildOf(cell),
            ));
    }
}

/// The imbuement slots of the shown item, each with its effect or as an empty one.
pub(super) fn imbued(commands: &mut Commands, skin: &Skins, header: Entity, item: &InspectedItem) {
    let slots = item
        .attributes
        .iter()
        .filter(|(label, _)| label.starts_with("Imbuement Slot "));
    for (_, effect) in slots {
        let empty = effect == "empty";
        let hover = if empty {
            caption("Empty Slot", "Puste miejsce").to_owned()
        } else {
            effect.clone()
        };
        let cell = commands
            .spawn((
                HoverText(hover),
                bevy::picking::hover::Hovered::default(),
                source::frame(skin.inset.clone(), [1.; 4]),
                sheet::styled(
                    "inspect.imbuement",
                    Node {
                        width: px(MARK),
                        height: px(MARK),
                        flex_shrink: 0.,
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                ChildOf(header),
            ))
            .id();
        // The letters stay while the player's folder has no picture.
        let letters = if empty {
            "—".to_owned()
        } else {
            let name = effect.split(" (").next().unwrap_or(effect);
            name.split(' ')
                .filter_map(|word| word.chars().next())
                .collect()
        };
        let letters = commands
            .spawn(source::text(
                letters,
                source::font(skin.font.clone(), false),
            ))
            .id();
        commands.entity(cell).add_child(letters);
        let picture = if empty {
            Some(imbuements::EMPTY)
        } else {
            imbuements::effect(effect)
        };
        if let Some(picture) = picture {
            parts::over(commands, cell, picture, letters, MARK - 2.);
        }
    }
}
