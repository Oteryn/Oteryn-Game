use super::*;
pub fn request(panel: &mut BattlePanel, action: Action) -> Option<CombatCommand> {
    // Every click goes out; the server answers them in order.
    let state = panel.shown().filter(|_| !panel.shutdown)?;
    let command = match action {
        Action::Attack(target) => panel
            .rows
            .iter()
            .any(|e| e.entity == target)
            .then_some(CombatCommand::Attack(target)),
        Action::Stop => Some(CombatCommand::Stop),
        Action::Fight(fight_mode) => Some(CombatCommand::Modes(FightModes {
            fight_mode,
            ..state.modes
        })),
        Action::Chase(chase) => Some(CombatCommand::Modes(FightModes {
            chase,
            ..state.modes
        })),
    };
    if let Some(command) = command {
        panel.pending = true;
        panel.pending_command = Some(command);
        panel.sending(command);
    }
    command
}

/// Ctrl+B toggles the battle panel; Ctrl+I remains available to inventory.
pub fn toggle_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("0017-battle-toggle", events)
}
