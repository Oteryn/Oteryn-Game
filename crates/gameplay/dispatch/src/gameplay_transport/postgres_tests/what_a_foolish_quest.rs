use super::fixture::{Harness, debug};
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult, quest_world_callbacks_fixtures as fixture,
};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack,
    QuestTransition, world_callbacks::Callback,
};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};

pub(super) const BASKET: &str = "foolish-cat-basket";

#[test]
fn foolish_basket_native_use_mints_once_and_expires_exact_creature() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callback = fixture::callback(BASKET)?;
    let position = callback.selector.native.ok_or("basket location")?.position;
    super::kill_reward_e2e_fixtures::scenario_thread::run("foolish-basket", move || {
        fixture::scenario(BASKET, position, false)
    })
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    eprintln!(
        "POSTGRES_DATABASE_READY foolish_basket_native_use_mints_once_and_expires_exact_creature"
    );
    let seed = "oteryn:quest-transition/fixture/foolish-basket-prerequisite";
    let production = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let mut transitions = vec![
        production
            .transition(&callback.key)
            .ok_or("basket transition")?
            .clone(),
    ];
    let stage = callback
        .storage
        .iter()
        .find(|state| state.preserve)
        .ok_or("basket stage guard")?;
    transitions.push(QuestTransition {
        key: seed.into(),
        quest: callback.quest.clone(),
        effects: vec![QuestEffect {
            track: stage.track.clone(),
            from: QuestComparison::Eq(0),
            effect: QuestEffectKind::Set(stage.minimum),
        }],
        completes: false,
        experience: None,
        world_change: None,
    });
    let catalogue = std::sync::Arc::new(
        QuestStateCatalogue::new(
            "content-1",
            callback
                .storage
                .iter()
                .map(|state| QuestTrack {
                    key: state.track.clone(),
                    quest: callback.quest.clone(),
                    initial: 0,
                    min: 0,
                    max: state.maximum.max(state.set),
                })
                .collect(),
            transitions,
        )
        .map_err(debug)?,
    );
    owner.quest_catalogue = Some(catalogue.clone());
    let source = callback.selector.native.as_ref().ok_or("basket selector")?;
    let at = source.position;
    let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, source.ordinal)
        .ok_or("basket map key")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let intent = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: 0,
    })
    .map_err(debug)?;

    let refused = fixture::wire(owner, admitted, 1, 2, intent.clone()).await?;
    assert_ne!(
        decode_use_result(&refused).map_err(debug)?,
        UseDisposition::Committed
    );
    let count = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_quest_floor_rewards")
            .fetch_one(&h.pool)
    };
    assert_eq!(count().await?, 0);

    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let seeded = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: seed.into(),
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(900).map_err(debug)?,
                )),
            },
            catalogue,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(seeded, QuestTransitionOutcome::Committed(_)));
    drop(slot);

    elapse_use_cooldown(owner)?;
    let committed = fixture::wire(owner, admitted, 2, 2, intent.clone()).await?;
    assert_eq!(
        decode_use_result(&committed).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(
        fixture::wire(owner, admitted, 2, 2, intent.clone()).await?,
        committed
    );
    elapse_use_cooldown(owner)?;
    let repeated = fixture::wire(owner, admitted, 3, 2, intent).await?;
    assert_ne!(
        decode_use_result(&repeated).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(count().await?, 1);

    let reward: (String, Vec<u8>) = sqlx::query_as(
        "SELECT i.definition_production_key,g.spatial_position FROM game_quest_floor_rewards r
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_ground_locations g USING(item_instance_id)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(Some(&reward.0), callback.effects.floor_reward.as_ref());
    assert_eq!(
        reward.1,
        crate::durability::map_item_mint_audit::map_item_spatial_position(at.x, at.y, at.floor)
    );

    let scope = owner.runtime.lock().await.binding().runtime_scope();
    let visible = owner.root.read_item_loop_ground_for_scope(scope).await?;
    assert!(
        visible
            .iter()
            .any(|entry| entry.item.definition.production_key == reward.0
                && entry.item.ground.spatial_position == reward.1)
    );

    let spawn = callback
        .effects
        .transient_spawn
        .as_ref()
        .ok_or("transient spawn")?;
    let expected = fixture::local(spawn.position(at).ok_or("adjacent tile")?);
    let cat = {
        let runtime = owner.runtime.lock().await;
        let creatures = runtime.current_live_creature_census().map_err(debug)?;
        let [cat] = creatures.as_slice() else {
            return Err("one exact spawned cat".into());
        };
        assert_eq!(
            runtime.read_actor_position(*cat).map_err(debug)?.position(),
            expected
        );
        *cat
    };
    let due = owner
        .states
        .quest_callbacks
        .next_encounter_due_us()
        .ok_or("cat expiry")?;
    owner.drain_quest_encounter_deadlines().await;
    assert!(owner.runtime.lock().await.read_actor_position(cat).is_ok());
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_micros(due))
        .ok_or("semantic clock")?;
    owner.drain_quest_encounter_deadlines().await;
    assert!(owner.runtime.lock().await.read_actor_position(cat).is_err());
    assert_eq!(count().await?, 1);
    Ok(())
}

fn elapse_use_cooldown(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("semantic clock")?;
    Ok(())
}

#[test]
fn foolish_bozo_consumes_cloth_and_grants_jester_outfit_and_final_addon() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let callback = fixture::callback(BASKET)?;
    let position = callback.selector.native.ok_or("basket location")?.position;
    super::kill_reward_e2e_fixtures::scenario_thread::run("foolish-bozo", move || {
        fixture::scenario("foolish-cat-basket#bozo", position, false)
    })
}

pub(super) async fn exercise_bozo(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Offering};
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
    let callbacks = reward_callbacks::load()?;
    let reward = |suffix: &str| {
        callbacks
            .iter()
            .find(|row| row.key.strip_prefix("oteryn:quest-reward/foolish-") == Some(suffix))
            .ok_or("Bozo reward callback")
    };
    let first = reward("outfit-red")?;
    let last = reward("stage-35")?;
    let seed = |callback: &reward_callbacks::RewardCallback| {
        callback
            .storage
            .iter()
            .map(|state| (state.track.clone(), state.minimum))
            .chain(
                callback
                    .requires
                    .iter()
                    .map(|state| (state.track.clone(), state.minimum)),
            )
            .collect::<Vec<_>>()
    };
    let [bozo] =
        super::classic_quests_fixtures::install(owner, admitted, [first.npc.as_str()]).await?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &seed(first),
        220,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    super::classic_quests_fixtures::talk(owner, admitted, bozo, 3000, "hi").await?;
    let mut sequence = 3001;
    for colour in ["red", "blue", "green", "yellow"] {
        let hand_in = reward(&format!("outfit-{colour}"))?;
        let [cloth] = hand_in.take.as_slice() else {
            return Err("one cloth hand-in".into());
        };
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        let position = fixture::callback(BASKET)?
            .selector
            .native
            .ok_or("basket")?
            .position;
        fixture::input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position,
                item: cloth.item.clone(),
                count: cloth.count,
            },
            sequence,
            true,
        )
        .await?;
        for word in ["jester outfit", "yes"] {
            let outcome =
                super::qengine_rewards_fixtures::talk(owner, admitted, bozo, sequence, word)
                    .await?;
            assert_eq!(outcome, NpcIntentDisposition::Ok);
            sequence += 1;
        }
        let left: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
             WHERE lifecycle=1 AND definition_production_key=$1",
        )
        .bind(&cloth.item)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(left, 0);
    }
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &seed(last),
        221,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    for word in ["mission", "yes"] {
        let outcome =
            super::qengine_rewards_fixtures::talk(owner, admitted, bozo, sequence, word).await?;
        assert_eq!(outcome, NpcIntentDisposition::Ok);
        sequence += 1;
    }
    let completed: bool = sqlx::query_scalar(
        "SELECT completes FROM game_character_quest_receipts WHERE transition_key=$1",
    )
    .bind(&last.key)
    .fetch_one(&h.pool)
    .await?;
    assert!(completed);
    let owned: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts
         WHERE unlock_key LIKE 'oteryn:outfit.jester/quest-grant/%' ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        owned,
        [
            "oteryn:outfit.jester/quest-grant/0",
            "oteryn:outfit.jester/quest-grant/2"
        ]
    );
    Ok(())
}
