use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    feature_0040_guild::input::request_locked,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::guildhall::GuildhallLeadershipIntent;
use oteryn_client_ui::{
    guild,
    guildhall::{Intent, Panel, leadership_guild, successors},
};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit_form(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
) {
    let panel = &mut mailbox.properties.guildhall;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    match action {
        0 => {
            let guild = &mailbox.guild;
            let mut members = successors(guild);
            let next = panel
                .selected_successor(guild)
                .and_then(|selected| {
                    members.find(|member| member.character == selected.character)?;
                    members.next()
                })
                .or_else(|| successors(guild).next());
            panel.successor =
                leadership_guild(guild)
                    .zip(next)
                    .map(|(own, member)| GuildhallLeadershipIntent {
                        guild: own.guild,
                        successor: member.character,
                        expected_revision: own.revision,
                    });
            if panel.successor.is_some() {
                panel.feedback.clear();
            }
        }
        1 => {
            let Some(choice) = panel
                .successor
                .filter(|_| panel.selected_successor(&mailbox.guild).is_some())
            else {
                panel.feedback = "Choose a vice leader from the confirmed roster".into();
                return;
            };
            if send(panel, commands, choice) {
                panel.successor = None;
                // The Guild query runs after the transfer reply. It reconciles the rank and
                // roster after acceptance or a refusal caused by a concurrent guild change.
                mailbox.guild.roster_revision = None;
                request_locked(mailbox, commands, guild::Intent::RefreshOwn);
            }
        }
        2 => {
            panel.successor = None;
            request_locked(mailbox, commands, guild::Intent::RefreshOwn);
        }
        _ => panel.feedback = "Unknown guildhall action".into(),
    }
}

/// Supports callers that already supply explicit transfer parameters.
fn submit(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, intent: Intent) {
    let panel = &mut mailbox.properties.guildhall;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    // Validate every submitted field before producing any command, including unused fields.
    if panel
        .fields
        .iter()
        .any(|value| !oteryn_client_ui::modal_dialogs::TextEditor::accepts(value, 512))
    {
        panel.feedback =
            "A form field exceeds its UTF-8 byte limit or contains invalid text".into();
        return;
    }
    let Intent::Transfer = intent;
    let request = (|| {
        let uuid = crate::play::feature_0115_mail::protocol::uuid;
        Ok::<_, String>(GuildhallLeadershipIntent {
            guild: uuid(&panel.fields[0])?,
            successor: uuid(&panel.fields[1])?,
            expected_revision: panel.fields[2]
                .trim()
                .parse()
                .map_err(|_| tr!("Enter a positive guild revision"))?,
        })
    })();
    match request {
        Ok(request) => {
            send(panel, commands, request);
        }
        Err(message) => panel.feedback = message,
    }
}

fn send(
    panel: &mut Panel,
    commands: &UnboundedSender<PlayCommand>,
    request: GuildhallLeadershipIntent,
) -> bool {
    let command = match super::protocol::command(request) {
        Ok(command) => command,
        Err(message) => {
            panel.feedback = message;
            return false;
        }
    };
    if !oteryn_client_ui::guildhall::request(panel, command.kind) {
        return false;
    }
    if commands.send(PlayCommand::Feature(command)).is_err() {
        panel.failed(tr!("The session has ended"));
        return false;
    }
    true
}

impl PlayLink {
    pub fn guildhall_edit(&self, field: usize, value: String) {
        edit(&mut lock(&self.mailbox).properties.guildhall, field, value);
    }
    pub fn guildhall_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn guildhall_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(
            crate::play::activity_scope::PanelRead::Guildhall,
            &self.commands,
            |mailbox, commands| {
                if mailbox.properties.guildhall.selected && mailbox.guild.own.is_none() {
                    request_locked(mailbox, commands, guild::Intent::RefreshOwn);
                }
            },
        );
    }
    /// The leader chose this vice leader in the list; the transfer itself is a separate request.
    pub fn guildhall_choose(&self, character: [u8; 16]) {
        let mut mailbox = lock(&self.mailbox);
        let mailbox = &mut *mailbox;
        let chosen = leadership_guild(&mailbox.guild)
            .zip(successors(&mailbox.guild).find(|member| member.character == character))
            .map(|(own, member)| GuildhallLeadershipIntent {
                guild: own.guild,
                successor: member.character,
                expected_revision: own.revision,
            });
        let panel = &mut mailbox.properties.guildhall;
        if panel.pending || chosen.is_none() {
            return;
        }
        panel.successor = chosen;
        panel.feedback.clear();
    }
    pub fn guildhall_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::guildhall::open_key(events) {
            return false;
        }
        self.guildhall_open();
        true
    }
}

fn edit(panel: &mut Panel, field: usize, value: String) {
    if panel.pending {
        return;
    }
    // Retain rejected input so a later submit cannot send the previous stored value.
    if let Some(slot) = panel.fields.get_mut(field) {
        if *slot == value {
            return;
        }
        *slot = value;
    }
}
