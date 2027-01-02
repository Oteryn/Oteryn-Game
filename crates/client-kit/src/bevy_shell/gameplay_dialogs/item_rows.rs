//! Rows of the item or corpse that a map menu was opened on. The server resolves an item on the
//! ground for each of them; trading or stowing one needs a carried item, so neither is offered.
use super::{Choice, HostOwner, popup::Item};
use crate::play::PlayLink;
use oteryn_client_runtime::inventory::ItemHandle;
use oteryn_client_ui::{
    inspection::Request,
    quick_loot::{Action, QuickLootFilterMode},
    world_interaction::menu::{Menu, Target},
};
use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;

/// The active Loot List and whether it names `definition`; `None` while the list cannot change.
pub fn loot_listing(link: &PlayLink, definition: u32) -> Option<(QuickLootFilterMode, bool)> {
    let panel = link.quick_loot_panel();
    let mode = panel
        .active_filter_mode
        .filter(|_| panel.selected && panel.pending.is_none())?;
    let list = if mode == QuickLootFilterMode::Accept {
        &panel.accepted
    } else {
        &panel.skipped
    };
    Some((mode, list.contains(&definition)))
}

/// Adds `definition` to the active Loot List, or removes a listed one.
pub fn toggle_loot(link: &PlayLink, definition: u32, offered: (QuickLootFilterMode, bool)) -> bool {
    let (mode, listed) = offered;
    loot_listing(link, definition) == Some(offered)
        && link.quick_loot_action(if listed {
            Action::Remove { mode, definition }
        } else {
            Action::Add { mode, definition }
        })
}

/// The server's catalogue lists the weapons.
pub fn has_proficiency(link: &PlayLink, definition: u32) -> bool {
    let panel = link.weapon_proficiency_panel();
    panel.selected
        && panel.takes_equipped_weapon()
        && panel.catalogue.is_some_and(|page| {
            page.entries
                .iter()
                .any(|entry| entry.definition == definition)
        })
}

#[derive(Default)]
pub struct ItemRows {
    definition: u32,
    inspect: Option<ItemHandle>,
    cyclopedia: bool,
    proficiency: bool,
    corpse: Option<EntityRef>,
    manage: bool,
    loot: Option<(QuickLootFilterMode, bool)>,
}

impl ItemRows {
    pub(super) fn capture(owner: &HostOwner, tile: TileCoord, menu: Option<&Menu>) -> Self {
        let Some(play) = &owner.play else {
            return Self::default();
        };
        let mut rows = Self {
            corpse: play.view.corpse_on(tile).filter(|_| {
                let panel = play.link.quick_loot_panel();
                panel.selected && panel.pending.is_none()
            }),
            ..Self::default()
        };
        // A creature on the tile is what the menu looks at; the item below it is only used.
        let Some((menu, item)) = menu
            .filter(|menu| !matches!(menu.target, Target::Creature(_)))
            .zip(play.view.scene().item_target_at(tile))
        else {
            return rows;
        };
        let Some(flags) = play.view.ground_item_flags(tile).filter(|f| f.carriable) else {
            return rows;
        };
        rows.definition = item.definition();
        // A request in flight refuses the next one, so its rows wait for the answer.
        let panel = play.link.inspection_panel();
        let inspection = panel.selected && !panel.pending;
        rows.inspect = match menu.target {
            Target::Item(handle) if inspection => Some(handle),
            _ => None,
        };
        rows.cyclopedia = inspection;
        rows.proficiency = has_proficiency(&play.link, rows.definition);
        rows.manage = flags.container && play.link.quick_loot_panel().selected;
        rows.loot = loot_listing(&play.link, rows.definition);
        rows
    }

    pub fn is_empty(&self) -> bool {
        self.inspect.is_none()
            && !self.cyclopedia
            && !self.proficiency
            && self.corpse.is_none()
            && !self.manage
            && self.loot.is_none()
    }

    /// Inspect, Cyclopedia and Weapon Proficiency after Look, Loot corpse after Browse Field, and
    /// the loot list in its own last group.
    pub(super) fn apply(&self, entries: &mut Vec<(Item, Choice)>) {
        let mut details = Vec::new();
        if self.inspect.is_some() {
            details.push((Item::entry("Inspect"), Choice::InspectItem));
        }
        if self.cyclopedia {
            details.push((Item::entry("Cyclopedia"), Choice::Cyclopedia));
        }
        if self.proficiency {
            details.push((Item::entry("Weapon Proficiency"), Choice::Proficiency));
        }
        let first = matches!(
            entries.first(),
            Some((Item::Entry { label, .. }, Choice::Context(_))) if label == "Look"
        );
        let at = usize::from(first);
        entries.splice(at..at, details);
        if self.corpse.is_some() {
            let at = entries
                .iter()
                .position(|(_, choice)| matches!(choice, Choice::Browse))
                .map_or(entries.len(), |at| at + 1);
            entries.insert(at, (Item::entry("Loot corpse"), Choice::LootCorpse));
        }
        if !self.manage && self.loot.is_none() {
            return;
        }
        if !entries.is_empty() {
            entries.push((Item::Separator, Choice::Cancel));
        }
        if self.manage {
            entries.push((Item::entry("Manage Loot Containers"), Choice::ManageLoot));
        }
        if let Some((_, listed)) = self.loot {
            let caption = if listed {
                "Remove from Loot List"
            } else {
                "Add to Loot List"
            };
            entries.push((Item::entry(caption), Choice::LootList));
        }
    }

    pub fn choose(&self, owner: &HostOwner, choice: Choice) -> bool {
        if owner.input_locked() {
            return false;
        }
        let Some(play) = &owner.play else {
            return false;
        };
        if play.view.gameplay_input_blocked(&play.link) {
            return false;
        }
        let link = &play.link;
        match choice {
            Choice::InspectItem => self.inspect.is_some_and(|handle| {
                let sent = link.inspect(Request::Item(handle));
                if sent {
                    link.inspection_set_open(true);
                }
                sent
            }),
            Choice::Cyclopedia if self.cyclopedia => link.item_catalogue_show(self.definition),
            Choice::Proficiency if self.proficiency => {
                link.open_weapon_proficiency(self.definition);
                true
            }
            Choice::LootCorpse => self
                .corpse
                .is_some_and(|corpse| play.view.loot_corpse(link, corpse)),
            Choice::ManageLoot if self.manage => {
                link.discovery_open(98);
                true
            }
            Choice::LootList => self
                .loot
                .is_some_and(|offered| toggle_loot(link, self.definition, offered)),
            _ => false,
        }
    }
}
