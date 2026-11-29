use crate::{
    combat_input::PlayCommand,
    play::{PlayLink, mailbox::Mailbox, mailbox::lock},
};
use oteryn_client_runtime::{
    charm_progression::catalogue as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::charm_progression::Panel;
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
        panel.catalogue.detail.clear();
        panel.catalogue.detail_card = None;
        panel.catalogue.next_loot = None;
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
                let Some(next) = panel.catalogue.next_loot else {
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
            panel.catalogue.detail_card = None;
            panel.catalogue.detail.clear();
            panel.catalogue.next_loot = None;
            return;
        }
        8 => {
            let Some(&previous) = panel.catalogue.previous.last() else {
                return;
            };
            request.after = previous;
        }
        9 => {
            panel.catalogue.detail_card = None;
            panel.catalogue.detail.clear();
            panel.catalogue.next_loot = None;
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
            panel.catalogue.detail.clear();
            panel.catalogue.detail_card = None;
            panel.catalogue.next_loot = None;
            return;
        }
        _ => return,
    }
    let payload = if request.race == 0 {
        wire::encode_echo_request(request)
    } else {
        wire::encode_tracker_detail_request(request)
    };
    let Ok(payload) = payload else {
        panel.feedback = "Invalid creature catalogue request".into();
        return;
    };
    if !panel.begin(84) {
        return;
    }
    panel.catalogue.pending = Some(request);
    if commands
        .send(PlayCommand::Feature(FeatureCommand {
            capability: 67,
            kind: 84,
            payload,
        }))
        .is_err()
    {
        panel.catalogue.pending = None;
        panel.failed(tr!("The session has ended"));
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
    let Ok(request) = wire::decode_request(&command.payload) else {
        return true;
    };
    if !panel.pending || panel.catalogue.pending != Some(request) {
        return true;
    }
    panel.pending = false;
    panel.catalogue.pending = None;
    if !crate::play::feature_0115_mail::protocol::accepted(result) {
        panel.feedback = "The server refused the creature catalogue request".into();
        return true;
    }
    let Ok(page) = wire::decode_page(&result.payload) else {
        panel.feedback = "Invalid creature catalogue reply".into();
        return true;
    };
    if page.next.is_some_and(|next| next <= request.after)
        || usize::from(request.category) > page.categories.len()
    {
        panel.feedback = "Invalid creature catalogue cursor or category".into();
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
            return true;
        }
        if page
            .cards
            .first()
            .is_some_and(|card| card.race <= request.after)
        {
            panel.feedback = "Invalid creature catalogue order".into();
            return true;
        }
        if let Some(search) = &mut panel.catalogue.search {
            search.next = page.next;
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
        panel.catalogue.detail.clear();
        panel.catalogue.detail_card = None;
        panel.catalogue.next_loot = None;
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
        let stage = panel
            .reply
            .as_ref()
            .and_then(|reply| {
                reply
                    .bestiary
                    .iter()
                    .find(|race| race.race.get() == u32::from(card.race))
            })
            .map_or(0, |race| race.unlocked_stage());
        let mut card = card.clone();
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
        panel.catalogue.detail_card = Some(card);
        panel.catalogue.next_loot = if stage == 3 { page.next } else { None };
    }
    panel.catalogue.names.extend(confirmed_names);
    panel.feedback = "Creature catalogue updated".into();
    true
}

#[cfg(test)]
#[path = "../tests/catalogue.rs"]
mod tests;
