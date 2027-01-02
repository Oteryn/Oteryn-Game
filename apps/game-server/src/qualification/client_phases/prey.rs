use super::*;
pub(super) async fn prey(client: &mut oteryn_dev_client::DevClientSession) -> TestResult<()> {
    use oteryn_dev_client::{client_runtime::prey, client_ui::prey as ui};
    if !client.selected_capabilities().contains(&140) {
        evidence(
            "mechanic=prey skipped=capability_140_not_selected source=crates/gameplay/dispatch-combat/src/gameplay_transport/world_required_capabilities.rs:26",
        );
        return Ok(());
    }
    let mut panel = ui::PreyPanel {
        selected: true,
        ..Default::default()
    };
    let command = ui::request(&mut panel, ui::Intent::Refresh).ok_or("prey request")?;
    let reply = send_retrying_busy(client, &command).await?;
    if !ui::apply_result(&mut panel, &reply) || panel.confirmed.is_none() {
        return Err(format!("prey reducer did not load state: {}", described(&reply)).into());
    }
    evidence("mechanic=prey client_codec=real reducer=real state=loaded");
    let before = panel
        .confirmed
        .as_ref()
        .and_then(|state| state.slots.iter().find(|slot| slot.state != 0))
        .cloned();
    let Some(before) = before else {
        evidence(
            "mechanic=prey skipped=no_unlocked_slot source=crates/gameplay/durability/src/durability/prey/storage.rs:99",
        );
        return Ok(());
    };
    let command = ui::request(&mut panel, ui::Intent::ListReroll { slot: before.slot })
        .ok_or("prey reroll")?;
    let reply = send_retrying_busy(client, &command).await?;
    let result = prey::prey::decode_reply(&reply.payload)
        .map_err(|error| format!("prey reroll reply: {error:?}; {}", described(&reply)))?;
    let applied = ui::apply_result(&mut panel, &reply);
    if result.status != 0 {
        evidence(&format!(
            "mechanic=prey skipped=list_reroll_refused_status_{} source=crates/gameplay/durability/src/durability/prey/command.rs:227",
            result.status
        ));
        return Ok(());
    }
    let after = panel.slot(before.slot).ok_or("prey reroll lost slot")?;
    if !applied || after.creatures.is_empty() || after.free_reroll_at <= before.free_reroll_at {
        return Err(format!(
            "prey reroll did not change the current slot deadline and populate candidates: {}",
            described(&reply)
        )
        .into());
    }
    evidence(
        "mechanic=prey list_reroll=committed current_slot_candidates=nonempty free_reroll_deadline=advanced",
    );
    Ok(())
}

fn described(reply: &oteryn_dev_client::client_runtime::prey::PreyResponse) -> String {
    format!(
        "request={:?} reply-status={:?} refusal={:?} current-read={}",
        reply.request,
        reply.status,
        oteryn_protocol_oteryn::refusal_detail::split_command_refusal_detail(&reply.payload)
            .map(|(_, detail)| detail),
        reply.current.is_some(),
    )
}

/// A typed Busy refusal changed nothing, so the same request is sent again, within the bound
/// that fixture logout gives a Busy reply.
async fn send_retrying_busy(
    client: &mut oteryn_dev_client::DevClientSession,
    request: &oteryn_dev_client::client_runtime::prey::prey::Request,
) -> TestResult<oteryn_dev_client::client_runtime::prey::PreyResponse> {
    use oteryn_dev_client::client_runtime::prey;
    use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_command_refusal_detail};
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let reply = prey::send(client.session_mut(), request).await?;
        let busy = reply.status == prey::CommandStatus::Rejected
            && matches!(
                split_command_refusal_detail(&reply.payload),
                Ok(([], Some(RefusalDetail::Busy)))
            );
        if !busy || tokio::time::Instant::now() >= deadline {
            return Ok(reply);
        }
        client
            .service_liveness(std::time::Duration::from_millis(250))
            .await?;
    }
}
