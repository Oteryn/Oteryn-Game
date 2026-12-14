use crate::guild::{
    GuildPanel,
    guild::{GuildMember, GuildSummary},
};
use oteryn_client_runtime::guildhall::GuildhallLeadershipIntent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Transfer,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub pending_kind: u32,
    pub fields: [String; 3],
    pub successor: Option<GuildhallLeadershipIntent>,
    pub feedback: String,
    pub summary: String,
}
impl Panel {
    pub fn selected_successor<'a>(&self, guild: &'a GuildPanel) -> Option<&'a GuildMember> {
        let choice = self.successor?;
        let own = leadership_guild(guild)?;
        if own.guild != choice.guild || own.revision != choice.expected_revision {
            return None;
        }
        successors(guild).find(|member| member.character == choice.successor)
    }

    pub fn begin(&mut self, kind: u32) -> bool {
        if !self.selected {
            self.feedback = tr!("Unavailable in this session").into();
            return false;
        }
        if self.pending {
            self.feedback = tr!("Waiting for the server").into();
            return false;
        }
        self.pending = true;
        self.pending_kind = kind;
        self.feedback.clear();
        true
    }
    pub fn failed(&mut self, message: &str) {
        self.pending = false;
        self.feedback = message.into();
    }
}

/// Transfer uses the same Guild revision for the leader's rank and the successor roster.
pub fn leadership_guild(guild: &GuildPanel) -> Option<&GuildSummary> {
    guild.own.as_ref().filter(|own| {
        guild.selected && own.own_rank == 1 && guild.roster_revision == Some(own.revision)
    })
}

pub fn successors(guild: &GuildPanel) -> impl Iterator<Item = &GuildMember> {
    guild.roster.iter().filter(|member| member.level == 2)
}
