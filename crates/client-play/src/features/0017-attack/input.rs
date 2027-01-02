use crate::combat_input::{CombatCommand, PlayCommand};
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::battle::{self, Action};
use oteryn_renderer::TileCoord;
impl crate::play::PlayView {
    /// Shared widgets obey the same gameplay gate as world target selection.
    #[must_use]
    pub fn gameplay_input_blocked(&self, link: &PlayLink) -> bool {
        link.lens_active()
            || self.death.dead
            || lock(&link.mailbox).world_input_blocked()
            || crate::play::feature_0450_server_modal::view::active()
    }

    /// The attackable player or monster on `tile` (never the own character or an NPC), and
    /// whether it is the current attack target.
    #[must_use]
    pub fn attack_context(&self, tile: TileCoord, link: &PlayLink) -> Option<bool> {
        self.attack_target(tile, link)
            .map(|(_, attacking)| attacking)
    }
    pub(crate) fn attack_target(
        &self,
        tile: TileCoord,
        link: &PlayLink,
    ) -> Option<(oteryn_session::EntityRef, bool)> {
        let own = self.scene.own_identity();
        let target = self
            .scene
            .target_at(tile)
            .and_then(|target| target.entity)
            .or_else(|| self.creature_leaving(tile))
            .filter(|target| {
                Some(target.identity) != own
                    && self.entities.iter().any(|entity| {
                        entity.entity == *target
                            && matches!(
                                entity.kind,
                                oteryn_session::EntityKind::Player
                                    | oteryn_session::EntityKind::Creature
                            )
                    })
            })?;
        let attacking = lock(&link.mailbox)
            .battle
            .shown()
            .is_some_and(|state| state.target == Some(target));
        Some((target, attacking))
    }

    /// The creature that is still drawn walking off `tile`, when nobody else stands there.
    pub(in crate::play) fn creature_leaving(
        &self,
        tile: TileCoord,
    ) -> Option<oteryn_session::EntityRef> {
        let taken = self.entities.iter().any(|entity| {
            entity.position.floor == self.floor
                && TileCoord::new(entity.position.x, entity.position.y) == tile
                && matches!(
                    entity.kind,
                    oteryn_session::EntityKind::Player
                        | oteryn_session::EntityKind::Creature
                        | oteryn_session::EntityKind::Npc
                )
        });
        if taken {
            return None;
        }
        self.scene.actor_leaving(tile, self.floor)
    }

    #[cfg(bevy_shell)]
    pub fn row_attack_target(
        &self,
        target: oteryn_session::EntityRef,
        link: &PlayLink,
    ) -> Option<(oteryn_session::ActorPosition, bool)> {
        self.context_creature_position(target)?;
        let mailbox = lock(&link.mailbox);
        if Some(target.identity) == self.scene.own_identity() {
            return None;
        }
        // The report may be one step ahead of the drawn creature: the creature decides, not the tile.
        let position = mailbox
            .battle
            .rows
            .iter()
            .find(|actor| actor.entity == target)?
            .position;
        Some((
            position,
            mailbox
                .battle
                .shown()
                .is_some_and(|combat| combat.target == Some(target)),
        ))
    }

    /// Alt+click on an opponent: stops the attack when it is the current target, else attacks it.
    pub fn attack_toggle_click(&self, tile: TileCoord, link: &PlayLink) -> bool {
        // Same guard as `PlayView::click`: no world input while dead or under a server modal.
        if self.gameplay_input_blocked(link) {
            return false;
        }
        let Some((target, attacking)) = self.attack_target(tile, link) else {
            return false;
        };
        link.request_context_combat(target, attacking)
    }
}
impl PlayLink {
    pub fn request_context_combat(
        &self,
        target: oteryn_session::EntityRef,
        attacking: bool,
    ) -> bool {
        self.request_positioned_combat(target, attacking, None)
    }
    pub fn request_positioned_combat(
        &self,
        target: oteryn_session::EntityRef,
        attacking: bool,
        position: Option<oteryn_session::ActorPosition>,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if position.is_some_and(|position| {
            !mailbox
                .battle
                .rows
                .iter()
                .any(|row| row.entity == target && row.position == position)
        }) || mailbox.world_input_blocked()
            || mailbox
                .battle
                .shown()
                .is_some_and(|state| state.target == Some(target))
                != attacking
        {
            return false;
        }
        let command = if attacking {
            PlayCommand::StopAttacking(target)
        } else {
            PlayCommand::Combat(CombatCommand::Attack(target))
        };
        mailbox.replace_walk();
        let sent = self.commands.send(command).is_ok();
        if sent {
            mailbox.battle.sending(if attacking {
                CombatCommand::Stop
            } else {
                CombatCommand::Attack(target)
            });
        }
        sent
    }

    pub fn battle_request(&self, action: Action) {
        let mut mailbox = lock(&self.mailbox);
        // Stop does not change modes. Keep the PvP update in flight and let
        // battle::request enforce its own pending-command and shutdown guards.
        if mailbox.properties.pvp_expert.pending && !matches!(action, Action::Stop) {
            mailbox.battle.feedback = Some(tr!("Waiting for the server"));
            return;
        }
        if let Some(command) = battle::request(&mut mailbox.battle, action) {
            mailbox.cancel_walk_for_combat(command);
            if self.commands.send(PlayCommand::Battle(command)).is_err() {
                mailbox.battle.forget_requests();
            }
        }
    }
    pub fn battle_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !battle::toggle_key(events) {
            return false;
        }
        {
            let mut mailbox = lock(&self.mailbox);
            if mailbox.battle.shutdown {
                return true;
            }
            mailbox.battle.open = !mailbox.battle.open;
            if !mailbox.battle.open {
                return true;
            }
        }
        true
    }
}

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn cancel_walk_for_combat(&mut self, command: CombatCommand) {
        if matches!(command, CombatCommand::Attack(_) | CombatCommand::Stop) {
            self.replace_walk();
        }
    }

    /// The player's newer action ends the walk that was asked for before it, and the walks that
    /// the view still holds back.
    fn replace_walk(&mut self) {
        oteryn_client_ui::target_move::cancel(&mut self.target_walk);
        self.held_walks_replaced = true;
        // The server ends its follow route with the same command.
        if let Some(Ok(followed)) = &mut self.actor_live_state.follow {
            *followed = None;
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod review_regressions {
    use super::*;
    #[test]
    fn pending_secure_mode_serializes_battle_and_expert_commands() {
        let (link, mut commands, _) = crate::play::play_channel();
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.properties.pvp_expert.selected = true;
            mailbox.properties.pvp_expert.fields = ["1", "1", "0", "0"].map(str::to_owned);
            mailbox.battle.combat = Some(oteryn_session::ActorCombatState {
                target: None,
                modes: oteryn_session::FightModes::DEFAULT,
                in_fight: false,
            });
        }
        link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
        assert!(matches!(commands.try_recv(), Ok(PlayCommand::Feature(_))));
        link.battle_request(Action::Fight(
            oteryn_client_runtime::attack::FightMode::Defensive,
        ));
        assert!(commands.try_recv().is_err());
        assert_eq!(
            lock(&link.mailbox).battle.feedback,
            Some(tr!("Waiting for the server"))
        );
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.properties.pvp_expert.pending = false;
        }
        link.battle_request(Action::Chase(
            oteryn_client_runtime::attack::ChaseMode::Chase,
        ));
        assert!(matches!(commands.try_recv(), Ok(PlayCommand::Battle(_))));
        link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
        assert!(commands.try_recv().is_err());
        let mut mailbox = lock(&link.mailbox);
        assert_eq!(
            mailbox.properties.pvp_expert.feedback,
            tr!("Waiting for the server")
        );
        let command = mailbox.battle.pending_command;
        mailbox.battle_feedback(
            crate::combat_input::CombatReport::Modes(oteryn_session::AttackIntentDisposition::Ok),
            command,
        );
        assert_eq!(
            mailbox.properties.pvp_expert.feedback, "",
            "the wait ends with the request it waited for"
        );
    }
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn stop_is_available_during_pvp_mode_confirmation() {
    let (link, mut commands, _outbox) = crate::play::play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.properties.pvp_expert.pending = true;
        mailbox.battle.combat = Some(oteryn_session::ActorCombatState {
            target: Some(oteryn_session::EntityRef {
                identity: [7; 16],
                generation: 1,
            }),
            modes: oteryn_session::FightModes::DEFAULT,
            in_fight: true,
        });
    }
    link.battle_request(Action::Stop);
    assert!(matches!(
        commands.try_recv(),
        Ok(PlayCommand::Battle(CombatCommand::Stop))
    ));
    assert!(lock(&link.mailbox).properties.pvp_expert.pending);
    // Every click goes out; the server answers them in order.
    link.battle_request(Action::Stop);
    assert!(matches!(
        commands.try_recv(),
        Ok(PlayCommand::Battle(CombatCommand::Stop))
    ));
    assert!(commands.try_recv().is_err());
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn target_change_between_context_check_and_submission_refuses_stop()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ActorCombatState, EntityRef, FightModes};
    let (link, mut commands, outbox) = crate::play::play_channel();
    let first = EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    let second = EntityRef {
        identity: [2; 16],
        generation: 1,
    };
    let combat = |target| {
        Some(ActorCombatState {
            target: Some(target),
            modes: FightModes::DEFAULT,
            in_fight: true,
        })
    };
    lock(&link.mailbox).battle.combat = combat(first);
    let was_attacking = lock(&link.mailbox)
        .battle
        .combat
        .is_some_and(|state| state.target == Some(first));
    assert!(was_attacking);
    lock(&link.mailbox).battle.combat = combat(second);
    assert!(!link.request_context_combat(first, was_attacking));
    assert!(commands.try_recv().is_err());
    assert!(link.request_context_combat(second, true));
    let mut commands = outbox.record_queued_combat_wire_for_test(&mut commands)?;
    assert!(matches!(
        commands.try_recv(),
        Ok(PlayCommand::Combat(CombatCommand::Stop))
    ));
    Ok(())
}
