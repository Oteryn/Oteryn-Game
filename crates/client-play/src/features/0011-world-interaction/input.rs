use crate::play::PlayView;
use oteryn_renderer::{BatchError, TileCoord};

impl PlayView {
    /// A plain click on `tile` walks there, whatever lies or stands on it, as in OTClient.
    pub fn click(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        if self.death.dead || crate::play::feature_0450_server_modal::view::active() {
            return Ok(());
        }
        if self.cast_at_cursor(tile) {
            return Ok(());
        }
        // The keys that follow or address an actor use the one clicked last.
        self.scene.select_actor(tile)?;
        self.walk_to(tile);
        Ok(())
    }
}

use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_runtime::world_interaction::{Action, Command};
/// How near an NPC the server lets the player talk to it.
#[cfg(bevy_shell)]
use oteryn_client_ui::npc_dialogue::npc_service::TALK_RANGE_TILES as TALK_RANGE;
use oteryn_client_ui::world_interaction::menu::Menu;

/// The map data does not tell which object is a bed. As in the reference, a bed is used with "Use",
/// which sends the same command, so no tile gets an entry of its own for it.
const NO_BED: bool = false;

impl PlayView {
    #[cfg(bevy_shell)]
    pub fn creature_context(
        &self,
        target: oteryn_session::EntityRef,
        link: &PlayLink,
    ) -> Option<Menu> {
        self.context_creature_position(target)?;
        let mailbox = lock(&link.mailbox);
        let menu = Menu::new(
            oteryn_client_runtime::world_interaction::Target::Creature(target),
            mailbox.world_context.look,
            false,
        );
        (!menu.entries.is_empty()).then_some(menu)
    }
    pub(in crate::play) fn context_creature_position(
        &self,
        target: oteryn_session::EntityRef,
    ) -> Option<oteryn_session::ActorPosition> {
        self.entities.iter().find_map(|row| {
            (row.entity == target
                && row.position.floor == self.floor
                && matches!(
                    row.detail,
                    oteryn_session::EntityDetail::Actor { .. }
                        | oteryn_session::EntityDetail::ActorWithIcons { .. }
                ))
            .then_some(row.position)
        })
    }

    /// The kind and name of a creature in view, for the menu opened on it.
    #[cfg(bevy_shell)]
    pub fn context_creature(
        &self,
        target: oteryn_session::EntityRef,
    ) -> Option<(oteryn_session::EntityKind, Option<String>)> {
        self.context_creature_position(target)?;
        let row = self.entities.iter().find(|row| row.entity == target)?;
        let name = row
            .display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        Some((row.kind, name))
    }

    /// The appearance facts of the item that a use on `tile` acts on.
    #[cfg(bevy_shell)]
    pub fn ground_item_flags(&self, tile: TileCoord) -> Option<crate::scene::ItemFlags> {
        let item = self.scene.item_target_at(tile)?;
        self.scene.item_flags(self.ground_appearance(item))
    }

    /// As the reference's `createThingMenu`, leaves one of Open, Use with and Use for the item on
    /// `tile`. An item without appearance data keeps every entry the session admits.
    #[cfg(bevy_shell)]
    pub fn one_use_entry(&self, tile: TileCoord, menu: &mut Menu) {
        let Some(item) = self.scene.item_target_at(tile) else {
            return;
        };
        let appearance = self.ground_appearance(item);
        let wanted = match self.scene.smart_item_action(appearance) {
            Some(action @ (Action::Open | Action::UseWith)) => action,
            None if self.scene.item_flags(appearance).is_none() => return,
            _ => Action::Use,
        };
        let keep = |entries: &mut Vec<(&'static str, Action)>| {
            // A base map object has no handle to aim with; the server resolves its plain use.
            let wanted = if entries.iter().any(|(_, action)| *action == wanted) {
                wanted
            } else {
                Action::Use
            };
            entries.retain(|(_, action)| {
                *action == wanted
                    || !matches!(
                        action,
                        Action::Open | Action::Use | Action::UseWith | Action::UseRune
                    )
            });
        };
        keep(&mut menu.entries);
        if let Some(item) = &mut menu.item {
            keep(&mut item.entries);
        }
    }

    fn ground_appearance(&self, item: crate::play::GroundItem) -> u16 {
        match item {
            crate::play::GroundItem::Map { item, .. } => item.appearance_id,
            crate::play::GroundItem::Entity { reference, .. } => self
                .entities
                .iter()
                .find(|entity| entity.entity == reference)
                .and_then(|entity| {
                    if let oteryn_session::EntityDetail::ObjectWithAppearance {
                        appearance_id,
                        ..
                    } = entity.detail
                    {
                        Some(appearance_id.get())
                    } else {
                        None
                    }
                })
                .unwrap_or_default(),
        }
    }
    /// The menu of a click on `tile`. As in the reference's `createThingMenu`, a creature gets Look
    /// and the item below it keeps its own entries.
    pub fn world_context(&self, tile: TileCoord, link: &PlayLink) -> Option<Menu> {
        use oteryn_client_runtime::world_interaction::Target;
        let top = self.world_context_for(tile, link, false);
        let item = matches!(
            self.world_context_target_for(tile, false),
            Some(Target::Creature(_))
        )
        .then(|| self.world_context_for(tile, link, true))
        .flatten()
        .filter(|menu| !matches!(menu.target, Target::Creature(_)));
        match (top, item) {
            (Some(top), Some(item)) => Some(top.with_item_below(item)),
            (Some(top), None) => match self.sight_menu(tile, link) {
                // The own character stands on the item.
                Some(own)
                    if matches!(own.target, Target::Creature(_))
                        && !matches!(top.target, Target::Creature(_)) =>
                {
                    Some(own.with_item_below(top))
                }
                _ => Some(top),
            },
            (None, item) => item.or_else(|| self.sight_menu(tile, link)),
        }
    }
    /// The menu with nothing but Look for the own character, a wall or the ground on `tile`.
    fn sight_menu(&self, tile: TileCoord, link: &PlayLink) -> Option<Menu> {
        let (target, item) = self.sight_at(tile)?;
        let mut menu = Menu::new(target, lock(&link.mailbox).world_context.look, NO_BED);
        menu.entries.retain(|(_, action)| *action == Action::Look);
        menu.tile = Some(tile);
        menu.binding = item.and_then(binding);
        (!menu.entries.is_empty()).then_some(menu)
    }
    /// The menu of the topmost creature on `tile`, or of the item there with `prefer_item`.
    pub fn world_context_for(
        &self,
        tile: TileCoord,
        link: &PlayLink,
        prefer_item: bool,
    ) -> Option<Menu> {
        let target = self.world_context_target_for(tile, prefer_item)?;
        let mailbox = lock(&link.mailbox);
        let mut menu = Menu::new(target, mailbox.world_context.look, NO_BED)
            .with_targeting(mailbox.world_context.use_with);
        menu.tile = Some(tile);
        let selected = if prefer_item {
            self.scene.item_target_at(tile)
        } else {
            self.scene.target_at(tile).and_then(|target| target.item)
        };
        if selected.is_some_and(|item| self.ground_appearance(item) == 7535) {
            menu.entries.retain(|(_, action)| *action != Action::Open);
        }
        menu.binding = selected.and_then(binding);
        (!menu.entries.is_empty()).then_some(menu)
    }
    pub fn world_context_choose(&self, link: &PlayLink, menu: &Menu, action: Action) -> bool {
        // The item below a creature is checked and commanded with its own target and binding.
        if let Some(item) = &menu.item
            && item.entries.iter().any(|(_, entry)| *entry == action)
        {
            return self.world_context_choose(link, item, action);
        }
        // Only Look means the creature on a tile that also has an item, or the ground itself.
        let now_on = |tile| {
            if action == Action::Look {
                self.world_context(tile, link)
            } else {
                self.world_context_for(tile, link, true)
            }
        };
        let current = menu.tile.map(now_on);
        if !menu.entries.iter().any(|(_, entry)| *entry == action)
            || current.as_ref().is_some_and(|current| {
                current.as_ref().map(|current| &current.target) != Some(&menu.target)
            })
        {
            lock(&link.mailbox)
                .world_context
                .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
            return false;
        }
        if let Some(Some(current)) = current
            && current.binding != menu.binding
        {
            lock(&link.mailbox)
                .world_context
                .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
            return false;
        }
        let mut mailbox = lock(&link.mailbox);
        if mailbox.logout_pending() || mailbox.scope_pending {
            return false;
        }
        let mut position = menu.tile.map(|tile| oteryn_session::ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: self.floor,
        });
        if menu.tile.is_none() {
            use oteryn_client_runtime::world_interaction::Target;
            let valid = match menu.target {
                Target::Item(handle) => {
                    mailbox
                        .inventory
                        .inventory
                        .as_ref()
                        .is_some_and(|inventory| {
                            inventory
                                .main_backpack
                                .iter()
                                .chain(&inventory.entries)
                                .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
                                .any(|item| item.handle == handle)
                        })
                        || mailbox.containers.corpse().is_some_and(|corpse| {
                            corpse.entries.iter().any(|item| item.handle == handle)
                        })
                        || mailbox.containers.views.as_ref().is_some_and(|containers| {
                            containers.views.iter().any(|view| {
                                view.container_handle == handle
                                    || view.entries.iter().any(|item| item.handle == handle)
                            })
                        })
                }
                Target::Creature(entity) => {
                    position = self.context_creature_position(entity);
                    position.is_some()
                }
                _ => false,
            };
            if !valid {
                mailbox
                    .world_context
                    .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
                return false;
            }
        }
        let current = Menu::new(menu.target.clone(), mailbox.world_context.look, NO_BED)
            .with_targeting(mailbox.world_context.use_with);
        if !current.entries.iter().any(|(_, entry)| *entry == action) {
            return false;
        }
        // Command 85 is the only imbuement route the server serves: a shrine USE opens the
        // panel and queries the selected item. The server answers a Query before its shrine
        // reach check, so only an adjacent shrine (one tile, as `shrine_in_reach`) opens it;
        // a farther one stays an ordinary world USE.
        if matches!(action, Action::Use | Action::Open)
            && matches!(
                menu.target,
                oteryn_client_runtime::world_interaction::Target::Object(_)
            )
            && let Some(tile) = menu.tile
            && self
                .own()
                .x
                .abs_diff(tile.x)
                .max(self.own().y.abs_diff(tile.y))
                <= 1
            && let Some(crate::play::GroundItem::Map { item, .. }) = self.scene.item_target_at(tile)
            && crate::play::feature_0068_imbue::input::is_imbuing_shrine(item.appearance_id)
            && mailbox.imbue.selected
            && !mailbox.imbue_shutdown
            && !mailbox.world_input_blocked()
        {
            crate::play::feature_0068_imbue::input::enqueue(
                &mut mailbox,
                &link.commands,
                oteryn_client_ui::imbue::Intent::Refresh,
            );
            mailbox.imbue.open = true;
            mailbox.world_context.feedback = None;
            mailbox.world_context.feedback_at = None;
            return true;
        }
        // A reward shrine opens the Reward Wall, which asks the server for it by itself.
        if matches!(action, Action::Use | Action::Open)
            && matches!(
                menu.target,
                oteryn_client_runtime::world_interaction::Target::Object(_)
            )
            && let Some(tile) = menu.tile
            && self
                .own()
                .x
                .abs_diff(tile.x)
                .max(self.own().y.abs_diff(tile.y))
                <= 1
            && let Some(crate::play::GroundItem::Map { item, .. }) = self.scene.item_target_at(tile)
            && crate::play::feature_0182_daily_reward::input::is_reward_shrine(item.appearance_id)
            && mailbox.daily_reward.selected
            && !mailbox.world_input_blocked()
        {
            crate::play::feature_0182_daily_reward::input::enqueue(
                &mut mailbox,
                &link.commands,
                oteryn_client_ui::daily_reward::Intent::Refresh,
            );
            mailbox.daily_reward.open = true;
            mailbox.world_context.feedback = None;
            mailbox.world_context.feedback_at = None;
            return true;
        }
        // The obelisk of the Soulpit opens the Soulseals. A core is still used with it.
        if matches!(action, Action::Use | Action::Open)
            && matches!(
                menu.target,
                oteryn_client_runtime::world_interaction::Target::Object(_)
            )
            && let Some(tile) = menu.tile
            && self
                .own()
                .x
                .abs_diff(tile.x)
                .max(self.own().y.abs_diff(tile.y))
                <= 1
            && let Some(crate::play::GroundItem::Map { item, .. }) = self.scene.item_target_at(tile)
            && item.appearance_id == crate::play::feature_0072_task_board::view::OBELISK
            && mailbox.task_board.selected
            && !mailbox.world_input_blocked()
        {
            mailbox.world_context.feedback = None;
            mailbox.world_context.feedback_at = None;
            drop(mailbox);
            link.open_soulseals();
            return true;
        }
        if matches!(action, Action::UseWith | Action::UseRune) {
            let oteryn_client_runtime::world_interaction::Target::Item(source) = menu.target else {
                return false;
            };
            mailbox.world_context.begin_targeting(source);
            // A rune keeps its targets when it was chosen with the common "Use with".
            let rune = action == Action::UseRune || rune_source(&mailbox, source);
            mailbox.world_context.rune_targeting = rune;
            return true;
        }
        send_world_context(
            &mut mailbox,
            link,
            Command {
                target: menu.target.clone(),
                action,
                selection: position.map(|position| {
                    oteryn_client_runtime::world_interaction::Selection {
                        position,
                        binding: menu.binding,
                    }
                }),
            },
        )
    }
}

/// Whether the item the player aims with is a rune.
fn rune_source(
    mailbox: &crate::play::mailbox::Mailbox,
    source: oteryn_session::ItemHandle,
) -> bool {
    let inventory = mailbox.inventory.inventory.iter().flat_map(|inventory| {
        inventory
            .main_backpack
            .iter()
            .chain(&inventory.entries)
            .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
    });
    let views = mailbox
        .containers
        .views
        .iter()
        .flat_map(|containers| &containers.views)
        .flat_map(|view| &view.entries);
    let corpse = mailbox
        .containers
        .corpse()
        .into_iter()
        .flat_map(|corpse| &corpse.entries);
    inventory
        .chain(views)
        .chain(corpse)
        .find(|item| item.handle == source)
        .is_some_and(|item| {
            crate::play::feature_local_spell_action_bar::view::shortcut_rune(
                mailbox,
                item.item_definition_ref,
            )
        })
}

/// Every click is sent in its turn, also while the server answers the last one; the text of the
/// last answer stays.
fn send_world_context(
    mailbox: &mut crate::play::mailbox::Mailbox,
    link: &PlayLink,
    command: Command,
) -> bool {
    let replaces = !matches!(command.action, Action::Look);
    let command = crate::combat_input::PlayCommand::WorldContext(command);
    if !mailbox.send_in_order(&link.commands, command) {
        return false;
    }
    if replaces {
        mailbox.held_walks_replaced = true;
    }
    mailbox.world_context.pending = true;
    mailbox
        .world_context
        .set_feedback(tr!("Waiting for server").into(), std::time::Instant::now());
    true
}

impl PlayLink {
    /// Shows why the client refused a world menu choice.
    #[cfg(bevy_shell)]
    pub fn world_context_refused(&self, reason: &str) {
        lock(&self.mailbox)
            .world_context
            .set_feedback(reason.into(), std::time::Instant::now());
    }
    pub fn world_context_feedback(&self) -> Option<String> {
        lock(&self.mailbox)
            .world_context
            .feedback(std::time::Instant::now())
    }
}

/// What a plain left click on the tile under the pointer does.
#[cfg(bevy_shell)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerAction {
    Attack,
    Talk,
    Look,
    Use,
    Open,
    Walk,
    QuickLoot,
}

impl PlayView {
    /// The action of a plain left click on `tile`, in the order in which `loot_click`,
    /// `direct_click` and `click` decide it. `None` when the click has no single known action.
    #[cfg(bevy_shell)]
    pub fn pointer_action(
        &self,
        tile: TileCoord,
        link: &PlayLink,
        scheme: crate::play::MouseScheme,
    ) -> Option<PointerAction> {
        if self.gameplay_input_blocked(link) || self.cursor_spell.is_some() {
            return None;
        }
        {
            let mailbox = lock(&link.mailbox);
            if mailbox.world_context.armed() || mailbox.hireling_picking {
                return None;
            }
        }
        if self.loot_target(link, tile, false, None, scheme).is_some() {
            return Some(PointerAction::QuickLoot);
        }
        let smart = scheme == crate::play::MouseScheme::LeftSmart;
        if self.npc_at(tile).is_some() {
            let own = self.own();
            let near = own.x.abs_diff(tile.x).max(own.y.abs_diff(tile.y)) <= TALK_RANGE;
            let talks = scheme != crate::play::MouseScheme::Classic;
            return (talks && near).then_some(PointerAction::Talk);
        }
        if let Some((target, _)) = self.attack_target(tile, link) {
            // The other schemes only select a player with this click.
            let creature = self.entities.iter().any(|entity| {
                entity.entity == target && entity.kind == oteryn_session::EntityKind::Creature
            });
            return (smart || creature).then_some(PointerAction::Attack);
        }
        if !smart {
            return None;
        }
        let item = self.scene.item_target_at(tile)?;
        match self.scene.smart_item_action(self.ground_appearance(item)) {
            Some(Action::Open) => Some(PointerAction::Open),
            Some(Action::Use | Action::UseWith) => Some(PointerAction::Use),
            Some(Action::Look) => Some(PointerAction::Look),
            Some(_) => None,
            // The click picks it up.
            None if self.scene.item_pickupable(self.ground_appearance(item)) => None,
            None => (tile != self.own()).then_some(PointerAction::Walk),
        }
    }

    #[cfg(bevy_shell)]
    pub fn direct_click(
        &mut self,
        tile: TileCoord,
        link: &PlayLink,
        scheme: crate::play::MouseScheme,
    ) -> bool {
        if self.gameplay_input_blocked(link) {
            return true;
        }
        self.drop_replaced_cursor_spell(link);
        if scheme == crate::play::MouseScheme::LeftSmart
            && (self.hireling_pick(tile, link)
                || self.use_with_click(tile, link)
                || self.cast_at_cursor(tile))
        {
            return true;
        }
        // Nobody attacks an NPC.
        if self.npc_click(tile, link) {
            return true;
        }
        self.attack_toggle_click(tile, link) || self.item_click(tile, link, scheme)
    }

    /// A click on the NPC of `tile` greets it, or tells the player that it is too far away. The
    /// character stays where it is.
    #[cfg(bevy_shell)]
    pub fn npc_click(&self, tile: TileCoord, link: &PlayLink) -> bool {
        if self.npc_at(tile).is_none() {
            return false;
        }
        let own = self.own();
        if own.x.abs_diff(tile.x).max(own.y.abs_diff(tile.y)) > TALK_RANGE {
            link.system_notice(tr!("Too far away.").into());
        } else {
            self.greet_click(tile, link);
        }
        true
    }

    /// Greets the NPC on `tile` when it is near enough to hear it.
    #[cfg(bevy_shell)]
    pub fn greet_click(&self, tile: TileCoord, link: &PlayLink) -> bool {
        !self.gameplay_input_blocked(link)
            && self
                .own()
                .x
                .abs_diff(tile.x)
                .max(self.own().y.abs_diff(tile.y))
                <= TALK_RANGE
            && self
                .npc_at(tile)
                .is_some_and(|npc| self.greet_npc(link, npc))
    }

    /// Whether the top item of `tile` is a container or a corpse.
    #[cfg(bevy_shell)]
    pub fn container_at(&self, tile: TileCoord) -> bool {
        self.scene.item_target_at(tile).is_some_and(|item| {
            let corpse = matches!(item, crate::play::GroundItem::Entity { reference, .. }
            if self.entities.iter().any(|entity| {
                entity.entity == reference
                    && entity.kind == oteryn_session::EntityKind::Corpse
            }));
            corpse
                || self.scene.smart_item_action(self.ground_appearance(item)) == Some(Action::Open)
        })
    }

    /// Opens the container or corpse on `tile`, also below a creature.
    #[cfg(bevy_shell)]
    pub fn open_click(&self, tile: TileCoord, link: &PlayLink) -> bool {
        if self.gameplay_input_blocked(link) || !self.container_at(tile) {
            return false;
        }
        self.world_context_for(tile, link, true)
            .is_some_and(|menu| {
                let action = if menu.entries.iter().any(|(_, entry)| *entry == Action::Open) {
                    Action::Open
                } else {
                    Action::Use
                };
                self.world_context_choose(link, &menu, action)
            })
    }

    /// Uses or opens the top item of `tile`, or in the smart scheme picks it up or walks there.
    #[cfg(bevy_shell)]
    pub(crate) fn item_click(
        &mut self,
        tile: TileCoord,
        link: &PlayLink,
        scheme: crate::play::MouseScheme,
    ) -> bool {
        let Some(item) = self.scene.item_target_at(tile) else {
            return false;
        };
        let id = self.ground_appearance(item);
        let action = match (scheme, self.scene.smart_item_action(id)) {
            (crate::play::MouseScheme::Classic, Some(Action::Look) | None) => Action::Use,
            (_, Some(action)) => action,
            (_, None) => {
                if !self.pick_up(tile, link) {
                    self.walk_to(tile);
                }
                return true;
            }
        };
        self.world_context_for(tile, link, true)
            .is_some_and(|menu| {
                let action = if action == Action::UseWith && use_only(&menu) {
                    Action::Use
                } else {
                    action
                };
                self.world_context_choose(link, &menu, action)
            })
    }

    /// Takes one piece of the item chosen on `tile`, else of the top one, to the backpack, when
    /// it can be carried.
    #[cfg(bevy_shell)]
    pub(crate) fn pick_up(&self, tile: TileCoord, link: &PlayLink) -> bool {
        use crate::play::feature_0014_container_tree::input::ground_handle;
        let chosen = self
            .scene
            .target()
            .filter(|target| target.tile == tile)
            .and_then(|target| target.item)
            .filter(|item| ground_handle(*item).is_some());
        let Some(binding) = self
            .item_drag_binding(tile)
            .map(|top| chosen.unwrap_or(top))
        else {
            return false;
        };
        let Some(item) =
            ground_handle(binding).map(|handle| oteryn_client_ui::inventory::movement::DragItem {
                equipped: false,
                handle,
                count: binding.quantity(),
            })
        else {
            return false;
        };
        if self.gameplay_input_blocked(link)
            || !self.scene.item_pickupable(self.ground_appearance(binding))
            || !link.item_drag_begin(item)
        {
            return false;
        }
        link.drop_stack(
            Some(oteryn_session::ItemMoveDestination::MainBackpack),
            false,
            true,
        );
        true
    }

    /// Looks at the thing on a visible tile of another floor; `None` when the own floor is seen.
    #[cfg(bevy_shell)]
    fn look_at_other_floor(&self, tile: TileCoord, link: &PlayLink) -> Option<bool> {
        let seen = self.viewport_tile_position(tile);
        if seen.floor == self.floor {
            return None;
        }
        let top = self
            .other_floor_items
            .iter()
            .rev()
            .filter_map(|target| target.item)
            .find(|item| {
                matches!(item, crate::play::GroundItem::Map { position, .. } if *position == seen)
            });
        let Some(item) = top else {
            return Some(false);
        };
        let (Some(target), crate::play::GroundItem::Map { header, .. }) =
            (super::state::item_target(item), item)
        else {
            return Some(false);
        };
        let mut mailbox = lock(&link.mailbox);
        if !mailbox.world_context.look || mailbox.logout_pending() || mailbox.scope_pending {
            return Some(false);
        }
        Some(send_world_context(
            &mut mailbox,
            link,
            Command {
                target,
                action: Action::Look,
                selection: Some(oteryn_client_runtime::world_interaction::Selection {
                    position: seen,
                    binding: Some((
                        header.content_generation,
                        header.bundle_digest,
                        header.reset_epoch,
                    )),
                }),
            },
        ))
    }

    /// Ordinary modifier clicks use the same observed target and negotiated command as menus.
    pub fn modifier_click(
        &mut self,
        tile: TileCoord,
        link: &PlayLink,
        modifier: oteryn_input_actions::Modifier,
    ) -> bool {
        use oteryn_input_actions::Modifier;
        if self.gameplay_input_blocked(link) {
            return false;
        }
        if modifier == Modifier::Super {
            return self.scene.cycle_stack(tile).is_ok();
        }
        if modifier == Modifier::Alt {
            return self.attack_toggle_click(tile, link);
        }
        #[cfg(bevy_shell)]
        if modifier == Modifier::Shift
            && let Some(sent) = self.look_at_other_floor(tile, link)
        {
            return sent;
        }
        let menu = if modifier == Modifier::Shift {
            self.world_context(tile, link)
        } else {
            self.world_context_for(tile, link, modifier == Modifier::Control)
        };
        let Some(menu) = menu else {
            return false;
        };
        let action = match modifier {
            Modifier::Shift => Action::Look,
            Modifier::Control => {
                let multi_use = match self.scene.item_target_at(tile) {
                    Some(crate::play::GroundItem::Map { item, .. }) => {
                        self.scene.item_multi_use(item.appearance_id)
                    }
                    _ => false,
                };
                if multi_use && !use_only(&menu) {
                    Action::UseWith
                } else {
                    Action::Use
                }
            }
            _ => return false,
        };
        self.world_context_choose(link, &menu, action)
    }
}

/// The map edition an item of the map was seen in.
fn binding(item: crate::play::GroundItem) -> Option<([u8; 32], [u8; 32], u64)> {
    let crate::play::GroundItem::Map { header, .. } = item else {
        return None;
    };
    Some((
        header.content_generation,
        header.bundle_digest,
        header.reset_epoch,
    ))
}

/// A thing of the map itself has no item handle to aim with; it can only be used.
fn use_only(menu: &Menu) -> bool {
    matches!(
        menu.target,
        oteryn_client_runtime::world_interaction::Target::Object(_)
    )
}
