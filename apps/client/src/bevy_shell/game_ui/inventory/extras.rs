//! The item menu entries whose functions otherwise live in their own windows. One function
//! decides which are offered, for the menu rows and again when a row is chosen.
use super::*;
use oteryn_client_ui::quick_loot::QuickLootFilterMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum MenuKind {
    /// Without the item's appearance the client cannot tell a closed container from another item.
    #[default]
    Unknown,
    Container,
    Targeted,
    /// A coin: its appearance asks for a target, and the server changes it on a plain use.
    Coin,
    Ordinary,
}

/// Gold, platinum and crystal coins.
pub(super) fn coin(appearance: u16) -> bool {
    matches!(appearance, 3031 | 3035 | 3043)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ItemExtras {
    /// The control scheme decides the click hints.
    pub(super) scheme: crate::play::MouseScheme,
    pub(super) kind: MenuKind,
    pub(super) rotate: bool,
    pub(super) quick_loot: bool,
    /// The container around the one the item is in.
    pub(super) parent: Option<oteryn_session::ItemHandle>,
    /// The writing window (115), for an item that carries a text.
    pub(super) write: bool,
    /// The timed item window (39), for an item that wears out or expires.
    pub(super) timed: bool,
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
    pub(super) fn of(slot: Slot, owner: &HostOwner) -> Self {
        let Some((play, item)) = owner.play.as_ref().zip(slot.current_item(owner)) else {
            return Self::default();
        };
        let definition = item.item_definition_ref.get();
        use crate::bevy_shell::gameplay_dialogs::item_rows;
        let loot = item_rows::loot_listing(&play.link, definition);
        let stash = play.link.stash_panel();
        let carried = stash.selected
            && !stash.pending
            && stash
                .carried
                .iter()
                .any(|entry| entry.handle == item.handle);
        // The stash window's own test of what is a container.
        let flagged = play.view.scene().container_flag(item.appearance_id);
        let container = stash.backpack == Some(item.handle)
            || flagged == Some(true)
            || play.link.container_panel().views.is_some_and(|set| {
                set.views
                    .iter()
                    .any(|view| view.browse.is_none() && view.container_handle == item.handle)
            });
        let stackable =
            !container && play.view.scene().stackable_flag(item.appearance_id) != Some(false);
        let inspection = play.link.inspection_panel();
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
                Some(Action::UseWith) if coin(item.appearance_id) => MenuKind::Coin,
                Some(Action::UseWith) => MenuKind::Targeted,
                Some(_) => MenuKind::Ordinary,
                None if flagged.is_some() => MenuKind::Ordinary,
                None => MenuKind::Unknown,
            }
        };
        // An item without a known appearance keeps the entry of each window.
        let flags = play.view.scene().item_flags(item.appearance_id);
        Self {
            scheme: owner.settings.preferences.controls.scheme,
            kind,
            rotate: super::actions::can_rotate(slot, owner),
            quick_loot: slot.offers_quick_loot(play),
            parent: slot.parent_container(&play.link.container_panel()),
            write: play.link.mail_panel().selected && flags.is_none_or(|flags| flags.inscribed),
            timed: play.link.timed_item_panel().selected && flags.is_none_or(|flags| flags.timed),
            manage: kind == MenuKind::Container && play.link.quick_loot_panel().selected,
            trade: play.link.player_trade_panel().selected,
            loot,
            stow: carried && stackable,
            stow_matching: carried && stackable && stash.actions_selected,
            // Only the preview path asks for confirmation before it stows.
            stow_contents: carried
                && container
                && stash.container_selected
                && stash.container_stow == oteryn_client_ui::stash::ContainerStow::Idle,
            cyclopedia: inspection.selected && !inspection.pending,
            proficiency: item_rows::has_proficiency(&play.link, definition),
        }
    }
}
