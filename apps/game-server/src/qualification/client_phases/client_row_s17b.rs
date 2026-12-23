//! S17b.client (livestream: read-only viewer login and fan-out). The player-side part runs
//! through the client's consent panel: query, change and restore the character's consent. A
//! viewer join with a ticket Platform never issued must be refused.
//!
//! No node-boot route issues a viewer ticket or opens the cast listener, so this row cannot pass.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, logout, report};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{CastViewerSession, cast};
use oteryn_dev_client::client_ui::cast_consent::{self, protocol};
use oteryn_dev_client::client_ui::cast_control::Panel;
use tokio_rustls::rustls::pki_types::ServerName;

pub(super) const NEEDED: &str = "needed:cast-listener-and-platform-issued-viewer-ticket";

/// The viewer's first frame, a cast Join with a ticket Platform never issued, on the real
/// listener. Returns the session error of the refused join.
pub(super) async fn refused_viewer_join(clients: &SeamClients<'_>) -> TestResult<String> {
    let connector =
        crate::qualification::connector(clients.certificate, &crate::qualification::EXACT)?;
    let tcp = tokio::net::TcpStream::connect(clients.address).await?;
    let stream = connector
        .connect(ServerName::try_from("localhost")?, tcp)
        .await?;
    match CastViewerSession::join(
        stream,
        b"oteryn-qualification-unissued-ticket",
        Duration::from_secs(5),
    )
    .await
    {
        Ok(_) => Err("step=viewer-join;observed=joined-with-an-unissued-ticket".into()),
        Err(error) => Ok(format!("{error:?}")),
    }
}

/// Send the consent panel's query (`None`) or change, apply the reply to it and record the
/// request, the reply payload and the panel text.
async fn consent(
    log: &mut String,
    client: &mut DevClientSession,
    panel: &mut Panel,
    allowed: Option<bool>,
) -> TestResult<bool> {
    let message = protocol::request(panel, allowed)
        .map_err(|error| format!("step=consent-command;observed={error}"))?;
    let payload = message
        .encode()
        .map_err(|error| format!("step=encode;observed={error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            cast::CAPABILITY_CAST_CONSENT_V1,
            cast::COMMAND_TYPE_CAST_CONSENT,
            &payload,
        )
        .await?;
    protocol::apply(panel, &reply.payload).map_err(|error| {
        format!(
            "step=consent-apply;observed=reply:{:?},{error}",
            reply.status
        )
    })?;
    log.push_str(&format!(
        "consent {} {} {}\n",
        match allowed {
            None => "query",
            Some(true) => "on",
            Some(false) => "off",
        },
        hex(&reply.payload),
        hex(cast_consent::panel_text(panel).as_bytes())
    ));
    Ok(panel.allow_shown)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let refused = refused_viewer_join(clients).await?;
    let mut client = connect_world(clients, 0x1a).await?;
    ensure(
        client
            .selected_capabilities()
            .contains(&cast::CAPABILITY_CAST_CONSENT_V1),
        "capability",
        "needed:capability-292-selected-at-join",
    )?;
    let mut panel = Panel {
        consent_selected: true,
        ..Panel::default()
    };
    let mut log = String::new();
    let initial = consent(&mut log, &mut client, &mut panel, None).await?;
    for wanted in [!initial, initial] {
        consent(&mut log, &mut client, &mut panel, Some(wanted)).await?;
        let held = consent(&mut log, &mut client, &mut panel, None).await?;
        let shown = cast_consent::panel_text(&panel);
        let line = format!(
            "Allow me to be shown in casts: {}",
            if wanted { "on" } else { "off" }
        );
        ensure(held == wanted && shown.contains(&line), "consent", shown)?;
    }
    write_capture("s17b-exchanges.txt", &log)?;
    logout(&mut client).await?;
    Err(format!(
        "step=viewer-join;observed=consent-panel-confirmed,join-refused:{refused};{NEEDED}"
    )
    .into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S17b.client", 90, journey(clients)).await;
}
