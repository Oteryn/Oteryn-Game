//! What a menu is opened on, captured before our own modal blocks new world input.
use super::*;
use oteryn_session::EntityKind;

/// The clicked tile, or the creature of a list row. The reference's `battle.lua` passes the
/// creature alone to `createThingMenu`: no item, so nothing of its tile either.
#[derive(Clone, Copy)]
enum Place {
    Tile(TileCoord),
    Row(oteryn_session::EntityRef),
}

impl HostOwner {
    pub(in crate::bevy_shell) fn request_world_context(&mut self, tile: TileCoord) {
        self.open_context(Place::Tile(tile));
    }

    pub fn request_creature_context(&mut self, target: oteryn_session::EntityRef) {
        let listed = self.play.as_ref().is_some_and(|play| {
            play.link
                .battle_panel()
                .visible_actors
                .iter()
                .any(|row| row.entity == target)
        });
        if listed {
            self.open_context(Place::Row(target));
        }
    }

    fn open_context(&mut self, place: Place) {
        if self.phase != Phase::Playing {
            return;
        }
        let Some(play) = &self.play else {
            return;
        };
        let (view, link) = (&play.view, &play.link);
        let (tile, creature, player) = match place {
            Place::Tile(tile) => (
                Some(tile),
                match view.world_context_target(tile) {
                    Some(Target::Creature(target)) => Some(target),
                    _ => None,
                },
                view.party_context_target(tile),
            ),
            Place::Row(target) => (None, Some(target), view.party_context_entity(target)),
        };
        let mut menu = match place {
            Place::Tile(tile) => view.world_context(tile, link),
            Place::Row(target) => view.creature_context(target, link),
        };
        if let (Some(tile), Some(menu)) = (tile, &mut menu) {
            view.one_use_entry(tile, menu);
        }
        let rotation = tile
            .filter(|_| link.item_rotate_available())
            .and_then(|tile| Some((tile, view.world_rotate_target(tile)?)));
        let party = party_target::context(self, player.clone()).map(Box::new);
        let report = rule_violation_target::context(self, player.clone()).map(Box::new);
        let inspection = player
            .as_ref()
            .and_then(|(entity, _)| inspect_player::player_context(self, *entity));
        let trade_panel = link.player_trade_panel();
        let trade = player.as_ref().map(|(entity, _)| *entity).filter(|_| {
            trade_panel.selected
                && !trade_panel.pending
                && !trade_panel.items.pending
                && crate::play::feature_0060_player_trade::view::trade_phase(&trade_panel)
                    == crate::play::feature_0060_player_trade::view::TradePhase::Inactive
        });
        // The server opens a field of the own floor only, and one request at a time.
        let browse_panel = link.browse_field_panel();
        let browse = tile
            .filter(|_| browse_panel.selected && !browse_panel.pending)
            .map(|tile| (tile, view.satellite_player().2))
            .filter(|(tile, floor)| view.viewport_tile_position(*tile).floor == *floor);
        let marker = tile
            .and_then(|tile| viewport_marker::Target::capture(self, tile))
            .map(Box::new);
        let npc = match place {
            Place::Tile(tile) => view.npc_at(tile),
            Place::Row(target) => Some(target),
        }
        .and_then(|target| npc::target(self, target));
        let kind = creature
            .and_then(|target| view.context_creature(target))
            .map(|(kind, _)| kind);
        // The server neither fights nor follows an NPC.
        let attack = creature
            .filter(|_| kind != Some(EntityKind::Npc))
            .and_then(|target| {
                let (_, attacking) = view.row_attack_target(target, link)?;
                Some(Box::new(AttackChoice { target, attacking }))
            });
        let follow = creature
            .filter(|target| view.can_follow_context(link, *target))
            .map(Box::new);
        let own = tile
            .filter(|_| creature.is_none())
            .and_then(|tile| view.own_context_creature(tile));
        let mut extras = StateEntries::capture(
            self,
            player.as_ref(),
            creature.or(own.as_ref().map(|(entity, _)| *entity)),
            follow.as_deref().copied(),
        );
        if let Some((_, name)) = own {
            extras.name = name;
        }
        extras.npc_row = tile.is_none() && kind == Some(EntityKind::Npc);
        let items = tile.map_or_else(item_rows::ItemRows::default, |tile| {
            item_rows::ItemRows::capture(self, tile, menu.as_ref())
        });
        let player = player.and_then(|(_, name)| name);
        if !(items.is_empty() && extras.is_empty())
            || attack.is_some()
            || follow.is_some()
            || rotation.is_some()
            || menu.is_some()
            || npc.is_some()
            || party.is_some()
            || report.is_some()
            || inspection.is_some()
            || trade.is_some()
            || marker.is_some()
            || browse.is_some()
        {
            self.dialogs.open(
                self.generation(),
                Content::Context {
                    menu: menu.map(Box::new),
                    party,
                    inspection,
                    report,
                    trade,
                    browse,
                    marker,
                    npc,
                    player,
                    attack,
                    follow,
                },
            );
            if let Some(request) = &mut self.dialogs.pending {
                request.rotation = rotation;
                request.extras = extras;
                request.items = items;
            }
        }
    }
}
