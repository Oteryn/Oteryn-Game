use crate::input::Targetable;
use crate::play::{Input, PlayView};
use oteryn_renderer::{BatchError, TileCoord};

impl PlayView {
    /// A click on `tile`: a drawn object or actor is selected, any other tile becomes the walk
    /// goal.
    pub fn click(&mut self, tile: TileCoord) -> Result<(), BatchError> {
        if self.death.dead || crate::play::feature_0450_server_modal::view::active() {
            return Ok(());
        }
        if self.cast_at_cursor(tile) {
            return Ok(());
        }
        match self.scene.select_tile(tile)? {
            None => self.walk_to(tile),
            Some(Targetable {
                entity: Some(target),
                ..
            }) => {
                if self.entities.iter().any(|entity| {
                    entity.entity == target && entity.kind == oteryn_session::EntityKind::Creature
                }) {
                    self.queue(Input::Attack(target));
                }
            }
            Some(_) => {}
        }
        Ok(())
    }
}

pub(in crate::play) fn send_attack(
    link: &crate::play::PlayLink,
    target: oteryn_session::EntityRef,
) {
    link.request_combat(crate::combat_input::CombatCommand::Attack(target));
}

use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_runtime::world_interaction::{Action, Command};
use oteryn_client_ui::world_interaction::menu::Menu;
impl PlayView {
    #[cfg(bevy_shell)]
    pub(crate) fn creature_context(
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
    pub(crate) fn context_creature(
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
    pub(crate) fn ground_item_flags(
        &self,
        tile: TileCoord,
    ) -> Option<crate::scene::ItemFlags> {
        let item = self.scene.item_target_at(tile)?;
        self.scene.item_flags(self.ground_appearance(item))
    }

    /// As the reference's `createThingMenu`, leaves one of Open, Use with and Use for the item on
    /// `tile`. An item without appearance data keeps every entry the session admits.
    #[cfg(bevy_shell)]
    pub(crate) fn one_use_entry(&self, tile: TileCoord, menu: &mut Menu) {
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
            (top, item) => top.or(item),
        }
    }
    /// The menu of the topmost creature on `tile`, or of the item there with `prefer_item`.
    pub(crate) fn world_context_for(
        &self,
        tile: TileCoord,
        link: &PlayLink,
        prefer_item: bool,
    ) -> Option<Menu> {
        let target = self.world_context_target_for(tile, prefer_item)?;
        let mailbox = lock(&link.mailbox);
        let mut menu = Menu::new(
            target,
            mailbox.world_context.look,
            mailbox.world_context.bed,
        )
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
        if let Some(crate::play::GroundItem::Map { header, .. }) = selected {
            menu.binding = Some((
                header.content_generation,
                header.bundle_digest,
                header.reset_epoch,
            ));
        }
        (!menu.entries.is_empty()).then_some(menu)
    }
    pub fn world_context_choose(&self, link: &PlayLink, menu: &Menu, action: Action) -> bool {
        // The item below a creature is checked and commanded with its own target and binding.
        if let Some(item) = &menu.item
            && item.entries.iter().any(|(_, entry)| *entry == action)
        {
            return self.world_context_choose(link, item, action);
        }
        // Only Look means the creature on a tile that also has an item.
        let prefer_item = action != Action::Look;
        if !menu.entries.iter().any(|(_, entry)| *entry == action)
            || menu.tile.is_some_and(|tile| {
                self.world_context_target_for(tile, prefer_item).as_ref() != Some(&menu.target)
            })
        {
            lock(&link.mailbox)
                .world_context
                .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
            return false;
        }
        if let Some(tile) = menu.tile {
            let Some(current) = self.world_context_for(tile, link, prefer_item) else {
                return false;
            };
            if current.binding != menu.binding {
                lock(&link.mailbox)
                    .world_context
                    .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
                return false;
            }
        }
        let mut mailbox = lock(&link.mailbox);
        if mailbox.logout_pending() || mailbox.world_context.pending {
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
        let current = Menu::new(
            menu.target.clone(),
            mailbox.world_context.look,
            mailbox.world_context.bed,
        )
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
            && self.own().x.abs_diff(tile.x).max(self.own().y.abs_diff(tile.y)) <= 1
            && let Some(crate::play::GroundItem::Map { item, .. }) =
                self.scene.item_target_at(tile)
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
        if matches!(action, Action::UseWith | Action::UseRune) {
            let oteryn_client_runtime::world_interaction::Target::Item(source) = menu.target else {
                return false;
            };
            mailbox.world_context.begin_targeting(source);
            mailbox.world_context.rune_targeting = action == Action::UseRune;
            return true;
        }
        if link
            .commands
            .send(crate::combat_input::PlayCommand::WorldContext(Command {
                target: menu.target.clone(),
                action,
                selection: position.map(|position| {
                    oteryn_client_runtime::world_interaction::Selection {
                        position,
                        binding: menu.binding,
                    }
                }),
            }))
            .is_err()
        {
            return false;
        }
        mailbox.world_context.pending = true;
        mailbox
            .world_context
            .set_feedback(tr!("Waiting for server").into(), std::time::Instant::now());
        true
    }
}
impl PlayLink {
    /// Shows why the client refused a world menu choice.
    #[cfg(bevy_shell)]
    pub(crate) fn world_context_refused(&self, reason: &str) {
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

impl PlayView {
    #[cfg(bevy_shell)]
    pub(crate) fn direct_click(
        &mut self,
        tile: TileCoord,
        link: &PlayLink,
        scheme: crate::play::MouseScheme,
    ) -> bool {
        if self.gameplay_input_blocked(link) {
            return true;
        }
        if scheme == crate::play::MouseScheme::LeftSmart
            && (self.hireling_pick(tile, link)
                || self.use_with_click(tile, link)
                || self.cast_at_cursor(tile))
        {
            return true;
        }
        if let Some(npc) = self.npc_at(tile) {
            return self
                .own()
                .x
                .abs_diff(tile.x)
                .max(self.own().y.abs_diff(tile.y))
                <= 3
                && self.greet_npc(link, npc);
        }
        if self.attack_toggle_click(tile, link) {
            return true;
        }
        let Some(item) = self.scene.item_target_at(tile) else {
            return false;
        };
        let id = self.ground_appearance(item);
        let action = match (scheme, self.scene.smart_item_action(id)) {
            (crate::play::MouseScheme::Classic, Some(Action::Look) | None) => Action::Use,
            (_, Some(action)) => action,
            (_, None) => {
                self.walk_to(tile);
                return true;
            }
        };
        // The first click is still with the server. A refused repeat would fall through to the
        // plain left click, which walks to the tile instead.
        if lock(&link.mailbox).world_context.pending {
            return true;
        }
        self.world_context_for(tile, link, true)
            .is_some_and(|menu| {
                let action = if action == Action::UseWith
                    && matches!(
                        menu.target,
                        oteryn_client_runtime::world_interaction::Target::Object(_)
                    ) {
                    Action::Use
                } else {
                    action
                };
                self.world_context_choose(link, &menu, action)
            })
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
        let Some(menu) = self.world_context_for(tile, link, modifier == Modifier::Control) else {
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
                if multi_use {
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
