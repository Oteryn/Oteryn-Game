use crate::play::{Outbox, mailbox::lock};
#[cfg(bevy_shell)]
use crate::{combat_input::PlayCommand, play::PlayLink};
#[cfg(bevy_shell)]
use oteryn_client_runtime::{
    cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_QUERY, raw_feature::FeatureCommand,
};
use oteryn_client_runtime::{
    cyclopedia_map::raid_warnings as wire, raw_feature::GatedCommandResult,
};
use oteryn_client_ui::cyclopedia_map::RaidWarnings;
#[cfg(bevy_shell)]
use std::time::{Duration, Instant};

#[cfg(bevy_shell)]
const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn cyclopedia_raid_warnings_refresh(&self, manual: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.cyclopedia_map;
        let warnings = &mut panel.raid_warnings;
        let now = Instant::now();
        if !panel.geometry.open
            || !panel.selected
            || panel.pending
            || panel.speed_pending
            || !warnings.selected
            || warnings.pending
            || (!manual && warnings.refresh_at.is_some_and(|at| now < at))
        {
            return;
        }
        warnings.refresh_at = Some(now + REFRESH_INTERVAL);
        let request = PlayCommand::Feature(FeatureCommand {
            capability: wire::CAPABILITY_CYCLOPEDIA_RAID_WARNINGS_V1,
            kind: COMMAND_TYPE_CYCLOPEDIA_QUERY,
            payload: wire::QUERY.to_vec(),
        });
        warnings.pending = self.commands.send(request).is_ok();
        warnings.feedback = (!warnings.pending).then_some(tr!("The session has ended"));
    }
}

impl Outbox {
    pub(crate) fn cyclopedia_raid_warnings_initialize(&self, selected: bool) {
        lock(&self.0).properties.cyclopedia_map.raid_warnings = RaidWarnings {
            selected,
            ..Default::default()
        };
    }

    pub(crate) fn cyclopedia_raid_warnings_result(&self, result: &GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.properties.cyclopedia_map;
        let warnings = &mut panel.raid_warnings;
        if !std::mem::take(&mut warnings.pending) || !panel.geometry.open {
            return;
        }
        if !crate::play::feature_0115_mail::protocol::accepted(result) {
            warnings.confirmed = None;
            warnings.feedback = Some("The server refused the raid warning query");
            return;
        }
        match wire::decode(&result.payload) {
            Ok(confirmed) => {
                warnings.confirmed = Some(confirmed);
                warnings.feedback = None;
            }
            Err(_) => {
                warnings.confirmed = None;
                warnings.feedback = Some("Invalid raid warning reply");
            }
        }
    }
}
