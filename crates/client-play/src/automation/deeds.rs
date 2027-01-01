//! What the `survey` step picks to do in the world. This module requires no renderer.
use super::survey::{Verdict, distance};
use oteryn_client_runtime::spell_catalog::SpellCatalogEntry;
use oteryn_client_ui::npc_shop::{NpcTradeSide, Quote};
use oteryn_session::{ActorPosition, ItemEntry};
#[cfg(bevy_shell)]
use oteryn_session::{EntityKind, EntityRef, WorldSpatialEntity};

/// How far from an NPC the character may stand to talk to it.
pub const TALK_RANGE: u32 = oteryn_client_ui::npc_dialogue::npc_service::TALK_RANGE_TILES;

/// The cheapest light or healing spell the character can cast on itself with `mana`.
pub fn own_spell(entries: &[SpellCatalogEntry], mana: u32) -> Option<&SpellCatalogEntry> {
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
pub fn cheapest(quotes: &[Quote]) -> Option<Quote> {
    quotes
        .iter()
        .filter(|quote| quote.side == NpcTradeSide::Buy)
        .min_by_key(|quote| quote.price)
        .copied()
}

/// What the character uses from its own things. Each use is judged by what the server changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Using {
    Potion,
    Food,
    Torch,
}

impl Using {
    pub const ALL: [Self; 3] = [Self::Potion, Self::Food, Self::Torch];
    const LIT_TORCH: u16 = 2921;

    pub const fn check(self) -> &'static str {
        match self {
            Self::Potion => "potion_drunk",
            Self::Food => "food_eaten",
            Self::Torch => "torch_switched",
        }
    }

    /// The common items of the kind, by their Tibia numbers.
    const fn items(self) -> &'static [u16] {
        match self {
            Self::Potion => &[236, 237, 238, 239, 266, 268, 7642, 7643, 7876],
            Self::Food => &[
                3577, 3578, 3579, 3580, 3582, 3583, 3584, 3585, 3586, 3587, 3600, 3601, 3602, 3606,
                3607, 3723, 3724, 3725,
            ],
            Self::Torch => &[2920, Self::LIT_TORCH],
        }
    }

    /// The kind that the item with this Tibia number belongs to.
    pub fn of(number: u16) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|using| using.items().contains(&number))
    }

    /// The first carried item of the kind; `carried` has the Tibia number of every item.
    pub fn pick(self, carried: &[(u16, ItemEntry)]) -> Option<ItemEntry> {
        carried
            .iter()
            .find(|(number, _)| self.items().contains(number))
            .map(|(_, item)| *item)
    }

    /// The pieces left, or the lit torches.
    pub fn amount(self, carried: &[(u16, ItemEntry)]) -> u32 {
        carried
            .iter()
            .filter(|(number, _)| match self {
                Self::Torch => *number == Self::LIT_TORCH,
                _ => self.items().contains(number),
            })
            .map(|(_, item)| item.count.get())
            .sum()
    }

    pub const fn worked(self, before: u32, after: u32) -> bool {
        match self {
            Self::Torch => after != before,
            Self::Potion | Self::Food => after < before,
        }
    }
}

/// Judges a deed whose effect did not show in time by what the client then says. The server's
/// refusal with a reason tells that the client works and only this character may not do it.
pub fn judged(said: &str) -> Verdict {
    // The client's own words, and those of a success whose effect never came.
    const NO_REFUSAL: [&str; 15] = [
        "",
        "no answer",
        "Waiting for server",
        "Session unavailable",
        "Session ended",
        "Item movement unavailable for this session",
        "Moving item…",
        "Drag items between inventory, equipment, containers and map",
        "Item moved",
        "Trade pending",
        "Completed",
        "Spell cast",
        "Attacking",
        "Attack stopped",
        "Combat modes updated",
    ];
    let said = said.trim();
    let silent = NO_REFUSAL
        .iter()
        .any(|text| said == *text || said == oteryn_client_ui::localization::tr(text))
        || said.ends_with(": completed")
        || said.ends_with(": unknown result");
    if silent {
        Verdict::Broken
    } else {
        Verdict::NotTested
    }
}

/// The NPCs on the character's floor, the nearest first.
#[cfg(bevy_shell)]
pub fn npcs(entities: &[WorldSpatialEntity], own: ActorPosition) -> Vec<EntityRef> {
    let mut rows = entities
        .iter()
        .filter(|row| row.kind == EntityKind::Npc && row.position.floor == own.floor)
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| distance(row.position, own));
    rows.into_iter().map(|row| row.entity).collect()
}

/// Tiles from which the character can talk to an NPC at `npc`, the nearest to `own` first. An
/// NPC may stand behind a counter, so the tiles next to it are left out.
pub fn talk_tiles(npc: ActorPosition, own: ActorPosition) -> Vec<ActorPosition> {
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

#[cfg(any(test, feature = "test-support"))]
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
    fn a_use_is_judged_by_what_it_left_behind() -> Result<(), Box<dyn std::error::Error>> {
        let carried = |number: u16, count: u32| -> Result<_, std::num::TryFromIntError> {
            let item = ItemEntry {
                appearance_id: number,
                handle: u64::from(number).try_into()?,
                item_definition_ref: u32::from(number).try_into()?,
                count: count.try_into()?,
                sub_type: 0,
            };
            Ok((number, item))
        };
        let before = [carried(3031, 9)?, carried(266, 3)?, carried(2920, 1)?];
        let after = [carried(3031, 9)?, carried(266, 2)?, carried(2921, 1)?];
        assert_eq!(Using::Potion.pick(&before), Some(before[1].1));
        assert_eq!(Using::Torch.pick(&before), Some(before[2].1));
        assert_eq!(Using::Food.pick(&before), None);
        assert_eq!(Using::of(266), Some(Using::Potion));
        assert_eq!(Using::of(3031), None);
        for using in [Using::Potion, Using::Torch] {
            let left = (using.amount(&before), using.amount(&after));
            assert!(using.worked(left.0, left.1), "{using:?} {left:?}");
            assert!(!using.worked(left.0, left.0), "{using:?} did nothing");
        }
        Ok(())
    }

    #[test]
    fn a_refusal_with_a_reason_is_not_a_broken_deed() {
        for said in [
            "Use: already full",
            "Use: requirements not met",
            "Not enough mana",
            "There is not enough room",
            "Insufficient funds",
        ] {
            assert_eq!(judged(said), Verdict::NotTested, "{said}");
        }
        for said in [
            "",
            "no answer",
            "Waiting for server",
            "Use: completed",
            "Trade pending",
        ] {
            assert_eq!(judged(said), Verdict::Broken, "{said}");
        }
    }

    #[test]
    fn talk_tiles_are_in_range_and_start_near_the_character() {
        let at = |x, y| ActorPosition { x, y, floor: 7 };
        let tiles = talk_tiles(at(10, 10), at(0, 10));
        assert_eq!(distance(tiles[0], at(0, 10)), 6);
        assert!(
            tiles
                .iter()
                .all(|&tile| (2..=TALK_RANGE).contains(&distance(tile, at(10, 10))))
        );
    }
}
