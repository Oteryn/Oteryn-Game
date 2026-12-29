use super::*;

impl HostOwner {
    pub(in crate::bevy_shell) fn request_world_context(&mut self, tile: TileCoord) {
        self.open_world_context(tile, false);
    }
    fn open_world_context(&mut self, tile: TileCoord, from_row: bool) {
        let menu = self
            .play
            .as_ref()
            .and_then(|play| {
                if from_row {
                    // A battle list row names only the creature, not the item below it.
                    play.view.world_context_for(tile, &play.link, false)
                } else {
                    play.view.world_context(tile, &play.link)
                }
            })
            .map(Box::new);
        let rotation = self.play.as_ref().and_then(|play| {
            (!from_row && play.link.item_rotate_available())
                .then(|| play.view.world_rotate_target(tile))
                .flatten()
                .map(|target| (tile, target))
        });
        // Capture the player before opening our own modal, which correctly blocks new world input.
        let party = party::context(self, tile).map(Box::new);
        let report = rule_violation::context(self, tile).map(Box::new);
        let inspection = item_details::player_context(self, tile).map(|entity| (tile, entity));
        let trade = self
            .play
            .as_ref()
            .filter(|play| {
                let panel = play.link.player_trade_panel();
                panel.selected
                    && !panel.pending
                    && !panel.items.pending
                    && crate::play::feature_0060_player_trade::view::trade_phase(&panel)
                        == crate::play::feature_0060_player_trade::view::TradePhase::Inactive
            })
            .and_then(|play| play.view.player_trade_context_target(tile))
            .map(|entity| (tile, entity));
        let browse = self
            .play
            .as_ref()
            .filter(|play| {
                let panel = play.link.browse_field_panel();
                panel.selected && !panel.pending
            })
            .map(|play| (tile, play.view.satellite_player().2));
        let marker = if from_row {
            None
        } else {
            viewport_marker::Target::capture(self, tile).map(Box::new)
        };
        let npc = npc::target(self, tile).map(|entity| (tile, entity));
        let player = self
            .play
            .as_ref()
            .and_then(|play| play.view.party_context_target(tile)?.1);
        let creature = self.play.as_ref().and_then(|play| {
            let Target::Creature(target) = play.view.world_context_target(tile)? else {
                return None;
            };
            Some((play, target))
        });
        let attack = creature.and_then(|(play, target)| {
            let (position, attacking) = play.view.row_attack_target(target, &play.link)?;
            Some(Box::new(AttackChoice {
                position,
                target,
                attacking,
                from_row,
            }))
        });
        let follow = creature
            .filter(|(play, target)| play.view.can_follow_context(&play.link, *target))
            .map(|(_, target)| Box::new(target));
        let extras = StateEntries::capture(self, tile, follow.as_deref().copied());
        if self.phase == Phase::Playing
            && (!extras.is_empty()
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
                || browse.is_some())
        {
            self.dialogs.open(
                self.generation(),
                Content::Context {
                    menu,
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
            }
        }
    }
    pub(in crate::bevy_shell) fn request_creature_context(
        &mut self,
        target: oteryn_session::EntityRef,
    ) {
        if self.phase != Phase::Playing {
            return;
        }
        let Some(play) = self.play.as_ref() else {
            return;
        };
        let row = play
            .link
            .battle_panel()
            .visible_actors
            .into_iter()
            .find(|row| row.entity == target);
        let Some(row) = row else {
            return;
        };
        let tile = TileCoord::new(row.position.x, row.position.y);
        if row.kind == oteryn_session::EntityKind::Npc {
            let menu = play.view.creature_context(target, &play.link).map(Box::new);
            let npc = npc::target(self, tile)
                .filter(|id| *id == target)
                .map(|id| (tile, id));
            let follow = play
                .view
                .can_follow_context(&play.link, target)
                .then(|| Box::new(target));
            let mut extras = StateEntries::following(self, follow.as_deref().copied());
            extras.npc_name = row
                .display_name
                .as_ref()
                .and_then(|n| n.as_str().ok())
                .filter(|n| !n.is_empty())
                .map(str::to_owned);
            if menu.is_some() || npc.is_some() || follow.is_some() || extras.npc_name.is_some() {
                self.dialogs.open(
                    self.generation(),
                    Content::Context {
                        menu,
                        npc,
                        follow,
                        attack: None,
                        party: None,
                        inspection: None,
                        report: None,
                        trade: None,
                        browse: None,
                        marker: None,
                        player: None,
                    },
                );
                if let Some(request) = &mut self.dialogs.pending {
                    request.extras = extras;
                }
            }
            return;
        }
        if play.view.world_context_target(tile) == Some(Target::Creature(target)) {
            self.open_world_context(tile, true);
            return;
        }
        let attack =
            play.view
                .row_attack_target(target, &play.link)
                .map(|(position, attacking)| {
                    Box::new(AttackChoice {
                        position,
                        target,
                        attacking,
                        from_row: true,
                    })
                });
        let menu = play.view.creature_context(target, &play.link).map(Box::new);
        let follow = play
            .view
            .can_follow_context(&play.link, target)
            .then(|| Box::new(target));
        let extras = StateEntries::following(self, follow.as_deref().copied());
        if menu.is_some() || attack.is_some() || follow.is_some() {
            self.dialogs.open(
                self.generation(),
                Content::Context {
                    menu,
                    party: None,
                    inspection: None,
                    report: None,
                    trade: None,
                    browse: None,
                    marker: None,
                    npc: None,
                    player: None,
                    attack,
                    follow,
                },
            );
            if let Some(request) = &mut self.dialogs.pending {
                request.extras = extras;
            }
        }
    }
}
