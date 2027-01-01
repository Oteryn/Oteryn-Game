use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        mailbox::{Mailbox, lock, logout::unsent::Fate},
    },
};
use oteryn_client_runtime::{
    charm_progression::{COMMAND_TYPE_CHARM_PROGRESSION, catalogue as wire},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::charm_progression::{
    Panel,
    catalogue::{drop_rows, text_rows},
};
use oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1;
use tokio::sync::mpsc::UnboundedSender;

/// The next creature page is asked for at most this many times.
const INDEX_TRIES: u8 = 2;

impl PlayLink {
    /// Asks for the next page of the creature list; says whether it did. It runs beside the
    /// player's own requests and never blocks them.
    pub fn bestiary_index_request(&self) -> bool {
        load_index(&mut lock(&self.mailbox), &self.commands)
    }
    /// Asks for the Animus Masteries of the creatures of this category, page after page. It runs
    /// beside the player's own requests, as the creature list does.
    pub fn bestiary_animus_list_request(&self, category: &str) {
        let mut mailbox = lock(&self.mailbox);
        let catalogue = &mut mailbox.properties.charm_progression.catalogue;
        let Some(request) = catalogue.animus_list_request(category) else {
            return;
        };
        let sent = wire::encode_request(request).is_ok_and(|payload| {
            self.commands
                .send(PlayCommand::Feature(FeatureCommand {
                    capability: CAPABILITY_ANIMUS_MASTERY_XP_V1,
                    kind: wire::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY,
                    payload,
                }))
                .is_ok()
        });
        if !sent {
            catalogue.animus_list.pending = None;
        }
    }
    /// Opens the page of this creature.
    pub fn bestiary_detail_request(&self, race: u16) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.charm_progression;
        if panel.pending {
            return;
        }
        panel.fields[1] = race.to_string();
        panel.catalogue.clear_detail();
        submit(&mut mailbox, &self.commands, race, 0);
    }
    /// Asks for the loot after the part of the detail that has arrived.
    pub fn bestiary_loot_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        let catalogue = &mailbox.properties.charm_progression.catalogue;
        if let (Some(card), Some(after)) = (&catalogue.detail_card, catalogue.next_loot) {
            let race = card.race;
            submit(&mut mailbox, &self.commands, race, after);
        }
    }
    /// Opens the Bestiary on the creature of this name.
    pub fn tracked_creature_open(&self, name: &str) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.charm_progression;
        panel.open = true;
        panel.catalogue.index_refusals = 0;
        panel.catalogue.target = Some(name.into());
    }
    /// The creature another window asked to show, once.
    pub fn bestiary_target_take(&self) -> Option<String> {
        lock(&self.mailbox)
            .properties
            .charm_progression
            .catalogue
            .target
            .take()
    }
}

fn load_index(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) -> bool {
    let panel = &mut mailbox.properties.charm_progression;
    let catalogue = &mut panel.catalogue;
    if !panel.selected
        || catalogue.complete
        || catalogue.index_pending.is_some()
        || catalogue.index_refusals >= INDEX_TRIES
    {
        return false;
    }
    let after = catalogue.cards.last().map_or(0, |card| card.race);
    let Ok(payload) = wire::encode_echo_request(index_request(after)) else {
        catalogue.index_refusals = INDEX_TRIES;
        return false;
    };
    let sent = commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: 67,
            kind: COMMAND_TYPE_CHARM_PROGRESSION,
            payload,
        }))
        .is_ok();
    if sent {
        catalogue.index_pending = Some(after);
    } else {
        catalogue.index_refusals = INDEX_TRIES;
    }
    sent
}

fn index_request(after: u16) -> wire::Request {
    wire::Request {
        after,
        race: 0,
        category: 0,
    }
}

/// Takes the answer to a page of the creature list, which no player request shares.
pub(in crate::play) fn apply_index(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) -> bool {
    if command.kind != COMMAND_TYPE_CHARM_PROGRESSION
        || command.payload.starts_with(&wire::quick_loot::PREFIX)
    {
        return false;
    }
    let Some(request) = wire::decode_request(&command.payload)
        .ok()
        .filter(|request| request.race == 0)
    else {
        return false;
    };
    let catalogue = &mut panel.catalogue;
    if catalogue.index_pending != Some(request.after) {
        return true;
    }
    catalogue.index_pending = None;
    let page = crate::play::feature_0115_mail::protocol::accepted(result)
        .then(|| wire::decode_page(&result.payload).ok())
        .flatten()
        .filter(|page| {
            page.cards
                .first()
                .is_none_or(|card| card.race > request.after)
                && page
                    .next
                    .is_none_or(|next| page.cards.last().is_some_and(|card| card.race == next))
        });
    let Some(page) = page else {
        catalogue.index_refusals += 1;
        if catalogue.index_refusals >= INDEX_TRIES {
            panel.feedback = "The server refused the creature catalogue request".into();
        }
        return true;
    };
    catalogue.index_refusals = 0;
    catalogue.complete = page.next.is_none();
    catalogue.categories = page.categories;
    std::sync::Arc::make_mut(&mut catalogue.cards).extend(page.cards);
    true
}

/// Asks for the identity of a creature whose loot was asked for. It runs beside the player's own
/// requests and never blocks them.
fn load_key(panel: &mut Panel, commands: &UnboundedSender<PlayCommand>, race: u16) {
    let catalogue = &mut panel.catalogue;
    if catalogue.tracker_keys.contains_key(&race) || catalogue.keys_pending.contains(&race) {
        return;
    }
    let request = wire::Request {
        after: 0,
        race,
        category: 0,
    };
    if let Ok(payload) = wire::encode_tracker_detail_request(request)
        && commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: 67,
                kind: COMMAND_TYPE_CHARM_PROGRESSION,
                payload,
            }))
            .is_ok()
    {
        catalogue.keys_pending.insert(race);
    }
}

/// Ends the request for a creature's identity that this command made; false for every other
/// command. Without an answer the creature asks again when it is opened the next time.
pub(in crate::play) fn key_ended(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: Option<&GatedCommandResult>,
) -> bool {
    if command.kind != COMMAND_TYPE_CHARM_PROGRESSION
        || !wire::requests_tracker_detail(&command.payload)
    {
        return false;
    }
    let Ok(request) = wire::decode_request(&command.payload) else {
        return false;
    };
    let catalogue = &mut panel.catalogue;
    if !catalogue.keys_pending.remove(&request.race) {
        return false;
    }
    let page = result
        .filter(|result| crate::play::feature_0115_mail::protocol::accepted(result))
        .and_then(|result| wire::decode_page(&result.payload).ok());
    for card in page.into_iter().flat_map(|page| page.cards) {
        if let Some(key) = card.tracker_key.filter(|_| card.race == request.race) {
            catalogue.tracker_keys.insert(card.race, key);
        }
    }
    true
}

/// Ends a page of the creature list that got no answer. An unanswered page counts as a try, so
/// the open window cannot ask for it for ever. False for every other request.
pub(in crate::play) fn index_dropped(
    panel: &mut Panel,
    command: &FeatureCommand,
    unanswered: bool,
) -> bool {
    if command.kind != COMMAND_TYPE_CHARM_PROGRESSION
        || command.payload.starts_with(&wire::quick_loot::PREFIX)
    {
        return false;
    }
    let Some(request) = wire::decode_request(&command.payload)
        .ok()
        .filter(|request| request.race == 0)
    else {
        return false;
    };
    let catalogue = &mut panel.catalogue;
    if catalogue.index_pending == Some(request.after) {
        catalogue.index_pending = None;
        if unanswered {
            catalogue.index_refusals += 1;
            if catalogue.index_refusals >= INDEX_TRIES {
                panel.feedback = Fate::Unknown.text().into();
            }
        }
    }
    true
}

/// Ends the Animus Mastery read of a category or of one creature that got no answer.
pub(in crate::play) fn animus_experience_dropped(panel: &mut Panel, command: &FeatureCommand) {
    let Ok(request) = wire::decode_request(&command.payload) else {
        return;
    };
    let catalogue = &mut panel.catalogue;
    if request.race == 0 {
        if catalogue.animus_list.pending == Some(request) {
            catalogue.animus_list.pending = None;
        }
        return;
    }
    if catalogue.animus_pending != Some(request) {
        return;
    }
    catalogue.animus_pending = None;
    if panel.pending && panel.pending_kind == wire::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY {
        panel.pending = false;
        panel.feedback = tr!("Animus XP bonus unavailable").into();
    }
}

fn submit(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, race: u16, after: u16) {
    // Only a session with the Bestiary tracker asks for the card's tracker identity.
    let tracker_selected = mailbox.cyclopedia_tracker.selected;
    let panel = &mut mailbox.properties.charm_progression;
    if !panel.selected || panel.pending {
        return;
    }
    let request = wire::Request {
        after,
        race,
        category: 0,
    };
    let drops_requested =
        panel.catalogue.quick_loot_selected && discovery_stage(panel, request.race) == 3;
    let payload = if drops_requested {
        wire::quick_loot::request(request)
    } else if !tracker_selected {
        wire::encode_echo_request(request)
    } else {
        wire::encode_tracker_detail_request(request)
    };
    let Ok(payload) = payload else {
        panel.feedback = "Invalid creature catalogue request".into();
        return;
    };
    if !panel.begin(COMMAND_TYPE_CHARM_PROGRESSION) {
        return;
    }
    panel.catalogue.pending = Some(request);
    if commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: 67,
            kind: COMMAND_TYPE_CHARM_PROGRESSION,
            payload,
        }))
        .is_err()
    {
        panel.catalogue.pending = None;
        panel.failed(tr!("The session has ended"));
        return;
    }
    // The XP projection is separate so the selected detail retains its
    // Echo Warden observation and any Quick Loot references.
    if after == 0
        && panel.catalogue.animus_xp_selected
        && let Ok(payload) = wire::encode_request(request)
        && commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: CAPABILITY_ANIMUS_MASTERY_XP_V1,
                kind: wire::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY,
                payload,
            }))
            .is_ok()
    {
        panel.catalogue.animus_pending = Some(request);
    }
    if after == 0 && drops_requested && tracker_selected {
        load_key(panel, commands, race);
    }
}

pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) -> bool {
    if command.payload.first() != Some(&255) {
        return panel.catalogue.pending.is_some();
    }
    let drops_requested = command.payload.starts_with(&wire::quick_loot::PREFIX);
    let request = if drops_requested {
        wire::quick_loot::decode_request(&command.payload)
    } else {
        wire::decode_request(&command.payload)
    };
    let Ok(request) = request else {
        return true;
    };
    if !panel.pending || panel.catalogue.pending != Some(request) {
        return true;
    }
    panel.pending = false;
    panel.catalogue.pending = None;
    if panel.catalogue.animus_pending.is_some() {
        panel.pending = true;
        panel.pending_kind = wire::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY;
    }
    if !crate::play::feature_0115_mail::protocol::accepted(result) {
        panel.feedback = "The server refused the creature catalogue request".into();
        return true;
    }
    let page = if drops_requested {
        wire::quick_loot::Page::decode(&result.payload)
            .map(|page| (page.catalogue, page.references))
    } else {
        wire::decode_page(&result.payload).map(|page| (page, Vec::new()))
    };
    let Ok((page, references)) = page else {
        panel.feedback = "Invalid creature catalogue reply".into();
        return true;
    };
    if page.next.is_some_and(|next| next <= request.after) {
        panel.feedback = "Invalid creature catalogue cursor".into();
        return true;
    }
    let [card] = page.cards.as_slice() else {
        panel.feedback = "Creature detail unavailable".into();
        return true;
    };
    if card.race != request.race {
        panel.feedback = "Mismatched creature detail".into();
        return true;
    }
    let stage = discovery_stage(panel, card.race);
    let mut card = card.clone();
    // The window shows common loot from the first stage on and hides what is still unknown.
    let rows = if stage < 1 {
        Vec::new()
    } else if drops_requested {
        let Some(rows) = drop_rows(&card.detail, references) else {
            panel.feedback = tr!("Invalid creature loot reply").into();
            return true;
        };
        rows
    } else {
        text_rows(&card.detail)
    };
    panel.catalogue.names.insert(card.race, card.name.clone());
    if let Some(key) = &card.tracker_key {
        (panel.catalogue.tracker_keys).insert(card.race, key.clone());
    }
    panel.catalogue.next_loot = page.next.filter(|_| stage >= 1);
    if request.after > 0 {
        // A later part repeats the values of the first one and adds only loot.
        panel.catalogue.drops.extend(rows);
        return true;
    }
    if drops_requested {
        card.echo_warden_completed = panel
            .catalogue
            .card(card.race)
            .and_then(|listed| listed.echo_warden_completed);
    }
    if stage < 3 {
        // The text keeps loot locked until completion, and retains only fields unlocked by
        // confirmed progress.
        card.detail = card
            .detail
            .lines()
            .take_while(|line| !line.starts_with("Loot"))
            .filter(|line| {
                line.starts_with("Discovery thresholds:")
                    || (stage >= 1
                        && ["Health:", "Experience:", "Speed:", "Armor:", "Defense:"]
                            .iter()
                            .any(|prefix| line.starts_with(prefix)))
                    || (stage >= 2
                        && [
                            "Resistance ",
                            "Healed by ",
                            "Condition immunity:",
                            "Immune to ",
                        ]
                        .iter()
                        .any(|prefix| line.starts_with(prefix)))
            })
            .collect::<Vec<_>>()
            .join("\r\n");
        card.detail
            .push_str("\r\nFurther creature details and loot are locked by discovery progress.");
    }
    panel.catalogue.detail = format!("{} [{}]\r\n{}", card.name, card.category, card.detail);
    panel.catalogue.detail_card = Some(card);
    panel.catalogue.drops = rows;
    true
}

impl crate::play::Outbox {
    pub(in crate::play) fn bestiary_animus_xp_result(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.properties.charm_progression;
        let Ok(request) = wire::decode_request(&command.payload) else {
            return;
        };
        if request.race == 0 {
            let page = crate::play::feature_0115_mail::protocol::accepted(result)
                .then_some(result.payload.as_slice());
            panel.catalogue.apply_animus_list(request, page);
            return;
        }
        if !panel.pending
            || panel.pending_kind != wire::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY
            || panel.catalogue.animus_pending != Some(request)
        {
            return;
        }
        panel.pending = false;
        panel.catalogue.animus_pending = None;

        if panel
            .catalogue
            .detail_card
            .as_ref()
            .is_some_and(|detail| detail.race == request.race)
            && (!crate::play::feature_0115_mail::protocol::accepted(result)
                || !panel
                    .catalogue
                    .apply_animus_bonus(request.race, &result.payload))
        {
            panel.feedback = tr!("Animus XP bonus unavailable").into();
        }
    }
}

fn discovery_stage(panel: &Panel, race: u16) -> u8 {
    panel
        .reply
        .as_ref()
        .and_then(|reply| {
            reply
                .bestiary
                .iter()
                .find(|entry| entry.race.get() == u32::from(race))
        })
        .map_or(0, |entry| entry.unlocked_stage())
}

#[cfg(any(test, feature = "test-support"))]
#[path = "../tests/catalogue.rs"]
mod tests;
