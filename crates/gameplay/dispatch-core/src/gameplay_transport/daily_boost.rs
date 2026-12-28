//! Core part of `gameplay_transport::daily_boost`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ProjectV2AuthoringProfileData;
use crate::durability::DurabilityError;
use crate::durability::daily_boost::DailyBoostBinding;
use crate::gameplay_transport::AdmissionOwners;

impl AdmissionOwners<'_, '_, '_> {
    pub fn daily_boost_pools(&self) -> (Vec<String>, Vec<String>) {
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
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn initialize_daily_boost(&self) -> Result<(), ()> {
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

    pub async fn load_daily_boost(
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
}
