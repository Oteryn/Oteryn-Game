//! Core part of `gameplay_transport::atelier::v2`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::character_wheel::WheelPresentationRead;
use crate::gameplay_transport::AdmissionOwners;

impl crate::gameplay_transport::AdmissionOwners<'_, '_, '_> {
    pub async fn atelier_wheel_read(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        refresh: bool,
    ) -> Option<WheelPresentationRead> {
        use crate::durability::character_progression::CharacterProgressionError;
        use crate::gameplay_transport::{AdmissionRefusal, AdmissionRetryBudget};

        let rules = self.wheel_ruleset.as_ref()?;
        let premium = self.premium_coordinator?;
        let retry = refresh.then(|| AdmissionRetryBudget::for_command(self.root));
        #[cfg(any(test, feature = "test-support"))]
        let mut checkout = refresh
            .then(|| {
                super::checkout_probe::hold(self.root, super::checkout_probe::Read::Projection)
            })
            .flatten();
        loop {
            let read = self.root.read_wheel_presentation(
                self.character,
                self.holder,
                fence,
                std::sync::Arc::clone(rules),
                premium,
            );
            #[cfg(any(test, feature = "test-support"))]
            let read = super::checkout_probe::beside(checkout.take(), read);
            let result = read.await;
            if matches!(
                &result,
                Err(CharacterProgressionError::Unavailable(error)) if error.is_holder_unavailable()
            ) && let Some(retry) = &retry
                && retry
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
            {
                continue;
            }
            return result.ok();
        }
    }
}
