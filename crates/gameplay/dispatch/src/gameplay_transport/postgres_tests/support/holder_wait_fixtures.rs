//! Runs a command's owner while another owner keeps the durable holder.
use super::{TestResult, debug};
use crate::gameplay_transport::{ComposedFreshAdmission, detect_parked_command, fixture_checkout};

/// Fails when `work` answers although the holder is away, instead of parking its command.
pub(super) async fn parks_behind_a_busy_holder<T: std::fmt::Debug>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    work: impl Future<Output = T>,
) -> TestResult {
    super::maintain_authority_ready(owner).await;
    let pass = fixture_checkout(owner.root.checkout_semantic_pass()).map_err(debug)?;
    let attempt = detect_parked_command(work).await;
    let _ = pass.run(|_, _| Box::pin(async { Ok(()) })).await;
    match attempt {
        Ok(answer) => Err(format!("the command ended behind a busy holder: {answer:?}").into()),
        Err(_) => Ok(()),
    }
}

/// Lose an acknowledged commit while providing the holder recovery normally driven by the node.
pub(super) async fn lose_commit_reply<T>(
    root: &crate::durability::DurabilityRoot,
    command: crate::foundation::CommandRef,
    work: impl Future<Output = T>,
) -> TestResult<(T, bool)> {
    let work = crate::durability::with_store_commit_ack_loss(
        crate::durability::observe_store_command_commit(command, |_| {}, work),
    );
    tokio::pin!(work);
    loop {
        tokio::select! {
            answer = &mut work => return Ok(answer),
            ready = async {
                while !root.has_ready_demand() {
                    tokio::task::yield_now().await;
                }
                root.maintain_ready_once().await
            } => { ready?; }
        }
    }
}
