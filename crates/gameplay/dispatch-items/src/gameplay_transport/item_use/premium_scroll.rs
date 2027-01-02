//! Premium scroll (Item 14758): the texts of its use and the publisher that brings the burnt
//! scrolls to Platform and gives refused ones back
//! (`docs/contracts/OTERYN_GAME_PREMIUM_SCROLL_GRANT_V1.md`). Donor Crystal
//! `data/scripts/actions/items/premium_scroll.lua`.

use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_use::premium_scroll::{PremiumScrollGrant, PremiumScrollOutcome};
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::premium::client::PullFailure;
use crate::premium::scroll_grants;
use crate::premium::scroll_grants::{Client, Decision, Peer};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Duration;

pub const ACTIVATED: &str =
    "You have activated your 30 day premium time, relog to make it effective.";

pub const LIMIT_REACHED: &str = "You can not buy more than 365 days of premium account.";

/// Requests sent in one pass; the next pass starts after [`TICK`].
pub const GRANTS_PER_PASS: usize = 8;

pub const TICK: Duration = Duration::from_secs(5);

/// The answer of a use, whether this command consumed the scroll, and the refusal's text.
pub const fn answer(outcome: PremiumScrollOutcome) -> (UseDisposition, bool, Option<&'static str>) {
    match outcome {
        PremiumScrollOutcome::Requested => (UseDisposition::Committed, true, None),
        PremiumScrollOutcome::AlreadyCommitted => (UseDisposition::Committed, false, None),
        PremiumScrollOutcome::LimitReached => {
            (UseDisposition::NotPossible, false, Some(LIMIT_REACHED))
        }
        PremiumScrollOutcome::NoEvidence => (UseDisposition::NotPossible, false, None),
    }
}

/// Send the stored requests until the serving lifetime ends.
pub async fn run_premium_scroll_grants(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    client: Client,
) {
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        // A busy or lost store is tried again at the next tick: every row is still there.
        let _ = publish(root, authority, &client).await;
    }
}

/// One pass: return the scrolls of stored refusals, then send the due requests.
pub async fn publish(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    peer: &impl Peer,
) -> Result<(), DurabilityError> {
    let work = root.premium_scroll_work().await?;
    for receipt in work.refused {
        give_back(root, authority, receipt).await;
    }
    if !work.due {
        return Ok(());
    }
    for _ in 0..GRANTS_PER_PASS {
        let Some(grant) = root.take_premium_scroll_grant(authority).await? else {
            break;
        };
        if !send(root, authority, peer, &grant).await? {
            break;
        }
    }
    Ok(())
}

/// `false` when Platform gave no answer at all, which ends the pass.
pub async fn send(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    peer: &impl Peer,
    grant: &PremiumScrollGrant,
) -> Result<bool, DurabilityError> {
    let Some(body) = scroll_grants::request_body(grant) else {
        scroll_grants::alarm("encode");
        return Ok(true);
    };
    let answer = match peer.send(body).await {
        Ok(answer) => answer,
        Err(PullFailure::Status { status: 409, .. }) => {
            scroll_grants::alarm("conflict");
            return Ok(true);
        }
        Err(PullFailure::Status {
            status: 400..=428 | 430..=499,
            ..
        }) => {
            scroll_grants::alarm("rejected");
            return Ok(true);
        }
        Err(_) => return Ok(false),
    };
    let Some(decision) = scroll_grants::decode_answer(grant.receipt, &answer) else {
        scroll_grants::alarm("answer");
        return Ok(true);
    };
    let granted = decision == Decision::Granted;
    match root
        .answer_premium_scroll_grant(authority, grant.receipt, granted, answer)
        .await
    {
        Ok(()) => {}
        Err(DurabilityError::InvalidStoredState) => {
            scroll_grants::alarm("contradiction");
            return Ok(true);
        }
        Err(error) => return Err(error),
    }
    if !granted {
        give_back(root, authority, grant.receipt).await;
    }
    Ok(true)
}

/// A failed return changes nothing: the refused row brings the scroll back in a later pass.
pub async fn give_back(
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    receipt: [u8; 16],
) {
    if let Err(error) = root.return_premium_scroll(authority, receipt).await
        && !matches!(error, DurabilityError::Unavailable)
    {
        scroll_grants::alarm("return");
    }
}
