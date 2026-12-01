use super::{EntityRef, PartyCommand, PartyPanel, party};

pub(super) fn prepare(panel: &PartyPanel, target: EntityRef) -> Result<PartyCommand, &'static str> {
    if !panel.can_revoke(target) {
        return Err(tr!("Select an invitation first"));
    }
    PartyCommand::intent(party::PartyIntent::Revoke(target))
        .map_err(|_| tr!("The party request could not be encoded"))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
