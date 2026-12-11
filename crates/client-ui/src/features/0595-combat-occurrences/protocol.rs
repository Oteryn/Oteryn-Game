//! Native requests and confirmed pages for the Character's combat receipts.
use oteryn_client_runtime::{
    character_info::PageRequest,
    cyclopedia_character::kill_credits::{self, PlayerKillCredit},
    death_protection::{CAPABILITY_COMBAT_OCCURRENCES_V1, COMMAND_TYPE_DEATH_OCCURRENCE},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};

pub fn request_death_occurrence() -> FeatureCommand {
    FeatureCommand {
        capability: CAPABILITY_COMBAT_OCCURRENCES_V1,
        kind: COMMAND_TYPE_DEATH_OCCURRENCE,
        payload: Vec::new(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KillCredits {
    pub selected: bool,
    pub(crate) pending: Option<PageRequest>,
    page: Option<(PageRequest, Vec<PlayerKillCredit>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    First,
    Previous,
    Next,
}

impl KillCredits {
    pub fn rows(&self) -> Option<&[PlayerKillCredit]> {
        self.page.as_ref().map(|(_, rows)| rows.as_slice())
    }

    pub(crate) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn clear_page(&mut self) {
        self.cancel();
        self.page = None;
    }

    pub fn can_page(&self, direction: Page) -> bool {
        self.selected && self.pending.is_none() && self.offset(direction).is_some()
    }

    fn offset(&self, direction: Page) -> Option<u16> {
        match direction {
            Page::First => Some(0),
            Page::Previous => {
                let (page, _) = self.page.as_ref()?;
                (page.offset > 0).then(|| page.offset.saturating_sub(u16::from(page.limit)))
            }
            Page::Next => {
                let (page, rows) = self.page.as_ref()?;
                (rows.len() == usize::from(page.limit))
                    .then(|| page.offset.checked_add(u16::from(page.limit)))
                    .flatten()
            }
        }
    }
}

pub fn request_kill_credits(
    state: &mut KillCredits,
    direction: Page,
    limit: u8,
) -> Option<FeatureCommand> {
    if !state.can_page(direction) {
        return None;
    }
    let page = PageRequest::new(state.offset(direction)?, limit)?;
    state.pending = Some(page);
    Some(FeatureCommand {
        capability: CAPABILITY_COMBAT_OCCURRENCES_V1,
        kind: kill_credits::COMMAND_TYPE_PLAYER_KILL_CREDITS,
        payload: kill_credits::encode_request(page).to_vec(),
    })
}

pub(crate) fn apply_kill_credits(
    state: &mut KillCredits,
    result: &GatedCommandResult,
) -> Result<(), &'static str> {
    let page = state
        .pending
        .take()
        .ok_or(tr!("The server returned an invalid character view"))?;
    apply_kill_credits_reply(state, page, result)
}

pub(crate) fn apply_kill_credits_reply(
    state: &mut KillCredits,
    page: PageRequest,
    result: &GatedCommandResult,
) -> Result<(), &'static str> {
    state.cancel();
    if !matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) {
        return Err(tr!("The server refused the character query"));
    }
    let rows = kill_credits::decode_reply(&result.payload)
        .filter(|rows| rows.len() <= usize::from(page.limit))
        .ok_or(tr!("The server returned an invalid character view"))?;
    state.page = Some((page, rows));
    Ok(())
}
