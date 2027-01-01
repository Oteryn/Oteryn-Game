//! The things a new character gets with its vocation, from the kit that the server hands out.
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    game_ui::parts::{Picture, Tile, tile},
    ui::Skins,
};
use bevy::prelude::*;
use oteryn_client_ui::tr;
use oteryn_client_ui_bevy as source;

// Vocation with its promotion, weapon, shield, mana and health potions, and whether a rune.
type Kit = ([String; 2], u32, Option<u32>, u32, u32, bool);

/// `content/starter/newhaven.json`, the file the server reads.
#[derive(serde::Deserialize)]
struct Newhaven {
    vocations: Vec<Kit>,
    equipment: Vec<(u32, u8)>,
    mana: u32,
    health: u32,
    supplies: Vec<(u32, u32)>,
    rune: u32,
    quiver: u32,
    arrows: (u32, u32, u32),
}

static NEWHAVEN: std::sync::LazyLock<Newhaven> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/starter/newhaven.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid starter kit: {error}"))
});

/// The row of pictures on the card of this vocation.
#[derive(Component)]
pub struct StartingItems(pub u8);

/// Item numbers and amounts: what is held first, then what is worn and carried.
pub fn starting_items(vocation: u8) -> Vec<(u32, u32)> {
    let name = match vocation {
        1 => "knight",
        2 => "sorcerer",
        3 => "druid",
        4 => "paladin",
        5 => "monk",
        _ => return Vec::new(),
    };
    let kit = &*NEWHAVEN;
    let Some((_, weapon, shield, mana, health, rune)) =
        kit.vocations.iter().find(|row| row.0[0] == name)
    else {
        return Vec::new();
    };
    let mut items = vec![(*weapon, 1)];
    items.extend(shield.map(|shield| (shield, 1)));
    if *shield == Some(kit.quiver) {
        let (arrow, count, stacks) = kit.arrows;
        items.push((arrow, count * stacks));
    }
    items.extend(kit.equipment.iter().map(|(item, _)| (*item, 1)));
    items.extend([(kit.mana, *mana), (kit.health, *health)]);
    items.extend(rune.then_some((kit.rune, 1)));
    items.extend(&kit.supplies);
    items
}

pub(super) fn spawn(commands: &mut Commands, skins: &Skins, card: Entity, vocation: u8) {
    let row = commands
        .spawn((
            StartingItems(vocation),
            sheet::styled(
                "tutorial.vocation.items",
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(card),
        ))
        .id();
    commands.spawn((
        source::text(
            tr!("You start with:"),
            source::font(skins.font.clone(), false),
        ),
        ChildOf(row),
    ));
    for (item, count) in starting_items(vocation) {
        tile(
            commands,
            skins,
            row,
            Tile {
                picture: Picture::item_key(&format!("oteryn:item.tibia.i{item}"), count),
                size: 24.,
                count: count.into(),
                ..default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_vocation_shows_a_picture_of_each_item_it_starts_with() {
        for vocation in 1..=5 {
            let items = starting_items(vocation);
            assert!(items.len() > NEWHAVEN.equipment.len(), "{vocation}");
            for (item, count) in items {
                let picture = Picture::item_key(&format!("oteryn:item.tibia.i{item}"), count);
                assert!(matches!(picture, Picture::Item { .. }), "{item}");
            }
        }
        assert!(starting_items(0).is_empty());
    }

    #[test]
    fn only_the_paladin_starts_with_arrows_and_only_the_mages_with_a_rune() {
        let has = |vocation, item| starting_items(vocation).iter().any(|(id, _)| *id == item);
        for vocation in 1..=5 {
            assert_eq!(has(vocation, NEWHAVEN.arrows.0), vocation == 4);
            assert_eq!(has(vocation, NEWHAVEN.rune), matches!(vocation, 2 | 3));
        }
    }
}
