pub use oteryn_client_runtime::hireling::{
    CommandStatus, HirelingCommand, HirelingResponse, hireling,
};
use oteryn_input_actions::{ButtonState, Modifier, NormalizedInputEvent};

pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| {
        matches!(event,
        NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false }
        if code.get() == 11 && modifiers.contains(Modifier::Control)
            && modifiers.contains(Modifier::Shift) && !modifiers.contains(Modifier::Alt)
            && !modifiers.contains(Modifier::Super))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Summon,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HirelingPanel {
    pub selected: bool,
    pub open: bool,
    pub managed_identity: Option<[u8; 16]>,
    pub active: Option<bool>,
    pub target: Option<(u16, u16, i8)>,
    pub pending: Option<HirelingCommand>,
    pub feedback: Option<&'static str>,
}

pub fn request(panel: &mut HirelingPanel, intent: Intent) -> Option<HirelingCommand> {
    let result = if !panel.selected {
        Err(tr!("Hirelings are unavailable in this session"))
    } else if panel.pending.is_some() {
        Err(tr!("Waiting for the server"))
    } else {
        match intent {
            Intent::Refresh => Ok(HirelingCommand(hireling::Request::Query)),
            Intent::Dismiss => Ok(HirelingCommand(hireling::Request::Dismiss)),
            // The session replaces the location with the player's own tile.
            Intent::Summon => {
                let (x, y, floor) = panel.target.unwrap_or_default();
                Ok(HirelingCommand(hireling::Request::Summon { x, y, floor }))
            }
        }
    };
    match result {
        Ok(command) => {
            panel.pending = Some(command);
            panel.feedback = None;
            Some(command)
        }
        Err(message) => {
            panel.feedback = Some(message);
            None
        }
    }
}

pub fn apply_result(panel: &mut HirelingPanel, response: &HirelingResponse) -> bool {
    let Some(command) = panel.pending.take() else {
        return false;
    };
    match (response.status, response.active) {
        (CommandStatus::Accepted | CommandStatus::DuplicateReplay, Some(true))
            if command.0 == hireling::Request::Dismiss =>
        {
            panel.active = Some(true);
            panel.feedback = Some(refusal_text());
            false
        }
        (CommandStatus::Accepted | CommandStatus::DuplicateReplay, Some(active))
            if active || !matches!(command.0, hireling::Request::Summon { .. }) =>
        {
            panel.active = Some(active);
            panel.feedback = Some(tr!("The server confirmed the hireling status"));
            true
        }
        // Older servers reported a refused summon as an accepted inactive reply.
        (CommandStatus::Rejected, _)
        | (CommandStatus::Accepted | CommandStatus::DuplicateReplay, Some(false)) => {
            panel.feedback = Some(refusal_text());
            false
        }
        _ => {
            panel.feedback = Some(tr!("The server returned an invalid hireling response"));
            false
        }
    }
}

fn refusal_text() -> &'static str {
    tr!("The server refused the hireling request")
}

pub fn panel_text(panel: &HirelingPanel) -> String {
    if panel.active != Some(true) && panel.feedback == Some(refusal_text()) {
        return refusal_text().to_owned();
    }
    let status = match panel.active {
        Some(true) => tr!("Banker hireling: summoned"),
        Some(false) => tr!("Banker hireling: dismissed"),
        None => tr!("Banker hireling: status unknown"),
    };
    let mut text = status.to_owned();
    if panel.pending.is_some() {
        text.push_str(tr!("\r\nWaiting for the server…"));
    }
    if let Some(feedback) = panel.feedback {
        text.push_str("\r\n");
        text.push_str(feedback);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_input_actions::{KeyCode, Modifiers};

    #[test]
    fn ctrl_shift_h_opens_panel() -> Result<(), Box<dyn std::error::Error>> {
        let events = [NormalizedInputEvent::Key {
            code: KeyCode::new(11)?,
            state: ButtonState::Pressed,
            repeat: false,
            modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
        }];
        assert!(open_key(&events));
        Ok(())
    }

    #[test]
    fn requests_use_the_codec_and_refusals_are_visible() {
        let mut panel = HirelingPanel {
            selected: true,
            target: Some((7, 9, 1)),
            ..Default::default()
        };
        let Some(command) = request(&mut panel, Intent::Summon) else {
            return;
        };
        assert_eq!(
            hireling::Request::decode(&command.0.encode()),
            Some(command.0)
        );
        assert!(!apply_result(
            &mut panel,
            &HirelingResponse {
                status: CommandStatus::Rejected,
                active: None
            }
        ));
        assert!(panel_text(&panel).contains("refused"));
    }

    #[test]
    fn dismiss_reply_with_active_hireling_reports_refusal() {
        for status in [CommandStatus::Accepted, CommandStatus::DuplicateReplay] {
            let mut panel = HirelingPanel {
                selected: true,
                ..Default::default()
            };
            assert!(request(&mut panel, Intent::Dismiss).is_some());
            assert!(!apply_result(
                &mut panel,
                &HirelingResponse {
                    status,
                    active: Some(true),
                },
            ));
            assert_eq!(panel.active, Some(true));
            assert!(panel.pending.is_none());
            let text = panel_text(&panel);
            assert!(text.contains("summoned"));
            assert!(text.contains("refused"));
        }
    }

    #[test]
    fn accepted_status_updates_plain_text() {
        let mut panel = HirelingPanel {
            selected: true,
            ..Default::default()
        };
        assert!(request(&mut panel, Intent::Refresh).is_some());
        assert!(apply_result(
            &mut panel,
            &HirelingResponse {
                status: CommandStatus::Accepted,
                active: Some(true)
            }
        ));
        assert!(panel_text(&panel).contains("summoned"));
    }
}
