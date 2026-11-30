use crate::play::feature_0115_mail::protocol::accepted;
use oteryn_client_runtime::{
    raid_schedule as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::{
    localization::{Language, current},
    raid_schedule::{Intent, Panel},
};
pub(in crate::play) fn command(_: &Panel, _: Intent) -> Result<FeatureCommand, String> {
    let payload = Vec::new();
    wire::decode_raid_schedule_query(&payload).map_err(|_| tr!("Invalid raid query"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_RAID_SCHEDULE_V1,
        kind: wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY,
        payload,
    })
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;
    if !accepted(result) {
        panel.feedback = tr!("The server refused the request").into();
        return;
    }
    let Ok(state) = wire::decode_raid_schedule_state(&result.payload) else {
        panel.feedback = tr!("Invalid raid schedule reply").into();
        return;
    };
    // Refresh reports the latest firing and carries no upcoming schedule data.
    panel.summary = if state.raid_key.is_empty() {
        let text = match current() {
            Language::En => "No recorded raid firing",
            Language::De => "Kein Raid-Start aufgezeichnet",
            Language::Es => "No se ha registrado ningún inicio de incursión",
            Language::Pl => "Nie odnotowano rozpoczęcia najazdu",
            Language::Pt => "Nenhum início de incursão registrado",
            Language::Sv => "Ingen raidstart har registrerats",
        };
        text.into()
    } else {
        lfmt!(
            "{} | {}\r\nCommitted steps: {} | Active creatures: {}",
            state.raid_key,
            if state.running { tr!("Running") } else { tr!("Completed") },
            state.committed_steps,
            state.active_creatures
        )
    };
    panel.feedback = tr!("Raid schedule updated").into();
}

#[cfg(test)]
#[path = "tests/e2e_w04.rs"]
mod e2e_w04;
