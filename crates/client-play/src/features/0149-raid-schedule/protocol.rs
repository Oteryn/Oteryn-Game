use crate::play::feature_0115_mail::protocol::accepted;
use oteryn_client_runtime::{
    raid_schedule as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::raid_schedule::{Intent, Panel};
pub(in crate::play) fn initialize(
    session: &impl crate::play::Stepper,
    previous: Option<bool>,
) -> Panel {
    let selected = session.feature_selected(wire::CAPABILITY_RAID_SCHEDULE_V1);
    // Capability 92 provides the server-message stream for raid announcements.
    let notices = session.feature_selected(92);
    Panel {
        selected,
        announcements: (selected && notices).then_some(previous.unwrap_or(true)),
        ..Default::default()
    }
}

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    let (kind, payload) = match intent {
        Intent::Query => (wire::COMMAND_TYPE_RAID_SCHEDULE_QUERY, Vec::new()),
        Intent::SetAnnouncements(enabled) if panel.announcements.is_some() => {
            (wire::COMMAND_TYPE_RAID_SUBSCRIBE, vec![u8::from(enabled)])
        }
        Intent::SetAnnouncements(_) => return Err(tr!("Unavailable in this session").into()),
    };
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_RAID_SCHEDULE_V1,
        kind,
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
    if command.kind == wire::COMMAND_TYPE_RAID_SUBSCRIBE {
        match wire::decode_raid_subscribe(&result.payload) {
            Ok(enabled) => {
                panel.announcements = Some(enabled);
                panel.feedback.clear();
            }
            Err(_) => panel.feedback = tr!("Invalid raid schedule reply").into(),
        }
        return;
    }
    let Ok(state) = wire::decode_raid_schedule_state(&result.payload) else {
        panel.feedback = tr!("Invalid raid schedule reply").into();
        return;
    };
    // Refresh reports the latest firing and carries no upcoming schedule data.
    panel.summary = if state.raid_key.is_empty() {
        tr!("No recorded raid firing").into()
    } else {
        lfmt!(
            "{} | {}\r\nCommitted steps: {} | Active creatures: {}",
            state.raid_key,
            if state.running {
                tr!("Running")
            } else {
                tr!("Completed")
            },
            state.committed_steps,
            state.active_creatures
        )
    };
    panel.feedback = tr!("Raid schedule updated").into();
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_w04.rs"]
mod e2e_w04;
