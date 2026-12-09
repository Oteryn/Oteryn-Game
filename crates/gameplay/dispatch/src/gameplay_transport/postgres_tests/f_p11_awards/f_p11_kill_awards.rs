//! Account achievement parity through Bestiary settlement and live notice observation.
use super::super::character_title_sources_fixtures::source_limits;
use super::super::fixture::{Harness, debug, fence, id};
use super::super::item_look_fixtures::read_frame;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::bestiary_progress::{
    BestiaryKillOccurrence, BestiaryKillOutcome, BestiaryKillRequest,
};
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, LivenessPolicy, serve_admitted};
use oteryn_protocol_oteryn::achievement_notices::{
    AchievementWatermark, CAPABILITY_ACHIEVEMENT_NOTICES_V1,
    STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, decode_achievement_earned,
    decode_achievement_notices_snapshot,
};
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_state_delta};
use std::time::Duration;

#[test]
fn f_p11_deepling_defeats_publish_threshold_awards_in_account_notice_order() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "p11_deepling_notice_order", true, false)
                .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut fence = fence(1)?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(fence.game_session_id)
            .await?;
        fence.character_lease_generation = current.current_character_lease().generation();
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[CAPABILITY_ACHIEVEMENT_NOTICES_V1],
        )
        .ok_or("achievement notice selection")?;
        admitted.continuity.achievement_notice_revision = Some(0);
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut serving = Box::pin(serve_admitted(
            &mut server,
            admitted,
            &owner,
            LivenessPolicy {
                interval: Duration::from_secs(1),
                missed_limit: 5,
            },
        ));
        tokio::select! {
            end = &mut serving => return Err(format!("initial connection ended: {end:?}").into()),
            initial = tokio::time::timeout(Duration::from_secs(10), read_initial_watermark(&mut client)) => {
                assert_eq!(initial??, AchievementWatermark { fact_count: 0, total_points: 0 });
            }
        }
        let state = h
            .root
            .read_character_progression(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("initialized progression")?;
        let races = crate::content::canonical_bestiary_rows(source_limits()).map_err(debug)?;
        let sequencer = CharacterRevisionSequencer::new();
        let mut slot = sequencer.acquire(fence.character_id).await;
        // TibiaWiki: Guardian Downfall (62850@845107), Death Song (62456@845032),
        // and Depth Dwellers (62459@845061) each require 300 distinct defeats.
        for (tag, race_key, achievement) in [
            (
                81,
                "oteryn:creature.deepling_guard",
                "oteryn:achievement/guardian_downfall",
            ),
            (
                82,
                "oteryn:creature.deepling_spellsinger",
                "oteryn:achievement/death_song",
            ),
            (
                83,
                "oteryn:creature.deepling_warrior",
                "oteryn:achievement/depth_dwellers",
            ),
        ] {
            let (race, _) = races
                .iter()
                .find(|(race, _)| race.key() == race_key)
                .ok_or("canonical Deepling Bestiary race")?;
            let request = |count: u32| -> TestResult<BestiaryKillRequest> {
                let mut occurrence = id(tag);
                occurrence[12..].copy_from_slice(&count.to_be_bytes());
                Ok(BestiaryKillRequest {
                    occurrence: BestiaryKillOccurrence::from_bytes(occurrence).map_err(debug)?,
                    race: race.clone(),
                    context: state.context.clone(),
                    policy_revision: state.policy_revision.clone(),
                    reward_revision: state.reward_revision.clone(),
                })
            };
            for count in 1..=299 {
                assert!(matches!(
                    slot.commit_bestiary(&h.root, &authority, &h.node, fence, request(count)?)
                        .await
                        .map_err(debug)?,
                    BestiaryKillOutcome::Committed(_)
                ));
            }
            assert!(matches!(
                slot.commit_bestiary(&h.root, &authority, &h.node, fence, request(299)?)
                    .await
                    .map_err(debug)?,
                BestiaryKillOutcome::AlreadyCommitted(_)
            ));
            assert!(
                grant_events(&h, achievement).await?.is_empty(),
                "{achievement}"
            );
            for count in [300, 300, 301] {
                slot.commit_bestiary(&h.root, &authority, &h.node, fence, request(count)?)
                    .await
                    .map_err(debug)?;
                assert_eq!(
                    grant_events(&h, achievement).await?,
                    [request(300)?.occurrence.as_bytes().to_vec()],
                    "{achievement} must retain the first threshold event"
                );
            }
        }
        drop(slot);
        // The server has seeded its empty seen set. Let the real liveness cadence
        // publish the committed batch and complete a second refresh to catch duplicates.
        let notices = tokio::select! {
            end = &mut serving => return Err(format!("live connection ended: {end:?}").into()),
            notices = tokio::time::timeout(Duration::from_secs(15), read_notice_batch(&mut client)) => notices??,
        };
        drop(serving);
        assert_eq!(
            notices,
            [
                ("Death Song".into(), 10),
                ("Depth Dwellers".into(), 10),
                ("Guardian Downfall".into(), 10),
            ]
        );
        let page = deps
            .achievements
            .account_achievements_page(
                &h.root
                    .read_account_achievements(
                        &authority,
                        admitted.controller.ok_or("controller")?.account_id,
                        5,
                    )
                    .await
                    .map_err(debug)?,
                0,
            )
            .map_err(debug)?;
        // The same TibiaWiki pages specify grade/points 2/4, 1/3 and 1/3.
        for (name, grade, points) in [
            ("Death Song", 1, 3),
            ("Depth Dwellers", 1, 3),
            ("Guardian Downfall", 2, 4),
        ] {
            let row = page
                .rows
                .iter()
                .find(|row| row.name == name)
                .ok_or("earned catalogue row")?;
            assert_eq!((row.grade, row.points), (grade, points), "{name}");
        }
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_p11_deepling_defeats_publish_threshold_awards_in_account_notice_order"
        );
        Ok(())
    })
}

async fn grant_events(h: &Harness, achievement: &str) -> TestResult<Vec<Vec<u8>>> {
    let row = sqlx::query_scalar(
        "SELECT r.source_event_id FROM game_account_achievements f \
         JOIN game_account_achievement_grant_requests r USING (account_id, achievement_key) \
         WHERE f.achievement_key = $1 AND r.source_kind = 'oteryn:bestiary-kill'",
    )
    .bind(achievement)
    .fetch_all(&h.pool)
    .await?;
    Ok(row)
}

async fn read_initial_watermark(
    client: &mut tokio::io::DuplexStream,
) -> TestResult<AchievementWatermark> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            for domain in domains {
                if domain.domain_id == STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES {
                    return Ok(decode_achievement_notices_snapshot(domain.payload).map_err(debug)?);
                }
            }
        }
    }
}

async fn read_notice_batch(client: &mut tokio::io::DuplexStream) -> TestResult<Vec<(String, u32)>> {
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
                    let notice = decode_achievement_earned(delta.payload).map_err(debug)?;
                    assert_eq!(notice.watermark.fact_count, 3);
                    notices.push((notice.name, notice.watermark.total_points));
                }
            }
            _ => {}
        }
    }
    Ok(notices)
}
