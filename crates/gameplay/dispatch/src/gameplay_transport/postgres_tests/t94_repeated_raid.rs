//! Drive two occurrences through the same Channel and T94 outcome owner.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::world_event_fixtures::T94Bootstrap;
use super::{TestResult, prepare_current_session};
use crate::durability::raid_runner::{CommittedRaidAction, RaidPlacementOutcome};
use crate::durability::raid_schedule::RaidWrite;
use crate::durability::world_event_outcomes::{Disposition, EventBinding};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration};
use crate::native_admission_source::world_event_outcomes::EventRecord;
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{
    Announcement, AnnouncementKind, RaidDefinition, RaidPolicy, Wave, WaveEntry,
};
use std::time::Duration;

#[test]
fn t94_same_raid_two_firings_both_settle() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "t94_repeat_raid", false, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    assert_eq!(
        h.root.t94_initialize(&authority, "oteryn:game:primary", &mut T94Bootstrap).await?,
        Disposition::Applied
    );

    let world = id(42);
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let digest = [7_u8; 32];
    let raid = "raid:t94-repeat";
    let definition = RaidDefinition {
        policy: RaidPolicy::SourceScheduled,
        despawn_after_ms: None,
        announcements: vec![Announcement {
            delay_ms: 0,
            text: "A raid is approaching.".into(),
            kind: AnnouncementKind::Advance,
        }],
        waves: vec![Wave {
            delay_ms: 5_000,
            entries: vec![WaveEntry {
                creature: ProductionKey::new("oteryn:creature.rat").map_err(debug)?,
                count: 1,
                area_anchor: ProductionKey::new("oteryn:raid-area.t94_repeat").map_err(debug)?,
            }],
        }],
    };
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,3,60000,0,NULL,false)")
        .bind(world.as_slice()).bind(raid).execute(&h.pool).await?;

    for ordinal in [1_i32, 2] {
        let firing = id(u8::try_from(90 + ordinal)?);
        let fired_at = db_seconds(h).await?;
        let first_wave = fired_at + i64::from(definition.waves[0].delay_ms) / 1_000;
        let deadline = first_wave + 60;
        let (occurrence, channel_text): (String, String) =
            sqlx::query_as("SELECT encode($1,'hex')::uuid::text,encode($2,'hex')::uuid::text")
                .bind(firing.as_slice()).bind(channel.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,1,$5,$6,$7,1)")
            .bind(world.as_slice()).bind(raid).bind(ordinal).bind(firing.as_slice()).bind(fired_at * 1_000)
            .bind(deadline * 1_000).bind(digest.as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_world_raid_targets VALUES($1::uuid,$2::uuid,1)")
            .bind(&occurrence).bind(&channel_text).execute(&h.pool).await?;
        let binding = EventBinding {
            occurrence_id: occurrence.clone(),
            question_key: format!("raid:t94-repeat/{ordinal}"),
            question: EventRecord {
                kind: "RAID".into(),
                source_key: raid.into(),
                occurrence_id: occurrence.clone(),
                ruleset_revision: "t94:repeat-fixture-v1".into(),
                content_sha256: "07".repeat(digest.len()),
                scheduled_start: first_wave.to_string(),
                scheduled_end: deadline.to_string(),
                lock_at: first_wave.to_string(),
                options: vec!["completed".into(), "timed-out".into()],
                state: "SCHEDULED".into(),
                outcome: vec![],
                decided_at: vec![],
                correction_of: vec![],
                reason_code: "NONE".into(),
                evidence_sha256: vec![],
            },
            channels: vec![channel_text],
            advance_approved: true,
            outcomes: [("completed".into(), "completed".into())].into(),
            channel_policy: Default::default(),
            withdraw_display: false,
            void_reason: None,
            corrections_closed: false,
            correction_deadline: None,
        };
        sqlx::query("INSERT INTO game_t94_bindings(family,world_id,subject_id,approved,binding) VALUES('world_event_outcome',encode($1,'hex')::uuid,$2::uuid,true,$3)")
            .bind(world.as_slice()).bind(&occurrence).bind(serde_json::to_vec(&binding)?).execute(&h.pool).await?;
        let advance = |at| h.root.advance_raid_run(
            &h.node, firing, channel, generation, definition.clone(), at,
        );
        let cue = advance(fired_at * 1_000).await?.ok_or("raid cue")?;
        assert_eq!(cue.identity.ordinal, 0);
        assert!(matches!(cue.action, CommittedRaidAction::Announcement { advance: true, .. }));
        assert_eq!(
            h.root.acknowledge_raid_effect(&h.node, cue.identity, vec![], fired_at * 1_000).await?,
            RaidWrite::Applied
        );
        let quarantined: bool = sqlx::query_scalar("SELECT quarantined FROM game_t94_control WHERE singleton")
            .fetch_one(&h.pool).await?;
        assert!(!quarantined, "native cue for firing {ordinal}");

        // Earlier bindings can take one producer turn before the current one.
        for state in ["SCHEDULED", "LOCKED", "SETTLED"] {
            if state == "LOCKED" {
                tokio::time::timeout(Duration::from_secs(10), async {
                    while db_seconds(h).await? < first_wave {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    Ok::<_, sqlx::Error>(())
                }).await??;
            }
            if state == "SETTLED" {
                let at_ms = first_wave * 1_000;
                let wave = advance(at_ms).await?.ok_or("raid wave")?;
                let CommittedRaidAction::Wave { creatures, .. } = wave.action else {
                    return Err("expected raid wave".into());
                };
                assert_eq!(creatures.len(), 1);
                let placements = vec![RaidPlacementOutcome {
                    identity: creatures[0].identity,
                    placed: true,
                }];
                assert_eq!(
                    h.root.acknowledge_raid_effect(&h.node, wave.identity, placements, at_ms).await?,
                    RaidWrite::Applied
                );
                let done = advance(at_ms).await?.ok_or("raid completion")?;
                assert_eq!(done.action, CommittedRaidAction::Complete { cleanup: false });
                for expected in [RaidWrite::Applied, RaidWrite::Replayed] {
                    assert_eq!(
                        h.root.acknowledge_raid_effect(&h.node, done.identity, vec![], at_ms).await?,
                        expected
                    );
                }
            }
            let first = h.root.t94_produce(&authority).await?;
            if first == Disposition::Pending {
                assert_eq!(h.root.t94_produce(&authority).await?, Disposition::Applied);
            } else {
                assert_eq!(first, Disposition::Applied);
            }
            let record: serde_json::Value = sqlx::query_scalar("SELECT convert_from(record,'UTF8')::jsonb FROM game_t94_subjects WHERE occurrence_id=$1::uuid")
                .bind(&occurrence).fetch_one(&h.pool).await?;
            assert_eq!(record["state"], state, "firing {ordinal}");
            if state == "SETTLED" {
                assert_eq!(record["outcome"], serde_json::json!(["completed"]));
            }
        }
    }
    let counts: (i64, i64) = sqlx::query_as("SELECT count(*),count(DISTINCT occurrence_id) FROM game_t94_native_receipts WHERE kind='RAID' AND source_key=$1 AND convert_from(receipt,'UTF8')::jsonb->>'phase'='completed'")
        .bind(raid).fetch_one(&h.pool).await?;
    assert_eq!(counts, (2, 2));
    Ok(())
}

async fn db_seconds(h: &Harness) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
        .fetch_one(&h.pool).await
}
