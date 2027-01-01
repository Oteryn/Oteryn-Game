use super::{REROLL_TOKEN_CAP, TaskBoardPanel, tree};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TaskBoardStatus {
    #[default]
    Idle,
    Refused {
        command_id: Option<u64>,
        code: Option<u8>,
    },
    InvalidReply(u64),
    LegacyConfirmed,
    Unavailable,
    SessionEnded,
    TalismanSelectionRequired,
    TalismanAtMaximum,
    /// The request has no answer; the text says what became of it.
    Dropped(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DailyBountyClaim {
    Unavailable,
    Unknown,
    AtTokenCap,
    AlreadyClaimed,
    Available,
}

impl TaskBoardPanel {
    pub fn can_replace_oldest_bounty_token(&self) -> bool {
        self.daily_bounty_claim() == DailyBountyClaim::AtTokenCap
            && self.weekly.as_ref().is_some_and(|board| {
                board.bounty.rerolls == REROLL_TOKEN_CAP
                    && !board.bounty.daily_bounty_claimed_for_committed_reset
            })
    }

    pub fn daily_bounty_claim(&self) -> DailyBountyClaim {
        if !self.daily_bounty_selected || !self.daily_bounty_claimed_selected {
            return DailyBountyClaim::Unavailable;
        }
        let Some(reply) = &self.weekly else {
            return DailyBountyClaim::Unknown;
        };
        if reply.bounty.rerolls >= REROLL_TOKEN_CAP {
            DailyBountyClaim::AtTokenCap
        } else if reply.bounty.daily_bounty_claimed_for_committed_reset {
            DailyBountyClaim::AlreadyClaimed
        } else {
            DailyBountyClaim::Available
        }
    }

    pub fn feedback(&self) -> Option<&'static str> {
        if self.pending && !self.quiet {
            return Some(tr!("Waiting for the server"));
        }
        Some(match self.status {
            TaskBoardStatus::Idle => return None,
            TaskBoardStatus::Refused {
                code: Some(code), ..
            } => return tree::refusal_message(code),
            TaskBoardStatus::Refused { code: None, .. } => {
                tr!("The server refused the Task Board action")
            }
            TaskBoardStatus::InvalidReply(_) => {
                tr!("The server returned an invalid Task Board reply")
            }
            TaskBoardStatus::LegacyConfirmed => tr!("The server confirmed the Task Board action"),
            TaskBoardStatus::Unavailable => tr!("Task Board is unavailable in this session"),
            TaskBoardStatus::SessionEnded => tr!("The session has ended"),
            TaskBoardStatus::TalismanSelectionRequired => {
                tr!("Refresh the board and select a talisman path")
            }
            TaskBoardStatus::TalismanAtMaximum => tr!("Maximum talisman level reached"),
            TaskBoardStatus::Dropped(text) => text,
        })
    }
}
