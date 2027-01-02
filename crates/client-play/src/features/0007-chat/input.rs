use crate::combat_input::{ChatCompletion, PlayCommand};
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::chat::{ChatIntent, ChatSpeechMode};
use oteryn_client_ui::chat::{Mode, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;
#[cfg(bevy_shell)]
pub struct ChatSubmission {
    pub completion: ChatCompletion,
    pub scope: u64,
    pub retained: String,
}

impl PlayLink {
    pub fn chat_text(&self, text: String) {
        self.chat_composer(true, text);
    }
    pub fn chat_request(&self, mode: Mode, recipient: &str) {
        enqueue(&mut lock(&self.mailbox), &self.commands, mode, recipient);
    }
    #[cfg(bevy_shell)]
    pub fn submit_chat_composer(
        &self,
        mode: Mode,
        text: &str,
        drafts: u64,
    ) -> Option<ChatSubmission> {
        let mut mailbox = lock(&self.mailbox);
        // `drafts` is the count the editor's text belongs to: a text the server's channel close
        // discarded since then is not sent.
        if mailbox.chat.console.drafts != drafts {
            return None;
        }
        mailbox.chat.text = text.to_owned();
        super::super::feature_0233_player_typing::input::composer(
            &mut mailbox,
            &self.commands,
            true,
        );
        let completion = ChatCompletion::default();
        // The session sends the lines in order, so a second one does not wait for the answer.
        let waiting = std::mem::take(&mut mailbox.chat.pending);
        if !enqueue_message(&mut mailbox, &self.commands, mode, "", Some(&completion)) {
            mailbox.chat.pending |= waiting;
            mailbox.chat.console.refusals = mailbox.chat.console.refusals.wrapping_add(1);
            return None;
        }
        let retained = if mailbox.chat.text.starts_with('*') && mailbox.chat.text != text {
            mailbox.chat.text.clone()
        } else {
            String::new()
        };
        Some(ChatSubmission {
            completion,
            scope: mailbox.chat.scope,
            retained,
        })
    }

    pub fn chat_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::chat::default_channel_key(events) {
            self.chat_console_tab(oteryn_client_ui::chat::ConsoleTab::All);
            self.open_chat();
            return true;
        }
        let off =
            lock(&self.mailbox).chat.console.mode == oteryn_client_ui::chat::ComposerMode::Off;
        let keypad = oteryn_client_ui::chat::temporary_mode_key(events);
        if keypad || off && oteryn_client_ui::chat::enter_key(events) {
            if off {
                self.chat_set_mode(oteryn_client_ui::chat::ComposerMode::On);
            }
            self.open_chat();
            return true;
        }
        if !oteryn_client_ui::chat::open_key(events) {
            return false;
        }
        self.open_chat();
        true
    }
    /// The text that a hotkey or an action button puts into the input for the player to send.
    pub fn take_chat_insert(&self) -> Option<String> {
        lock(&self.mailbox).custom_chat_paste.take()
    }

    pub fn open_chat(&self) {
        // Reopening the console refreshes opt-in current levels immediately.
        let display = {
            let mut mailbox = lock(&self.mailbox);
            if !mailbox.chat.open {
                mailbox.chat.console.close();
            }
            mailbox.chat.console.display
        };
        if let Err(message) = self.console_display(display) {
            lock(&self.mailbox).chat.feedback = Some(message.into());
        }
        lock(&self.mailbox).chat.open = true;
    }
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    mode: Mode,
    recipient: &str,
) {
    enqueue_message(mailbox, commands, mode, recipient, None);
}

fn enqueue_message(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    mode: Mode,
    recipient: &str,
    completion: Option<&ChatCompletion>,
) -> bool {
    if let Some(queued) =
        super::super::feature_0036_chat_guild_room::input::setmotd(mailbox, commands)
    {
        if let Some(completion) = completion {
            completion.finish(queued);
        }
        return queued;
    }
    // A line of a hotkey is said aloud, whatever tab is open.
    if let Some(completion) = completion
        && let Some(sent) =
            super::super::feature_0003_npc_service::input::composer(mailbox, commands)
    {
        if sent {
            super::super::feature_0233_player_typing::input::composer(mailbox, commands, false);
        }
        completion.finish(sent);
        return sent;
    }
    if let Some(guest) = oteryn_client_ui::chat_guild_guest::request(&mut mailbox.chat) {
        let Some((guild, text)) = guest else {
            return false;
        };
        return send_composer(
            mailbox,
            commands,
            PlayCommand::ChatGuildGuest {
                guild,
                text,
                completion: completion.cloned(),
            },
        );
    }
    // A selected channel tab receives the composer text; the fixed tabs use the speech modes.
    let intent = if mailbox.chat.console.current.is_some() {
        oteryn_client_ui::chat::channel_request(&mut mailbox.chat, mode)
    } else {
        request(&mut mailbox.chat, mode, recipient)
    };
    let Some(mut intent) = intent else {
        return false;
    };
    if let ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text,
    } = &intent
        && let Some(spell) =
            super::super::feature_local_spell_action_bar::protocol::spoken_house_list(mailbox, text)
    {
        // No chat line is sent, so none is answered.
        mailbox.chat.pending = false;
        super::super::feature_0233_player_typing::input::composer(mailbox, commands, false);
        let sent = super::super::feature_local_spell_action_bar::protocol::send_parameter_cast(
            mailbox, commands, spell, None,
        );
        if sent {
            mailbox.chat.console.sent();
        } else {
            mailbox.chat.feedback = Some(tr!("The session has ended").into());
        }
        if let Some(completion) = completion {
            completion.finish(sent);
        }
        return sent;
    }
    if let ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text,
    } = &mut intent
        && let Some(own) =
            super::super::feature_local_spell_action_bar::protocol::kicked_without_name(
                mailbox, text,
            )
    {
        *text = format!("alana sio \"{own}\"");
    }
    let command = match completion {
        Some(completion) => PlayCommand::ChatComposer(intent, completion.clone()),
        None => PlayCommand::ChatPublic(intent),
    };
    send_composer(mailbox, commands, command)
}

fn send_composer(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: PlayCommand,
) -> bool {
    super::super::feature_0233_player_typing::input::composer(mailbox, commands, false);
    if commands.send(command).is_err() {
        mailbox.chat.pending = false;
        mailbox.chat.feedback = Some(tr!("The session has ended").into());
        return false;
    }
    mailbox.chat.console.sent();
    true
}

pub(in crate::play) fn enqueue_hotkey_text(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    text: String,
) {
    use oteryn_client_ui::chat::ComposerMode;

    let draft = std::mem::replace(&mut mailbox.chat.text, text);
    let mode = mailbox.chat.console.mode;
    if matches!(mode, ComposerMode::Off | ComposerMode::Auto) {
        mailbox.chat.console.mode = ComposerMode::Temporary;
    }
    enqueue(mailbox, commands, Mode::Say, "");
    mailbox.chat.text = draft;
    mailbox.chat.console.mode = mode;
}

/// The native composer uses the same destination precedence as `enqueue`.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn composer_enabled(
    panel: &oteryn_client_ui::chat::ChatPanel,
    mode: Mode,
) -> bool {
    panel.console.current.is_some()
        || mode != Mode::Guild
        || oteryn_client_ui::chat_guild_room::available(panel)
}
