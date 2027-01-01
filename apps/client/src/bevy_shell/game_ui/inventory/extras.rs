//! The item menu entries whose functions otherwise live in their own windows. One function
//! decides which are offered, for the menu rows and again when a row is chosen.
use super::*;
use oteryn_client_ui::quick_loot::QuickLootFilterMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MenuKind {
    #[default]
    Unknown,
    Container,
    Targeted,
    Ordinary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ItemExtras {
    pub(super) backpack: bool,
    pub(super) kind: MenuKind,
    pub(super) manage: bool,
    /// The server supports trades between players.
    pub(super) trade: bool,
    /// Add to or remove from the active Loot List; `true` when the item is listed.
    pub(super) loot: Option<(QuickLootFilterMode, bool)>,
    pub(super) stow: bool,
    pub(super) stow_matching: bool,
    pub(super) stow_contents: bool,
    pub(super) cyclopedia: bool,
    pub(super) proficiency: bool,
}

impl ItemExtras {
    #[cfg(test)]
    pub(super) fn count(self) -> u8 {
        u8::from(self.loot.is_some())
            + u8::from(self.stow)
            + u8::from(self.stow_matching)
            + u8::from(self.stow_contents)
            + u8::from(self.cyclopedia)
            + u8::from(self.proficiency)
    }

    pub(super) fn of(slot: Slot, owner: &HostOwner) -> Self {
        let Some((play, item)) = owner.play.as_ref().zip(slot.current_item(owner)) else {
            return Self::default();
        };
        let definition = item.item_definition_ref.get();
        let loot_panel = play.link.quick_loot_panel();
        let loot = loot_panel
            .active_filter_mode
            .filter(|_| loot_panel.selected && loot_panel.pending.is_none())
            .map(|mode| {
                let listed = if mode == QuickLootFilterMode::Accept {
                    loot_panel.accepted.contains(&definition)
                } else {
                    loot_panel.skipped.contains(&definition)
                };
                (mode, listed)
            });
        let stash = play.link.stash_panel();
        let carried = stash.selected
            && !stash.pending
            && stash
                .carried
                .iter()
                .any(|entry| entry.handle == item.handle);
        // The stash window's own test of what is a container.
        let flagged = play.view.scene().container_flag(item.appearance_id);
        let panel = play.link.container_panel();
        let container = stash.backpack == Some(item.handle)
            || flagged == Some(true)
            || panel.views.as_ref().is_some_and(|set| {
                set.views
                    .iter()
                    .any(|view| view.browse.is_none() && view.container_handle == item.handle)
            });
        let stackable =
            !container && play.view.scene().stackable_flag(item.appearance_id) != Some(false);
        let inspection = play.link.inspection_panel();
        let proficiency = play.link.weapon_proficiency_panel();
        let backpack = slot.destination == Some(ItemMoveDestination::MainBackpack)
            && play
                .link
                .inventory_panel()
                .inventory
                .and_then(|inv| inv.main_backpack)
                .is_some_and(|pack| pack.handle == item.handle);
        use oteryn_client_ui::world_interaction::menu::Action;
        let kind = if container || backpack {
            MenuKind::Container
        } else {
            match play.view.scene().smart_item_action(item.appearance_id) {
                Some(Action::Open) => MenuKind::Container,
                Some(Action::UseWith) => MenuKind::Targeted,
                Some(_) => MenuKind::Ordinary,
                None if flagged.is_some() => MenuKind::Ordinary,
                None => MenuKind::Unknown,
            }
        };
        Self {
            kind,
            backpack,
            manage: backpack && loot_panel.selected,
            trade: play.link.player_trade_panel().selected,
            loot,
            stow: stackable
                && (carried
                    || (stash.selected
                        && !stash.pending
                        && ground_source(
                            slot.location,
                            &panel,
                            play.view.selected_ground_container(),
                        ))),
            stow_matching: carried && stackable && stash.actions_selected,
            // Only the preview path asks for confirmation before it stows.
            stow_contents: carried
                && container
                && stash.container_selected
                && stash.container_stow == oteryn_client_ui::stash::ContainerStow::Idle,
            cyclopedia: inspection.selected && !inspection.pending,
            // The server's catalogue lists the weapons.
            proficiency: proficiency.selected
                && proficiency.catalogue.is_some_and(|page| {
                    page.entries
                        .iter()
                        .any(|entry| entry.definition == definition)
                }),
        }
    }
}

// Missing carried state alone never proves ground placement. Trace only live
// parent entries and cap traversal at the view count, even for cyclic snapshots.
fn ground_source(
    location: Location,
    panel: &oteryn_client_ui::container_tree::ContainerPanel,
    selected: Option<oteryn_session::ItemHandle>,
) -> bool {
    let Location::Container { view, handle } = location else {
        return false;
    };
    let Some(set) = &panel.views else {
        return false;
    };
    let mut current = set
        .views
        .iter()
        .find(|row| row.view_id == view && row.container_handle == handle);
    for _ in 0..set.views.len() {
        let Some(row) = current else {
            return false;
        };
        if panel.page_needs_refresh(row.view_id) {
            return false;
        }
        if row.browse.is_some() || selected == Some(row.container_handle) {
            return true;
        }
        current = set.views.iter().find(|parent| {
            (parent.browse.is_some() || row.parent_handle == Some(parent.container_handle))
                && !panel.page_needs_refresh(parent.view_id)
                && panel
                    .visible_rows(parent)
                    .iter()
                    .any(|entry| entry.handle == row.container_handle)
        });
    }
    false
}
