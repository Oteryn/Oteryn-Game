//! Vascalir's level gate and report confirmation, plus the carried barn stone.
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::UseCommand;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

/// The first barn stone pile of `q115-rookie-guard.json`.
pub(super) const NAME: &str = "rookie-stone-pile-1";
const MISSION: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/mission02";
/// Vascalir's mission offer names the orc shaman (Crystal npc/vascalir.lua).
const OFFER: &str = "Kraknaknork";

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
    lines.iter().any(|line| line.contains(OFFER))
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    callback: &Callback,
    case: &str,
) -> TestResult {
    let [npc] = install(owner, admitted, ["oteryn:npc.vascalir"]).await?;
    eprintln!("POSTGRES_STARTED Q115_ROOKIE_MISSION02 {case}");
    talk(owner, admitted, npc, 101, "hi").await?;
    let opening = if case == "opening_yes" { "yes" } else { "mission" };
    assert!(offers_mission(
        &talk(owner, admitted, npc, 102, opening).await?
    ));
    if case == "level" {
        // The offer was made at level five; level six refuses the confirmation and
        // any later offer (Crystal npc/vascalir.lua:64-66).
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
    if matches!(case, "opening" | "opening_yes") {
        return Ok(());
    }
    if case == "report" {
        // Seed the loaded catapults so this case isolates the report confirmation.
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
        talk(owner, admitted, npc, 104, "bye").await?;
        talk(owner, admitted, npc, 105, "hi").await?;
        assert_eq!(stage(h).await?, 4);
        assert_eq!(carried(h, "oteryn:item.tibia.i3426").await?, 0);
        talk(owner, admitted, npc, 106, "yes").await?;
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
            command_id: 107,
            item_fence: admitted.item_fence,
        },
        WorldObjectTarget {
            placement,
            expected_revision: revision,
        },
    );
    let outcome = if case == "revision_wait" {
        use crate::gameplay_transport::quest_callbacks::ROOKIE_REVISION_WAIT;
        use std::sync::Arc;
        use std::time::Duration;

        let fence = admitted.item_fence.ok_or("Rookie item fence")?;
        let slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let ready = Arc::new(tokio::sync::Notify::new());
        let use_pile = ROOKIE_REVISION_WAIT.scope(Arc::clone(&ready), use_pile);
        tokio::pin!(use_pile);
        tokio::select! {
            _ = &mut use_pile => return Err("Rookie use finished before waiting for the revision slot".into()),
            result = tokio::time::timeout(Duration::from_secs(5), ready.notified()) => result?,
        }
        let lane = owner
            .spell_lane
            .try_acquire()
            .ok_or("Rookie use occupied the spell lane while waiting for its slot")?;
        drop(lane);
        drop(slot);
        use_pile.await
    } else if case == "snapshot_wait" {
        use crate::gameplay_transport::quest_callbacks::ROOKIE_SNAPSHOT_WAIT;
        use std::sync::Arc;
        use std::time::Duration;

        let pause = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        *owner
            .states
            .quest_callbacks
            .before_commit
            .lock()
            .map_err(|_| "Rookie commit probe")? = Some(Arc::clone(&pause));
        let snapshot = Arc::new(tokio::sync::Notify::new());
        let use_pile = ROOKIE_SNAPSHOT_WAIT.scope(Arc::clone(&snapshot), use_pile);
        let probe = async {
            tokio::time::timeout(Duration::from_secs(5), pause.0.notified()).await?;
            let attack = owner.states.attack.lock().await;
            pause.1.notify_one();
            tokio::time::timeout(Duration::from_secs(5), snapshot.notified()).await?;
            assert_eq!(stage(h).await?, 2);
            assert!(
                owner.runtime.try_lock().is_ok(),
                "snapshot wait held the Channel runtime"
            );
            drop(attack);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (outcome, probe) = tokio::join!(use_pile, probe);
        probe?;
        outcome
    } else {
        use_pile.await
    };
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    assert_eq!(stage(h).await?, 2);
    assert_eq!(carried(h, "oteryn:item.tibia.i12724").await?, 1);
    Ok(())
}
