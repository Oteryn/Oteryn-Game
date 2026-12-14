use super::super::fixture::{Harness, debug, id};
use super::{TestResult, support};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{
        AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt, FreshAdmissionAuthority,
    },
};
use oteryn_protocol_oteryn::{
    FoundationProtocolError, channel_list::STATE_DOMAIN_CHANNEL_LIST,
    world_spatial::WorldSpatialObservation,
};
use oteryn_session::SessionError;

#[test]
fn client_e2e_add0083_shows_durable_channel_and_refuses_missing_channel_snapshot() -> TestResult {
    support::scenario(support::Case::Add0083)
}

struct WithoutChannel<'a, 'b, 'c, 'd>(&'a ComposedFreshAdmission<'b, 'c, 'd>);

impl FreshAdmissionAuthority for WithoutChannel<'_, '_, '_, '_> {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.0.admit(attempt).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.0.observe(actor).await
    }
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session_at(admitted.game_session_id).await?.0;
    let scope = current.current_runtime_scope();
    let expected = (
        *scope.world_id().as_bytes(),
        *scope.channel_id().ok_or("Channel")?.as_bytes(),
    );
    assert_ne!(expected.0, expected.1);
    assert_eq!(
        current.current_character_lease().character_id().as_bytes(),
        &id(41)
    );
    support::play_selected(owner, admitted, async |session| {
        let snapshot = session
            .gated_snapshot(STATE_DOMAIN_CHANNEL_LIST)
            .ok_or("served channel")?;
        let channel =
            oteryn_client_runtime::channel_list::decode(&snapshot.payload).map_err(debug)?;
        assert_eq!(session.admission_route(), Some(expected));
        assert_eq!(
            (channel.world_id, channel.channel_id, channel.premium_only),
            (expected.0, expected.1, false)
        );
        let uuid = crate::gameplay_transport::canonical_uuid;
        assert_eq!(
            oteryn_client_ui::channel_list::channel_text(channel),
            format!(
                "World: {} | Channel: {} | Premium-only: false",
                uuid(&expected.0),
                uuid(&expected.1)
            )
        );
        Ok(())
    })
    .await?;

    support::join_selected(&WithoutChannel(owner), admitted, async |result| {
        assert!(matches!(result, Err(SessionError::ServerProtocolError { code, .. }) if code == FoundationProtocolError::SessionJoinUnavailable.code()));
        Ok(())
    }).await?;
    assert_eq!(
        store
            .current_session_at(admitted.game_session_id)
            .await?
            .0
            .current_runtime_scope(),
        scope
    );
    Ok(())
}
