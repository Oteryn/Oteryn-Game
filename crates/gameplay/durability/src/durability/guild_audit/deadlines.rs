use super::*;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuildJobAuditProposal {
    pub version: u8,
    pub guild_id: [u8; 16],
    pub world_id: [u8; 16],
    pub step: u8,
    pub reason: i16,
    pub previous_revision: u64,
    pub revision: u64,
    pub occurred_at_unix_ms: i64,
}
impl GuildJobAuditProposal {
    pub fn checked_bytes(&self) -> Option<Vec<u8>> {
        if self.version != 1
            || self.step != 1
            || !matches!(self.reason, 1 | 2 | 4)
            || self.previous_revision == 0
            || self.previous_revision.checked_add(1) != Some(self.revision)
            || self.occurred_at_unix_ms <= 0
        {
            return None;
        }
        check_uuid_v7(&self.guild_id).ok()?;
        check_uuid_v7(&self.world_id).ok()?;
        serde_json::to_vec(self).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guild_job_audit_accepts_premium_deficit_reason() -> Result<(), serde_json::Error> {
        let id = [0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
        let mut proposal = GuildJobAuditProposal {
            version: 1,
            guild_id: id,
            world_id: id,
            step: 1,
            reason: 4,
            previous_revision: 1,
            revision: 2,
            occurred_at_unix_ms: 1,
        };
        assert_eq!(
            proposal.checked_bytes(),
            Some(serde_json::to_vec(&proposal)?)
        );
        proposal.reason = 3;
        assert_eq!(proposal.checked_bytes(), None);
        Ok(())
    }
}
