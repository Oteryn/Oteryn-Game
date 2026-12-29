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
}

/// The values of `loot_click`; 0 leaves looting to the menu and 3 is the left click.
pub(crate) const RIGHT_CLICK_LOOT: u8 = 1;
#[cfg(any(test, bevy_shell))]
pub(crate) const SHIFT_RIGHT_CLICK_LOOT: u8 = 2;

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
            link.request_combat(crate::combat_input::CombatCommand::Modes(
                oteryn_session::FightModes {
                    chase: oteryn_session::ChaseMode::Stand,
                    ..state.modes
                },
            ));
            self.chase_cancelled = true;
        }
    }

    #[cfg(any(test, bevy_shell))]
    pub(crate) fn loot_click(
        &self,
        link: &PlayLink,
        tile: oteryn_renderer::TileCoord,
        secondary: bool,
        shortcut: Option<oteryn_input_actions::Modifier>,
    ) -> bool {
        let gesture = (
            self.preferences().gameplay.loot_click,
            secondary,
            shortcut,
        );
        if !matches!(
            gesture,
            (RIGHT_CLICK_LOOT, true, None)
                | (SHIFT_RIGHT_CLICK_LOOT, true, Some(oteryn_input_actions::Modifier::Shift))
                | (3, false, None)
        ) || gesture.0 == RIGHT_CLICK_LOOT && !self.right_click_loots()
        {
            return false;
        }
        if !self.quick_loot_available(link) {
            return false;
        }
        // A plain click on a creature, player or NPC keeps its attack or greeting; only the
        // Shift chord loots the corpse under it.
        if shortcut.is_none()
            && (self.attack_target(tile, link).is_some() || self.npc_at(tile).is_some())
        {
            return false;
        }
        // The topmost corpse, also with a creature standing on it.
        let Some(entity) = self.entities.iter().rev().find(|row| {
            row.position.x == tile.x
                && row.position.y == tile.y
                && row.position.floor == self.floor
                && row.kind == oteryn_session::EntityKind::Corpse
        }) else {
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
        link.quick_loot_action(action);
        true
    }
    #[cfg(bevy_shell)]
    pub(crate) fn secondary_click_reserved_for_loot(&self) -> bool {
        let gameplay = &self.preferences().gameplay;
        self.right_click_loots() || gameplay.secondary_click_loots_nearby
    }

    /// OTClient's `lootControlMode` belongs to Classic; elsewhere the right click is the menu.
    #[cfg(any(test, bevy_shell))]
    fn right_click_loots(&self) -> bool {
        self.preferences().gameplay.loot_click == RIGHT_CLICK_LOOT
            && self.preferences().controls.scheme == crate::play::MouseScheme::Classic
    }

    #[cfg(any(test, bevy_shell))]
    pub(crate) fn quick_loot_available(&self, link: &PlayLink) -> bool {
        if self.gameplay_input_blocked(link) || self.cursor_spell.is_some() {
            return false;
        }
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected
            && !mailbox.world_context.armed()
            && !mailbox.use_with_pending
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
