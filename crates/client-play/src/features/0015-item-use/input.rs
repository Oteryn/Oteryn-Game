//! Targeting consumes primary clicks before walking or attacking.
use crate::play::{
    PlayLink, PlayView,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};
use oteryn_input_actions::{ButtonState, NormalizedInputEvent};
use oteryn_renderer::TileCoord;

struct RealmFire {
    position: oteryn_session::ActorPosition,
    appearance: u16,
    ordinal: u8,
    rune: u16,
}

static REALM_FIRE: std::sync::LazyLock<RealmFire> = std::sync::LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Position {
        x: i32,
        y: i32,
        floor: i16,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Native {
        position: Position,
        ordinal: u8,
        appearance: u16,
    }
    let trial: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/quests/world-callbacks/m07-realm-trial.json"
    )))
    .unwrap_or_else(|error| unreachable!("Invalid realm trial: {error}"));
    let mut targets = trial["callbacks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["item_on_target"].is_object());
    let Some(target) = targets.next() else {
        unreachable!("Missing realm trial item target");
    };
    assert!(
        targets.next().is_none(),
        "Ambiguous realm trial item target"
    );
    let native: Native = serde_json::from_value(target["selector"]["native"].clone())
        .unwrap_or_else(|error| unreachable!("Invalid realm fire: {error}"));
    let rune = target["item_on_target"]["item"]
        .as_str()
        .and_then(|key| key.strip_prefix("oteryn:item.tibia.i"))
        .and_then(|id| id.parse().ok())
        .unwrap_or_else(|| unreachable!("Missing realm trial rune"));
    RealmFire {
        position: oteryn_session::ActorPosition {
            x: native.position.x,
            y: native.position.y,
            // Map index floors are the negative of Global z.
            floor: native
                .position
                .floor
                .checked_neg()
                .unwrap_or_else(|| unreachable!("Invalid realm floor")),
        },
        appearance: native.appearance,
        ordinal: native.ordinal,
        rune,
    }
});

impl PlayLink {
    /// Whether an item is waiting for a use-with or trade target.
    pub fn use_with_armed(&self) -> bool {
        lock(&self.mailbox).world_context.armed()
    }

    pub fn inventory_use_rune(&self) -> bool {
        self.inventory_use(true)
    }
    pub fn inventory_use_with(&self) -> bool {
        self.inventory_use(false)
    }
    fn inventory_use(&self, rune: bool) -> bool {
        Self::inventory_use_shared(&self.mailbox, &self.commands, rune)
    }
    pub(in crate::play) fn inventory_use_shared(
        shared: &crate::play::mailbox::SharedMailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
        rune: bool,
    ) -> bool {
        let mut mailbox = lock(shared);
        if mailbox.inventory_shutdown || mailbox.logout_pending() || mailbox.scope_pending {
            return false;
        }
        if !mailbox.world_context.use_with {
            mailbox.world_context.set_feedback(
                tr!("Use with unavailable").into(),
                std::time::Instant::now(),
            );
            return false;
        }
        let Some(source) = mailbox.inventory.selected_item().map(|item| item.handle) else {
            mailbox.world_context.set_feedback(
                tr!("Use with: select an inventory item").into(),
                std::time::Instant::now(),
            );
            return false;
        };
        if let Some(action) = mailbox.world_context.targeting_action() {
            if action == Action::UseOn(source) || rune || mailbox.world_context.rune_targeting {
                mailbox.world_context.set_feedback(
                    tr!("Use with: choose another target").into(),
                    std::time::Instant::now(),
                );
                return false;
            }
            return Self::submit_use_with(
                &mut mailbox,
                commands,
                action,
                Target::Item(source),
                None,
            );
        }
        mailbox.world_context.begin_targeting(source);
        mailbox.world_context.rune_targeting = rune;
        true
    }

    /// Aims the waiting use at a carried item, as OTClient's `onUseWith` does for a `UIItem`.
    /// A left click without a usable target and a right click take the crosshair away. `false`
    /// when no crosshair waits, so the click keeps its own meaning.
    #[cfg(bevy_shell)]
    pub fn carried_item_targeted(
        &self,
        item: Option<oteryn_session::ItemHandle>,
        cancel: bool,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.world_context.armed() {
            return false;
        }
        let (Some(action), Some(item), false) =
            (mailbox.world_context.targeting_action(), item, cancel)
        else {
            mailbox.world_context.cancel_targeting();
            return true;
        };
        if action == Action::UseOn(item) || mailbox.world_context.rune_targeting {
            mailbox.world_context.set_feedback(
                tr!("Use with: choose another target").into(),
                std::time::Instant::now(),
            );
            return true;
        }
        Self::submit_use_with(
            &mut mailbox,
            &self.commands,
            action,
            Target::Item(item),
            None,
        );
        true
    }

    pub(in crate::play) fn submit_use_with(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
        action: Action,
        target: Target,
        selection: Option<Selection>,
    ) -> bool {
        if mailbox.logout_pending() {
            return false;
        }
        mailbox.world_context.clear_targeting();
        let command = Command {
            target,
            action,
            selection,
        };
        if !mailbox.send_in_order(
            commands,
            crate::combat_input::PlayCommand::WorldContext(command),
        ) {
            mailbox
                .world_context
                .set_feedback(tr!("Session unavailable").into(), std::time::Instant::now());
            return false;
        }
        // The use comes after a walk that still waits here, so that walk is over.
        mailbox.held_walks_replaced = true;
        mailbox.world_context.pending = true;
        mailbox.world_context.set_feedback(
            tr!("Use with: waiting for server").into(),
            std::time::Instant::now(),
        );
        true
    }

    pub fn use_with_cancel_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !events.iter().any(|event| {
            matches!(event,
                NormalizedInputEvent::Key {
                    code, state: ButtonState::Pressed, repeat: false, ..
                } if *code == oteryn_input_actions::KeyCode::ESCAPE
            )
        }) {
            return false;
        }
        let use_with = lock(&self.mailbox).world_context.cancel_targeting();
        self.hireling_pick_cancel() || use_with
    }
}
impl PlayView {
    /// Tibia Global cancels an armed crosshair (Use with, a cursor spell or the banker's
    /// location pick) on a secondary click instead of opening the context menu or looting.
    pub fn secondary_click_cancels_targeting(&mut self, link: &PlayLink) -> bool {
        let use_with = lock(&link.mailbox).world_context.cancel_targeting();
        let spell = self.cursor_spell.take().is_some();
        link.hireling_pick_cancel() || use_with || spell
    }
    /// Whether a crosshair waits for the click.
    #[cfg(bevy_shell)]
    pub fn aiming(&self, link: &PlayLink) -> bool {
        let mailbox = lock(&link.mailbox);
        self.cursor_spell.is_some() || mailbox.world_context.armed() || mailbox.hireling_picking
    }
    pub fn primary_click(
        &mut self,
        tile: TileCoord,
        link: &PlayLink,
    ) -> Result<(), oteryn_renderer::BatchError> {
        self.drop_replaced_cursor_spell(link);
        if !self.hireling_pick(tile, link) && !self.use_with_click(tile, link) {
            self.click(tile)?;
        }
        Ok(())
    }

    /// Consume a Battle List activation while item targeting is armed.
    #[cfg(bevy_shell)]
    pub fn battle_row_use_with(&self, link: &PlayLink, target: oteryn_session::EntityRef) -> bool {
        if link.trade_with_target(|| self.player_trade_visible(target)) {
            return true;
        }
        let mut mailbox = lock(&link.mailbox);
        let Some(action) = mailbox.world_context.targeting_action() else {
            return false;
        };
        if let Some(position) = self.context_creature_position(target) {
            PlayLink::submit_use_with(
                &mut mailbox,
                &link.commands,
                action,
                Target::Creature(target),
                Some(Selection {
                    position,
                    binding: None,
                }),
            );
        } else {
            mailbox
                .world_context
                .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
        }
        true
    }

    /// The own character, for a potion aimed at its tile. The creatures around it leave it out;
    /// a rune or a tool keeps the tile.
    fn own_drink(&self, mailbox: &Mailbox, action: Action, tile: TileCoord) -> Option<Target> {
        use crate::play::feature_local_spell_action_bar::view::{potion, used_definition};
        let own = mailbox.bar_actions.own_actor?;
        (tile == self.own && used_definition(mailbox, action).is_some_and(potion))
            .then_some(Target::Creature(own.entity))
    }

    pub fn use_with_click(&self, tile: TileCoord, link: &PlayLink) -> bool {
        #[cfg(bevy_shell)]
        if link.trade_with_target(|| self.player_trade_context_target(tile)) {
            return true;
        }
        let mut mailbox = lock(&link.mailbox);
        let Some(action) = mailbox.world_context.targeting_action() else {
            return false;
        };
        let position = oteryn_session::ActorPosition {
            x: tile.x,
            y: tile.y,
            floor: self.floor,
        };
        let selected_item = self.scene.item_target_at(tile);
        let realm_fire = matches!(selected_item, Some(crate::play::GroundItem::Map { item, position, .. })
            if item.appearance_id == REALM_FIRE.appearance && position == REALM_FIRE.position
                && matches!(item.origin, oteryn_session::world_map::MapOrigin::BaseOrdinal { ordinal, .. } if ordinal == REALM_FIRE.ordinal));
        let explicitly_selected = self
            .scene
            .target()
            .is_some_and(|entry| entry.tile == tile && entry.item.is_some());
        let destroy_field = mailbox.world_context.rune_targeting
            && realm_fire
            && matches!(action, Action::UseOn(source) if mailbox.inventory.inventory.iter().flat_map(|inventory| {
                inventory.main_backpack.iter().chain(&inventory.entries)
                    .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
            })
            .chain(mailbox.containers.views.iter()
                .flat_map(|views| &views.views)
                .flat_map(|view| &view.entries))
            .any(|item| item.handle == source
                && (item.appearance_id == REALM_FIRE.rune
                    // Without appearances, forward the explicitly selected fire
                    // so the server can identify the tool in its active index.
                    || item.appearance_id == 0 && explicitly_selected)));
        let prefer_item =
            destroy_field || !mailbox.world_context.rune_targeting && explicitly_selected;
        let target = oteryn_client_ui::item_use::input::destination(
            mailbox.world_context.rune_targeting && !destroy_field,
            self.own_drink(&mailbox, action, tile)
                .or_else(|| self.world_context_target_for(tile, prefer_item)),
            position,
        );
        if matches!(action, Action::UseOn(source) if target == Target::Item(source)) {
            mailbox.world_context.set_feedback(
                tr!("Use with: choose another target").into(),
                std::time::Instant::now(),
            );
            return true;
        }
        let binding_item = if prefer_item {
            selected_item
        } else {
            self.scene.target_at(tile).and_then(|target| target.item)
        };
        let binding = match binding_item {
            Some(crate::play::GroundItem::Map { header, .. }) => Some((
                header.content_generation,
                header.bundle_digest,
                header.reset_epoch,
            )),
            _ => None,
        };
        PlayLink::submit_use_with(
            &mut mailbox,
            &link.commands,
            action,
            target,
            Some(Selection { position, binding }),
        );
        true
    }
}
