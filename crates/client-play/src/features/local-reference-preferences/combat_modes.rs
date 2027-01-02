//! The fight, chase, secure and PvP mode a character last played with. They are asked from the
//! server again when the character enters the game, as the reference client does.
use super::*;
use crate::combat_input::{CombatCommand, PlayCommand};
use crate::play::feature_local_reference_preferences::settings::SavedCombatModes;
use oteryn_client_runtime::pvp_expert::ExpertFightModes;
use oteryn_session::{ChaseMode, FightMode, FightModes};

/// The play session (by its mailbox) whose modes were restored, and the modes last seen there.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    session: usize,
    modes: SavedCombatModes,
}

fn saved(modes: FightModes, expert: Option<ExpertFightModes>) -> SavedCombatModes {
    SavedCombatModes {
        fight: modes.fight_mode as u8,
        chase: modes.chase as u8,
        secure: modes.secure,
        expert: expert.map(|state| state.expert as u8),
    }
}

fn wire(saved: SavedCombatModes) -> Option<FightModes> {
    Some(FightModes {
        fight_mode: match saved.fight {
            1 => FightMode::Offensive,
            2 => FightMode::Balanced,
            3 => FightMode::Defensive,
            _ => return None,
        },
        chase: match saved.chase {
            1 => ChaseMode::Stand,
            2 => ChaseMode::Chase,
            _ => return None,
        },
        secure: saved.secure,
    })
}

impl SettingsState {
    pub fn sync_combat_modes(&mut self, link: &crate::play::PlayLink) {
        #[cfg(bevy_shell)]
        if self.preference_transfer_pending() {
            return;
        }
        if self.character.is_none() {
            return;
        }
        let session = std::sync::Arc::as_ptr(&link.mailbox) as usize;
        let live = {
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            let expert = &mailbox.properties.pvp_expert;
            if mailbox.battle.pending || expert.pending || mailbox.world_input_blocked() {
                return;
            }
            if expert.selected {
                expert
                    .confirmed
                    .map(|state| saved(state.modes, Some(state)))
            } else {
                mailbox.battle.combat.map(|state| saved(state.modes, None))
            }
        };
        let Some(live) = live else { return };
        match self.combat_modes_seen {
            Some(seen) if seen.session == session => {
                if seen.modes == live {
                    return;
                }
                self.combat_modes_seen = Some(Seen {
                    session,
                    modes: live,
                });
                let kept = SavedCombatModes {
                    // A session without expert modes keeps the last PvP mode.
                    expert: live
                        .expert
                        .or(self.preferences.combat_modes.and_then(|modes| modes.expert)),
                    ..live
                };
                if self.preferences.combat_modes != Some(kept) {
                    let mut preferences = self.preferences.clone();
                    preferences.combat_modes = Some(kept);
                    self.apply(preferences);
                }
            }
            // The character entered the game: its own modes go out once.
            _ => {
                self.combat_modes_seen = Some(Seen {
                    session,
                    modes: live,
                });
                if let Some(modes) = self.preferences.combat_modes {
                    restore(link, modes, live);
                }
            }
        }
    }
}

fn restore(link: &crate::play::PlayLink, modes: SavedCombatModes, live: SavedCombatModes) {
    let Some(wanted) = wire(modes) else { return };
    if let Some(expert) = live.expert {
        let expert = modes.expert.unwrap_or(expert);
        let target = SavedCombatModes {
            expert: Some(expert),
            ..modes
        };
        if target == live {
            return;
        }
        for (field, value) in [modes.fight, modes.chase, u8::from(modes.secure), expert]
            .into_iter()
            .enumerate()
        {
            link.pvp_expert_edit(field, value.to_string());
        }
        link.pvp_expert_request(oteryn_client_ui::pvp_expert::Intent::Apply);
    } else if wire(live) != Some(wanted) {
        let command = CombatCommand::Modes(wanted);
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        // The battle panel owns the answer like any other mode button.
        mailbox.battle.pending = true;
        mailbox.battle.pending_command = Some(command);
        if link.commands.send(PlayCommand::Battle(command)).is_err() {
            mailbox.battle.pending = false;
            mailbox.battle.pending_command = None;
        } else {
            mailbox.battle.sending(command);
        }
    }
}
