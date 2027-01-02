use crate::play::{PlayLink, mailbox::lock};
pub fn team_application_allowed(panel: &oteryn_client_ui::team_finder::Panel) -> bool {
    use oteryn_client_ui::team_finder::{MemberStatus, TeamFinderResult};
    let Some(TeamFinderResult::Browse { listings, .. }) = &panel.result else {
        return false;
    };
    panel
        .visible_indices()
        .get(panel.selected_row)
        .and_then(|index| listings.get(*index))
        .is_some_and(|row| row.status == MemberStatus::None)
}
/// A declined application stays on the listing until it is cancelled; then a new one can be sent.
pub fn team_cancellation_allowed(status: oteryn_client_ui::team_finder::MemberStatus) -> bool {
    status != oteryn_client_ui::team_finder::MemberStatus::None
}
impl PlayLink {
    /// Opens the window; a window that was closed asks for the teams at once.
    pub fn team_finder_open(&self) {
        let ask = {
            let mut mailbox = lock(&self.mailbox);
            let teams = &mut mailbox.discovery.teams;
            !std::mem::replace(&mut teams.open, true) && teams.selected
        };
        if ask {
            self.team_finder_browse(false, false);
        }
    }
    pub fn team_finder_browse(&self, applicants: bool, next: bool) -> bool {
        let command = oteryn_client_ui::team_finder::query(
            &mut lock(&self.mailbox).discovery.teams,
            applicants,
            next,
        );
        command.is_some_and(|command| self.discovery_send(command))
    }
    pub fn team_finder_select(&self, row: usize) {
        lock(&self.mailbox).discovery.teams.selected_row = row;
    }
    pub fn team_finder_member(&self, cancel: bool) -> bool {
        let command = {
            let mut mailbox = lock(&self.mailbox);
            let panel = &mut mailbox.discovery.teams;
            if !cancel && !team_application_allowed(panel) {
                return false;
            }
            oteryn_client_ui::team_finder::member(panel, cancel)
        };
        command.is_some_and(|command| self.discovery_send(command))
    }
    pub fn team_finder_decide(&self, action: u8) -> bool {
        let command =
            oteryn_client_ui::team_finder::leader(&mut lock(&self.mailbox).discovery.teams, action);
        command.is_some_and(|command| self.discovery_send(command))
    }
}

impl PlayLink {
    pub fn team_finder_control(&self, action: usize, fields: &[String], row: usize) -> bool {
        self.team_finder_select(row);
        match action {
            1 => self.team_finder_browse(false, false),
            2 => self.team_finder_browse(true, false),
            3 => self.team_finder_browse(self.discovery_panel().teams.applicants, true),
            4 | 5 => self.team_finder_member(action == 5),
            6..=8 => self.team_finder_decide((action - 4) as u8),
            9 => self.team_finder_publish_fields(fields),
            10 => self.team_finder_advertise(None),
            11 => {
                let parse = |index: usize| fields.get(index)?.trim().parse::<u16>().ok();
                let Some((level, mask, target, open)) = parse(11)
                    .zip(parse(12))
                    .zip(parse(13))
                    .zip(parse(14))
                    .map(|(((l, m), t), o)| (l, m, t, o))
                else {
                    return false;
                };
                if mask > 255 || target > 3 || open > 1 {
                    return false;
                }
                let mut mailbox = lock(&self.mailbox);
                mailbox.discovery.teams.filter = oteryn_client_ui::team_finder::TeamFilter {
                    name: fields.get(10).cloned().unwrap_or_default(),
                    level: (level != 0).then_some(level),
                    vocation_mask: mask as u8,
                    // The form names the one activity to show; the filter keeps the hidden ones.
                    hidden_targets: match target {
                        1 => 6,
                        2 => 5,
                        3 => 3,
                        _ => 0,
                    },
                    only_open: open == 1,
                };
                mailbox.discovery.teams.selected_row = 0;
                true
            }
            12 => {
                let mut mailbox = lock(&self.mailbox);
                mailbox.discovery.teams.filter = Default::default();
                mailbox.discovery.teams.selected_row = 0;
                true
            }
            _ => false,
        }
    }
    fn team_finder_publish_fields(&self, fields: &[String]) -> bool {
        listing_from_fields(fields).is_some_and(|listing| self.team_finder_advertise(Some(listing)))
    }
}

/// The leader's advertisement typed as fields: minimum and maximum level, vocation mask,
/// team size, free slots, party members join (0/1), activity (1 boss, 2 hunt, 3 quest),
/// activity id, hunting area and an optional start timestamp.
pub fn listing_from_fields(
    fields: &[String],
) -> Option<oteryn_client_ui::team_finder_leader::LeaderListing> {
    use oteryn_client_ui::team_finder_leader::{LeaderListing, TeamTarget};
    let parse = |index: usize| fields.get(index)?.parse::<u16>().ok();
    Some(LeaderListing {
        min_level: parse(0)?,
        max_level: parse(1)?,
        vocation_mask: u8::try_from(parse(2)?).ok()?,
        slots: parse(3)?,
        free_slots: parse(4)?,
        party_members_join: match parse(5)? {
            0 => false,
            1 => true,
            _ => return None,
        },
        timestamp: fields.get(9).map_or(Some(0), |value| value.parse().ok())?,
        target: match parse(6)? {
            1 => TeamTarget::Boss(parse(7)?),
            2 => TeamTarget::Hunt {
                kind: parse(7)?,
                area: parse(8)?,
            },
            3 => TeamTarget::Quest(parse(7)?),
            _ => return None,
        },
    })
}

/// Why the listing protocol refuses an otherwise parsed listing, as the leader should read it.
#[cfg(bevy_shell)]
fn listing_problem(
    listing: &oteryn_client_ui::team_finder_leader::LeaderListing,
) -> Option<&'static str> {
    if listing.min_level == 0 || listing.min_level > listing.max_level {
        Some(tr!(
            "The minimum level must be at least 1 and not above the maximum level"
        ))
    } else if listing.vocation_mask == 0 {
        Some(tr!("Choose at least one vocation (mask 1-255)"))
    } else if listing.slots == 0 {
        Some(tr!("The team size must be at least 1"))
    } else if listing.free_slots > listing.slots {
        Some(tr!("Free slots cannot exceed the team size"))
    } else {
        None
    }
}
/// Snapshot-bound actions for the shared Social dialog.
#[cfg(bevy_shell)]
#[derive(Clone, PartialEq, Eq)]
pub enum TeamControl {
    Browse(bool),
    /// The leader's applicants page; `true` asks for the next page.
    Applicants(bool),
    Select(usize),
    Apply(bool),
    /// Invite (2), accept (3) or deny (4) the selected applicant.
    Decide(u8),
    Filter(oteryn_client_ui::team_finder::TeamFilter),
    /// Publish the leader's advertisement from the typed listing fields.
    Publish(Vec<String>),
    /// Remove the leader's advertisement.
    Withdraw,
    Close,
}
#[cfg(bevy_shell)]
impl PlayLink {
    /// Says why a level filter that is not a number was not searched.
    pub fn team_finder_refuse_level(&self) {
        lock(&self.mailbox).discovery.teams.feedback =
            tr!("Enter a level as a whole number").into();
    }
    /// Takes that word back once a level was searched.
    pub fn team_finder_accept_level(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.discovery.teams.feedback == tr!("Enter a level as a whole number") {
            mailbox.discovery.teams.feedback.clear();
        }
    }
    pub fn team_dispatch_bound(
        &self,
        expected: &oteryn_client_ui::team_finder::Panel,
        leader: &oteryn_client_ui::team_finder_leader::Panel,
        action: TeamControl,
    ) -> bool {
        use oteryn_client_ui::team_finder::{TeamFinderResult, leader as decide, member, query};
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.discovery.teams.open {
            return false;
        }
        if action == TeamControl::Close {
            mailbox.discovery.teams.open = false;
            return true;
        }
        let teams = &mailbox.discovery.teams;
        if mailbox.discovery.leader != *leader {
            return false;
        }
        if matches!(action, TeamControl::Publish(_) | TeamControl::Withdraw) {
            // Listing actions depend on the leader observation, even when a reply
            // has changed the applicants page under the same mailbox lock.
            if teams.applicants != expected.applicants {
                return false;
            }
            let panel = &mut mailbox.discovery.leader;
            let listing = match action {
                TeamControl::Publish(fields) => {
                    let Some(listing) = listing_from_fields(&fields) else {
                        panel.feedback = tr!("Enter a valid team listing").into();
                        return false;
                    };
                    if let Some(problem) = listing_problem(&listing) {
                        panel.feedback = problem.into();
                        return false;
                    }
                    Some(listing)
                }
                _ => None,
            };
            let Some(command) =
                oteryn_client_ui::team_finder_leader::protocol::request(panel, listing)
            else {
                return false;
            };
            if self
                .commands
                .send(crate::combat_input::PlayCommand::ServerMechanic(command))
                .is_err()
            {
                panel.pending = false;
                panel.submitted = None;
                panel.feedback = tr!("Session ended").into();
                return false;
            }
            return true;
        }
        if teams != expected {
            // Text edits can settle after layout. Filtering the same page is still
            // valid when the only unprojected change is the selection highlight.
            if !matches!(action, TeamControl::Filter(_)) {
                return false;
            }
            let mut expected = expected.clone();
            expected.selected_row = teams.selected_row;
            if *teams != expected {
                return false;
            }
        }
        let panel = &mut mailbox.discovery.teams;
        if !panel.selected || panel.pending.is_some() {
            return false;
        }
        let command = match action {
            TeamControl::Select(row) if row < panel.visible_indices().len() => {
                panel.selected_row = row;
                return true;
            }
            TeamControl::Filter(filter) if !panel.applicants => {
                panel.filter = filter;
                panel.selected_row = 0;
                return true;
            }
            TeamControl::Browse(next) => query(panel, false, next),
            TeamControl::Applicants(next) => query(panel, true, next),
            TeamControl::Decide(action) => decide(panel, action),
            TeamControl::Apply(cancel) => {
                let Some(TeamFinderResult::Browse { listings, .. }) = &panel.result else {
                    return false;
                };
                let Some(row) = panel
                    .visible_indices()
                    .get(panel.selected_row)
                    .and_then(|index| listings.get(*index))
                else {
                    return false;
                };
                let allowed = if cancel {
                    team_cancellation_allowed(row.status)
                } else {
                    team_application_allowed(panel)
                };
                if !allowed {
                    return false;
                }
                member(panel, cancel)
            }
            _ => return false,
        };
        let Some(command) = command else {
            return false;
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::ServerMechanic(command))
            .is_err()
        {
            panel.pending = None;
            panel.feedback = tr!("Session ended").into();
            return false;
        }
        true
    }
}
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    pub fn bevy_team_leader_response(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        self.discovery_result(200, response);
    }
    pub fn bevy_team_leader_selected(&self, selected: bool) {
        lock(&self.0).discovery.leader.selected = selected;
    }
    pub fn bevy_team_selected(&self, selected: bool) {
        lock(&self.0).discovery.teams.selected = selected;
    }
    pub fn bevy_team_response(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        self.discovery_result(232, response);
    }
}
