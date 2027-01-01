use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::player_report::SanctionSuggestion;
use oteryn_client_ui::player_report::{Intent, Panel};

pub const CONVERSATION_FIELD: usize = 5;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let panel = &mut mailbox.properties.player_report;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match super::protocol::command(panel, intent) {
        Ok(command) => {
            if oteryn_client_ui::player_report::request(panel, command.kind)
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    pub fn player_report_edit(&self, field: usize, value: String) {
        edit(
            &mut lock(&self.mailbox).properties.player_report,
            field,
            value,
        );
    }
    pub fn player_report_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn player_report_open(&self) {
        lock(&self.mailbox).properties.player_report.open = true;
    }
    pub fn player_report_input(&self, events: &[NormalizedInputEvent]) -> bool {
        use oteryn_input_actions::{ButtonState, Modifier, Modifiers};
        if events.iter().any(|event| matches!(event, NormalizedInputEvent::Key {
            code, state: ButtonState::Pressed, modifiers, repeat: false
        } if code.get() == 69 && *modifiers == Modifiers::one(Modifier::Control).with(Modifier::Shift))) {
            self.bug_report_open();
            return true;
        }
        if !oteryn_client_ui::player_report::open_key(events) {
            return false;
        }
        self.player_report_open();
        true
    }
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::player_report::Panel,
    field: usize,
    value: String,
) {
    if panel.pending || value.len() > 7996 {
        return;
    }
    let slot = if field == CONVERSATION_FIELD && panel.named_selected {
        Some(&mut panel.conversation_message)
    } else if value.contains('\0') {
        None
    } else {
        panel.fields.get_mut(field)
    };
    if let Some(slot) = slot {
        if *slot == value {
            return;
        }
        *slot = value;
    }
}

/// "Statement" of the report types that Canary numbers from zero.
const STATEMENT: &str = "1";

impl PlayLink {
    /// Begin a fresh report for the captured, server-named player.
    pub fn rule_violation_open(&self, target: &str) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.player_report;
        if !panel.selected || panel.pending {
            return;
        }
        panel.fields = Default::default();
        panel.fields[2] = target.to_owned();
        panel.suggestion = None;
        panel.conversation_message.clear();
        panel.feedback.clear();
        panel.summary.clear();
        panel.violation_reviewed = None;
        panel.open = true;
    }
    /// As `rule_violation_open`, for a line of the chat. The report has no field for the line
    /// itself, so it opens as a report of a statement with the line in the comment.
    pub fn rule_violation_open_quoting(&self, target: &str, line: &str) {
        self.rule_violation_open(target);
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.player_report;
        if !panel.open || panel.pending || panel.fields[2] != target {
            return;
        }
        if line.trim().is_empty() {
            return;
        }
        panel.fields[1] = STATEMENT.into();
        // Half of the comment stays free for the player's own words.
        let line = line.trim();
        let end = (0..=line.len().min(oteryn_client_runtime::player_report::MAX_COMMENT_BYTES / 2))
            .rev()
            .find(|end| line.is_char_boundary(*end))
            .unwrap_or_default();
        panel.fields[4] = format!("\"{}\" ", line.get(..end).unwrap_or_default());
    }
    pub fn rule_violation_close(&self) {
        lock(&self.mailbox).properties.player_report.open = false;
    }
    pub fn rule_violation_suggest(&self, suggestion: SanctionSuggestion) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.player_report;
        if panel.open && panel.named_selected && !panel.pending {
            panel.suggestion = Some(suggestion);
        }
    }
    pub fn rule_violation_can_send(&self) -> bool {
        self.rule_violation_can_request(Intent::Violation)
    }
    pub fn rule_violation_send(&self) {
        self.rule_violation_request(Intent::Violation);
    }
    pub fn rule_violation_can_request(&self, intent: Intent) -> bool {
        violation_ready(&lock(&self.mailbox).properties.player_report, intent)
    }
    pub fn rule_violation_request(&self, intent: Intent) {
        let mut mailbox = lock(&self.mailbox);
        if violation_ready(&mailbox.properties.player_report, intent) {
            submit(&mut mailbox, &self.commands, intent);
        }
    }
}
fn violation_ready(panel: &Panel, intent: Intent) -> bool {
    panel.open
        && panel.selected
        && !panel.pending
        && super::protocol::command(panel, intent).is_ok()
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_report_selected(&self, selected: bool) {
        lock(&self.0).properties.player_report.selected = selected;
    }
}
