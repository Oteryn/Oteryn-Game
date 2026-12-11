use oteryn_client_runtime::death_protection::{DeathOutcome, DeathReportReply};

/// Command 6331 keeps its owning capability and uses the selected reply layout.
pub fn decode(
    bytes: &[u8],
    outcome_selected: bool,
) -> Option<(DeathReportReply, Option<DeathOutcome>)> {
    if outcome_selected {
        DeathReportReply::decode_with_outcome(bytes)
    } else {
        DeathReportReply::decode(bytes).map(|reply| (reply, None))
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
