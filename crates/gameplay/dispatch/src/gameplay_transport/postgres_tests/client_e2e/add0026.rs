use super::super::fixture::{Harness, debug};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::{Dependencies, house_transfer_fixtures, reset, track};
use super::{TestResult, support};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmissionRefusal, AdmittedSession, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority,
    },
    world_spatial::{ChannelEntities, WorldSpatialObservation},
};
use crate::world_weather::{WEATHER_SLOT_MS, WorldWeatherSource};
use oteryn_client_runtime::world_weather::{WorldWeather, decode_world_weather};
use oteryn_protocol_oteryn::world_weather::STATE_DOMAIN_WORLD_WEATHER;

struct RegionalClock<'a, 'b, 'c, 'd> {
    owner: &'a ComposedFreshAdmission<'b, 'c, 'd>,
    utc: Option<u64>,
}

impl FreshAdmissionAuthority for RegionalClock<'_, '_, '_, '_> {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.owner.admit(attempt).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        self.owner.observe_visible_entities(actor).await
    }

    fn world_weather(&self) -> Option<&WorldWeatherSource> {
        self.owner.world_weather()
    }

    fn world_clock_utc_ms(&self) -> Option<u64> {
        self.utc
    }
}

#[test]
fn client_e2e_add0026_regional_weather_and_unavailable_clock() -> TestResult {
    scenario_thread::run_async(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "client_weather", false, false).await?;
        let recovery = house_transfer_fixtures::RecoverySource::start(&h).await?;
        house_transfer_fixtures::prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        track(&owner, &deps)?;
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current = store.current_session(admitted.game_session_id).await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 26])
                .ok_or("weather selection")?;
        admitted.continuity.world_weather_revision = 7;
        owner.states.command_ingress.admit(admitted.game_session_id);
        let position = owner
            .observe(deps.actor)
            .await
            .ok_or("actor position")?
            .actor_position;
        let utc = 12 * WEATHER_SLOT_MS;
        let expected = owner
            .world_weather()
            .ok_or("shipped source")?
            .observe(position, utc);
        assert!(matches!(
            expected,
            WorldWeather::Active {
                absolute_slot: 12,
                ..
            }
        ));
        for (utc, expected) in [(Some(utc), expected), (None, WorldWeather::Unavailable)] {
            let clock = RegionalClock { owner: &owner, utc };
            support::play_selected(&clock, admitted, async |session| {
                let weather = session
                    .gated_snapshot(STATE_DOMAIN_WORLD_WEATHER)
                    .ok_or("regional weather snapshot")?;
                assert_eq!(weather.revision, 7);
                let weather = decode_world_weather(&weather.payload).map_err(debug)?;
                assert_eq!(weather, expected);
                let mut presented = None;
                oteryn_client_ui::world_weather::protocol::apply(&mut presented, weather);
                assert_eq!(presented, Some(expected));
                Ok(())
            })
            .await?;
        }
        let persisted = store.current_session(admitted.game_session_id).await?;
        assert_eq!(
            persisted.current_runtime_scope(),
            current.current_runtime_scope()
        );
        assert_eq!(
            persisted.current_character_lease(),
            current.current_character_lease()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
