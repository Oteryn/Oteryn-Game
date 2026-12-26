//! Registers the Channel switch of `oteryn-gameplay-dispatch-movement`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::channel_switch::SwitchLock;

pub use oteryn_gameplay_dispatch_movement::gameplay_transport::channel_switch::ChannelSwitchOutcome;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn switch_encounter_lock(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<SwitchLock> {
        self.movement()
            .switch_encounter_lock(runtime, actor, session)
    }

    pub(super) async fn channel_switch_status_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<ChannelSwitchOutcome> {
        self.movement()
            .channel_switch_status_wire(admitted, id, payload)
            .await
    }

    pub(super) async fn channel_load_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<ChannelSwitchOutcome> {
        self.movement()
            .channel_load_wire(admitted, id, payload)
            .await
    }

    pub(super) async fn channel_switch_request_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> Option<ChannelSwitchOutcome> {
        self.movement()
            .channel_switch_request_wire(admitted, id, payload)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn channel_switch_execute(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _command_type: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = Option<$crate::gameplay_transport::channel_switch::ChannelSwitchOutcome>,
        > {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn channel_switch_execute(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            command_type: u32,
            payload: &[u8],
        ) -> Option<channel_switch::ChannelSwitchOutcome> {
            match command_type {
                oteryn_protocol_oteryn::channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_STATUS => {
                    self.channel_switch_status_wire(admitted, id, payload).await
                }
                oteryn_protocol_oteryn::channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST => {
                    Box::pin(self.channel_switch_request_wire(admitted, id, payload)).await
                }
                oteryn_protocol_oteryn::channel_switch::COMMAND_TYPE_CHANNEL_LOAD => {
                    self.channel_load_wire(admitted, id, payload).await
                }
                _ => None,
            }
        }
    };
}
pub(super) use composed_methods;
