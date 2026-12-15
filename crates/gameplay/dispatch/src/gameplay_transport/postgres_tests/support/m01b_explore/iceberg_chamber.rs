//! Fixed iceberg chamber uses real first STEP and separate three-kill evidence.
use super::koshei::{relocate, step};
use super::*;
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(in super::super) const QUEST: &str = "oteryn:quest.authored.chakoya_iceberg_mini_world_change";
pub(in super::super) const PREFIX: &str =
    "oteryn:quest-progress/authored/chakoya_iceberg_mini_world_change/";
pub(in super::super) const START: Position = Position {
    x: 32621,
    y: 32556,
    floor: -6,
};

pub(in super::super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene};
    let tile = |position, ids| ExpectedTile {
        position,
        ids,
        counted_entry: None,
    };
    native_scene(
        native,
        vec![
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z06-x127-y127.b3"
                )),
                region: (6, 127, 127),
                bounds: (32618, 32553, 32623, 32557),
                start: (START.x, START.y),
                expected: vec![
                    tile((32620, 32554), vec![799, 7107, 7163]),
                    tile((32620, 32553), vec![6869, 6729, 6952]),
                    tile((32618, 32555), vec![6869, 6728]),
                    tile((32622, 32555), vec![6591, 7110, 6728]),
                    tile((32621, 32555), vec![6585]),
                    tile((START.x, START.y), vec![799]),
                ],
            },
            iceberg_entry::crop(),
        ],
        &[],
    )
}

pub(in super::super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("iceberg chamber actor")?;
    step(owner, admitted, 1, StepDirection::North).await?;
    assert_eq!(counts(h).await?, (0, 0, 0));
    relocate(
        owner,
        actor,
        admitted.game_session_id,
        Position {
            x: 32622,
            y: 32586,
            floor: -7,
        },
    )
    .await?;
    step(owner, admitted, 2, StepDirection::North).await?;
    let first:i64=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
        .bind(super::super::fixture::id(41).as_slice()).bind(format!("{PREFIX}s1")).fetch_one(&h.pool).await?;
    assert_eq!(first, 1, "first survey is a real native visit");
    assert_eq!(counts(h).await?, (0, 0, 0));
    relocate(owner, actor, admitted.game_session_id, START).await?;
    step(owner, admitted, 3, StepDirection::North).await?;
    assert_eq!(
        counts(h).await?,
        (0, 0, 0),
        "first survey cannot replace three-kill evidence"
    );
    earn_kills(owner, admitted, h).await?;
    step(owner, admitted, 3, StepDirection::North).await?;
    assert_eq!(
        counts(h).await?,
        (0, 0, 0),
        "new evidence cannot retro-credit a refused visit"
    );
    relocate(owner, actor, admitted.game_session_id, START).await?;
    let premium = owner
        .premium_coordinator
        .take()
        .ok_or("Current Premium provider")?;
    let refused = step(owner, admitted, 4, StepDirection::North).await;
    owner.premium_coordinator = Some(premium);
    refused?;
    assert_eq!(counts(h).await?, (0, 0, 0));
    step(owner, admitted, 4, StepDirection::North).await?;
    assert_eq!(counts(h).await?, (0, 0, 0));
    relocate(owner, actor, admitted.game_session_id, START).await?;
    step(owner, admitted, 5, StepDirection::North).await?;
    assert_eq!(counts(h).await?, (1, 1, 0));
    step(owner, admitted, 5, StepDirection::North).await?;
    assert_eq!(counts(h).await?, (1, 1, 0));
    step(owner, admitted, 6, StepDirection::South).await?;
    step(owner, admitted, 7, StepDirection::North).await?;
    assert_eq!(
        counts(h).await?,
        (1, 1, 0),
        "revisits cannot farm or complete the whole quest"
    );
    let xp = "SELECT total_experience::bigint FROM game_character_progression_state";
    let before_xp: i64 = sqlx::query_scalar(xp).fetch_one(&h.pool).await?;
    let map = owner.bundle_map().ok_or("native map")?;
    use oteryn_gameplay_world::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_object as wire;
    let placement_key = oteryn_world_bundle::bundle::placement_key(-6, 32620, 32554, 2)
        .ok_or("igloo furniture placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let payload = wire::encode_use_intent(&wire::WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(placement_key),
    })
    .map_err(super::super::fixture::debug)?;
    let result =
        super::super::quest_world_callbacks_fixtures::wire(owner, admitted, 8, 2, payload).await?;
    assert_eq!(
        wire::decode_use_result(&result).map_err(super::super::fixture::debug)?,
        wire::UseDisposition::Committed
    );
    assert_eq!(counts(h).await?, (1, 1, 1));
    let after_xp: i64 = sqlx::query_scalar(xp).fetch_one(&h.pool).await?;
    assert_eq!(after_xp - before_xp, 500);
    Ok(())
}

async fn earn_kills(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::super::fixture::debug;
    use crate::foundation::{
        CharacterId, CharacterLease, CommandId, CommandRef, OwnerDamageCommand,
    };
    use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    let lease = CharacterLease::new(
        CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
        fence.character_lease_generation,
    )
    .map_err(debug)?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, lease)
            .map_err(debug)?;
    }
    let queue = owner.states.attack.lock().await.kills().clone();
    let at = super::super::quest_world_callbacks_fixtures::local(Position {
        x: 32620,
        y: 32557,
        floor: -6,
    });
    let before = counts(h).await?;
    let bindings = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.authored_bindings())
        .ok_or("authored quest bindings")?;
    let quest = bindings
        .quests
        .iter()
        .find(|quest| quest.quest == QUEST)
        .ok_or("patrol quest")?;
    let mut credited = 0;
    for stage in &quest.stages {
        let oteryn_gameplay_quests::quest::authored_bindings::Trigger::Kill { counter } =
            &stage.trigger
        else {
            continue;
        };
        let now = owner.owner_now();
        {
            let mut runtime = owner.runtime.lock().await;
            let pin = runtime.content_pin().clone();
            runtime
                .realize_native_qualification_spawn_for_source(
                    u16::try_from(credited + 1)?,
                    pin,
                    &counter.creature,
                    at,
                )
                .map_err(debug)?;
            let target = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|row| row.position == at)
                .ok_or("spawned Chakoya")?
                .actor;
            let snapshot = runtime.companion_snapshot(target).map_err(debug)?;
            runtime
                .borrow_exact_actor_commit_at(now.get() / 1000)
                .commit_damage_for_bound_attacker(
                    target,
                    actor,
                    CommandRef::new(session, CommandId::new(9001 + credited).map_err(debug)?),
                    0,
                    OwnerDamageCommand {
                        target: counter.creature.as_bytes(),
                        occurrence: b"iceberg-patrol",
                        binding: b"iceberg-patrol",
                        damage: snapshot.maximum_health,
                    },
                )
                .map_err(debug)?;
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue: &queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                target,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    actor,
                    session,
                },
                now.get() / 1000,
                Some(now),
            );
        }
        owner.drain_kill_rewards(session).await;
        credited += 1;
        let value: i64 =
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(&counter.track)
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(value, i64::try_from(credited)?);
    }
    assert_eq!(credited, 3);
    assert_eq!(counts(h).await?, before);
    Ok(())
}

pub(in super::super) async fn counts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key='oteryn:quest-callback/m01b/chakoya-iceberg-mini-world-change/s3/entry'),(SELECT coalesce(max(value),0) FROM game_character_quest_tracks WHERE track_key=$1),(SELECT count(*) FROM game_character_quest_states WHERE quest_key=$2 AND completed_character_revision IS NOT NULL)")
        .bind(format!("{PREFIX}s3")).bind(QUEST).fetch_one(&h.pool).await?)
}
