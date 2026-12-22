use std::{cell::Cell, time::Duration};

use super::super::client_e2e_wait::for_events;
use super::{
    Dependencies, Harness, TestResult, WorldId, debug, prepare_current_session, retire, scenario,
};
use crate::durability::world_reset::PlannedWorldReset;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmissionRefusal, AdmittedSession, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority,
    },
    server_save_countdown::{DueServerSaveCountdown, ServerSaveCountdownPass},
    world_spatial::WorldSpatialObservation,
};
use oteryn_client_ui::{server_save_countdown, tutorial_notices::NoticePanel};
use oteryn_session::SessionEvent;

struct SaveInput<'a, 'b, 'c, 'd> {
    owner: &'a ComposedFreshAdmission<'b, 'c, 'd>,
    due: Cell<Option<DueServerSaveCountdown>>,
    // The serve loop reads the countdown only on a liveness probe.
    probes: Cell<u32>,
}

impl FreshAdmissionAuthority for SaveInput<'_, '_, '_, '_> {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.owner.admit(attempt).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    fn server_save_countdown(&self) -> Option<DueServerSaveCountdown> {
        self.probes.set(self.probes.get() + 1);
        self.due.get()
    }
}

#[test]
fn client_e2e_w05a_save_warning_and_retirement_suppression() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(128 << 20)
        .spawn(|| scenario(true).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "server save client E2E panicked")??;
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    world: WorldId,
    planned: PlannedWorldReset,
) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    deps.initialize(&owner).await;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[75])
            .ok_or("countdown offer")?;
    assert!(admitted.continuity.selected_capabilities.contains(75));
    let mut pass = ServerSaveCountdownPass::default();
    // Drive the production countdown pass with controlled observation times for the real reset row.
    assert!(
        pass.observe(Some(PlannedWorldReset {
            database_now_unix_ms: planned.reset_at_unix_ms - 600_000,
            ..planned
        }))
        .is_none()
    );
    let due = pass
        .observe(Some(PlannedWorldReset {
            database_now_unix_ms: planned.reset_at_unix_ms - 300_000,
            ..planned
        }))
        .ok_or("five-minute warning")?;
    let clock = SaveInput {
        owner: &owner,
        due: Cell::new(Some(due)),
        probes: Cell::new(0),
    };
    super::super::source_boss_handoff_fixtures::with_client_peer(
        &clock,
        admitted,
        async |mut peer| {
            let mut panel = NoticePanel::default();
            let is_countdown =
                |event: &SessionEvent| matches!(event, SessionEvent::ServerSaveCountdown(_));
            let mut events = for_events(&mut peer, "save warning", |_, events| {
                events.iter().any(is_countdown)
            })
            .await?;
            // A later probe must not repeat the same minute.
            let probed = clock.probes.get();
            peer.service_liveness(Duration::from_secs(6)).await?;
            assert!(clock.probes.get() > probed, "no later save probe");
            events.extend(peer.take_events());
            let mut count = 0;
            for event in events {
                if let SessionEvent::ServerSaveCountdown(delta) = event {
                    assert_eq!(delta.value.ending_epoch, planned.ending_epoch);
                    server_save_countdown::apply(&mut panel, delta.value);
                    count += 1;
                }
            }
            assert_eq!((count, panel.save_minutes), (1, Some(5)));

            retire(h, world).await?;
            let retired = h.root.planned_world_reset(world).await?;
            assert_eq!(retired, None);
            clock.due.set(pass.observe(retired));
            let probed = clock.probes.get();
            peer.service_liveness(Duration::from_secs(6)).await?;
            assert!(clock.probes.get() > probed, "no probe after retirement");
            assert!(
                !peer
                    .take_events()
                    .iter()
                    .any(|event| matches!(event, SessionEvent::ServerSaveCountdown(_)))
            );
            let phase: String = sqlx::query_scalar("SELECT phase::text FROM game_world_reset_jobs")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(phase, "RETIRING");
            Ok(())
        },
    )
    .await?;
    Ok(())
}
