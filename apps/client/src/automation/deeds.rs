//! What the `survey` step picks to do in the world. This module requires no renderer.
use super::survey::distance;
use oteryn_client_runtime::spell_catalog::SpellCatalogEntry;
use oteryn_client_ui::npc_shop::{NpcTradeSide, Quote};
use oteryn_session::ActorPosition;
#[cfg(bevy_shell)]
use oteryn_session::{EntityKind, EntityRef, WorldSpatialEntity};

/// How far from an NPC the character may stand to talk to it.
pub(crate) const TALK_RANGE: u32 = 3;

/// The cheapest light or healing spell the character can cast on itself with `mana`.
pub(crate) fn own_spell(entries: &[SpellCatalogEntry], mana: u32) -> Option<&SpellCatalogEntry> {
    entries
        .iter()
        .filter(|spell| {
            let words = spell.words.to_lowercase();
            let light = words.starts_with("utevo") && words.ends_with(" lux");
            let healing = words.starts_with("exura") && !words.contains(" sio");
            spell.available
                && spell.rune_item.is_none()
                && spell.needs_direction != Some(true)
                && !spell.mana_percent
                && spell.soul == 0
                && (1..=mana).contains(&spell.mana)
                && (light || healing)
        })
        .min_by_key(|spell| spell.mana)
}

/// The cheapest thing the shop sells, with the whole price of one offer.
pub(crate) fn cheapest(quotes: &[Quote]) -> Option<Quote> {
    quotes
        .iter()
        .filter(|quote| quote.side == NpcTradeSide::Buy)
        .min_by_key(|quote| quote.price)
        .copied()
}

/// The NPCs on the character's floor, the nearest first.
#[cfg(bevy_shell)]
pub(crate) fn npcs(entities: &[WorldSpatialEntity], own: ActorPosition) -> Vec<EntityRef> {
    let mut rows = entities
        .iter()
        .filter(|row| row.kind == EntityKind::Npc && row.position.floor == own.floor)
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| distance(row.position, own));
    rows.into_iter().map(|row| row.entity).collect()
}

/// Tiles from which the character can talk to an NPC at `npc`, the nearest to `own` first. An
/// NPC may stand behind a counter, so the tiles next to it are left out.
pub(crate) fn talk_tiles(npc: ActorPosition, own: ActorPosition) -> Vec<ActorPosition> {
    let range = TALK_RANGE.cast_signed();
    let mut tiles = (-range..=range)
        .flat_map(|dx| (-range..=range).map(move |dy| (dx, dy)))
        .map(|(dx, dy)| ActorPosition {
            x: npc.x.saturating_add(dx),
            y: npc.y.saturating_add(dy),
            floor: npc.floor,
        })
        .filter(|&tile| distance(tile, npc) >= 2)
        .collect::<Vec<_>>();
    tiles.sort_by_key(|&tile| distance(tile, own));
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spell(name: &str, words: &str, mana: u32) -> SpellCatalogEntry {
        SpellCatalogEntry {
            cast_index: mana,
            name: name.into(),
            words: words.into(),
            level: 1,
            mana,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: Vec::new(),
            rune_item: None,
            needs_direction: Some(false),
            target_or_direction: None,
        }
    }

    #[test]
    fn a_cheap_spell_on_oneself_is_chosen() {
        let mut locked = spell("Light", "utevo lux", 5);
        locked.available = false;
        let spells = [
            spell("Energy Strike", "exori vis", 10),
            spell("Lightest Magic Missile", "adori dis min vis", 6),
            spell("Heal Friend", "exura sio", 12),
            locked,
            spell("Light Healing", "exura", 20),
            spell("Great Light", "utevo gran lux", 60),
            spell("Bruise Bane", "exura infir ico", 10),
        ];
        assert_eq!(own_spell(&spells, 100), Some(&spells[6]));
        assert_eq!(own_spell(&spells[..6], 100), Some(&spells[4]));
        assert_eq!(own_spell(&spells, 9), None);
    }

    #[test]
    fn the_cheapest_offer_to_buy_is_chosen() {
        let quote = |side, price| Quote {
            npc: oteryn_session::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            revision: 1,
            offer_index: 0,
            item: 1,
            side,
            count: 1,
            price,
        };
        let quotes = [
            quote(NpcTradeSide::Sell, 1),
            quote(NpcTradeSide::Buy, 9),
            quote(NpcTradeSide::Buy, 4),
        ];
        assert_eq!(cheapest(&quotes), Some(quotes[2]));
        assert_eq!(cheapest(&quotes[..1]), None);
    }

    #[test]
    fn talk_tiles_are_in_range_and_start_near_the_character() {
        let at = |x, y| ActorPosition { x, y, floor: 7 };
        let tiles = talk_tiles(at(10, 10), at(0, 10));
        assert_eq!(distance(tiles[0], at(0, 10)), 7);
        assert!(
            tiles
                .iter()
                .all(|&tile| (2..=TALK_RANGE).contains(&distance(tile, at(10, 10))))
        );
    }
}
