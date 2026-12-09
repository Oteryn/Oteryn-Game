//! Live notices and generation handoff for a counted terrain achievement.
use super::super::achievement_granters::{assert_progress, seed_progress};
use super::super::fixture::{Harness, debug, id};
use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::spell_owner_commit::SpellLane;
use crate::durability::terrain_tool::{TerrainMutation, TerrainScope};
use crate::foundation::{
    AuthenticatedTransportRefV1, CommandId, CommandRef, MessageType, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, LivenessPolicy, ResumeAttempt,
    serve_admitted,
};
use oteryn_gameplay_world::terrain_tools::{TerrainTool, crystal_core_bindings};
use oteryn_protocol_oteryn::achievement_notices::{
    AchievementEarned, AchievementWatermark, CAPABILITY_ACHIEVEMENT_NOTICES_V1,
    STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, decode_achievement_earned,
    decode_achievement_notices_snapshot,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_state_delta};
use std::time::Duration;

const KEY: &str = "oteryn:achievement/nothing_can_stop_me";
const TOOL: &str = "oteryn:item.tibia.i3308";
const SOURCE: &str = "oteryn:terrain-tool";
// Crystal 201189f8 data-crystal/scripts/lib/register_actions.lua:233–252.
const THRESHOLD: i64 = 100;
pub(super) const POLICY: LivenessPolicy = LivenessPolicy {
    interval: Duration::from_secs(1),
    missed_limit: 5,
};

#[test]
fn f_p11_hundredth_grass_cut_publishes_one_notice_even_when_replayed() -> TestResult {
    counted_case(
        "f_p11_hundredth_grass_cut_publishes_one_notice_even_when_replayed",
        false,
    )
}

#[test]
fn f_p11_resume_after_award_commit_recovers_total_and_fences_old_producer() -> TestResult {
    counted_case(
        "f_p11_resume_after_award_commit_recovers_total_and_fences_old_producer",
        true,
    )
}

fn counted_case(name: &'static str, reconnect: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        super::super::reset();
        let h =
            Harness::create_with_admission_seed(admin, "p11_counted_terrain_award", true, false)
                .await?;
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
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

        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?;
        let fence =
            crate::gameplay_transport::item_fence_of(current).ok_or("current item fence")?;
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let supported = [CAPABILITY_ACHIEVEMENT_NOTICES_V1];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
                .ok_or("achievement capability selection")?;
        admitted.continuity.achievement_notice_revision = Some(0);
        owner.states.command_ingress.admit(admitted.game_session_id);

        let content_generation = owner
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        let scope = TerrainScope {
            map_revision: "p11-grass-fixture".into(),
            content_generation,
            reset_epoch: 0,
        };
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
            .bind(content_generation.as_slice()).bind([5_u8; 32].as_slice()).bind([6_u8; 32].as_slice())
            .execute(&h.pool).await?;
        seed_main_backpack(&h, &[(TOOL, 1)]).await?;
        seed_progress(&h, KEY, THRESHOLD - 2).await?;

        let binding = crystal_core_bindings()
            .into_iter()
            .find(|binding| binding.tool == TerrainTool::Machete && binding.target == 3696)
            .ok_or("canonical jungle-grass transformation")?;
        let lane = SpellLane::for_scope(fence.runtime_scope);
        let permit = lane
            .acquire()
            .await
            .map_err(|_| "terrain lane must be resolved")?;
        let cut = async |using, number, x| -> TestResult<Option<UseDisposition>> {
            let mut placement = [7; 32].to_vec();
            let key =
                oteryn_world_bundle::bundle::placement_key(-7, x, 1, 1).ok_or("grass placement")?;
            placement.extend(key.to_be_bytes());
            let intent = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement: placement.clone(),
                    expected_revision: 0,
                })),
                use_with_position: None,
            })
            .map_err(debug)?;
            let mutation = TerrainMutation {
                quest_catalogue: None,
                tool: id(71),
                tool_key: TOOL.into(),
                tool_revision: "definition-r1".into(),
                placement,
                expected_revision: 0,
                before: binding.target,
                after: binding.transformed,
                decay: binding
                    .decay
                    .iter()
                    .map(|step| Ok((step.state, i64::try_from(step.after.as_millis())?)))
                    .collect::<TestResult<Vec<_>>>()?,
            };
            Ok(h.root
                .apply_terrain_tool(
                    &permit,
                    &authority,
                    &h.node,
                    using,
                    CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(number).map_err(debug)?,
                    ),
                    intent,
                    scope.clone(),
                    Some(mutation),
                )
                .await
                .map_err(debug)?)
        };

        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut serving = Box::pin(serve_admitted(&mut server, admitted, &owner, POLICY));
        tokio::select! {
            end = &mut serving => return Err(format!("baseline connection ended: {end:?}").into()),
            watermark = tokio::time::timeout(Duration::from_secs(15), snapshot(&mut client)) => {
                assert_eq!(watermark??, AchievementWatermark { fact_count: 0, total_points: 0 });
            }
        }
        assert_eq!(cut(fence, 1, 6).await?, Some(UseDisposition::Committed));
        assert_progress(&h, KEY, THRESHOLD - 1, false, SOURCE).await?;
        assert_eq!(cut(fence, 2, 7).await?, Some(UseDisposition::Committed));
        let first = assert_progress(&h, KEY, THRESHOLD, true, SOURCE).await?;
        assert_eq!(cut(fence, 2, 7).await?, Some(UseDisposition::Committed));
        assert_eq!(
            assert_progress(&h, KEY, THRESHOLD, true, SOURCE).await?,
            first
        );
        let earned = AchievementWatermark {
            fact_count: 1,
            total_points: 1,
        };

        if reconnect {
            // Stop the old connection after the durable commit and before its next notice refresh.
            drop(serving);
            super::super::maintain_ready(&h.root).await?;
            assert_eq!(
                owner.lose_control(admitted, Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            let token = RecoverySource::token(93)?;
            let resumed = owner
                .resume(ResumeAttempt {
                    game_session_id: admitted.game_session_id,
                    recovery_material: token.as_bytes(),
                    transport: AuthenticatedTransportRefV1::decode(&[93; 16]).map_err(debug)?,
                    last_applied_server_sequence: admitted.continuity.server_sequence,
                    supported_capabilities: &supported,
                })
                .await
                .map_err(debug)?;
            assert_eq!(
                resumed.continuity.connection_generation,
                admitted.continuity.connection_generation + 1
            );
            assert!(
                owner
                    .observe_achievement_notice_facts(admitted)
                    .await
                    .is_none()
            );
            assert_eq!(cut(fence, 3, 8).await?, Some(UseDisposition::Rejected));
            assert_eq!(
                assert_progress(&h, KEY, THRESHOLD, true, SOURCE).await?,
                first
            );
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let mut serving = Box::pin(serve_admitted(&mut server, resumed, &owner, POLICY));
            tokio::select! {
                end = &mut serving => return Err(format!("resumed connection ended: {end:?}").into()),
                values = tokio::time::timeout(Duration::from_secs(15), async {
                    Ok::<_, Box<dyn std::error::Error>>((snapshot(&mut client).await?, live_notices(&mut client).await?))
                }) => {
                    assert_eq!(values??, (earned, vec![]));
                }
            }
        } else {
            let notices = tokio::select! {
                end = &mut serving => return Err(format!("live connection ended: {end:?}").into()),
                notices = tokio::time::timeout(Duration::from_secs(15), live_notices(&mut client)) => notices??,
            };
            drop(serving);
            // TibiaWiki Nothing Can Stop Me (62578@853055) gives grade 1 and 1 point.
            assert_eq!(
                notices,
                [AchievementEarned {
                    key: KEY.into(),
                    name: "Nothing Can Stop Me".into(),
                    watermark: earned
                }]
            );
        }
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_terrain_tool_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(receipts, 2);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

pub(super) async fn snapshot(
    client: &mut tokio::io::DuplexStream,
) -> TestResult<AchievementWatermark> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                if domain.domain_id == STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES {
                    return Ok(decode_achievement_notices_snapshot(domain.payload).map_err(debug)?);
                }
            }
        }
    }
}

pub(super) async fn live_notices(
    client: &mut tokio::io::DuplexStream,
) -> TestResult<Vec<AchievementEarned>> {
    let mut notices = Vec::new();
    let mut probes = 0;
    while probes < 3 {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::LivenessProbe => probes += 1,
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES {
                    notices.push(decode_achievement_earned(delta.payload).map_err(debug)?);
                }
            }
            _ => {}
        }
    }
    Ok(notices)
}
