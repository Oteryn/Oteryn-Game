#[path = "../0590-player-trade-artwork/protocol.rs"]
mod artwork;
#[path = "../0590-player-trade-artwork/view.rs"]
mod artwork_view;
pub use artwork::apply_projection;
pub use artwork_view::offer_artwork;
pub use oteryn_client_runtime::player_trade::*;
use oteryn_input_actions::{ButtonState, Modifier, NormalizedInputEvent};

/// The direct-player-trade panel opens on the chord the player binds (no default key).
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| matches!(event, NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false } if code.get() == 23 && modifiers.contains(Modifier::Control) && !modifiers.contains(Modifier::Alt) && !modifiers.contains(Modifier::Shift) && !modifiers.contains(Modifier::Super)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Offer { partner: EntityRef, item: u64 },
    Accept,
    Cancel,
    LookOwn,
    LookCounter,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerTradePanel {
    pub selected: bool,
    pub open: bool,
    pub show_requested: bool,
    pub pending: bool,
    pub state: Option<player_trade::State>,
    pub feedback: Option<&'static str>,
    /// Exact live handles supplied by world interaction for the Offer action.
    pub offer: Option<(EntityRef, u64)>,
    pub partner: Option<EntityRef>,
    pub items: picker::TradeItems,
    pub context_pointer: Option<(i32, i32)>,
}

pub fn request(panel: &mut PlayerTradePanel, intent: Intent) -> Option<PlayerTradeCommand> {
    if !panel.selected || panel.pending || panel.items.pending {
        return None;
    }
    let wire = match intent {
        Intent::Offer { partner, item } => player_trade::Intent::Offer { partner, item },
        Intent::Cancel => player_trade::Intent::Cancel,
        Intent::Accept | Intent::LookOwn | Intent::LookCounter => {
            let trade_id = panel.state.as_ref().and_then(|state| state.trade_id);
            let Some(trade_id) = trade_id else {
                panel.feedback = Some(tr!("No active trade"));
                return None;
            };
            match intent {
                Intent::Accept => player_trade::Intent::Accept { trade_id },
                Intent::LookOwn => player_trade::Intent::Look {
                    trade_id,
                    counter_offer: false,
                },
                Intent::LookCounter => player_trade::Intent::Look {
                    trade_id,
                    counter_offer: true,
                },
                Intent::Offer { .. } | Intent::Cancel => return None,
            }
        }
    };
    let command = PlayerTradeCommand::new(wire)?;
    panel.pending = true;
    panel.feedback = None;
    Some(command)
}

pub fn apply_result(panel: &mut PlayerTradePanel, response: &PlayerTradeResponse) {
    panel.pending = false;
    if let Some(state) = &response.state {
        panel.state = Some(state.clone());
    }
    let message = match response.result {
        player_trade::ResultCode::NotSupported => {
            tr!("This trade action is unavailable in this session.")
        }
        player_trade::ResultCode::Rejected => tr!("The server refused the trade action."),
        player_trade::ResultCode::Stale => {
            tr!("The trade offer changed or is no longer available.")
        }
        result => result.message(),
    };
    panel.feedback = if !message.is_empty() {
        Some(message)
    } else if matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        None
    } else {
        Some(tr!("The server refused the trade action."))
    };
}

pub use view::{panel_text, status_text};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_all_wire_actions_and_applies_refusal() -> Result<(), &'static str> {
        let mut panel = PlayerTradePanel {
            selected: true,
            state: Some(player_trade::State {
                trade_id: Some([3; 16]),
                partner: Some(EntityRef {
                    identity: [4; 16],
                    generation: 1,
                }),
                own: Some(player_trade::Offer {
                    appearance_id: None,
                    definition: 10,
                    count: 1,
                    sub_type: 0,
                }),
                phase: 1,
                reason: 0,
                ..Default::default()
            }),
            ..Default::default()
        };
        for intent in [
            Intent::Accept,
            Intent::Cancel,
            Intent::LookOwn,
            Intent::LookCounter,
        ] {
            assert!(request(&mut panel, intent).is_some());
            panel.pending = false;
        }
        assert!(
            request(
                &mut panel,
                Intent::Offer {
                    partner: EntityRef {
                        identity: [5; 16],
                        generation: 2
                    },
                    item: 7
                }
            )
            .is_some()
        );
        apply_result(
            &mut panel,
            &PlayerTradeResponse {
                status: CommandStatus::Accepted,
                result: player_trade::ResultCode::TooFar,
                state: Some(player_trade::State::default()),
            },
        );
        if !panel_text(&panel).contains("Move closer") {
            return Err("refusal missing");
        }
        Ok(())
    }
}

mod input;
#[path = "state/picker.rs"]
pub mod picker;
mod protocol;
mod state;
mod view;
