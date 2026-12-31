//! What the open pages ask of the server on their own.
use super::*;

/// A refused read of the kills is asked for again this many times in all, until the player acts.
const PROGRESS_TRIES: u8 = 2;
/// The same for a part of the loot.
const LOOT_TRIES: u8 = 2;

/// The requests of one opening of the window.
#[derive(Default)]
pub(super) struct Loads {
    progress: u8,
    /// The panel waits for a request of this file, not for one of the player.
    automatic: bool,
    /// Why such a request failed; the next one empties the feedback they share.
    pub refused: String,
    /// The charm catalogue: done, and the cursor of the page asked for last.
    charms: bool,
    charm_cursor: Option<u16>,
    /// The creature whose page was asked for, and the last part of its loot.
    detail: Option<u16>,
    loot: Option<u16>,
    loot_tries: u8,
    level: bool,
}

impl Loads {
    /// The player used the page: what the server refused before is asked for again.
    pub fn again(&mut self, panel: &Panel) {
        self.refused.clear();
        if panel.reply.is_none() {
            self.progress = 0;
        }
        if !panel.pending {
            self.loot_tries = 0;
        }
        let browser = &panel.charm_browser;
        if self.charms && !(browser.loaded && browser.next.is_none()) {
            self.charms = false;
            self.charm_cursor = None;
        }
    }
}

/// Asks for what is missing, one request of the player's kind at a time: the kills, the first page
/// of the creature list, the charms, the other pages. The list runs beside the player's requests.
pub(super) fn run(play: &ActivePlay, state: &mut State) {
    if let Some(name) = play.link.bestiary_target_take() {
        state.view.go(Stage::Search {
            text: name,
            exact: true,
        });
        state.view.single = true;
    }
    let mut panel = play.link.charm_progression_panel();
    if !panel.selected {
        return;
    }
    open_single(&panel, &mut state.view);
    let loads = &mut state.loads;
    if !panel.pending && std::mem::take(&mut loads.automatic) && !routine(&panel) {
        loads.refused.clone_from(&panel.feedback);
    }
    let missing = panel.reply.is_none() && loads.progress < PROGRESS_TRIES;
    if (loads.progress == 0 || missing) && !panel.pending {
        play.link.charm_progression_request(Intent::Query);
        loads.progress += 1;
        loads.refused.clear();
        loads.automatic = true;
        panel = play.link.charm_progression_panel();
    }
    if state.charms && !loads.level && level(play).is_none() {
        play.link.skill_progress_request();
        loads.level = true;
    }
    if panel.catalogue.index_pending.is_none() && (panel.catalogue.cards.is_empty() || loads.charms)
    {
        play.link.bestiary_index_request();
    }
    if panel.pending || loads.progress == 0 {
        return;
    }
    if let Some(order) = state.due.take() {
        send(play, order);
        return;
    }
    if let Stage::Creature(race) = state.view.stage {
        if loads.detail != Some(race) {
            loads.automatic = true;
            loads.detail = Some(race);
            loads.loot = None;
            play.link.bestiary_detail_request(race);
            return;
        }
        let shown = (panel.catalogue.detail_card.as_ref()).is_some_and(|card| card.race == race);
        if let Some(next) = panel.catalogue.next_loot
            && shown
            && (loads.loot != Some(next) || loads.loot_tries < LOOT_TRIES)
        {
            if loads.loot != Some(next) {
                loads.loot = Some(next);
                loads.loot_tries = 0;
            }
            loads.loot_tries += 1;
            loads.refused.clear();
            loads.automatic = true;
            play.link.bestiary_loot_request();
            return;
        }
    } else {
        // The page of the same creature asks again when the player comes back.
        loads.detail = None;
    }
    let listed = panel.catalogue.index_pending.is_none() || !panel.catalogue.cards.is_empty();
    if !loads.charms && listed {
        let browser = &panel.charm_browser;
        let request = match loads.charm_cursor {
            None => Some((false, 0)),
            Some(last) => browser
                .next
                .filter(|next| browser.loaded && *next != last)
                .map(|next| (true, next)),
        };
        if let Some((next, after)) = request {
            play.link.charm_catalogue_request(next);
            loads.charm_cursor = Some(after);
            loads.automatic = true;
        } else {
            loads.charms = true;
        }
    }
    // The masteries come last, so that they delay no other page.
    if loads.charms
        && panel.catalogue.animus_xp_selected
        && let Stage::Category(name) = &state.view.stage
    {
        play.link.bestiary_animus_list_request(name);
    }
}

/// `loadBestiaryOverview` opens the only creature a search finds.
fn open_single(panel: &Panel, view: &mut View) {
    let Stage::Search { text, exact } = &view.stage else {
        return;
    };
    if !view.single || !(panel.catalogue.complete || *exact) {
        return;
    }
    let mut found = model::found(&panel.catalogue, text, *exact);
    let race = match (found.next(), found.next()) {
        (Some(card), None) => Some(card.race),
        _ => None,
    };
    drop(found);
    match race {
        Some(race) => view.open_creature(race),
        None if panel.catalogue.complete => view.single = false,
        None => {}
    }
}

fn send(play: &ActivePlay, order: Order) {
    let link = &play.link;
    link.charm_progression_edit(0, order.charm.to_string());
    let intent = match order.question {
        Question::Unlock => Intent::Unlock,
        Question::Assign => {
            let Some(race) = order.creature else {
                return;
            };
            link.charm_progression_edit(1, race.to_string());
            Intent::Assign
        }
        Question::Clear => Intent::Remove,
        Question::ResetAll => Intent::ResetAll,
    };
    link.charm_progression_request(intent);
}
