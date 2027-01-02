use crate::play::feature_0115_mail::protocol::accepted;
use oteryn_client_runtime::{
    party_skull as wire,
    boss_encounter::COMMAND_BUSY_REFUSAL,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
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
pub(in crate::play) fn apply_to_mailbox(
    mailbox: &mut crate::play::mailbox::Mailbox,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    let panel = &mut mailbox.properties.party_skull;
    if !apply(panel, command, result, &mailbox.entities_wire) {
        return;
    }
    super::view::pvp_status::show_incoming_attackers(panel, &mailbox.entities_wire);
    if let Some(reports) = &mut mailbox.capture_pvp_reports
        && std::mem::take(&mut reports.requested)
        && let Some(incoming) = &panel.incoming_ids
    {
        reports
            .ids
            .extend(incoming.iter().chain(&panel.outgoing_ids).copied());
    }
}

pub(super) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
    entities: &[oteryn_session::WorldSpatialEntity],
) -> bool {
    if !panel.pending || panel.pending_kind != command.kind {
        return false;
    }
    panel.pending = false;

    let busy = matches!(
        result.status,
        CommandStatus::Rejected | CommandStatus::DuplicateReplay
    ) && result.payload == COMMAND_BUSY_REFUSAL;
    if command.payload == [8, 1] {
        super::view::pvp_status::apply(panel, result, entities);
        if busy {
            panel.feedback = oteryn_client_ui::localization::tr("The server is busy. Try again shortly.").into();
        }
        return panel.situation_attacker;
    }
    // A request made during this poll was not sent; the window's own poll asks again.
    // The notice may have been written before a language change.
    if oteryn_client_ui::localization::Language::ALL
        .into_iter()
        .any(|language| {
            panel.feedback
                == oteryn_client_ui::localization::translate(language, "Waiting for the server")
        })
    {
        panel.feedback.clear();
    }
    if busy {
        set_icon_query_error(panel, tr!("The server is busy. Party icons will retry shortly."));
        return false;
    }
    if !accepted(result) {
        set_icon_query_error(panel, tr!("The server refused the party icon request."));
        return false;
    }
    let Ok(icons) = wire::decode_party_icons(&result.payload) else {
        set_icon_query_error(panel, tr!("Invalid party icons reply"));
        return false;
    };
    panel.icon_query_error = None;
    show_icons(panel, &icons);
    false
}
fn set_icon_query_error(panel: &mut Panel, message: &'static str) {
    panel.icon_query_error = Some(message);
    set_icon_feedback(panel, message);
}
/// The open window shows the player's PvP status; the periodic icon query leaves it alone.
fn set_icon_feedback(panel: &mut Panel, message: &str) {
    if !panel.open {
        panel.feedback = message.into();
    }
}

fn show_icons(panel: &mut Panel, icons: &[wire::PartyIcon]) {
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
    set_icon_feedback(panel, tr!("Party icons updated"));
}
fn shield(value: u8) -> &'static str {
    [
        tr!("None"),
        tr!("Invitation blue"),
        tr!("Invitation yellow"),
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
            oteryn_session::SessionEvent::PartyIcons(delta) => show_icons(panel, &delta.value),
            oteryn_session::SessionEvent::WorldSpatialEntities(delta)
                if !delta.value.leave.is_empty() =>
            {
                let mut icons = panel.icons.clone();
                icons.retain(|icon| !delta.value.leave.contains(&icon.entity));
                show_icons(panel, &icons);
            }
            oteryn_session::SessionEvent::GatedSnapshotReplaced(delta)
                if delta.value.domain_id == 1 =>
            {
                show_icons(panel, &[])
            }
            _ => {}
        }
    }
}
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_s02.rs"]
mod e2e_s02;
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_s08.rs"]
mod e2e_s08;
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/feedback.rs"]
mod feedback;
