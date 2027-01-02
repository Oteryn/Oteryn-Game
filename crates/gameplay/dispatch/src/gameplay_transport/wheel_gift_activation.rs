//! Registers the Gift of Life activation of `oteryn-gameplay-dispatch-progression`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use oteryn_protocol_oteryn::wheel::GiftActivationReply;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn observe_wheel_gift_activation(
        &self,
        admitted: AdmittedSession,
    ) -> Option<GiftActivationReply> {
        self.progression()
            .observe_wheel_gift_activation(admitted)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn wheel_gift_activation(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::wheel::GiftActivationReply>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn wheel_gift_activation(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> Option<oteryn_protocol_oteryn::wheel::GiftActivationReply> {
            self.observe_wheel_gift_activation(admitted).await
        }
    };
}
pub(super) use composed_methods;
