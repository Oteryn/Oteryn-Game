use super::fixture::{Harness, debug, fence};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_protocol_oteryn::{
    FoundationProtocolError, MessageType, ProtocolDisposition,
    channel_list::{CAPABILITY_CHANNEL_LIST_V1, STATE_DOMAIN_CHANNEL_LIST},
    decode_protocol_error, decode_wire_envelope,
    world_spatial::WorldSpatialObservation,
};
use std::time::Duration;

struct WithoutChannelSnapshot<'a, 'b, 'c, 'd>(&'a ComposedFreshAdmission<'b, 'c, 'd>);

impl FreshAdmissionAuthority for WithoutChannelSnapshot<'_, '_, '_, '_> {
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

#[test]
fn composed_channel_join_displays_durable_scope_and_premium_policy() -> TestResult {
    use super::e2e_mkt_wire::Transport;
    use super::fixture::id;
    use super::house_transfer_fixtures::RecoverySource;
    use super::preadmission_fixtures::{FrozenAdmissionClock, race_grant};
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    use crate::gameplay_transport::connection::admit_frame;
    use oteryn_session::{Admission, Session};

    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "served_channel", true, false).await?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let host_time = i64::try_from(now)?;
        let _clock = FrozenAdmissionClock::install(&h, host_time).await?;
        let source = RecoverySource::start_at(&h, Some(now)).await?;
        let mut runtime = super::fresh_fixture::fresh::Source::new(host_time)?;
        runtime
            .rows
            .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
        let publication =
            AdmissionAuthorityPublicationV1::prepare(&runtime, host_time).map_err(debug)?;
        h.root
            .publish_runtime_readiness(&h.node, &publication)
            .await
            .map_err(debug)?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let scope = fence(1)?.runtime_scope;
        let world = scope.world_id();
        let channel = scope.channel_id().ok_or("expected a Channel scope")?;
        assert_ne!(world.as_bytes(), channel.as_bytes());
        let deps = Dependencies::with_content_and_capacity(
            super::ChannelContentPin::test(world),
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            4,
        )?;
        let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &source.evidence;
        owner.premium_only = true;
        owner.premium_coordinator = Some(&premium);

        let game_session = crate::foundation::GameSessionId::decode(&id(91))?;
        let ids = Transport {
            session: Some(game_session),
            nonce: 91,
        };
        let (mut server, client) = tokio::io::duplex(1 << 20);
        let owner = &owner;
        let serve = async move {
            let frame = read_frame(&mut server).await?;
            let admitted = admit_frame(&mut server, &frame, owner, &ids)
                .await
                .map_err(debug)?;
            assert_eq!((admitted.world_id, admitted.channel_id), (world, channel));
            assert_eq!(admitted.game_session_id, game_session);
            Ok::<_, Box<dyn std::error::Error>>(
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
            )
        };
        let grant = race_grant(now)?;
        let join = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))?,
                admission_material: grant.as_bytes(),
                client_build_id: "served-channel",
                supported_capabilities: &[CAPABILITY_CHANNEL_LIST_V1],
                deadline: Duration::from_secs(10),
            },
        );
        let (end, joined) = tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(serve, async {
                let joined = join.await?;
                let snapshot = joined
                    .gated_snapshot(STATE_DOMAIN_CHANNEL_LIST)
                    .ok_or("missing Channel snapshot")?;
                assert_eq!((snapshot.revision, snapshot.snapshot_type), (1, 1));
                let served = oteryn_session::channel_list::decode(&snapshot.payload)?;
                assert_eq!(
                    (served.world_id, served.channel_id, served.premium_only),
                    (*world.as_bytes(), *channel.as_bytes(), true)
                );
                assert_eq!(
                    oteryn_client_ui::channel_list::channel_text(served),
                    format!(
                        "World: {} | Channel: {} | Premium-only: true",
                        crate::gameplay_transport::canonical_uuid(world.as_bytes()),
                        crate::gameplay_transport::canonical_uuid(channel.as_bytes())
                    )
                );
                Ok::<_, Box<dyn std::error::Error>>(())
            })
        })
        .await?;
        let end = end?;
        joined?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(game_session)
            .await?;
        assert_eq!(current.current_runtime_scope(), scope);
        assert_eq!(
            current.current_character_lease().character_id().as_bytes(),
            &id(41)
        );
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!(
            "POSTGRES_CASE_COMPLETED composed_channel_join_displays_durable_scope_and_premium_policy"
        );
        Ok(())
    })
}

#[test]
fn selected_channel_snapshot_without_authority_refuses_join_before_publishing() -> TestResult {
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "missing_channel_snapshot", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let deps = Dependencies::new()?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;

        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            PRODUCTION_OFFERED_CAPABILITIES,
            &[CAPABILITY_CHANNEL_LIST_V1],
        )
        .ok_or("Channel list capability was not offered")?;
        let (mut server, mut peer) = tokio::io::duplex(1 << 20);
        let owner = WithoutChannelSnapshot(&owner);
        let serving =
            async move { serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await };
        let read = async {
            let frame = read_frame(&mut peer).await?;
            let frame = decode_wire_envelope(&frame)?;
            assert_eq!(
                frame.connection_generation(),
                admitted.continuity.connection_generation
            );
            assert_eq!(frame.message_type(), MessageType::ProtocolError);
            let refusal = decode_protocol_error(frame.payload())?;
            assert_eq!(
                refusal.error_code,
                FoundationProtocolError::SessionJoinUnavailable.code()
            );
            assert_eq!(refusal.disposition, ProtocolDisposition::TransportFatal);
            use tokio::io::AsyncReadExt;
            assert_eq!(
                peer.read(&mut [0]).await?,
                0,
                "the refusal must be the final frame"
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(serving, read)
        })
        .await?;
        result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!(
            "POSTGRES_CASE_COMPLETED selected_channel_snapshot_without_authority_refuses_join_before_publishing"
        );
        Ok(())
    })
}
