use crate::play::feature_0115_mail::protocol::accepted;
use oteryn_client_runtime::{
    party_skull as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::party_skull::{Intent, Panel};
pub(in crate::play) fn command(_: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_PARTY_SKULL_V1,
        kind: wire::COMMAND_TYPE_PARTY_SKULL_QUERY,
        payload: if intent == Intent::PvpStatus {
            vec![8, 1]
        } else {
            Vec::new()
        },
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

    if command.payload == [8, 1] {
        super::view::pvp_status::apply(panel, result);
        return;
    }
    if !accepted(result) {
        panel.feedback = tr!("The server refused the request").into();
        return;
    }
    let Ok(icons) = wire::decode_party_icons(&result.payload) else {
        panel.feedback = tr!("Invalid party icons reply").into();
        return;
    };
    show_icons(panel, result.server_sequence, &icons);
}
fn show_icons(panel: &mut Panel, sequence: u64, icons: &[wire::PartyIcon]) {
    // Replies and queued visibility events can reach the mailbox in a different order.
    if sequence <= panel.icon_sequence {
        return;
    }
    panel.icon_sequence = sequence;
    panel.icons = icons.to_vec();
    panel.summary = if icons.is_empty() {
        tr!("No visible party icons").into()
    } else {
        icons
            .iter()
            .map(|icon| {
                lfmt!(
                    "Entity {:02x?} / {} | Shield: {} | Skull: {}",
                    icon.entity.identity,
                    icon.entity.generation,
                    shield(icon.shield),
                    skull(icon.skull)
                )
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    };
    panel.feedback = tr!("Party icons updated").into();
}
fn shield(value: u8) -> &'static str {
    [
        tr!("None"),
        tr!("Invitation yellow"),
        tr!("Invitation blue"),
        tr!("Member"),
        tr!("Leader"),
        tr!("Shared member"),
        tr!("Shared leader"),
        tr!("Inactive blinking member"),
        tr!("Inactive blinking leader"),
        tr!("Inactive member"),
        tr!("Inactive leader"),
        tr!("Outsider gray"),
    ][usize::from(value)]
}
fn skull(value: u8) -> &'static str {
    [
        tr!("None"),
        tr!("Yellow"),
        tr!("Green"),
        tr!("White"),
        tr!("Red"),
        tr!("Black"),
        tr!("Orange"),
    ][usize::from(value)]
}

pub(in crate::play) fn reduce(panel: &mut Panel, events: &[oteryn_session::SessionEvent]) {
    if !panel.selected {
        return;
    }
    for event in events {
        match event {
            oteryn_session::SessionEvent::PartyIcons(delta) => {
                show_icons(panel, delta.server_sequence, &delta.value)
            }
            oteryn_session::SessionEvent::WorldSpatialEntities(delta)
                if !delta.value.leave.is_empty() =>
            {
                let mut icons = panel.icons.clone();
                icons.retain(|icon| !delta.value.leave.contains(&icon.entity));
                show_icons(panel, delta.server_sequence, &icons);
            }
            oteryn_session::SessionEvent::GatedSnapshotReplaced(delta)
                if delta.value.domain_id == 1 =>
            {
                show_icons(panel, delta.server_sequence, &[])
            }
            _ => {}
        }
    }
}
#[cfg(test)]
#[path = "tests/e2e_s02.rs"]
mod e2e_s02;
#[cfg(test)]
#[path = "tests/e2e_s08.rs"]
mod e2e_s08;
