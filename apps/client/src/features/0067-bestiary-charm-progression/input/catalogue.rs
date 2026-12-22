use crate::{
    combat_input::PlayCommand,
    play::{PlayLink, mailbox::Mailbox, mailbox::lock},
};
use oteryn_client_runtime::{
    charm_progression::{COMMAND_TYPE_CHARM_PROGRESSION, catalogue as wire},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::charm_progression::{Panel, catalogue::drop_rows};
use oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn bestiary_search(&self, name: &str, targets: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.charm_progression;
        if panel.pending || !panel.selected || name.len() > 96 {
            return;
        }
        let eligible = if targets {
            let Some(reply) = &panel.reply else { return };
            let Some(charm) = reply
                .charms
                .charms
                .iter()
                .find(|c| c.charm.to_string() == panel.fields[0])
            else {
                return;
            };
            let stage = match charm.kind {
                oteryn_client_runtime::charm_progression::charm::CharmKind::Major => {
                    oteryn_client_ui::bestiary_charms::MAJOR_CHARM_RACE_STAGE
                }
                oteryn_client_runtime::charm_progression::charm::CharmKind::Minor => {
                    oteryn_client_ui::bestiary_charms::MINOR_CHARM_RACE_STAGE
                }
            };
            let assigned = reply
                .charms
                .charms
                .iter()
                .filter(|c| c.assigned_race.is_some())
                .count();
            let free = charm.unlocked_stage > 0
                && charm.assigned_race.is_none()
                && reply
                    .charms
                    .assignment_slot_limit
                    .is_none_or(|limit| assigned < limit.get() as usize);
            Some(
                reply
                    .bestiary
                    .iter()
                    .filter(|race| {
                        free && race.unlocked_stage() >= stage
                            && !reply.charms.charms.iter().any(|other| {
                                other.kind == charm.kind && other.assigned_race == Some(race.race)
                            })
                    })
                    .filter_map(|race| u16::try_from(race.race.get()).ok())
                    .collect(),
            )
        } else {
            None
        };
        let previous_race = panel
            .catalogue
            .search
            .take()
            .map_or_else(|| panel.fields[1].clone(), |s| s.previous_race);
        let search = panel.catalogue.search.insert(Default::default());
        search.name = name.trim().to_lowercase();
        search.previous_race = previous_race;
        search.eligible = eligible;
        panel.fields[1].clear();
        search.next = Some(0);
        panel.catalogue.clear_detail();
        submit(&mut mailbox, &self.commands, 10);
    }
    pub fn bestiary_catalogue_request(&self, action: usize) {
        submit(&mut lock(&self.mailbox), &self.commands, action);
    }
}
pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
) {
    // Only a session with the Bestiary tracker asks for the card's tracker identity.
    let tracker_selected = mailbox.cyclopedia_tracker.selected;
    let panel = &mut mailbox.properties.charm_progression;
    if !panel.selected || panel.pending {
        return;
    }
    let mut request = wire::Request {
        after: 0,
        race: 0,
        category: panel.catalogue.category,
    };
    if matches!(action, 0 | 1 | 4 | 5 | 8)
        && let Some(search) = panel.catalogue.search.take()
    {
        panel.fields[1] = search.previous_race;
    }
    match action {
        0 => {}
        1 => {
            let Some(next) = panel.catalogue.page.next else {
                panel.feedback = "End of creature catalogue".into();
                return;
            };
            request.after = next;
        }
        2 | 3 => {
            let Some(race) = panel.fields[1]
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|n| (1..=1024).contains(n))
            else {
                panel.feedback = "Select a creature race from the catalogue".into();
                return;
            };
            request.race = race;
            if action == 3 {
                let Some(next) = panel.catalogue.next_loot.filter(|_| {
                    panel
                        .catalogue
                        .detail_card
                        .as_ref()
                        .is_some_and(|detail| detail.race == race)
                }) else {
                    panel.feedback = "End of creature loot".into();
                    return;
                };
                request.after = next;
            }
        }
        4 | 5 => {
            let count = panel.catalogue.page.categories.len() + 1;
            let index = usize::from(request.category);
            request.category = (if action == 4 {
                (index + count - 1) % count
            } else {
                (index + 1) % count
            }) as u8;
        }
        10 => {
            if (panel.catalogue.search.as_ref()).is_some_and(|search| search.refusals >= 2) {
                return;
            }
            let Some(after) = panel
                .catalogue
                .search
                .as_mut()
                .and_then(|search| search.next.take())
            else {
                return;
            };
            request.after = after;
            request.category = 0;
        }
        11 => {
            if let Some(search) = panel.catalogue.search.take() {
                panel.fields[1] = search.previous_race;
            }
            panel.catalogue.clear_detail();
            return;
        }
        8 => {
            let Some(&previous) = panel.catalogue.previous.last() else {
                return;
            };
            request.after = previous;
        }
        9 => {
            panel.catalogue.clear_detail();
            return;
        }
        6 | 7 => {
            let cards = &panel.catalogue.page.cards;
            if cards.is_empty() {
                return;
            }
            let selected = panel.fields[1].parse::<u16>().ok();
            let index = cards
                .iter()
                .position(|c| Some(c.race) == selected)
                .unwrap_or(0);
            let index = if action == 6 {
                (index + cards.len() - 1) % cards.len()
            } else {
                (index + 1) % cards.len()
            };
            panel.fields[1] = cards[index].race.to_string();
            panel.catalogue.clear_detail();
            return;
        }
        _ => return,
    }
    let drops_requested = panel.catalogue.quick_loot_selected
        && request.race != 0
        && discovery_stage(panel, request.race) == 3;
    let payload = if drops_requested {
        request.category = 0;
        wire::quick_loot::request(request)
    } else if request.race == 0 || !tracker_selected {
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
    if action == 2 && panel.catalogue.animus_xp_selected {
        let xp_request = wire::Request {
            category: 0,
            ..request
        };
        if let Ok(payload) = wire::encode_request(xp_request)
            && commands
                .send(PlayCommand::Feature(FeatureCommand {
                    capability: CAPABILITY_ANIMUS_MASTERY_XP_V1,
                    kind: wire::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY,
                    payload,
                }))
                .is_ok()
        {
            panel.catalogue.animus_pending = Some(xp_request);
        }
    }
}

/// A refused or unusable search page keeps its cursor: it is not the last page.
fn keep_search_page(panel: &mut Panel, request: wire::Request) {
    if request.race == 0
        && let Some(search) = &mut panel.catalogue.search
    {
        search.next = Some(request.after);
        search.refusals = search.refusals.saturating_add(1);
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
        keep_search_page(panel, request);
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
        keep_search_page(panel, request);
        return true;
    };
    if page.next.is_some_and(|next| next <= request.after)
        || usize::from(request.category) > page.categories.len()
    {
        panel.feedback = "Invalid creature catalogue cursor or category".into();
        keep_search_page(panel, request);
        return true;
    }
    let confirmed_names: Vec<_> = page
        .cards
        .iter()
        .map(|card| (card.race, card.name.clone()))
        .collect();
    if request.race == 0 {
        if page
            .next
            .is_some_and(|next| page.cards.last().is_none_or(|card| next != card.race))
        {
            panel.feedback = "Invalid creature catalogue page boundary".into();
            keep_search_page(panel, request);
            return true;
        }
        if page
            .cards
            .first()
            .is_some_and(|card| card.race <= request.after)
        {
            panel.feedback = "Invalid creature catalogue order".into();
            keep_search_page(panel, request);
            return true;
        }
        if let Some(search) = &mut panel.catalogue.search {
            search.next = page.next;
            search.refusals = 0;
            search.cards.extend(page.cards.into_iter().filter(|card| {
                card.name.to_lowercase().contains(&search.name)
                    && search
                        .eligible
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&card.race))
            }));
            panel.catalogue.names.extend(confirmed_names);
            return true;
        }
        if request.category != panel.catalogue.category || request.after == 0 {
            panel.catalogue.previous.clear();
        } else if panel.catalogue.previous.last() == Some(&request.after) {
            panel.catalogue.previous.pop();
        } else if request.after > panel.catalogue.cursor {
            panel.catalogue.previous.push(panel.catalogue.cursor);
        }
        panel.catalogue.cursor = request.after;
        panel.catalogue.category = request.category;
        panel.catalogue.clear_detail();
        if let Some(card) = page.cards.first() {
            panel.fields[1] = card.race.to_string();
        }
        panel.catalogue.page = page;
    } else {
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
        let drops = if drops_requested && stage == 3 {
            let Some(rows) = drop_rows(&card.detail, references) else {
                panel.feedback = tr!("Invalid creature loot reply").into();
                return true;
            };
            rows
        } else {
            Vec::new()
        };
        if drops_requested {
            card.echo_warden_completed = panel
                .catalogue
                .selected_card(&card.race.to_string())
                .and_then(|previous| previous.echo_warden_completed);
        }
        if stage < 3 {
            // The legacy detail text has no per-drop discovery tags. Keep loot locked
            // until completion, and retain only fields unlocked by confirmed progress.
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
            card.detail.push_str(
                "\r\nFurther creature details and loot are locked by discovery progress.",
            );
        }
        panel.catalogue.detail = format!("{} [{}]\r\n{}", card.name, card.category, card.detail);
        if panel
            .catalogue
            .detail_card
            .as_ref()
            .is_none_or(|previous| previous.race != card.race)
        {
            panel.catalogue.animus_bonus_basis_points = None;
        }
        panel.catalogue.detail_card = Some(card);
        panel.catalogue.drops = drops;
        panel.catalogue.next_loot = if stage == 3 { page.next } else { None };
    }
    panel.catalogue.names.extend(confirmed_names);
    panel.feedback = "Creature catalogue updated".into();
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

#[cfg(test)]
#[path = "../tests/catalogue.rs"]
mod tests;
