//! The character's current admitted region/subarea, read through the real connection.
use super::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::cyclopedia as wire;

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_SUBAREA_V1)
        .collect();
    if available {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_SUBAREA_V1);
        offers.insert(
            at,
            OfferedCapability {
                id: wire::CAPABILITY_SUBAREA_V1,
                requires: &[],
            },
        );
    }
    offers
}

macro_rules! authority_methods {
    () => {
        fn subarea_available(&self) -> bool {
            false
        }
        fn subarea_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn subarea_available(&self) -> bool {
            self.bundle_map()
                .is_some_and(|m| !m.overlay.base().subareas.masks.is_empty())
        }
        async fn subarea_command(
            &self,
            admitted: connection::AdmittedSession,
            kind: u32,
            payload: &[u8],
        ) -> guild_intent::GuildReply {
            self.current_subarea(admitted, kind, payload).await
        }
    };
}
pub(super) use composed_methods;
