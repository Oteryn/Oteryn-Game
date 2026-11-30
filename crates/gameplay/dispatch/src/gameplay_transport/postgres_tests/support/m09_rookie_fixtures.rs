//! Vascalir's level and keywords, plus carried World rewards under Character contention.
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::GameSessionId;
use crate::gameplay_transport::connection::UseCommand;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::time::Duration;

const MISSION: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/mission02";

async fn stage(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),-1)",
    )
    .bind(MISSION)
    .fetch_one(&h.pool)
    .await?)
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint FROM
         game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 AND i.definition_production_key=$3",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(item)
    .fetch_one(&h.pool)
    .await?)
}

fn offers_mission(lines: &[String]) -> bool {
    lines
        .iter()
        .any(|line| line.contains("reinforce Rookgaard's defences"))
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    callback: &Callback,
    case: &str,
) -> TestResult {
    let [npc] = install(owner, admitted, ["oteryn:npc.vascalir"]).await?;
    eprintln!("POSTGRES_STARTED M09_ROOKIE {case}");
    talk(owner, admitted, npc, 101, "hi").await?;
    let opening = if case == "opening" { "yes" } else { "mission" };
    assert!(offers_mission(
        &talk(owner, admitted, npc, 102, opening).await?
    ));
    if case == "level" {
        super::questpc8_magic_sword_fixtures::raise_level(owner, admitted, 6, 231).await?;
        talk_expecting(
            owner,
            admitted,
            npc,
            103,
            "yes",
            NpcIntentDisposition::Rejected,
        )
        .await?;
        assert_eq!(stage(h).await?, -1);
        talk(owner, admitted, npc, 104, "bye").await?;
        talk(owner, admitted, npc, 105, "hi").await?;
        let lines = talk_expecting(
            owner,
            admitted,
            npc,
            106,
            "mission",
            NpcIntentDisposition::Rejected,
        )
        .await?;
        assert!(!offers_mission(&lines));
        assert_eq!(stage(h).await?, -1);
        return Ok(());
    }
    talk(owner, admitted, npc, 103, "yes").await?;
    assert_eq!(stage(h).await?, 1);
    if case == "opening" {
        return Ok(());
    }
    if case == "report" {
        // Seed the completed loading stage so this case isolates the report keywords.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_character_quest_tracks SET value=4 WHERE track_key=$1")
            .bind(MISSION)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        talk(owner, admitted, npc, 104, "mission").await?;
        assert_eq!(stage(h).await?, 4);
        assert_eq!(carried(h, "oteryn:item.tibia.i3426").await?, 0);
        talk(owner, admitted, npc, 105, "yes").await?;
        assert_eq!(stage(h).await?, 5);
        assert_eq!(carried(h, "oteryn:item.tibia.i3426").await?, 1);
        return Ok(());
    }
    let actor = admitted.runtime_actor.ok_or("Rookie actor")?;
    let selector = callback
        .selector
        .native
        .as_ref()
        .ok_or("Rookie pile selector")?;
    let Position { x, y, floor } = selector.position;
    let key = oteryn_world_bundle::bundle::placement_key(floor, x, y, selector.ordinal)
        .ok_or("Rookie pile placement")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let revision = map.facts.object_revision(key);
    let use_pile = owner.use_world_object(
        actor,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 104,
            item_fence: admitted.item_fence,
        },
        WorldObjectTarget {
            placement,
            expected_revision: revision,
        },
    );
    let outcome = if case == "snapshot-contention" {
        let attack = owner.states.attack.lock().await;
        tokio::pin!(use_pile);
        let published = async {
            while map.facts.object_revision(key) == revision {
                tokio::task::yield_now().await;
            }
        };
        // The snapshot wait starts after publishing the durable stone mint.
        tokio::select! {
            result = &mut use_pile => return Err(format!("pile USE ended before the snapshot wait: {result:?}").into()),
            result = tokio::time::timeout(Duration::from_secs(5), published) => result?,
        }
        assert!(
            owner.runtime.try_lock().is_ok(),
            "snapshot wait held the Channel runtime"
        );
        drop(attack);
        use_pile.await
    } else if matches!(case, "contention" | "slot-contention") {
        let other_session = GameSessionId::decode(&id(225)).map_err(debug)?;
        let (other, destination) = {
            let mut runtime = owner.runtime.lock().await;
            let position = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let reservation = runtime
                .reserve_fresh_session(other_session)
                .map_err(debug)?;
            let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(other, position)
                .map_err(debug)?;
            let destination = owner
                .wire_position_frame(&runtime)
                .and_then(|frame| frame.project(position))
                .ok_or("push destination")?;
            (other, destination)
        };
        let push = || {
            tokio::time::timeout(
                Duration::from_secs(1),
                owner.push_creature_now(
                    other,
                    other_session,
                    CreaturePushIntent {
                        target: npc,
                        destination,
                    },
                ),
            )
        };
        if case == "slot-contention" {
            let fence = admitted.item_fence.ok_or("Rookie item fence")?;
            let slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let reached = owner.states.quest_callbacks.rookie_revision_wait.notified();
            let probe = async {
                tokio::time::timeout(Duration::from_secs(3), reached).await?;
                let result = push().await;
                drop(slot);
                assert_eq!(result?, CreaturePushDisposition::NotEnoughRoom);
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (outcome, probe) = tokio::join!(use_pile, probe);
            probe?;
            outcome
        } else {
            let mut blocker = h.pool.begin().await?;
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            sqlx::query("SELECT character_id FROM game_character_progression_state FOR UPDATE")
                .execute(&mut *blocker)
                .await?;
            let probe = async {
                tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let waiting: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                         WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                        )
                        .bind(pid)
                        .fetch_one(&h.pool)
                        .await?;
                        if waiting {
                            return Ok::<_, sqlx::Error>(());
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await??;
                let result = push().await;
                blocker.rollback().await?;
                assert_eq!(result?, CreaturePushDisposition::NotEnoughRoom);
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (outcome, probe) = tokio::join!(use_pile, probe);
            probe?;
            outcome
        }
    } else {
        use_pile.await
    };
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    assert_eq!(stage(h).await?, 2);
    assert_eq!(carried(h, "oteryn:item.tibia.i12724").await?, 1);
    Ok(())
}
