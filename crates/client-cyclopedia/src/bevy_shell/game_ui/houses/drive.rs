//! What the tab asks the server for and what it makes of the answers.
use super::{captions::caption, *};
use oteryn_client_runtime::premium_overview::State as Premium;

/// The feedback of an accepted catalogue command.
fn done(feedback: &str) -> bool {
    let done = "House updated";
    feedback == done || feedback == oteryn_client_ui::localization::tr(done)
}

pub(super) fn drive(owner: NonSend<HostOwner>, mut state: ResMut<HouseWindow>) {
    let Some(play) = &owner.play else {
        return;
    };
    if state.view.is_none() {
        if state.ranks.is_some() || state.sent.is_some() {
            state.finish_save(play, owner.generation());
        }
        return;
    }
    let link = &play.link;
    let state = &mut *state;
    link.house_browse_all(false);
    let mut panel = link.house_panel();
    if state.activity != Some(panel.activity_revision) {
        // Another activity knows none of the old answers.
        if state.activity.is_some() {
            state.wanted = None;
        }
        state.activity = Some(panel.activity_revision);
        state.close_form();
        state.sent = None;
        state.ranks = None;
        state.notice.clear();
        state.query = state.filter.town != 0;
        state.own = true;
        state.stale = true;
    }
    state.answered(&panel);
    state.premium = match link.premium_overview_facts().1 {
        Some(facts) if facts.state == Premium::Active => Some(facts.left_seconds > 0),
        Some(facts) if facts.state != Premium::Unavailable => Some(false),
        _ => None,
    };
    let blocked = play.view.gameplay_input_blocked(link);
    if state.own && !panel.ownership.model.pending() {
        if !panel.ownership.model.available() {
            state.own = false;
            if state.filter.town == 0 {
                state.notice = caption("House ownership is unavailable in this session").into();
            }
        } else if !blocked {
            state.own = false;
            link.house_ownership_open();
            panel = link.house_panel();
        }
    }
    // Before anything that reads another town: the command goes by the row of this one.
    if state.sent.is_none()
        && !blocked
        && panel.model.pending.is_none()
        && let Some(ranks) = state.ranks.take()
    {
        state.save_ranks(link, ranks);
        panel = link.house_panel();
    }
    if state.query && !panel.model.selected {
        state.query = false;
        state.notice = caption("Houses are unavailable in this session").into();
    } else if state.query
        && !matches!(state.sent, Some(Sent::Sale(_)))
        && !blocked
        && panel.model.pending.is_none()
        && let Some(town) = state.filter.town_key()
    {
        state.query = false;
        let mut fields = panel.fields.clone();
        fields[1] = town;
        fields[2].clear();
        link.house_submit(
            panel.activity_revision,
            &panel.model,
            &panel.fields,
            fields,
            0,
        );
        panel = link.house_panel();
        if panel.model.pending.is_some() {
            // The whole town belongs to one list.
            link.house_browse_all(true);
            panel = link.house_panel();
            state.sent = Some(Sent::Town);
        } else {
            state.notice.clone_from(&panel.model.feedback);
        }
    }
    if state.read_list
        && !matches!(state.sent, Some(Sent::Sale(_)))
        && !blocked
        && panel.model.pending.is_none()
    {
        state.read_list = false;
        let mut fields = panel.fields.clone();
        fields[5].clone_from(&state.draft.door);
        link.house_submit(
            panel.activity_revision,
            &panel.model,
            &panel.fields,
            fields,
            11 + state.draft.list.min(2),
        );
        panel = link.house_panel();
        match &panel.model.pending {
            Some(command) => state.sent = Some(Sent::List(command.clone())),
            None => state.notice.clone_from(&panel.model.feedback),
        }
    }
    let changed = state.stale || state.differs(&panel);
    if changed {
        state.stale = false;
        let lines = rows::lines(&panel, state.filter);
        if lines != state.lines {
            state.lines = lines;
            state.repaint = true;
        }
    }
    if !state.query
        && !matches!(state.sent, Some(Sent::Town))
        && panel.model.pending.is_none()
        && !panel.model.collecting
        && let Some(list) = state.wanted.take()
    {
        state.edit_spell_list(list, &panel);
    }
    if state.house().is_none() {
        state.close_form();
        let first = state.lines.iter().find_map(|line| match line {
            Line::House(house) => Some(house.id.clone()),
            Line::Page(_) => None,
        });
        // An empty list may be a list on its way, which shows the same house again.
        if first.is_some() {
            state.chosen = first;
        }
    }
    let bound = panel.model.pending.is_none() && state.ranks.is_none() && state.bind(link, &panel);
    if bound {
        panel = link.house_panel();
    }
    state.map = if state.house().is_some()
        && panel.model.house_at(&panel.fields[2]) == state.chosen.as_deref()
    {
        map_houses(&panel.model)
    } else {
        Vec::new()
    };
    let time = |panel: &Panel| panel.ownership.model.data().map(|data| data.now_unix_ms);
    if let Some(now) = time(&panel)
        && (time(&state.panel) != Some(now) || state.received.is_none())
    {
        state.received = Some((now, std::time::Instant::now()));
    }
    state.panel = panel;
    let minute = state.now() / 60_000;
    if state.minute != minute {
        state.minute = minute;
        // The time an auction still has is part of its line.
        state.repaint |= (state.lines.iter())
            .any(|line| matches!(line, Line::House(house) if house.bid.is_some()));
    }
}

impl HouseWindow {
    /// Completes the save of an access list whose window the player closed, and says how it went.
    fn finish_save(&mut self, play: &crate::bevy_shell::owner::ActivePlay, generation: u64) {
        let link = &play.link;
        let panel = link.house_panel();
        if self.generation != Some(generation) || self.activity != Some(panel.activity_revision) {
            self.sent = None;
            self.ranks = None;
            return;
        }
        self.answered(&panel);
        if self.sent.is_none()
            && panel.model.pending.is_none()
            && !play.view.gameplay_input_blocked(link)
            && let Some(ranks) = self.ranks.take()
        {
            self.save_ranks(link, ranks);
        }
        if !self.notice.is_empty() {
            link.local_persistence_notice(std::mem::take(&mut self.notice));
        }
    }

    /// Chooses the house whose access list a spell opened and opens that list.
    fn edit_spell_list(&mut self, list: SpellList, panel: &Panel) {
        let rows = &panel.model.page.rows;
        let Some(row) = rows.iter().find(|row| row.house == list.house) else {
            if self.notice.is_empty() {
                self.notice = caption("The server refused the action").into();
            }
            return;
        };
        self.filter.guildhalls = row.kind == rows::GUILDHALL;
        self.lines = rows::lines(panel, self.filter);
        self.repaint = true;
        self.chosen = Some(list.house);
        let ahead = list.ahead.filter(|_| list.list == 2);
        let here = ahead.is_some().then(|| list.here.clone());
        self.open_form(Act::Lists, ahead.unwrap_or(list.here));
        self.draft.list = list.list;
        self.draft.ahead = here.is_some();
        self.draft.here = here;
    }

    fn differs(&self, panel: &Panel) -> bool {
        let [old, new] = [&self.panel.ownership, &panel.ownership];
        self.panel.model.page != panel.model.page
            || self.panel.model.town != panel.model.town
            || old.model.data() != new.model.data()
            || old.current_cursor() != new.current_cursor()
    }

    /// Names the chosen house to the session, whose commands go by the row of the catalogue.
    fn bind(&self, link: &crate::play::PlayLink, panel: &Panel) -> bool {
        let row = self.house().and_then(|house| {
            let rows = &panel.model.page.rows;
            rows.iter().position(|row| row.house == house.id)
        });
        let Some(row) = row else {
            if panel.fields[2].is_empty() {
                return false;
            }
            link.house_unselect();
            return true;
        };
        let number = (row + 1).to_string();
        if panel.fields[2] == number && panel.model.index == row {
            return false;
        }
        let mut fields = panel.fields.clone();
        fields[2] = number;
        link.house_map(panel.activity_revision, &panel.model, fields);
        let now = link.house_panel();
        if now.list_misplaced(&now.fields[2]) {
            link.house_drop_list();
        }
        true
    }

    fn answered(&mut self, panel: &Panel) {
        let Some(sent) = self.sent.take() else {
            return;
        };
        let model = &panel.model;
        let waiting = match &sent {
            Sent::Town => model.pending.is_some() || model.collecting,
            Sent::Refresh(_) => {
                model.pending.is_some()
                    || model.committed_intent.is_some()
                    || model.bid_refresh_next.is_some()
            }
            Sent::Sale(_) => panel.ownership.model.pending(),
            Sent::Bid(command, _) | Sent::List(command) | Sent::Save(command) => {
                model.pending.as_ref() == Some(command)
            }
        };
        if waiting {
            self.sent = Some(sent);
            return;
        }
        let refused = (!done(&model.feedback)).then(|| model.feedback.clone());
        match sent {
            Sent::Town => {
                if let Some(refused) = refused {
                    self.notice = refused;
                }
            }
            Sent::Bid(_, house) => {
                self.finish();
                if let Some(refused) = refused {
                    self.notice = refused;
                } else {
                    self.notice = caption("Your bid was successful.").into();
                    self.sent = Some(Sent::Refresh(house));
                }
            }
            Sent::Refresh(house) => {
                // Without a fresh row the client knows only that the bid was taken.
                let row = (model.bid_refreshed.as_ref() == Some(&house))
                    .then(|| model.page.rows.iter().find(|row| row.house == house))
                    .flatten();
                if let Some((row, limit)) = row.and_then(|row| Some((row, row.maximum?))) {
                    // Of equal limits the server prefers the earlier one, which the client is
                    // not told.
                    self.notice = caption(match limit.cmp(&row.price) {
                        std::cmp::Ordering::Greater => {
                            "Your bid was successful. You are currently holding the highest bid."
                        }
                        std::cmp::Ordering::Equal => "Your bid was successful.",
                        std::cmp::Ordering::Less => {
                            "Your bid was successful, but another player holds the highest bid."
                        }
                    })
                    .into();
                }
            }
            Sent::List(_) => {
                self.list_loaded = model.feedback.starts_with("Access list loaded");
                self.drawing = self.drawing.wrapping_add(1);
                self.loaded = [&panel.fields[4], &panel.fields[7]].map(Clone::clone);
                let here = self.draft.here.take_if(|_| self.draft.list == 2);
                if !self.list_loaded {
                    if let Some(here) = here {
                        // No door in front of the player: the spell took the one at the player.
                        self.draft.door = here;
                        self.draft.ahead = false;
                        self.read_list = true;
                    } else {
                        self.notice.clone_from(&model.feedback);
                    }
                }
            }
            Sent::Save(_) => {
                if let Some(refused) = refused {
                    self.ranks = None;
                    self.notice = refused;
                } else if self.ranks.is_none() {
                    self.notice = caption("The access list has been saved.").into();
                    self.read_list = self.form == Some(Act::Lists);
                }
            }
            Sent::Sale(act) => {
                self.finish();
                self.notice = if panel.ownership.model.data().is_some() {
                    caption(match act {
                        Act::MoveOut => "You have successfully initiated your move out.",
                        Act::KeepHouse => {
                            "You have successfully cancelled your move out. You will keep the house."
                        }
                        Act::Transfer => {
                            "You have successfully initiated the transfer of your house."
                        }
                        Act::Cancel => {
                            "You have successfully cancelled the transfer. You will keep the house."
                        }
                        Act::Accept => "You have successfully accepted the transfer.",
                        _ => {
                            "You rejected the house transfer successfully. The old owner will keep the house."
                        }
                    })
                    .into()
                } else {
                    // The refusal took the list away.
                    self.own = true;
                    caption("The server refused the action").into()
                };
            }
        }
    }

    /// Back to the list with every state, by name.
    fn finish(&mut self) {
        self.close_form();
        self.filter.state = 0;
        self.filter.sort = 0;
        self.stale = true;
    }
}
