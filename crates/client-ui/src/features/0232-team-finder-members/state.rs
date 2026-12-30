use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub filter: TeamFilter,
    pub selected: bool,
    pub open: bool,
    pub pending: Option<u32>,
    pub applicants: bool,
    /// The current Applicants query started without a continuation cursor.
    pub first_applicants_page: bool,
    /// The shown page was requested with a continuation cursor.
    pub later_page: bool,
    pub result: Option<TeamFinderResult>,
    pub selected_row: usize,
    /// The server announced a Team Finder change after the shown page was requested.
    pub refresh_due: bool,
    pub feedback: String,
}
impl Panel {
    /// The server announced a change that the shown later page cannot follow on its own: its
    /// cursor expired with the previous page, so only the player may go back to the first one.
    pub fn outdated(&self) -> bool {
        self.refresh_due && self.later_page && self.result.is_some()
    }
    pub fn next(&self) -> Option<u64> {
        match self.result.as_ref()? {
            TeamFinderResult::Browse { next, .. } | TeamFinderResult::Applicants { next, .. } => {
                *next
            }
        }
    }
    pub fn handle(&self) -> Option<u64> {
        match self.result.as_ref()? {
            TeamFinderResult::Browse { listings, .. } => self
                .visible_indices()
                .get(self.selected_row)
                .and_then(|index| listings.get(*index))
                .map(|v| v.leader_handle),
            TeamFinderResult::Applicants { members, .. } => {
                members.get(self.selected_row).map(|v| v.handle)
            }
        }
    }

    /// Selects the row that carries `handle`, or the first row when no shown row does.
    pub(super) fn select_handle(&mut self, handle: Option<u64>) {
        let rows = self.visible_indices().len();
        self.selected_row = 0;
        if handle.is_some() {
            let found = (0..rows).find(|row| {
                self.selected_row = *row;
                self.handle() == handle
            });
            self.selected_row = found.unwrap_or(0);
        }
    }

    pub fn decision_handle(&self) -> Option<u64> {
        if !self.applicants {
            return None;
        }
        let TeamFinderResult::Applicants { members, .. } = self.result.as_ref()? else {
            return None;
        };
        let member = members.get(self.selected_row)?;
        // The server prepends the leader as Accepted on the first page.
        if self.first_applicants_page
            && self.selected_row == 0
            && member.status == MemberStatus::Accepted
        {
            return None;
        }
        Some(member.handle)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamFilter {
    pub name: String,
    pub level: Option<u16>,
    /// Zero includes every vocation.
    pub vocation_mask: u8,
    /// The activities the player has unticked: 1 boss, 2 hunt, 4 quest.
    pub hidden_targets: u8,
    pub only_open: bool,
}
impl Panel {
    pub fn visible_indices(&self) -> Vec<usize> {
        match &self.result {
            Some(TeamFinderResult::Browse { listings, .. }) => {
                let name = self.filter.name.to_lowercase();
                listings
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| {
                        use crate::team_finder_leader::TeamTarget;
                        row.name.to_lowercase().contains(&name)
                            && self.filter.level.is_none_or(|level| {
                                (row.listing.min_level..=row.listing.max_level).contains(&level)
                            })
                            && (self.filter.vocation_mask == 0
                                || self.filter.vocation_mask & row.listing.vocation_mask != 0)
                            && (!self.filter.only_open || row.occupied_slots < row.listing.slots)
                            && self.filter.hidden_targets
                                & match row.listing.target {
                                    TeamTarget::Boss(_) => 1,
                                    TeamTarget::Hunt { .. } => 2,
                                    TeamTarget::Quest(_) => 4,
                                }
                                == 0
                    })
                    .map(|(index, _)| index)
                    .collect()
            }
            Some(TeamFinderResult::Applicants { members, .. }) => (0..members.len()).collect(),
            None => Vec::new(),
        }
    }
    /// The columns of the shown rows: activity, level, size, leader and status of a team, or name,
    /// level, vocation and status of an applicant.
    pub fn visible_cells(&self) -> Vec<Vec<String>> {
        match &self.result {
            Some(TeamFinderResult::Browse { listings, .. }) => self
                .visible_indices()
                .into_iter()
                .filter_map(|index| listings.get(index))
                .map(|row| {
                    vec![
                        target_label(row.listing.target),
                        format!("{}–{}", row.listing.min_level, row.listing.max_level),
                        format!("{}/{}", row.occupied_slots, row.listing.slots),
                        row.name.clone(),
                        membership_label(row.status).into(),
                    ]
                })
                .collect(),
            Some(TeamFinderResult::Applicants { members, .. }) => members
                .iter()
                .map(|row| {
                    vec![
                        row.name.clone(),
                        row.level.to_string(),
                        vocation_label(row.vocation).into(),
                        membership_label(row.status).into(),
                    ]
                })
                .collect(),
            None => Vec::new(),
        }
    }
    pub fn visible_names(&self) -> Vec<String> {
        let indices = self.visible_indices();
        match &self.result {
            Some(TeamFinderResult::Browse { listings, .. }) => indices
                .into_iter()
                .filter_map(|index| listings.get(index))
                .map(|row| {
                    lfmt!(
                        "{} — {}–{}; {} free; {}; {}",
                        row.name,
                        row.listing.min_level,
                        row.listing.max_level,
                        row.listing.slots.saturating_sub(row.occupied_slots),
                        target_label(row.listing.target),
                        membership_label(row.status)
                    )
                })
                .collect(),
            Some(TeamFinderResult::Applicants { members, .. }) => members
                .iter()
                .map(|row| {
                    lfmt!(
                        "{} — level {}; {}",
                        row.name,
                        row.level,
                        membership_label(row.status)
                    )
                })
                .collect(),
            None => Vec::new(),
        }
    }
}

pub(super) fn target_label(target: crate::team_finder_leader::TeamTarget) -> String {
    use crate::team_finder_leader::TeamTarget;
    match target {
        TeamTarget::Boss(id) => lfmt!("Boss #{}", id),
        TeamTarget::Hunt { kind, area } => lfmt!("Hunt #{} in area #{}", kind, area),
        TeamTarget::Quest(id) => lfmt!("Quest #{}", id),
    }
}

/// The base vocation of the ids that the server sends with an applicant (`client_vocation`).
fn vocation_label(id: u8) -> &'static str {
    match id {
        1 | 11 => tr!("Knight"),
        2 | 12 => tr!("Paladin"),
        3 | 13 => tr!("Sorcerer"),
        4 | 14 => tr!("Druid"),
        5 | 15 => tr!("Monk"),
        _ => "",
    }
}

pub(super) fn membership_label(status: MemberStatus) -> &'static str {
    match status {
        MemberStatus::None => tr!("No application"),
        MemberStatus::Pending => tr!("Application pending"),
        MemberStatus::Invited => tr!("Invited to join"),
        MemberStatus::Accepted => tr!("Accepted into the team"),
        MemberStatus::Denied => tr!("Application declined"),
    }
}
