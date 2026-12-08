use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    LogoutReply, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::quick_loot as loot;
use oteryn_protocol_oteryn::{CommandStatus, MessageType, decode_snapshot_chunk, decode_wire_envelope};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const FILTER_SNAPSHOT_CAPABILITY: u32 = 747;
const QUICK_LOOT_DOMAIN: u32 = 63;
const POSITION: MovementLocalPosition = MovementLocalPosition { x: 7, y: 0, floor: 7 };

#[test]
fn quick_loot_filters_are_restored_in_successor_join_snapshot() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-relog", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "quick_loot_relog", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active Item generation")?;
        let frame = pin.frame_binding().digest();
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content(pin.into_channel_pin(), room, crate::spell::cast::v1_spell_book().map_err(debug)?)?;
        deps.runtime.lock().await.initialize_pinned_test_position(deps.actor, POSITION).map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
            .execute(&h.pool).await?;

        let store = FreshAdmissionStore::from_root(h.root.clone());
        let mut admitted = deps.admitted;
        let current = store.current_session(admitted.game_session_id).await?;
        deps.runtime.lock().await.bind_attacker_lease(deps.actor, admitted.game_session_id, current.current_character_lease()).map_err(debug)?;
        admitted.item_fence = item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let offers = [
            OfferedCapability { id: 4, requires: &[] },
            OfferedCapability { id: 6, requires: &[] },
            OfferedCapability { id: loot::CAPABILITY_QUICK_LOOT_V1, requires: &[4] },
            OfferedCapability { id: FILTER_SNAPSHOT_CAPABILITY, requires: &[loot::CAPABILITY_QUICK_LOOT_V1] },
        ];
        let legacy = SelectedCapabilities::select(&offers, &[4, 6, loot::CAPABILITY_QUICK_LOOT_V1]).ok_or("legacy selection")?;
        admitted.continuity.selected_capabilities = legacy;
        let item_index = active.native_gameplay().and_then(|native| native.item_index()).ok_or("Item index")?;
        let item_ref = |key| {
            let revision = item_index.revision(key).ok_or("fixture Item revision")?;
            item_index.definition_ref("Item", key, revision).ok_or("fixture Item reference")
        };
        let skipped = item_ref("oteryn:item.tibia.i3031")?;
        let accepted = item_ref("oteryn:item.tibia.i2854")?;
        let mut commands = Vec::new();
        for (mode, definition) in [(loot::QuickLootFilterMode::Skip, skipped), (loot::QuickLootFilterMode::Accept, accepted)] {
            let payload = loot::encode_quick_loot_request(&loot::QuickLootRequest {
                action: loot::QuickLootAction::FilterAdd,
                corpse: None,
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: Some(mode),
                filter_definition_ref: Some(definition.get()),
            }).map_err(debug)?;
            commands.push((loot::COMMAND_TYPE_QUICK_LOOT, payload));
        }
        let (replies, _) = super::parameter_spell_fixtures::exchange(&owner, &mut admitted, &commands, false, false).await?;
        assert_eq!(replies, [(CommandStatus::Accepted, Vec::new()), (CommandStatus::Accepted, Vec::new())]);
        let fence = owner.current_quest_fence(admitted.game_session_id).await
            .map_err(|()| "logout fence unavailable")?.ok_or("logout fence")?;
        assert!(owner.track_restored(admitted.game_session_id, deps.actor, &AdmissionPosition::FirstLogin, fence));
        assert_eq!(owner.logout_session(admitted).await, LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted));

        let successor = super::full_world_support::relogin(&h).await?;
        let current = store.current_session(successor).await?;
        let actor = {
            let mut runtime = deps.runtime.lock().await;
            let reservation = runtime.reserve_fresh_session(successor).map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime.initialize_pinned_test_position(actor, POSITION).map_err(debug)?;
            runtime.bind_attacker_lease(actor, successor, current.current_character_lease()).map_err(debug)?;
            actor
        };
        let mut binding = admitted.controller.ok_or("initial controller")?;
        binding.transport = current.current_transport().ok_or("successor transport")?;
        let mut relogged = AdmittedSession {
            game_session_id: successor,
            runtime_actor: Some(actor),
            item_fence: item_fence_of(current),
            controller: Some(binding),
            continuity: SessionContinuity { selected_capabilities: legacy, ..SessionContinuity::FRESH },
            ..admitted
        };
        let legacy_frames = join_domains(&owner, relogged).await?;
        relogged.continuity.selected_capabilities = SelectedCapabilities::select(
            &offers, &[4, 6, loot::CAPABILITY_QUICK_LOOT_V1, FILTER_SNAPSHOT_CAPABILITY],
        ).ok_or("snapshot selection")?;
        let mut projected_frames = join_domains(&owner, relogged).await?;
        let snapshot = projected_frames.iter().position(|domain| domain.0 == QUICK_LOOT_DOMAIN);
        assert!(snapshot.is_some(), "successor join must carry the saved quick-loot filters");
        let snapshot = projected_frames.remove(snapshot.ok_or("quick-loot filter snapshot")?);
        assert_eq!(snapshot.2, 1);
        assert_eq!(projected_frames, legacy_frames, "legacy domain payloads must match byte for byte");
        assert!(!legacy_frames.iter().any(|domain| domain.0 == QUICK_LOOT_DOMAIN));
        let mut expected = vec![8, 2];
        for (tag, definition) in [(18, skipped), (26, accepted)] {
            expected.push(tag);
            let mut value = definition.get();
            let mut packed = Vec::new();
            while value >= 128 {
                packed.push((value as u8 & 0x7f) | 0x80);
                value >>= 7;
            }
            packed.push(value as u8);
            expected.push(u8::try_from(packed.len())?);
            expected.extend(packed);
        }
        assert_eq!(snapshot.3, expected);
        eprintln!("POSTGRES_CASE_COMPLETED quick_loot_filters_are_restored_in_successor_join_snapshot");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

type SnapshotDomain = (u32, u64, u32, Vec<u8>);

async fn join_domains(owner: &ComposedFreshAdmission<'_, '_, '_>, admitted: AdmittedSession) -> TestResult<Vec<SnapshotDomain>> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let reading = async move {
        let mut rows = Vec::new();
        loop {
            let frame = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                    rows.extend(domains.into_iter().map(|domain| (domain.domain_id, domain.revision, domain.snapshot_type, domain.payload.to_vec())));
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(rows)
    };
    let (end, domains) = tokio::time::timeout(Duration::from_secs(45), join_two(serving, reading)).await?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)), "join ended with {end:?}");
    domains
}
