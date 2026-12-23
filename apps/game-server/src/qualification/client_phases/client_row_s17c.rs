//! S17c.client (livestream: viewer chat and moderation). The caster-side part runs through the
//! client's cast panels: without an active cast they offer no chat or moderation, and the server
//! is asked what it answers to a caster chat line. A viewer join with an unissued ticket must be
//! refused.
//!
//! No node-boot route issues a viewer ticket or opens the cast listener, so this row cannot pass.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, logout, report};
use super::client_row_s17a::{apply, control};
use super::client_row_s17b::{NEEDED, refused_viewer_join};
use super::*;
use oteryn_dev_client::client_runtime::cast;
use oteryn_dev_client::client_runtime::server_mechanic::CommandStatus;
use oteryn_dev_client::client_ui::cast_chat;
use oteryn_dev_client::client_ui::cast_control::Panel;

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let refused = refused_viewer_join(clients).await?;
    let mut client = connect_world(clients, 0x1b).await?;
    for capability in [
        cast::CAPABILITY_CAST_CONTROL_V1,
        cast::CAPABILITY_CAST_CHAT_V1,
    ] {
        ensure(
            client.selected_capabilities().contains(&capability),
            "capability",
            format!("needed:capability-{capability}-selected-at-join"),
        )?;
    }
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let mut log = String::new();
    let reply = control(&mut client, &panel, 5).await?;
    apply(&mut log, &mut panel, 5, &reply)?;
    let chat_panel = cast_chat::Panel {
        selected: true,
        ..Default::default()
    };
    let offered = cast_chat::protocol::command(&chat_panel, &panel, "hello", "", 0, [1; 16]);
    ensure(
        offered.is_err(),
        "chat-without-cast",
        "panel-built-a-chat-command",
    )?;
    let payload = cast::Message::Reply("hello".to_owned())
        .encode()
        .map_err(|error| format!("step=encode;observed={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            cast::CAPABILITY_CAST_CHAT_V1,
            cast::COMMAND_TYPE_CAST_CHAT,
            &payload,
        )
        .await?;
    ensure(
        reply.status != CommandStatus::Accepted,
        "chat-without-cast",
        reply.status,
    )?;
    log.push_str(&format!("chat {:?} {}\n", reply.status, hex(&reply.payload)));
    write_capture("s17c-exchanges.txt", &log)?;
    logout(&mut client).await?;
    Err(format!(
        "step=viewer-chat;observed=no-chat-without-cast,join-refused:{refused},chat-reply:{:?};{NEEDED}",
        reply.status
    )
    .into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S17c.client", 90, journey(clients)).await;
}
