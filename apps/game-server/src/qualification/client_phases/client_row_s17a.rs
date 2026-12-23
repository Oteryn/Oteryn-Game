//! S17a.client (livestream: caster on/off, password, description) through the client's cast
//! control panel: the panel applies the server's answer to its state query and its Start.
//!
//! A node-boot server runs no cast service (no `OTERYN_CAST_ENABLED`, no Platform cast mTLS), and
//! the wire carries no password or description text, so this row cannot pass.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, logout, report};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::cast;
use oteryn_dev_client::client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_dev_client::client_ui::cast_control::{self, Panel};

/// The node-boot configuration and the Platform-owned settings that the row lacks.
const NEEDED: &str = "needed:OTERYN_CAST_ENABLED+platform-cast-mTLS;password-and-description-are-platform-account-settings-with-no-node-boot-Platform-route";

/// Send the panel's cast control command for `action`.
pub(super) async fn control(
    client: &mut DevClientSession,
    panel: &Panel,
    action: usize,
) -> TestResult<ServerMechanicResponse> {
    let message = cast_control::command(panel, action)
        .map_err(|error| format!("step=cast-command;observed={error}"))?;
    let payload = message
        .encode()
        .map_err(|error| format!("step=encode;observed={error:?}"))?;
    Ok(client
        .session_mut()
        .gated_command(
            cast::CAPABILITY_CAST_CONTROL_V1,
            cast::COMMAND_TYPE_CAST_CONTROL,
            &payload,
        )
        .await?)
}

/// Apply an accepted cast reply to the control panel and record the action, the reply payload
/// and the text the panel shows for it.
pub(super) fn apply(
    log: &mut String,
    panel: &mut Panel,
    action: usize,
    reply: &ServerMechanicResponse,
) -> TestResult {
    ensure(
        reply.status == CommandStatus::Accepted,
        "cast-reply",
        reply.status,
    )?;
    let message = cast_control::Message::decode(&reply.payload)
        .map_err(|error| format!("step=cast-decode;observed={error:?}"))?;
    panel
        .apply(message)
        .map_err(|error| format!("step=cast-apply;observed={error}"))?;
    log.push_str(&format!(
        "control {action} {} {}\n",
        hex(&reply.payload),
        hex(cast_control::panel_text(panel).as_bytes())
    ));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut client = connect_world(clients, 0x15).await?;
    ensure(
        client
            .selected_capabilities()
            .contains(&cast::CAPABILITY_CAST_CONTROL_V1),
        "capability",
        "needed:capability-290-selected-at-join",
    )?;
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let mut log = String::new();
    let reply = control(&mut client, &panel, 5).await?;
    apply(&mut log, &mut panel, 5, &reply)?;
    ensure(
        !panel.active && cast_control::panel_text(&panel).starts_with("Casting off"),
        "state-query",
        cast_control::panel_text(&panel),
    )?;
    let reply = control(&mut client, &panel, 0).await?;
    let started = if reply.status == CommandStatus::Accepted {
        apply(&mut log, &mut panel, 0, &reply)?;
        ensure(panel.active, "start", cast_control::panel_text(&panel))?;
        let reply = control(&mut client, &panel, 1).await?;
        apply(&mut log, &mut panel, 1, &reply)?;
        ensure(!panel.active, "stop", cast_control::panel_text(&panel))?;
        "start-and-stop-accepted"
    } else {
        ensure(!panel.active, "start", cast_control::panel_text(&panel))?;
        "start-refused"
    };
    write_capture("s17a-exchanges.txt", &log)?;
    logout(&mut client).await?;
    Err(format!("step=cast-start;observed=panel-off-then-{started};{NEEDED}").into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S17a.client", 90, journey(clients)).await;
}
