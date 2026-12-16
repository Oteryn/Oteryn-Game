//! Staff invisibility retains the actor for peers while changing the appearance binding.
use super::super::appearance_change_postgres_fixtures::observer_visibility_tests as peer;
use super::super::fixture::id;
use super::super::staff_fixtures::{Signing, canonical, hex, sha};
use super::*;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::staff::rules;
use crate::foundation::{CharacterId, CharacterLease, GameSessionId};
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, SessionContinuity,
};
use wire::{appearance, staff, staff_tools};

#[test]
fn q04_empty_outfit_staff_hide_and_restore_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("q04-empty-outfit", || {
        run(async |admin| {
            super::super::reset();
            let source = PinnedActivitySourceRoom::Primal;
            let scene = SourceScene::new(
                source,
                MovementLocalPosition {
                    x: 33548,
                    y: 32752,
                    floor: 14,
                },
            )?;
            let h = Harness::create_appearance(admin, "q04_empty_outfit").await?;
            eprintln!("Q04_EMPTY_OUTFIT_POSTGRES_STARTED");
            let result = qualify(&h, &scene, source).await;
            h.cleanup().await?;
            result?;
            eprintln!("Q04_EMPTY_OUTFIT_POSTGRES_COMPLETED");
            Ok(())
        })
    })
}

async fn qualify(h: &Harness, scene: &SourceScene, source: PinnedActivitySourceRoom) -> TestResult {
    super::super::prepare_current_session(h).await?;
    h.seed_appearance_observer().await?;
    peer::admit(h).await?;
    let signing = Signing::new()?;
    signing.bootstrap(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = scene.dependencies()?;
    let mut owner = deps.owner(h, &authority);
    install_scene(&mut owner, scene, source)?;
    super::super::boss_activity_fixtures::issue_content_and_reset(h, &scene.pin).await?;
    let mut subject = deps.admitted;
    subject.continuity.selected_capabilities =
        fresh_capability_selection(&owner, &[6, 51, staff_tools::CAPABILITY_STAFF_TOOLS_V1])
            .await
            .ok_or("staff capability")?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session_at(subject.game_session_id).await?.0;
    subject.item_fence = crate::gameplay_transport::item_fence_of(current);
    subject.first_entry = FirstEntryOutcome::Positioned;
    let subject_fence = subject.item_fence.ok_or("staff character fence")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                subject.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(subject_fence.character_id.as_bytes()).map_err(debug)?,
                    subject_fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    let session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let current = store.current_session_at(session).await?.0;
    let mut observer = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(peer::initialize(&deps, &owner).await?),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            account_id: id(100),
            transport: current.current_transport().ok_or("observer transport")?,
        }),
        item_fence: crate::gameplay_transport::item_fence_of(current),
        continuity: SessionContinuity::FRESH,
        ..subject
    };
    observer.continuity.selected_capabilities = fresh_capability_selection(
        &owner,
        &[
            4,
            6,
            18,
            30,
            appearance::CAPABILITY_APPEARANCE_V1,
            appearance::CAPABILITY_EMPTY_OUTFIT_V1,
        ],
    )
    .await
    .ok_or("observer appearance capabilities")?;
    assert!(
        observer
            .continuity
            .selected_capabilities
            .contains(appearance::CAPABILITY_EMPTY_OUTFIT_V1)
    );
    let target = subject.runtime_actor.ok_or("staff actor")?;
    // The production signed self-inspection binds this exact Character to the roster.
    let inspect = signing.request(
        2,
        &signing.config.newest_activation_sha256,
        120,
        unix_millis()?,
        rules::Action::Inspect {
            character_id: hex(&id(41)),
        },
    );
    let signed = signing.sign(&canonical(&inspect)?, false)?;
    let inspected = submit(
        &owner,
        &mut subject,
        staff_tools::COMMAND_TYPE_STAFF_TOOLS_REQUEST,
        &signed,
    )
    .await?;
    assert_eq!(
        (inspected.code, inspected.disposition),
        (staff::StaffCode::Ok, 1)
    );
    let mut previous = sha(&signed.canonical);
    let mut stages = Vec::new();
    let mut original = None;
    for (step, hidden) in [None, Some(true), Some(false)].into_iter().enumerate() {
        if let Some(enabled) = hidden {
            let now = unix_millis()?;
            let seq = 1 + u64::try_from(step)? * 2;
            let request = signing.request(
                seq,
                &previous,
                u8::try_from(120 + step)?,
                now,
                rules::Action::Invisible {
                    character_id: hex(&id(41)),
                    enabled,
                },
            );
            let signed = signing.sign(&canonical(&request)?, false)?;
            let result = submit(
                &owner,
                &mut subject,
                staff_tools::COMMAND_TYPE_STAFF_TOOLS_REQUEST,
                &signed,
            )
            .await?;
            assert_eq!((result.code, result.disposition), (staff::StaffCode::Ok, 1));
            let receipt = signing.sign(
                &canonical(&rules::Receipt {
                    activation_sha256: signing.config.newest_activation_sha256.clone(),
                    control_seq: (seq + 1).to_string(),
                    disposition: rules::ReceiptDisposition::Committed,
                    environment: signing.config.environment.clone(),
                    operation_id: request.operation_id,
                    outcome_sha256: sha(&staff::encode_result(&result)?),
                    previous_link_sha256: sha(&signed.canonical),
                    request_sha256: sha(&signed.canonical),
                    roster_sha256: signing.config.allowed_signers_sha256.clone(),
                })?,
                true,
            )?;
            let ack = submit(
                &owner,
                &mut subject,
                staff_tools::COMMAND_TYPE_STAFF_TOOLS_RECEIPT,
                &receipt,
            )
            .await?;
            assert_eq!((ack.code, ack.disposition), (staff::StaffCode::Ok, 3));
            previous = sha(&receipt.canonical);

            let fence = subject.item_fence.ok_or("staff Character fence")?;
            let facts = h.root.staff_live_status(&authority, &h.node, fence).await?;
            assert_eq!(facts.invisible, enabled);
            assert!(facts.group >= 4);
            // The staff connection's normal read installs the current, fenced durable flags.
            assert!(owner.refresh_staff(subject).await);
        }
        let metadata = super::capture_metadata(observer);
        let mut frames = Vec::new();
        super::super::boss_activity_fixtures::capture_current_snapshot(
            &owner,
            &mut observer,
            &mut frames,
        )
        .await?;
        let mut body = Vec::new();
        for raw in &frames {
            let frame = wire::decode_wire_envelope(raw)?;
            if frame.message_type() == wire::MessageType::SnapshotChunk {
                let (_, part) = wire::decode_snapshot_chunk_framing(frame.payload())?;
                body.extend_from_slice(part);
            }
        }
        let snapshot = wire::decode_snapshot_body(&body)?
            .into_iter()
            .find(|domain| domain.domain_id == appearance::STATE_DOMAIN_APPEARANCE)
            .ok_or("native appearance snapshot")?;
        let snapshot = appearance::Snapshot::decode(snapshot.payload).map_err(debug)?;
        let look = snapshot
            .bindings
            .into_iter()
            .find(|binding| {
                binding.entity.identity == target.placement_identity()
                    && binding.entity.generation == target.actor_local_generation()
            })
            .ok_or("exact visible staff appearance binding")?
            .look;
        match hidden {
            None => {
                assert!(matches!(look, appearance::Look::Outfit { .. }));
                original = Some(look);
            }
            Some(true) => assert_eq!(look, appearance::Look::EmptyOutfit),
            Some(false) => assert_eq!(Some(look), original),
        }
        stages.push(serde_json::json!({
            "admission":metadata, "frames": frames.iter().map(|frame| hex(frame)).collect::<Vec<_>>(),
        }));
    }

    if let Some(path) = std::env::var_os("Q04_EMPTY_OUTFIT_CAPTURE_PATH") {
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({
                "schema":"OTERYN_NATIVE_SCOPE_REPLAY/v1",
                "character_id":hex(observer.item_fence.ok_or("observer fence")?.character_id.as_bytes()),
                "subject":hex(&target.placement_identity()),
                "stages": stages,
            }))?,
        )?;
    }
    Ok(())
}

fn unix_millis() -> TestResult<u64> {
    Ok(u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis(),
    )?)
}

async fn submit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    subject: &mut AdmittedSession,
    kind: u32,
    envelope: &staff::SignedEnvelope,
) -> TestResult<staff::StaffResult> {
    let payload = staff_tools::encode_envelope(envelope)?;
    let (status, reply) = super::super::guild_wire_fixtures::exchange(
        owner,
        subject,
        subject.continuity.next_command_id,
        kind,
        &payload,
    )
    .await?;
    assert_eq!(status, wire::CommandStatus::Accepted);
    Ok(staff_tools::decode_reply(&reply)?.result)
}
