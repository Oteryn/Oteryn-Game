use super::super::{
    soulpit_shared_entry_fixtures::{entry_counts, native},
    source_boss_handoff_fixtures::with_client_peer,
};
use super::{Harness, TestResult};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_dev_client::client_runtime::world_interaction::{
    self, Action, Command, Selection, Target,
};
use oteryn_protocol_oteryn::{activity_scope::ActivityScope, world_object::WorldObjectTarget};
use oteryn_session::ActorPosition;
use std::{num::NonZeroU32, time::Duration};

#[test]
fn client_e2e_w07_soul_core_entry_and_wave_capacity_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    for capacity in [11, 32] {
        native::client_entry(capacity, |owner, h, admitted, portal, core, enters| {
            Box::pin(exercise(owner, h, admitted, portal, core, enters))
        })?;
    }
    Ok(())
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    portal: WorldObjectTarget,
    core: NonZeroU32,
    enters: bool,
) -> TestResult {
    with_client_peer(owner, admitted, async |mut peer| {
        let old = peer.world_spatial().actor_position;
        assert_eq!(entry_counts(h).await?, (2, 0, 0, 0));
        let message = world_interaction::send(
            &mut peer,
            &Command {
                action: Action::UseDefinitionOn(core),
                target: Target::Object(portal),
                selection: Some(Selection {
                    position: ActorPosition {
                        x: 32375,
                        y: 31157,
                        floor: 8,
                    },
                    binding: None,
                }),
            },
        )
        .await?;
        if enters {
            assert_eq!(message, "Use with: completed");
            tokio::time::timeout(Duration::from_secs(20), async {
                while peer.activity_scope().is_none() {
                    peer.service_liveness_discarding_events(Duration::from_millis(20))
                        .await?;
                }
                Ok::<(), oteryn_session::SessionError>(())
            })
            .await??;
            let scope = peer.activity_scope().ok_or("client Soulpit scope")?;
            assert!(matches!(scope.scope, ActivityScope::Instance { .. }));
            assert_eq!(scope.source_session, *admitted.game_session_id.as_bytes());
            let arrived = peer.world_spatial().actor_position;
            assert_eq!((arrived.x, arrived.y), (32373, 31151));
            assert_eq!(entry_counts(h).await?, (1, 1, 1, 1));
        } else {
            assert_eq!(message, "Use with refused");
            assert!(peer.activity_scope().is_none());
            assert_eq!(peer.world_spatial().actor_position, old);
            assert_eq!(entry_counts(h).await?, (2, 0, 0, 0));
        }
        Ok(())
    })
    .await?;
    Ok(())
}
