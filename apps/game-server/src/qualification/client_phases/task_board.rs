use super::*;
pub(super) async fn task_board(client: &mut oteryn_dev_client::DevClientSession) -> TestResult<()> {
    use oteryn_dev_client::client_ui::task_board as ui;
    if !client.selected_capabilities().contains(&72) {
        evidence(
            "mechanic=task_board skipped=capability_72_not_selected source=crates/gameplay/dispatch-combat/src/gameplay_transport/world_required_capabilities.rs:26",
        );
        return Ok(());
    }
    let mut panel = ui::TaskBoardPanel {
        selected: true,
        ..Default::default()
    };
    let request = ui::weekly_request(&mut panel, None).ok_or("weekly query")?;
    let reply = send_named(client, "weekly query", &request).await?;
    if reply.refusal != 0 || reply.weekly.started {
        return Err(format!(
            "new character weekly state: weekly query {request:?} reply={reply:?}"
        )
        .into());
    }
    ui::apply_weekly(&mut panel, reply);
    let request = ui::weekly_request(&mut panel, Some(0)).ok_or("weekly start")?;
    let reply = send_named(client, "weekly start", &request).await?;
    if reply.refusal != 0 {
        // Refusal 3 is the level 8 minimum (task_board_full.rs).
        return Err(format!(
            "needed: weekly task start accepted; weekly start {request:?} refusal={}",
            reply.refusal
        )
        .into());
    }
    ui::apply_weekly(&mut panel, reply);
    let request = ui::weekly_request(&mut panel, None).ok_or("weekly current query")?;
    ui::apply_weekly(
        &mut panel,
        send_named(client, "weekly current query", &request).await?,
    );
    let current = panel
        .weekly
        .ok_or_else(|| format!("weekly reducer lost state: weekly current query {request:?}"))?;
    if current.refusal != 0
        || !current.weekly.started
        || current.weekly.difficulty != 0
        || current.weekly.kills.is_empty()
    {
        return Err(format!(
            "weekly task start was not reflected by current query: weekly current query {request:?} reply={current:?}"
        )
        .into());
    }
    evidence(
        "mechanic=task_board weekly_start=committed current_query_started=true difficulty=0 kill_tasks=nonempty",
    );
    Ok(())
}

/// Names the request and keeps the session error as the source, which the verdict classifies.
#[derive(Debug)]
struct RequestError {
    name: &'static str,
    request: String,
    source: oteryn_dev_client::SessionError,
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} {}: {}", self.name, self.request, self.source)
    }
}

impl std::error::Error for RequestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

async fn send_named(
    client: &mut oteryn_dev_client::DevClientSession,
    name: &'static str,
    request: &oteryn_dev_client::client_runtime::task_board::task_board::full::Request,
) -> TestResult<oteryn_dev_client::client_runtime::task_board::task_board::full::Reply> {
    oteryn_dev_client::client_runtime::task_board::send_full(client.session_mut(), request)
        .await
        .map_err(|source| -> Box<dyn std::error::Error> {
            Box::new(RequestError {
                name,
                request: format!("{request:?}"),
                source,
            })
        })
}
