//! T165: observe the authenticated actor's existing Premium fence and live gate.

use super::AdmissionRefusal;
use super::AdmissionRetryBudget;
use super::character_info::CharacterInfoReply;
use super::connection::AdmittedSession;
use super::spell_premium_coordinator::RegisteredSpellAccessOwner;
use crate::durability::DurabilityError;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::premium_fence::EntitlementState;
use crate::durability::premium_fence::PremiumAccountRecord;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_error_codes::FieldValue;
use oteryn_error_codes::Level;
use oteryn_error_codes::Line;
use oteryn_error_codes::emit;
use oteryn_protocol_oteryn::premium_overview::Feature;
use oteryn_protocol_oteryn::premium_overview::Overview;
use oteryn_protocol_oteryn::premium_overview::State;
use std::time::Duration;
use tokio::time::Instant;

const SNAPSHOT_WAIT: Duration = Duration::from_secs(2);

const SNAPSHOT_POLL: Duration = Duration::from_millis(100);

const ACCOUNT_WAIT: Duration = Duration::from_millis(250);

pub async fn query(
    owner: &AdmissionOwners<'_, '_, '_>,
    admitted: AdmittedSession,
) -> CharacterInfoReply {
    match observe(owner, admitted).await.and_then(|v| v.encode()) {
        Some(bytes) => CharacterInfoReply::Payload(bytes),
        None => CharacterInfoReply::Rejected,
    }
}

pub async fn observe(
    owner: &AdmissionOwners<'_, '_, '_>,
    admitted: AdmittedSession,
) -> Option<Overview> {
    let fence = admitted.item_fence?;
    if !super::battle_instinct_status::actor_is_current(&*owner.runtime.lock().await, admitted) {
        return None;
    }
    let account = resolve_account(owner, fence).await?;
    let mut result = Overview {
        state: State::Unavailable,
        authority_revision: 0,
        observed_at_us: 0,
        expires_at_us: None,
        valid_for_us: 0,
        features: features(false),
    };
    if let Some(coordinator) = owner.premium_coordinator {
        // One first-snapshot budget covers both the scheduled pull and the durable poll.
        let snapshot_deadline = Instant::now() + SNAPSHOT_WAIT;
        let _ =
            tokio::time::timeout_at(snapshot_deadline, owner.premium.wait_for_snapshot(account))
                .await;
        let budget = AdmissionRetryBudget::for_command(owner.root);
        let view = coordinator.view(account);
        if let RegisteredSpellAccessOwner::Premium {
            consumer, clock, ..
        } = view.as_ref()
            && clock.read_current_window().is_some()
        {
            let record = budget
                .retry_durability("premium_overview_fence", || {
                    snapshot_record(owner, account, snapshot_deadline)
                })
                .await
                .ok()?;
            let current = budget
                .retry_durability("premium_overview_activation", || {
                    coordinator.market_premium_gate(account)
                })
                .await
                .unwrap_or(false);
            let now = clock.read_current_window();
            if let Some(now) = now {
                result.observed_at_us = now.upper_us().max(0);
            }
            if !record.conflicting
                && let Some(now) = now
                && let Some(fence) = record.fence.filter(|f| !f.conflicting)
            {
                let e = fence.latest;
                result.authority_revision = e.authority_revision;
                result.expires_at_us = (e.effective_until_us > 0).then_some(e.effective_until_us);
                result.state = match e.state {
                    EntitlementState::None => State::None,
                    EntitlementState::Active => State::Active,
                    EntitlementState::Expired => State::Expired,
                    EntitlementState::Revoked => State::Revoked,
                    EntitlementState::NotYetEffective => State::Scheduled,
                };
                if current
                    && let Some(current) = consumer
                        .current_premium(account, Some(now))
                        .filter(|c| c.authority_revision == e.authority_revision)
                {
                    result.valid_for_us =
                        u64::try_from(current.benefit_until_us.checked_sub(now.upper_us())?)
                            .ok()?
                            .min(60_000_000);
                }
                result.features = features(result.valid_for_us > 0);
            }
        }
    }
    // An ownership/lease takeover during the observation cannot return a predecessor's account.
    if resolve_account(owner, fence).await? != account
        || !super::battle_instinct_status::actor_is_current(&*owner.runtime.lock().await, admitted)
    {
        return None;
    }
    Some(result)
}

// The scheduled pull also uses the shared holder. Retrying only checkout
// misses preserves the account/lease verification on both sides of the wait.
async fn resolve_account(
    owner: &AdmissionOwners<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
) -> Option<[u8; 16]> {
    let deadline = super::operation_deadline(ACCOUNT_WAIT).min(Instant::now() + ACCOUNT_WAIT);
    let retry = AdmissionRetryBudget {
        deadline,
        backoff: SNAPSHOT_POLL,
        ..AdmissionRetryBudget::for_command(owner.root)
    };
    let mut attempt = 0;
    loop {
        let read = owner
            .root
            .premium_overview_account(owner.character, owner.holder, fence);
        match tokio::time::timeout_at(deadline, read).await {
            Ok(Ok(account)) => return Some(account),
            Ok(Err(CharacterAuthorityError::Unavailable(error)))
                if super::checkout_outcome(&error).is_some() =>
            {
                attempt += 1;
                log_wait("account_holder_unavailable", attempt);
                if !retry
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
                {
                    return None;
                }
            }
            Ok(Err(_)) | Err(_) => return None,
        }
    }
}

fn log_wait(reason: &str, attempt: u64) {
    emit(
        "oteryn-game-server",
        &Line::new(Level::Info, "social", "premium_overview_wait")
            .field("reason", FieldValue::Token(reason))
            .field("attempt", FieldValue::U64(attempt)),
    );
}

/// Serve existing accepted evidence immediately. A first snapshot can be in
/// flight after admission, so allow a short wait for its durable result.
async fn snapshot_record(
    owner: &AdmissionOwners<'_, '_, '_>,
    account: [u8; 16],
    deadline: Instant,
) -> Result<PremiumAccountRecord, DurabilityError> {
    if !owner.premium.has_schedule(account) {
        return owner.root.load_premium_fence(account).await;
    }
    // The first read still gets a short grace when the scheduled pull used the shared budget.
    let first_read = deadline.max(Instant::now() + ACCOUNT_WAIT);
    let mut attempt = 0;
    loop {
        let read_deadline = if attempt == 0 { first_read } else { deadline };
        let result =
            tokio::time::timeout_at(read_deadline, owner.root.load_premium_fence(account)).await;
        let reason = match result {
            Ok(Ok(record)) if record.conflicting || record.fence.is_some() => return Ok(record),
            Ok(Ok(_)) => "awaiting_first_snapshot",
            Ok(Err(error)) if super::checkout_outcome(&error).is_some() => "holder_unavailable",
            Ok(Err(error)) => return Err(error),
            Err(_) => "deadline",
        };
        attempt += 1;
        log_wait(reason, attempt);
        if Instant::now() >= deadline || !owner.premium.has_schedule(account) {
            return Ok(PremiumAccountRecord {
                fence: None,
                conflicting: false,
            });
        }
        tokio::time::sleep_until((Instant::now() + SNAPSHOT_POLL).min(deadline)).await;
    }
}

pub fn features(enabled: bool) -> Vec<Feature> {
    [
        (
            "Premium channels",
            "Enter Premium-only channels when the world and channel permit it.",
        ),
        (
            "Promotion benefits",
            "Use promotion benefits while the character has the required promotion.",
        ),
        (
            "Premium spells",
            "Use learned Premium spells when vocation, level and other spell rules permit it.",
        ),
        (
            "Private channels",
            "Create private channels where the channel service is available.",
        ),
        (
            "House services",
            "Qualify for Premium-gated house services, subject to ownership and world rules.",
        ),
    ]
    .into_iter()
    .map(|(title, description)| Feature {
        title: title.into(),
        description: description.into(),
        enabled,
    })
    .collect()
}
