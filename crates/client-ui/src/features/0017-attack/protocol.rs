use super::*;
use oteryn_client_runtime::attack::EntityDetail;

/// A state that follows an accepted command arrives well within this time, or never: the
/// target may be gone already.
const STATE_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

fn apply(state: &mut ActorCombatState, command: CombatCommand) {
    match command {
        CombatCommand::Attack(target) => state.target = Some(target),
        CombatCommand::Stop => state.target = None,
        CombatCommand::Modes(modes) => state.modes = modes,
        _ => {}
    }
}

impl BattlePanel {
    /// The combat state the player sees: the target and the modes of the last click at once,
    /// as OTClient, until the server's answer confirms or refuses them.
    #[must_use]
    pub fn shown(&self) -> Option<ActorCombatState> {
        let mut state = self.combat?;
        let accepted = self
            .accepted
            .iter()
            .filter(|(_, since)| since.elapsed() < STATE_WAIT)
            .map(|(command, _)| *command);
        for command in accepted.chain(self.sent.iter().copied()) {
            apply(&mut state, command);
        }
        Some(state)
    }

    /// The command goes to the server.
    pub fn sending(&mut self, command: CombatCommand) {
        self.sent.push_back(command);
    }

    /// The server answered the command, or it was never sent.
    pub fn answered(&mut self, command: CombatCommand, accepted: bool) {
        // Its state was here already. An equal command behind it still waits for its own answer.
        if let Some(index) = self.applied.iter().position(|done| *done == command) {
            self.applied.remove(index);
            return;
        }
        let Some(index) = self.sent.iter().position(|sent| *sent == command) else {
            return;
        };
        self.sent.remove(index);
        if accepted {
            self.accepted.push((command, std::time::Instant::now()));
        }
    }

    /// Whether the server took an attack on this target and its state is still on the way.
    #[must_use]
    pub fn accepted_attack(&self, target: EntityRef) -> bool {
        self.accepted
            .iter()
            .any(|(command, _)| *command == CombatCommand::Attack(target))
    }

    /// Takes the server's combat state.
    pub fn take_state(&mut self, state: Option<ActorCombatState>) {
        let key = |state: Option<ActorCombatState>| state.map(|state| (state.target, state.modes));
        if key(state) != key(self.combat) {
            let made_by = |command: &CombatCommand| {
                state.is_some_and(|state| {
                    let mut after = state;
                    apply(&mut after, *command);
                    after == state
                })
            };
            let answered = self.accepted.iter().any(|(command, _)| made_by(command));
            self.accepted.clear();
            // The state can be here before the answer to the command that made it.
            if !answered
                && let Some(done) = self.sent.iter().position(made_by)
                && let Some(command) = self.sent.remove(done)
            {
                self.applied.push_back(command);
            }
        }
        self.combat = state;
    }

    /// No answer will come any more.
    pub fn forget_requests(&mut self) {
        self.pending = false;
        self.pending_command = None;
        self.sent.clear();
        self.applied.clear();
        self.accepted.clear();
    }

    pub fn replace_entities(&mut self, entities: &[WorldSpatialEntity], own_floor: Option<i16>) {
        let mut visible: std::collections::BTreeMap<_, _> = entities
            .iter()
            .filter(|e| {
                // The dead leave the list, as in OTClient's `battle.lua`.
                Some(e.position.floor) == own_floor
                    && !matches!(
                        e.detail,
                        EntityDetail::Actor {
                            health_percent: 0,
                            ..
                        } | EntityDetail::ActorWithIcons {
                            health_percent: 0,
                            ..
                        }
                    )
                    && matches!(
                        e.kind,
                        EntityKind::Player | EntityKind::Creature | EntityKind::Npc
                    )
            })
            .map(|row| (row.entity, *row))
            .collect();
        self.visible_actors.retain_mut(|row| {
            if let Some(updated) = visible.remove(&row.entity) {
                *row = updated;
                true
            } else {
                false
            }
        });
        self.visible_actors.extend(
            entities
                .iter()
                .filter_map(|row| visible.remove(&row.entity)),
        );
        self.rows = self
            .visible_actors
            .iter()
            .copied()
            .filter(|row| row.kind != EntityKind::Npc)
            .collect();
    }
}

/// The registered read-only metadata command path for battle filters.
pub fn metadata_request(
    state: &mut super::PlayerMetadataState,
    visible: &[oteryn_client_runtime::combat::EntityRef],
    now: std::time::Instant,
) -> Option<oteryn_client_runtime::server_mechanic::ServerMechanicCommand> {
    super::metadata::request(state, visible, now)
}
