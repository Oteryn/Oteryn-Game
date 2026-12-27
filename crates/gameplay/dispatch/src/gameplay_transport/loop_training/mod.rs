//! LOOP-TRAIN-1 server composition. Rates, clocks and charges stay server-owned.
mod exercise;
#[cfg(test)]
pub(in crate::gameplay_transport) use exercise::{
    EXERCISE_COMMIT_BARRIER, EXERCISE_READBACK_BARRIER, EXERCISE_SESSION_READ_BARRIER,
    ExerciseCommitBarrier,
};
pub(super) mod wire;
use super::capabilities::OfferedCapability;
use super::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use super::{ComposedFreshAdmission, item_view::ItemKey};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::loop_training::{
    CAPABILITY_OFFLINE_TRAINING_CHOICE_V1, CAPABILITY_TRAINING_V1, OfflineTrainingSkills,
    TrainingResult,
};
use std::sync::Arc;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::loop_training::TrainingRuntime;

#[cfg(test)]
#[allow(unused_imports)]
pub(in  crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::loop_training::{LOGOUT_TRAINING_FENCE_BARRIER, TRAINING_RELEASE_FENCE_BARRIER};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_training::{
    house_dummy_key, same_training_house,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn offline_training_skills(
        &self,
        admitted: AdmittedSession,
    ) -> Option<OfflineTrainingSkills> {
        self.owners.offline_training_skills(admitted).await
    }

    pub(in crate::gameplay_transport) async fn choose_offline_training(
        &self,
        admitted: AdmittedSession,
        family: usize,
    ) -> Option<TrainingResult> {
        let Some(actor) = admitted.runtime_actor else {
            return Some(TrainingResult::REFUSED);
        };
        if self.bundle_map().is_none()
            || self.training_context().is_none()
            || !self.turn_actor_valid(actor, admitted.game_session_id).await
        {
            return Some(TrainingResult::REFUSED);
        }
        self.start_offline_training(admitted, family).await
    }

    pub(in crate::gameplay_transport) async fn offline_training(
        &self,
        admitted: AdmittedSession,
        command: UseCommand,
        target: ItemKey,
    ) -> Option<TrainingResult> {
        let Some(context) = self.training_context() else {
            return Some(TrainingResult::REFUSED);
        };
        let Some(actor) = admitted.runtime_actor else {
            return Some(TrainingResult::REFUSED);
        };
        if command.item_fence != admitted.item_fence {
            return Some(TrainingResult::REFUSED);
        }
        let Some(target) = self.training_target(actor, command, target, 1).await else {
            return Some(TrainingResult::REFUSED);
        };
        let Some(family) = context.rates.statues.get(&target.production_key).copied() else {
            return Some(TrainingResult::REFUSED);
        };
        self.start_offline_training(admitted, family).await
    }

    async fn start_offline_training(
        &self,
        admitted: AdmittedSession,
        family: usize,
    ) -> Option<TrainingResult> {
        let (Some(actor), Some(controller), Some(fence)) = (
            admitted.runtime_actor,
            admitted.controller,
            admitted.item_fence,
        ) else {
            return Some(TrainingResult::REFUSED);
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Some(TrainingResult::REFUSED);
        }
        let Some(premium) = self.premium_coordinator else {
            return Some(TrainingResult::REFUSED);
        };
        let current = premium
            .with_premium_gate(controller.account_id, |status, _| {
                Box::pin(
                    async move { matches!(status, crate::domain::premium::PremiumStatus::Current) },
                )
            })
            .await
            .ok()?;
        // Both reads precede the logout this command starts: each waits for a busy holder, and
        // one that still fails refuses the statue instead of ending the connection.
        let budget = super::AdmissionRetryBudget::for_command(self.root);
        let Ok(Some(gameplay)) = budget
            .retry_durability("offline_training_fence", || {
                self.training_fence_durable(fence)
            })
            .await
        else {
            return Some(TrainingResult::REFUSED);
        };
        let Ok(Ok(pvp)) = budget
            .retry_durability("offline_training_pvp", || async {
                match self
                    .root
                    .read_pvp_state(self.character, self.holder, gameplay)
                    .await
                {
                    Err(CharacterProgressionError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await
        else {
            return Some(TrainingResult::REFUSED);
        };
        if pvp.is_some_and(|state| state.readmission_clock.has_running_lock()) {
            return Some(TrainingResult::REFUSED);
        }
        // NotActivated is never Premium for statues; the marker transaction rechecks durable PvP locks.
        if !current
            || self
                .combat_lock_fact(actor, admitted.game_session_id)
                .await
                .pve_in_fight_until
                .is_some()
        {
            return Some(TrainingResult::REFUSED);
        }
        if !self.states.world_gate.lock().ok()?.admit(
            actor,
            std::time::Duration::from_micros(self.owner_now().get()),
        ) {
            return Some(TrainingResult::REFUSED);
        }
        self.states
            .training
            .sessions
            .lock()
            .await
            .entry(admitted.game_session_id)
            .or_default()
            .selected = Some((fence, family));
        let reply = self.logout_session(admitted).await;
        match reply {
            super::logout::LogoutReply::Result(
                oteryn_protocol_oteryn::logout::LogoutResult::Accepted,
            ) => {
                let marker = self
                    .root
                    .read_training_logout(self.character, gameplay)
                    .await
                    .ok()??;
                Some(TrainingResult {
                    disposition: 3,
                    revision: marker.revision.get(),
                    pool_seconds: marker.offline.pool_seconds,
                    charges: 0,
                })
            }
            super::logout::LogoutReply::Result(_) | super::logout::LogoutReply::NoLogout => {
                if let Some(state) = self
                    .states
                    .training
                    .sessions
                    .lock()
                    .await
                    .get_mut(&admitted.game_session_id)
                {
                    state.selected = None;
                }
                Some(TrainingResult::REFUSED)
            }
            super::logout::LogoutReply::Unknown => None,
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod donor_house_tests {
    use crate::foundation::WorldId;

    #[test]
    fn exercise_dummy_requires_player_and_dummy_in_the_same_house_class() {
        assert!(super::same_training_house(None, None));
        assert!(super::same_training_house(Some("house-a"), Some("house-a")));
        assert!(!super::same_training_house(None, Some("house-a")));
        assert!(!super::same_training_house(Some("house-a"), None));
        assert!(!super::same_training_house(
            Some("house-a"),
            Some("house-b")
        ));
    }

    #[test]
    fn training_target_house_dummy_key_only_for_house_tiles() -> Result<(), &'static str> {
        let world_id = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .map_err(|_| "world")?;
        assert_eq!(super::house_dummy_key(None, world_id, [2; 32], 3, 4), None);
        let key =
            super::house_dummy_key(Some("house"), world_id, [2; 32], 3, 4).ok_or("house key")?;
        assert_eq!(key.world_id, world_id);
        assert_eq!(key.bundle_digest, [2; 32]);
        assert_eq!(key.placement_key, 3);
        assert_eq!(key.reset_epoch, 4);
        Ok(())
    }
}

pub(super) fn offer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    base: &'static [OfferedCapability],
) -> &'static [OfferedCapability] {
    if owner.bundle_map().is_none() || owner.training_context().is_none() {
        return base;
    }
    with_training_offer(base)
}

pub(super) fn with_training_offer(
    base: &'static [OfferedCapability],
) -> &'static [OfferedCapability] {
    type Cache = Vec<(&'static [OfferedCapability], &'static [OfferedCapability])>;
    static CACHE: std::sync::Mutex<Cache> = std::sync::Mutex::new(Vec::new());
    let Ok(mut cache) = CACHE.lock() else {
        return base;
    };
    if let Some((_, offer)) = cache.iter().find(|(key, _)| *key == base) {
        return offer;
    }
    let mut offer = base.to_vec();
    offer.extend([
        OfferedCapability {
            id: CAPABILITY_TRAINING_V1,
            requires: &[4, 18, 21],
        },
        OfferedCapability {
            id: CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
            requires: &[CAPABILITY_TRAINING_V1],
        },
    ]);
    offer.push(OfferedCapability {
        id: oteryn_protocol_oteryn::world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1,
        requires: &[
            oteryn_protocol_oteryn::world_object::CAPABILITY_WORLD_INTERACTION_V1,
            CAPABILITY_OFFLINE_TRAINING_CHOICE_V1,
        ],
    });
    offer.sort_unstable_by_key(|entry| entry.id);
    let offer = Box::leak(offer.into_boxed_slice());
    cache.push((base, offer));
    offer
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::TrainingRuntime;

    #[test]
    fn fully_offered_bundle_can_negotiate_its_panel_capabilities() -> Result<(), String> {
        use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
        use crate::gameplay_transport::{
            capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES, store::with_store_offer,
            world_required_capabilities::BoundRequiredCapabilities,
        };
        let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
        let scope = RuntimeScopeRefV1::channel(
            WorldId::decode(&id).map_err(|error| format!("{error:?}"))?,
            ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?,
        );
        let offers = with_store_offer(
            super::with_training_offer(BUNDLE_WORLD_OFFERED_CAPABILITIES),
            true,
        );
        // A bundle channel declares its mandatory capability floor before panel negotiation.
        let requirements = BoundRequiredCapabilities::for_channel_boot(
            &[11, 18, 30],
            scope,
            1,
            "policy-1",
            offers,
        )
        .map_err(|error| format!("{error:?}"))?;
        let supported: Vec<u32> = offers.iter().map(|offer| offer.id).collect();
        let authenticated = requirements
            .authenticate_support(&supported)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(authenticated.selected().as_slice(), supported);
        Ok(())
    }

    #[test]
    fn shipped_training_is_enabled_without_environment_opt_in() -> Result<(), &'static str> {
        let runtime = TrainingRuntime::default();
        let rates = runtime
            .config
            .as_ref()
            .ok_or("shipped training unavailable")?;
        assert!(rates.enabled);
        // Exercise gains and integer conversion are pinned to the Crystal donor.
        assert_eq!(
            rates.donor_revision,
            "201189f871d23597b82caf88fd611454a2ddefb8"
        );
        assert_eq!(rates.exercise_gains, [600, 7, 7, 7, 7, 7, 7, 0]);
        assert_eq!(rates.percent_scale, 100);
        assert_eq!(rates.offline_divisors, [1, 2, 2, 2, 2, 5, 4, 0]);
        let vocations = [
            ("none", 6000),
            ("sorcerer", 2000),
            ("druid", 2000),
            ("paladin", 3000),
            ("knight", 6000),
            ("master_sorcerer", 2000),
            ("elder_druid", 2000),
            ("royal_paladin", 3000),
            ("elite_knight", 6000),
            ("monk", 3000),
            ("exalted_monk", 3000),
        ];
        assert_eq!(rates.vocations.len(), vocations.len());
        for (rate, (name, mana_ticks)) in rates.vocations.iter().zip(vocations) {
            assert_eq!(rate.vocation, name);
            assert_eq!(rate.top_attack_ms, 2000);
            assert_eq!(rate.mana_amount, 2);
            assert_eq!(rate.top_mana_ticks_ms, mana_ticks);
        }
        assert_eq!(rates.offline_gain("knight", 3, 3600), Ok(900));
        assert_eq!(rates.offline_gain("paladin", 5, 3600), Ok(720));
        assert_eq!(rates.offline_gain("sorcerer", 0, 3600), Ok(1800));
        Ok(())
    }
}
