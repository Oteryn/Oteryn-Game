//! BOOSTED-1: the committed World/server-save choice shared by queries, kills and home spawns.
use super::task_board::host::{AdmittedSession, ComposedFreshAdmission};
use crate::content::ProjectV2AuthoringProfileData;
use crate::durability::{DurabilityError, daily_boost::DailyBoostBinding};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_protocol_oteryn::daily_boost as wire;

#[derive(Debug)]
pub enum DailyBoostReply {
    Rejected,
    Busy,
    Payload(Vec<u8>),
    Unavailable,
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static PRE_DAILY_BOOST_REPLY: super::task_board::host::RetryBarrier;
}

pub(super) fn offered(
    base: &[super::task_board::host::OfferedCapability],
    available: bool,
) -> Vec<super::task_board::host::OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_DAILY_BOOST_V1)
        .collect();
    if available {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_DAILY_BOOST_V1);
        offers.insert(
            at,
            super::task_board::host::OfferedCapability {
                id: wire::CAPABILITY_DAILY_BOOST_V1,
                requires: &[],
            },
        );
    }
    offers
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn daily_boost_pools(&self) -> (Vec<String>, Vec<String>) {
        let mut creatures = Vec::new();
        let mut bosses = Vec::new();
        if let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        {
            for record in &native.creature_profiles().records {
                let ProjectV2AuthoringProfileData::Creature(profile) = &record.profile.data else {
                    continue;
                };
                if profile.bestiary.is_some()
                    && profile.bosstiary.is_none()
                    && profile.familiar.is_none()
                    && !profile.details.as_ref().is_some_and(|d| {
                        d.bosstiary.is_some()
                            || d.system_eligibility.reward_boss
                            || d.summoning.is_familiar
                    })
                {
                    creatures.push(record.profile.target.key.clone());
                }
                if profile
                    .bosstiary
                    .as_ref()
                    .map(|b| b.category.as_str())
                    .or_else(|| {
                        profile
                            .details
                            .as_ref()?
                            .bosstiary
                            .as_ref()
                            .map(|b| b.category.as_str())
                    })
                    .is_some_and(|category| category.eq_ignore_ascii_case("archfoe"))
                {
                    bosses.push(record.profile.target.key.clone());
                }
            }
        }
        (creatures, bosses)
    }

    pub(super) async fn initialize_daily_boost(&self) -> Result<(), ()> {
        self.load_daily_boost(
            false,
            super::task_board::host::operation_deadline(
                super::task_board::host::COMMAND_HOLDER_WINDOW,
            ),
        )
        .await
        .map(|_| ())
        .map_err(|_| ())
    }

    async fn load_daily_boost(
        &self,
        refresh: bool,
        deadline: tokio::time::Instant,
    ) -> Result<bool, DurabilityError> {
        let Some(map) = self.bundle_map() else {
            return Ok(false);
        };
        let runtime = tokio::time::timeout_at(deadline, self.runtime.lock())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
        runtime
            .owner_fence()
            .map_err(|_| DurabilityError::Unavailable)?;
        if self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .is_some_and(|native| {
                native.source_digest() != runtime.content_pin().server_artifact_digest()
            })
        {
            return Err(DurabilityError::Unavailable);
        }

        if !refresh
            && runtime
                .daily_boost()
                .is_some_and(|choice| choice.reset_epoch == self.reset_epoch)
        {
            return Ok(true);
        }
        let binding = runtime.binding();
        let pin = runtime.content_pin();
        let content = (pin.activation_sequence(), pin.server_artifact_digest());
        let epoch = self.reset_epoch;
        drop(runtime);
        // Small qualification worlds with no eligible pools have no boosted mechanic.
        let pools = self.daily_boost_pools();
        if pools.0.is_empty() || pools.1.is_empty() {
            return Ok(false);
        }
        let selection = super::task_board::host::AdmissionRetryBudget::for_command(self.root)
            .retry_preflight("daily_boost", || {
                self.root.prepare_daily_boost(
                    self.character,
                    self.holder,
                    DailyBoostBinding {
                        scope: binding.runtime_scope(),
                        generation: binding.scope_generation().get(),
                        bundle: map.overlay.base().digest(),
                        epoch,
                    },
                    pools.clone(),
                )
            })
            .await?;
        let mut runtime = tokio::time::timeout_at(deadline, self.runtime.lock())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
        let pin = runtime.content_pin();
        if runtime.owner_fence().is_err()
            || runtime.binding() != binding
            || (pin.activation_sequence(), pin.server_artifact_digest()) != content
            || selection.reset_epoch != epoch
            || runtime
                .daily_boost()
                .is_some_and(|current| current.reset_epoch > epoch)
        {
            return Err(DurabilityError::Unavailable);
        }
        runtime
            .install_daily_boost(selection)
            .map(|()| true)
            .map_err(|_| DurabilityError::Unavailable)
    }

    #[cfg(test)]
    async fn load_with_test_trade_contention(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        load: impl std::future::Future<Output = Result<bool, DurabilityError>>,
    ) -> Result<bool, DurabilityError> {
        use std::sync::atomic::Ordering;
        if !self
            .states
            .test_daily_boost_parked_trade
            .swap(false, Ordering::Relaxed)
        {
            return load.await;
        }
        // Enter after command ingress has read its own fences, so the fixture
        // competes with the draw checkout while a trade request is retained.
        let binding = self.runtime.lock().await.binding();
        super::task_board::host::maintain_authority_ready(self).await;
        let holder = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                super::task_board::host::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        self.states
            .player_trades
            .retain_test_request(binding, fence)?;
        let result = load.await;
        self.states
            .player_trades
            .remove_test_request(fence.game_session_id)?;
        drop(holder);
        result
    }

    pub(super) async fn daily_boost_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> DailyBoostReply {
        let Some(fence) = admitted.item_fence else {
            return DailyBoostReply::Rejected;
        };
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || id == 0
            || kind != wire::COMMAND_TYPE_DAILY_BOOST_QUERY
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_DAILY_BOOST_V1)
            || wire::decode_query(payload).is_err()
        {
            return DailyBoostReply::Rejected;
        }
        let deadline = super::task_board::host::operation_deadline(
            super::task_board::host::COMMAND_HOLDER_WINDOW,
        );
        let load = self.load_daily_boost(true, deadline);
        #[cfg(test)]
        let load = self.load_with_test_trade_contention(fence, load);
        match load.await {
            Ok(true) => {}
            Ok(false) => return DailyBoostReply::Rejected,
            // The draw could not obtain a holder or its bounded SQL locks.
            Err(error)
                if error.is_holder_unavailable()
                    || matches!(error, DurabilityError::RootPassDeadlineExceeded)
                    || matches!(
                        error,
                        DurabilityError::Database(
                            crate::durability::SqlxFailureClass::RetryableStatement
                        )
                    ) =>
            {
                return DailyBoostReply::Busy;
            }
            Err(_) => return DailyBoostReply::Unavailable,
        }
        #[cfg(test)]
        if let Ok(barrier) = PRE_DAILY_BOOST_REPLY.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let Ok(runtime) = tokio::time::timeout_at(deadline, self.runtime.lock()).await else {
            return DailyBoostReply::Busy;
        };
        let Some(actor) = admitted.runtime_actor else {
            return DailyBoostReply::Rejected;
        };
        if runtime.owner_fence().is_err()
            || self
                .activity_runtimes
                .connection(admitted.game_session_id)
                .is_none_or(|current| {
                    current.runtime_actor != Some(actor)
                        || current.controller != admitted.controller
                        || current.item_fence != Some(fence)
                        || current.continuity.connection_generation
                            != fence.connection_generation.get()
                        || !current
                            .continuity
                            .selected_capabilities
                            .contains(wire::CAPABILITY_DAILY_BOOST_V1)
                })
            || !runtime
                .bound_attacker_lease(actor, admitted.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
            || fence.runtime_scope
                != RuntimeScopeRefV1::channel(admitted.world_id, admitted.channel_id)
            || fence.scope_ownership_generation != runtime.binding().scope_generation()
            || runtime.binding().world_id() != admitted.world_id
            || runtime.binding().channel_id() != Some(admitted.channel_id)
            || !runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|f| f.control_loss.is_none())
        {
            return DailyBoostReply::Rejected;
        }
        let Some(choice) = runtime.daily_boost() else {
            return DailyBoostReply::Rejected;
        };
        match wire::encode_view(&wire::DailyBoostView {
            reset_epoch: choice.reset_epoch,
            creature_key: choice.creature.clone(),
            boss_key: choice.boss.clone(),
        }) {
            Ok(bytes) => DailyBoostReply::Payload(bytes),
            Err(_) => DailyBoostReply::Unavailable,
        }
    }
}

macro_rules! authority_methods {
    () => {
        fn daily_boost_available(&self) -> bool {
            false
        }
        fn daily_boost_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::daily_boost::DailyBoostReply>
        {
            async { $crate::gameplay_transport::daily_boost::DailyBoostReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn daily_boost_available(&self) -> bool {
            if self.bundle_map().is_none() {
                return false;
            }
            let pools = self.daily_boost_pools();
            !pools.0.is_empty() && !pools.1.is_empty()
        }
        async fn daily_boost_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> crate::gameplay_transport::daily_boost::DailyBoostReply {
            self.daily_boost_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;
