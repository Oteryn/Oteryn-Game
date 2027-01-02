use crate::play::{
    Outbox, PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_session::{ActorVitals, SessionEvent};

pub(in crate::play) fn vitals_events(mailbox: &mut Mailbox, events: &[SessionEvent]) {
    for event in events {
        match event {
            SessionEvent::SpellParametersSelected => {
                mailbox.bar_actions.parameters_selected = true;
            }
            SessionEvent::ActivityScope(delta) => {
                mailbox.bar_actions.parameters_selected = delta.value.selection.contains(
                    &oteryn_session::actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2,
                );
                mailbox.bar_actions.parameter_feedback = None;
                mailbox.bar_actions.house_list = None;
            }
            SessionEvent::ParameterSpellCast { result, position } => {
                let position = mailbox.wire_frame().to_native(*position);
                let (text, effect) =
                    oteryn_client_ui::spell_action_bar::parameter_cast_feedback(result, position);
                let list = house_list(mailbox, result, position);
                // The editor shows the list; a refusal and a list it cannot open are text.
                mailbox.bar_actions.parameter_feedback =
                    list.is_none().then(|| (text, std::time::Instant::now()));
                if list.is_some() {
                    mailbox.bar_actions.house_list = list;
                }
                super::super::feature_0023_presentation::protocol::absorb_visuals(
                    &mut mailbox.pushed.visuals,
                    effect,
                );
            }
            SessionEvent::ActorCooldowns(delta) => {
                mailbox.spell_bar.apply_cooldowns(&delta.value);
            }
            SessionEvent::ActorVitals(delta) => mailbox.apply_death_vitals(delta.value),
            SessionEvent::GiftOfLife { cooldowns, vitals } => {
                mailbox.spell_bar.apply_cooldowns(&cooldowns.value);
                mailbox.apply_death_vitals(vitals.value);
            }
            _ => {}
        }
    }
}

/// The list of the answer as the house editor opens it, in a session that has the houses.
fn house_list(
    mailbox: &Mailbox,
    result: &oteryn_session::actor_spell_v2::ParameterSpellCastResult,
    position: oteryn_session::ActorPosition,
) -> Option<crate::play::feature_0049_house::state::SpellList> {
    use oteryn_session::EntityDetail::{Actor, ActorWithIcons};

    if !mailbox.properties.house.model.selected {
        return None;
    }
    let own = mailbox.bar_actions.own_actor.as_ref();
    let facing = own.and_then(|actor| match actor.detail {
        Actor { direction, .. } | ActorWithIcons { direction, .. } => Some(direction),
        _ => None,
    });
    crate::play::feature_0049_house::state::SpellList::new(
        result.editor.as_ref()?,
        position,
        facing,
    )
}

impl Outbox {
    pub(in crate::play) fn spell_bar_initialize(
        &self,
        cooldowns: Option<oteryn_session::ActorCooldownUpdate>,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.spell_bar = Default::default();
        mailbox.bar_actions.parameters_selected = false;
        mailbox.bar_actions.parameter_feedback = None;
        mailbox.bar_actions.house_list = None;
        if let Some(cooldowns) = cooldowns {
            mailbox.spell_bar.apply_cooldowns(&cooldowns);
        }
    }
    pub(in crate::play) fn vitals(&self, vitals: Option<ActorVitals>) {
        if let Some(vitals) = vitals {
            lock(&self.0).apply_death_vitals(vitals);
        }
    }
}

impl PlayLink {
    #[must_use]
    pub fn actor_vitals(&self) -> Option<ActorVitals> {
        lock(&self.mailbox).vitals
    }
}

impl Outbox {
    pub(in crate::play) fn hotkey_own_actor(
        &self,
        actor: Option<oteryn_session::WorldSpatialEntity>,
    ) {
        let mut mailbox = lock(&self.0);
        let frame = mailbox.wire_frame();
        mailbox.bar_actions.own_actor = actor.map(|mut actor| {
            actor.position = frame.to_native(actor.position);
            actor
        });
    }
}

impl Outbox {
    pub(in crate::play) fn bar_item_cooldowns_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        let state = &mut mailbox.bar_actions;
        state.item_cooldowns_selected = selected;
        state.item_cooldowns.clear();
        state.item_cooldown_read = None;
        state.deferred_presses.clear();
        state.item_cooldown_rejected.clear();
    }
    pub(in crate::play) fn bar_action_scope(&self) -> u64 {
        lock(&self.0).bar_actions.scope
    }
    pub(in crate::play) fn bar_item_cooldowns_result(
        &self,
        scope: u64,
        result: &oteryn_session::GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        let state = &mut mailbox.bar_actions;
        if state.scope != scope {
            return;
        }
        let Some(request) = &mut state.item_cooldown_read else {
            return;
        };
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        let items = accepted
            .then(|| oteryn_client_runtime::action_bar_cooldowns::decode_reply(&result.payload))
            .flatten();
        if let Some(items) = items
            && items
                .iter()
                .map(|item| item.definition)
                .eq(request.definitions.iter().copied())
        {
            let now = std::time::Instant::now();
            for item in items {
                state
                    .item_cooldowns
                    .insert(item.definition, (now, item.remaining_ms));
                state.item_cooldown_rejected.remove(&item.definition);
            }
            request.ready = true;
        } else {
            state
                .item_cooldown_rejected
                .extend(request.definitions.iter().copied());
            state.item_cooldown_read = None;
            let message = match result.status {
                oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay => {
                    "Invalid item cooldown reply. No action sent."
                }
                oteryn_session::CommandStatus::Rejected => {
                    "Item cooldown query was refused. No action sent."
                }
                oteryn_session::CommandStatus::DuplicateOutcomeExpired => {
                    "Item cooldown query result expired. No action sent."
                }
            };
            mailbox.spell_bar.feedback = message.into();
            // The Bevy action hint also shows short-lived spell parameter feedback.
            mailbox.bar_actions.parameter_feedback =
                Some((message.into(), std::time::Instant::now()));
        }
    }
}

/// Sends the cast, or says why it was not sent.
pub(in crate::play) fn send_parameter_cast(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    spell: std::num::NonZeroU32,
    parameter: Option<String>,
) -> bool {
    let message =
        if let Some(command) = oteryn_client_runtime::spell::parameter_cast(spell, parameter) {
            if commands
                .send(crate::combat_input::PlayCommand::Feature(command))
                .is_ok()
            {
                return true;
            }
            "Session unavailable"
        } else {
            "Spell parameter must fit in 128 characters and contain no control characters."
        };
    mailbox.bar_actions.parameter_feedback = Some((message.into(), std::time::Instant::now()));
    false
}

/// The spells that open an access list of the house the character is in.
const HOUSE_LISTS: [&str; 3] = ["aleta grav", "aleta sio", "aleta som"];

/// The parameter of a spell that command 6380 casts from its words alone; `None` for a spell
/// that is cast another way. House lists and Magic Rope return private results with none.
pub(super) fn bare_parameter(mailbox: &Mailbox, words: &str) -> Option<Option<String>> {
    if !mailbox.bar_actions.parameters_selected {
        return None;
    }
    if let Some(own) = kicked_without_name(mailbox, words) {
        return Some(Some(own.to_owned()));
    }
    HOUSE_LISTS
        .iter()
        .chain(&["exani tera"])
        .any(|incantation| incantation.eq_ignore_ascii_case(words))
        .then_some(None)
}

/// The spell of a said text that opens an access list: only command 6380 returns the list, a
/// chat line casts the spell without an answer.
pub(in crate::play) fn spoken_house_list(
    mailbox: &Mailbox,
    text: &str,
) -> Option<std::num::NonZeroU32> {
    let words = text.trim_matches(' ');
    if !mailbox.bar_actions.parameters_selected
        || !HOUSE_LISTS
            .iter()
            .any(|list| list.eq_ignore_ascii_case(words))
    {
        return None;
    }
    let (spell, _) = super::view::spoken_spell(words, mailbox.spell_catalog.catalog.entries())?;
    std::num::NonZeroU32::new(spell.cast_index)
}

/// The own name for "alana sio" without one: it takes the speaker out of the house. The server
/// wants the name.
pub(in crate::play) fn kicked_without_name<'a>(
    mailbox: &'a Mailbox,
    words: &str,
) -> Option<&'a str> {
    let own = mailbox.party.own_character_name.as_str();
    (!own.is_empty() && words.trim_matches(' ').eq_ignore_ascii_case("alana sio")).then_some(own)
}

/// Whether the open chat tab says a text aloud. Chat sends the text of a selected room, private
/// channel or conversation there, where the server casts nothing (it casts spoken Say only).
pub(super) fn local_speech(mailbox: &Mailbox) -> bool {
    use oteryn_client_ui::chat::ChannelTab;
    matches!(
        mailbox.chat.console.current,
        None | Some(ChannelTab::Loot | ChannelTab::ServerLog | ChannelTab::Npc)
    )
}

/// The cast that a text said aloud becomes: command 6380 with the parameter after the words.
fn spoken_parameter(mailbox: &Mailbox, text: &str) -> Option<(std::num::NonZeroU32, String)> {
    if !mailbox.bar_actions.parameters_selected {
        return None;
    }
    let (spell, parameter) =
        super::view::spoken_spell(text, mailbox.spell_catalog.catalog.entries())?;
    let spell = std::num::NonZeroU32::new(spell.cast_index)?;
    Some((spell, parameter?.to_owned()))
}

/// Whether an action sends a chat line, which waits while the server answers the last one.
pub(super) fn waits_for_chat(mailbox: &Mailbox, action: &super::view::BarAction) -> bool {
    let Some(text) = action.sent_text() else {
        return false;
    };
    let aloud =
        matches!(action, super::view::BarAction::ParameterSpell { .. }) || local_speech(mailbox);
    mailbox.chat.pending && !(aloud && spoken_parameter(mailbox, text).is_some())
}

pub(super) fn send_text_cast(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    text: String,
) {
    if local_speech(mailbox)
        && let Some((spell, parameter)) = spoken_parameter(mailbox, &text)
    {
        send_parameter_cast(mailbox, commands, spell, Some(parameter));
    } else {
        crate::play::feature_0007_chat::input::enqueue_hotkey_text(mailbox, commands, text);
    }
}
