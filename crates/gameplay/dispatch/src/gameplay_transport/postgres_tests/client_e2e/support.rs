use super::TestResult;
use super::fixture::{debug, id};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::{AdmittedSession, FreshAdmissionAuthority}};
use oteryn_protocol_oteryn as wire;

// Some shards carry no client-runtime cases.
#[allow(dead_code)]
pub(super) async fn play<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    drive: impl AsyncFnOnce(oteryn_session::Session<tokio::io::DuplexStream>) -> TestResult<T>,
) -> TestResult<T> {
    join(owner, admitted, false, false, async move |result| {
        drive(result?).await
    })
    .await
}

// Some shards carry no first-entry cases.
#[allow(dead_code)]
pub(super) async fn refused_join(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    join(owner, admitted, true, false, async |result| {
        assert!(matches!(
            result,
            Err(oteryn_session::SessionError::ServerProtocolError { code, .. })
                if code == wire::FoundationProtocolError::SessionJoinUnavailable.code()
        ));
        Ok(())
    })
    .await
}

// The ADD cases offer exactly the capabilities selected by their fixtures.
#[allow(dead_code)]
pub(super) async fn play_selected<T>(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    drive: impl AsyncFnOnce(oteryn_session::Session<tokio::io::DuplexStream>) -> TestResult<T>,
) -> TestResult<T> {
    join_selected(owner, admitted, async move |result| drive(result?).await).await
}

#[allow(dead_code)]
pub(super) async fn join_selected<T>(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    drive: impl AsyncFnOnce(
        Result<oteryn_session::Session<tokio::io::DuplexStream>, oteryn_session::SessionError>,
    ) -> TestResult<T>,
) -> TestResult<T> {
    join(owner, admitted, false, true, drive).await
}

async fn join<T>(
    owner: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    refused: bool,
    selected_only: bool,
    drive: impl AsyncFnOnce(
        Result<oteryn_session::Session<tokio::io::DuplexStream>, oteryn_session::SessionError>,
    ) -> TestResult<T>,
) -> TestResult<T> {
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted, serve_admitted_by},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session};
    use std::time::Duration;

    let (mut server, client) = tokio::io::duplex(1 << 20);
    let continuity = admitted.continuity;
    let serving = async {
        // The fixture has already acquired the PostgreSQL controller. Only bootstrap
        // acceptance is supplied here. Dispatch writes every snapshot and gameplay frame.
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        let acceptance = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: continuity.connection_generation,
            current_server_sequence: continuity.server_sequence,
            next_command_id: continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &acceptance).await?;
        let end = if refused {
            Box::pin(serve_admitted_by(
                &mut server,
                admitted,
                owner,
                IDLE_LIVENESS,
                Some(tokio::time::Instant::now() + Duration::from_secs(10)),
            ))
            .await
        } else {
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await
        };
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let driving = async {
        let session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(
                    &admitted
                        .item_fence
                        .map_or_else(|| id(41), |fence| *fence.character_id.as_bytes()),
                )
                .map_err(debug)?,
                admission_material: if selected_only { b"client-e2e" } else { b"client e2e fixture" },
                client_build_id: "client-e2e",
                supported_capabilities: if selected_only { continuity.selected_capabilities.as_slice() } else { CLIENT_SUPPORTED_CAPABILITIES },
                deadline: Duration::from_secs(10),
            },
        )
        .await;
        drive(session).await
    };
    let timeout = Duration::from_secs(if selected_only { 30 } else { 45 });
    tokio::time::timeout(timeout, async {
        let (result, ()) = tokio::try_join!(Box::pin(driving), Box::pin(serving))?;
        Ok(result)
    })
    .await?
}

// Some client-runtime shards only exercise synchronous command results.
#[allow(dead_code)]
pub(super) async fn wait_for(
    session: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    ready: impl Fn(&oteryn_session::Session<tokio::io::DuplexStream>) -> bool,
) -> TestResult {
    use std::time::Duration;

    tokio::time::timeout(Duration::from_secs(5), async {
        while !ready(session) {
            session.service_liveness(Duration::from_millis(20)).await?;
        }
        Ok(())
    })
    .await?
}

// Some shards carry no combat cases.
#[allow(dead_code)]
pub(super) async fn target(
    client: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    target: oteryn_session::EntityRef,
) -> TestResult {
    use oteryn_client_runtime::{
        combat::{CombatCommand, CombatReport, run_combat},
        spell::SpellFeedback,
    };
    use oteryn_session::AttackIntentDisposition;

    assert!(
        client
            .world_entities()
            .is_some_and(|entities| entities.get(&target).is_some())
    );
    let mut feedback = SpellFeedback::default();
    let stale = oteryn_session::EntityRef {
        generation: target.generation + 1,
        ..target
    };
    let refused = run_combat(client, &mut feedback, CombatCommand::Attack(stale)).await?;
    assert_eq!(
        refused,
        CombatReport::Attack(AttackIntentDisposition::TargetNotVisible)
    );
    assert_eq!(refused.text(), Some("Target not visible"));
    assert_eq!(
        client.combat_state().ok_or("initial combat state")?.target,
        None
    );
    let accepted = run_combat(client, &mut feedback, CombatCommand::Attack(target)).await?;
    assert_eq!(accepted.text(), Some("Attacking"));
    assert_eq!(
        client.combat_state().ok_or("selected combat state")?.target,
        Some(target)
    );
    Ok(())
}

// Some shards carry no rune cases.
#[allow(dead_code)]
pub(super) async fn use_rune(
    client: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    source: oteryn_session::ItemHandle,
    target: oteryn_client_runtime::world_interaction::Target,
    position: oteryn_session::ActorPosition,
    raw_wire: bool,
) -> TestResult<String> {
    use oteryn_client_runtime::world_interaction::{Action, Command, Selection, send_framed};
    Ok(send_framed(
        client,
        &Command {
            target,
            action: Action::UseOn(source),
            selection: Some(Selection {
                position,
                binding: None,
            }),
        },
        raw_wire,
    )
    .await?)
}

// Some shards carry no player death cases.
#[allow(dead_code)]
pub(super) async fn lethal_hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("death target")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let hit = states
        .apply_creature_damage_native(
            &runtime,
            actor,
            admitted.game_session_id,
            100_000,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(owner.owner_now().get()),
        )
        .ok_or("lethal creature hit")?;
    assert_eq!(hit.damage.health_after, 0);
    Ok(())
}

// Some shards carry no player death cases.
#[allow(dead_code)]
pub(super) async fn death_report(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<oteryn_client_runtime::death_protection::DeathReport> {
    use oteryn_client_runtime::raw_feature;
    use oteryn_session::CommandStatus;

    play(owner, admitted, async |mut client| {
        let query = oteryn_client_ui::death_and_blessings::request_death_report();
        let mut malformed = query.clone();
        malformed.payload.push(1);
        let refusal = raw_feature::send(&mut client, &malformed).await?;
        assert_eq!(refusal.status, CommandStatus::Rejected);
        assert!(refusal.payload.is_empty());

        lethal_hit(owner, admitted).await?;
        wait_for(&mut client, |client| {
            client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health == 0 && vitals.death_occurrence_id.is_some())
        })
        .await?;
        let occurrence = client
            .actor_vitals()
            .and_then(|vitals| vitals.death_occurrence_id)
            .ok_or("lethal occurrence")?;
        // The delta leaves before the settlement; the respawn follows the committed receipt.
        wait_for(&mut client, |client| {
            client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health > 0)
        })
        .await?;
        let accepted = raw_feature::send(&mut client, &query).await?;
        assert_eq!(accepted.status, CommandStatus::Accepted);
        let (reply, _) = oteryn_client_ui::death_outcome::decode(&accepted.payload, false)
            .ok_or("client death report")?;
        let report = reply.0.ok_or("committed death report")?;
        assert_eq!(report.protection.occurrence, occurrence);
        Ok(report)
    })
    .await
}

// Hunting stamina uses the shared party kill fixture.
pub(super) async fn stamina_page(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expected: u16,
) -> TestResult {
    use oteryn_client_runtime::{cyclopedia_character::CharacterTab, raw_feature};
    use oteryn_client_ui::cyclopedia_character::{
        CyclopediaCharacterPanel, Intent, apply_result, request,
    };
    use oteryn_session::CommandStatus;

    play(owner, admitted, async move |mut client| {
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            ..CyclopediaCharacterPanel::default()
        };
        let tab = Intent::SelectTab(CharacterTab::GeneralStats);
        let command = request(&mut panel, tab).ok_or("General Stats refresh")?;
        let result = raw_feature::send(&mut client, &command).await?;
        assert_eq!(result.status, CommandStatus::Accepted);
        assert!(apply_result(&mut panel, &result));
        assert_eq!(
            panel.general.ok_or("client stamina")?.stamina_minutes,
            expected
        );

        let mut malformed = request(&mut panel, tab).ok_or("second General Stats refresh")?;
        malformed.payload.push(0xff);
        let result = raw_feature::send(&mut client, &malformed).await?;
        assert_eq!(result.status, CommandStatus::Rejected);
        assert!(!apply_result(&mut panel, &result));
        assert!(panel.feedback.is_some());
        Ok(())
    })
    .await
}
