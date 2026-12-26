//! Core part of `gameplay_transport::composed_admission::wheel::house`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::super::BundleCollisionIndexExt;
use super::super::super::ConnectionIdentifiers;
use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// House handoff and recovery publish the Wheel, Atelier and promotion views.
    /// Recheck Premium at use so a resident's maxima fall even without a Channel tick.
    pub fn refresh_house_wheel_vitals(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut actor_spell::ChannelSpellStates,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) {
        let session = fence.game_session_id;
        if states.has_pending_spell_commit(actor, session)
            || runtime
                .assert_house_actor_spell_unreserved(actor, session)
                .is_err()
            || runtime.house_player_writes_fenced(actor, session) != Ok(false)
        {
            return;
        }
        let Some(state) = states.house_state_mut(runtime, actor, session, fence) else {
            return;
        };
        let (promoted, account) = self
            .states
            .premium_sessions
            .lock()
            .ok()
            .map(|sessions| {
                (
                    sessions.promotion_snapshot(session)
                        == crate::gameplay_transport::promotion_login::PromotionSnapshot::Known(
                            true,
                        ),
                    sessions.account_of(session),
                )
            })
            .unwrap_or_default();
        let premium = account
            .zip(self.premium_coordinator)
            .is_some_and(|(account, owner)| owner.view(account).premium_gate().premium_current());
        let bonuses = self.state_wheel_bonuses(state, session, promoted, premium);
        let _ = state.apply_wheel_maximum_bonus(bonuses.max_health, bonuses.max_mana);
    }
}
