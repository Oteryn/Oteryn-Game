//! Local gameplay choices consume the same capability-gated callers as the game controls.
use crate::play::{PlayLink, PlayView};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GameplayPreferences {
    pub allow_inspection: bool,
    pub loot_click: u8,
    pub sort_recursive: bool,
    pub warn_recursive_sort: bool,
    pub inspect_context_menu: bool,
    pub cancel_chase_on_walk: bool,
    pub secondary_click_loots_nearby: bool,
    /// Off, the client confirms the server's quote for a whole-container stow it asked for.
    pub confirm_stow_container: bool,
    /// Off, the client confirms the server's quote for the managed move it asked for.
    pub confirm_managed_move: bool,
    /// A container opens with all its rows, not only with the filled ones.
    pub open_containers_maximised: bool,
}

/// The values of `loot_click`; 0 leaves looting to the menu and 3 is the left click.
pub const RIGHT_CLICK_LOOT: u8 = 1;
#[cfg(any(test, feature = "test-support", bevy_shell))]
pub const SHIFT_RIGHT_CLICK_LOOT: u8 = 2;
#[cfg(any(test, feature = "test-support", bevy_shell))]
const LEFT_CLICK_LOOT: u8 = 3;

impl Default for GameplayPreferences {
    fn default() -> Self {
        Self {
            allow_inspection: false,
            // OTClient `lootControlMode`: looting with the right click of Classic.
            loot_click: RIGHT_CLICK_LOOT,
            sort_recursive: false,
            warn_recursive_sort: true,
            inspect_context_menu: true,
            // OTClient `data_options.lua` `autoChaseOverride`.
            cancel_chase_on_walk: true,
            secondary_click_loots_nearby: false,
            confirm_stow_container: true,
            confirm_managed_move: true,
            open_containers_maximised: false,
        }
    }
}

impl PlayView {
    /// Asks once per walk: a walk that waits is tried again every tick.
    pub(in crate::play) fn cancel_chase_for_walk(&mut self, link: &PlayLink) {
        if self.chase_cancelled
            || !self.preferences().gameplay.cancel_chase_on_walk
            || crate::play::mailbox::lock(&link.mailbox).world_input_blocked()
        {
            return;
        }
        if let Some(state) = link.battle_panel().combat
            && state.target.is_some()
            && state.modes.chase == oteryn_session::ChaseMode::Chase
        {
            // The command names every mode: those the player just chose must not go back.
            let modes = link.pending_pvp_modes().unwrap_or(state.modes);
            link.request_combat(crate::combat_input::CombatCommand::Modes(
                oteryn_session::FightModes {
                    chase: oteryn_session::ChaseMode::Stand,
                    ..modes
                },
            ));
            self.chase_cancelled = true;
        }
    }

    /// The looting click on something that is no corpse: a container opens, and what can be
    /// carried goes to the backpack unless a creature stands on it.
    #[cfg(bevy_shell)]
    fn loot_item(&self, link: &PlayLink, tile: oteryn_renderer::TileCoord, open: bool) -> bool {
        if self.container_at(tile) {
            return open && self.open_click(tile, link);
        }
        let creature = self
            .scene
            .target_at(tile)
            .is_some_and(|target| target.kind == crate::input::TargetKind::Entity);
        !creature && self.pick_up(tile, link)
    }

    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub fn loot_click(
        &mut self,
        link: &PlayLink,
        tile: oteryn_renderer::TileCoord,
        secondary: bool,
        shortcut: Option<oteryn_input_actions::Modifier>,
        scheme: crate::play::MouseScheme,
    ) -> bool {
        #[cfg(bevy_shell)]
        let classic = scheme == crate::play::MouseScheme::Classic;
        #[cfg(bevy_shell)]
        let mode = self.loot_mode(scheme);
        // There Shift+right opens what a plain right click loots.
        #[cfg(bevy_shell)]
        if classic
            && mode == RIGHT_CLICK_LOOT
            && secondary
            && shortcut == Some(oteryn_input_actions::Modifier::Shift)
        {
            return !self.gameplay_input_blocked(link) && self.item_click(tile, link, scheme);
        }
        if !self.click_may_loot(link, tile, secondary, shortcut, scheme) {
            return false;
        }
        let Some(corpse) = self.corpse_on(tile) else {
            // Classic controls also pick up a thing with the click that loots; the smart left
            // click does so when nothing else can be done with it.
            #[cfg(bevy_shell)]
            if classic && matches!(mode, SHIFT_RIGHT_CLICK_LOOT | LEFT_CLICK_LOOT) {
                return self.loot_item(link, tile, mode == LEFT_CLICK_LOOT);
            }
            return false;
        };
        self.loot_corpse(link, corpse);
        true
    }

    /// How the player loots with a click. OTClient's `lootControlMode` belongs to Classic;
    /// elsewhere the right click is the menu.
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    fn loot_mode(&self, scheme: crate::play::MouseScheme) -> u8 {
        match self.preferences().gameplay.loot_click {
            RIGHT_CLICK_LOOT if scheme != crate::play::MouseScheme::Classic => 0,
            mode => mode,
        }
    }

    /// Whether this click loots the corpse on `tile`, if there is one.
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    fn click_may_loot(
        &self,
        link: &PlayLink,
        tile: oteryn_renderer::TileCoord,
        secondary: bool,
        shortcut: Option<oteryn_input_actions::Modifier>,
        scheme: crate::play::MouseScheme,
    ) -> bool {
        use crate::play::MouseScheme;
        use oteryn_input_actions::Modifier;
        let looting = matches!(
            (self.loot_mode(scheme), secondary, shortcut),
            (RIGHT_CLICK_LOOT, true, None)
                | (SHIFT_RIGHT_CLICK_LOOT, true, Some(Modifier::Shift))
                | (LEFT_CLICK_LOOT, false, None)
        ) || (scheme, secondary, shortcut) == (MouseScheme::LeftSmart, false, None);
        // A plain click on a creature, player or NPC keeps its attack or greeting; only the
        // Shift chord loots the corpse under it.
        looting
            && self.quick_loot_available(link)
            && (shortcut.is_some()
                || self.attack_target(tile, link).is_none() && self.npc_at(tile).is_none())
    }

    /// The topmost corpse, also with a creature standing on it.
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub fn corpse_on(&self, tile: oteryn_renderer::TileCoord) -> Option<oteryn_session::EntityRef> {
        self.entities
            .iter()
            .rev()
            .find(|row| {
                row.position.x == tile.x
                    && row.position.y == tile.y
                    && row.position.floor == self.floor
                    && row.kind == oteryn_session::EntityKind::Corpse
            })
            .map(|row| row.entity)
    }

    /// Asks the server to quick loot a corpse in view; a refusal is the server's.
    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub fn loot_corpse(&self, link: &PlayLink, corpse: oteryn_session::EntityRef) -> bool {
        let Some(entity) = self.entities.iter().find(|row| row.entity == corpse) else {
            return false;
        };
        use oteryn_client_ui::quick_loot::Action;
        use oteryn_session::EntityDetail;
        let handles_selected = crate::play::mailbox::lock(&link.mailbox)
            .discovery
            .loot
            .handles_selected;
        let action = match (&entity.detail, handles_selected) {
            (
                EntityDetail::Object {
                    item_handle: Some(handle),
                    ..
                }
                | EntityDetail::ObjectWithAppearance {
                    item_handle: Some(handle),
                    ..
                },
                true,
            ) => Action::Item(*handle),
            _ => Action::Corpse(entity.entity.identity),
        };
        link.quick_loot_action(action)
    }
    /// The corpse that this click loots.
    #[cfg(bevy_shell)]
    pub(in crate::play) fn loot_target(
        &self,
        link: &PlayLink,
        tile: oteryn_renderer::TileCoord,
        secondary: bool,
        shortcut: Option<oteryn_input_actions::Modifier>,
        scheme: crate::play::MouseScheme,
    ) -> Option<oteryn_session::EntityRef> {
        self.click_may_loot(link, tile, secondary, shortcut, scheme)
            .then(|| self.corpse_on(tile))
            .flatten()
    }
    #[cfg(bevy_shell)]
    pub fn secondary_click_reserved_for_loot(&self) -> bool {
        let gameplay = &self.preferences().gameplay;
        self.right_click_loots() || gameplay.secondary_click_loots_nearby
    }

    #[cfg(bevy_shell)]
    fn right_click_loots(&self) -> bool {
        self.loot_mode(self.preferences().controls.scheme) == RIGHT_CLICK_LOOT
    }

    #[cfg(any(test, feature = "test-support", bevy_shell))]
    pub fn quick_loot_available(&self, link: &PlayLink) -> bool {
        if self.gameplay_input_blocked(link) || self.cursor_spell.is_some() {
            return false;
        }
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected
            && !mailbox.world_context.armed()
            && !mailbox.hireling_picking
    }

    /// A configured secondary click is consumed even when the server refuses looting.
    pub fn gameplay_secondary_click(&self, link: &PlayLink) -> bool {
        if !self.preferences().gameplay.secondary_click_loots_nearby {
            return false;
        }
        link.quick_loot_action(oteryn_client_ui::quick_loot::Action::LootAll);
        true
    }
}
