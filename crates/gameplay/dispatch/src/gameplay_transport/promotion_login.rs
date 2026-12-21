//! Premium session registrations and the promotion display snapshot captured at login.
use super::*;

#[path = "promotion_login/house_transfer.rs"]
mod house_transfer;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn admit_promotion(
        &self,
        session: GameSessionId,
        admission_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) -> Result<(), AdmissionRefusal> {
        use crate::durability::DurabilityError;
        use crate::durability::character_progression::CharacterProgressionError;
        let budget = AdmissionRetryBudget::for_root(&session, self.root);
        let mut terminal_checkout = None;
        let result = budget
            .retry_command_guard(async || {
                let (result, observed) =
                    crate::durability::observe_holder_checkout_refusal(async {
                        // Committed admission already carries the session and lease binding.
                        // The promotion transaction rechecks that exact binding before reading.
                        let fence = match admission_fence {
                            Some(fence) if fence.game_session_id == session => fence,
                            Some(_) => return Err(DurabilityError::CommitRejected),
                            None => self
                                .current_quest_fence_durable(session)
                                .await?
                                .ok_or(DurabilityError::CommitRejected)?
                                .item_fence(),
                        };
                        let _slot = self.revision_sequencer.acquire(fence.character_id).await;
                        self.root
                            .read_promotion_for_session(self.character, self.holder, fence)
                            .await
                            .map_err(|error| match error {
                                CharacterProgressionError::Unavailable(error) => error,
                                _ => DurabilityError::CommitRejected,
                            })
                    })
                    .await;
                terminal_checkout = observed;
                result
            })
            .await;
        let promoted = match result {
            Ok(promoted) => promoted,
            Err(error) if checkout_outcome(&error).is_some() => {
                // Admission already committed. Keep the session when the holder
                // stays busy through the bounded promotion snapshot read.
                let waiter = terminal_checkout
                    .map(|refusal| promotion_holder_family(Some(Some(refusal.waiter.file()))))
                    .unwrap_or("unobserved");
                let blocker = promotion_holder_family(terminal_checkout.map(|refusal| {
                    refusal.owner.map(|owner| owner.caller.file())
                }));
                if let Some(owner) = terminal_checkout.and_then(|refusal| refusal.owner) {
                    let held_ms = owner.held.as_millis().min(120_000);
                    operator_event(&format!(
                        "event=promotion_login_snapshot_unavailable reason=busy_holder waiter_family={waiter} blocker_family={blocker} blocker_held_ms={held_ms}"
                    ));
                } else {
                    operator_event(&format!(
                        "event=promotion_login_snapshot_unavailable reason=busy_holder waiter_family={waiter} blocker_family={blocker}"
                    ));
                }
                return Ok(());
            }
            Err(_) => return Err(AdmissionRefusal::Unavailable),
        };
        let account = self
            .states
            .premium_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.account_of(session));
        let premium = match (account, self.premium_coordinator) {
            (Some(account), Some(coordinator)) => {
                coordinator.premium_gate(account).await.premium_current()
            }
            _ => false,
        };
        let mut sessions = self
            .states
            .premium_sessions
            .lock()
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        sessions.2.insert(session, promoted);
        sessions.1.insert(
            session,
            oteryn_gameplay_progression::promotion::login_projection(promoted, premium),
        );
        Ok(())
    }
}

fn promotion_holder_family(site: Option<Option<&str>>) -> &'static str {
    match site {
        None => "unobserved",
        Some(None) => "no_active_owner",
        Some(Some("crates/gameplay/durability/src/durability/character_promotion.rs")) => "promotion",
        Some(Some("crates/gameplay/durability/src/durability/character_authority.rs")) => {
            "character_authority"
        }
        Some(Some("crates/gameplay/durability/src/durability/admission_journal.rs")) => {
            "admission_journal"
        }
        Some(Some("crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle.rs")) => {
            "monster_profile"
        }
        Some(Some("crates/gameplay/dispatch/src/gameplay_transport/spell_timer_callbacks.rs")) => {
            "spell_timer"
        }
        Some(Some(
            "crates/gameplay/dispatch/src/gameplay_transport/pvp_expert.rs"
            | "crates/gameplay/dispatch/src/gameplay_transport/pvp_live.rs",
        )) => "pvp",
        Some(Some(_)) => "other",
    }
}

#[cfg(test)]
#[test]
fn promotion_holder_families_require_an_exact_site() {
    let known = "crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle.rs";
    assert_eq!(promotion_holder_family(None), "unobserved");
    assert_eq!(promotion_holder_family(Some(None)), "no_active_owner");
    assert_eq!(promotion_holder_family(Some(Some(known))), "monster_profile");
    assert_eq!(
        promotion_holder_family(Some(Some("private/monster_profile_cycle.rs"))),
        "other"
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromotionSnapshot {
    Unknown,
    Known(bool),
}

/// PREM-1b (D476): the sessions of this node holding each account's Premium registration.
#[derive(Default)]
pub struct PremiumSessions(
    std::collections::HashMap<[u8; 16], std::collections::HashSet<GameSessionId>>,
    pub(super) std::collections::HashMap<GameSessionId, bool>,
    /// VITALS-SOUL-1: the stored promotion read at admission, for the soul cadence only.
    std::collections::HashMap<GameSessionId, bool>,
);

impl PremiumSessions {
    pub(super) fn admit(&mut self, account_id: [u8; 16], session: GameSessionId) {
        self.0.entry(account_id).or_default().insert(session);
    }

    /// Drops `session`'s registration. True only when it held one and was the account's last,
    /// so a repeated release, or one racing a successor's admission, stops no pulls.
    /// PREM-WIRE-1: the account `session` was admitted for, if it holds a registration.
    pub(super) fn account_of(&self, session: GameSessionId) -> Option<[u8; 16]> {
        self.0
            .iter()
            .find_map(|(account, sessions)| sessions.contains(&session).then_some(*account))
    }

    pub(super) fn accounts(&self) -> impl Iterator<Item = [u8; 16]> + '_ {
        self.0.keys().copied()
    }

    pub(super) fn promotion_snapshot(&self, session: GameSessionId) -> PromotionSnapshot {
        self.2
            .get(&session)
            .copied()
            .map_or(PromotionSnapshot::Unknown, PromotionSnapshot::Known)
    }

    pub(super) fn release(&mut self, account_id: [u8; 16], session: GameSessionId) -> bool {
        self.1.remove(&session);
        self.2.remove(&session);
        let Some(sessions) = self.0.get_mut(&account_id) else {
            return false;
        };
        if !sessions.remove(&session) || !sessions.is_empty() {
            return false;
        }
        self.0.remove(&account_id);
        true
    }
}

impl PremiumSessions {
    pub(super) fn transfer_activity(
        &mut self,
        destination: &mut Self,
        old: GameSessionId,
        new: GameSessionId,
    ) {
        if let Some(account) = self.account_of(old) {
            destination.admit(account, new);
            if let Some(value) = self.1.remove(&old) {
                destination.1.insert(new, value);
            }
            if let Some(value) = self.2.remove(&old) {
                destination.2.insert(new, value);
            }
            // The shared Premium refresher keeps its live account registration.
            if let Some(sessions) = self.0.get_mut(&account) {
                sessions.remove(&old);
            }
            if self
                .0
                .get(&account)
                .is_some_and(|sessions| sessions.is_empty())
            {
                self.0.remove(&account);
            }
        }
    }
}
