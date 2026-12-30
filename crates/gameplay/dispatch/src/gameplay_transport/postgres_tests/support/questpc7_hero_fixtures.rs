#[path = "questpc7_hero_fixtures/chambers.rs"]
mod chambers;

use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

const TRACK: &str = "oteryn:quest-progress/questpc7/hero/programme";

const KILLS: &str = "oteryn:quest-progress/questpc7/hero/constructs";

const BOSS: &str = "oteryn:quest-progress/questpc7/hero/maxxen";

async fn reward_quantities(h: &Harness) -> TestResult<[i64; 6]> {
    use super::questpc7_outfit_items_fixtures::quantity;

    Ok([
        quantity(h, 2853).await?,
        quantity(h, 21897).await?,
        quantity(h, 21203).await?,
        quantity(h, 3035).await?,
        quantity(h, 9058).await?,
        quantity(h, 836).await?,
    ])
}

async fn reward_sources(h: &Harness) -> TestResult<i64> {
    let count = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$1",
    )
    .bind("oteryn:quest-callback/questpc7-hero-reward")
    .fetch_one(&h.pool)
    .await?;
    Ok(count)
}

async fn professor_grants(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievement_grant_requests r \
         JOIN game_account_achievements a USING (account_id, achievement_key) \
         WHERE r.achievement_key = 'oteryn:achievement/the_professor_s_nut' \
           AND r.source_kind = 'oteryn:quest-world-reward'",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn value(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    key: &str,
) -> TestResult<i64> {
    let f = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let s = owner
        .root
        .read_character_quest_state(owner.character, f.character_id)
        .await
        .map_err(debug)?;
    Ok(s.tracks().get(key).copied().unwrap_or(-1))
}

async fn walk(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    x: i32,
    y: i32,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    for _ in 0..32 {
        let p = owner
            .runtime
            .lock()
            .await
            .read_actor_position(a.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position();
        if (p.x, p.y) == (x, y) {
            return Ok(());
        }
        let direction = if p.x < x {
            StepDirection::East
        } else if p.x > x {
            StepDirection::West
        } else if p.y < y {
            StepDirection::South
        } else {
            StepDirection::North
        };
        tokio::time::sleep(std::time::Duration::from_millis(210)).await;
        let n = a.continuity.next_command_id;
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            a,
            n,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
    }
    Err("walk bound".into())
}

async fn use_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    x: u16,
    y: u16,
    appearance: u16,
) -> TestResult<oteryn_protocol_oteryn::world_object::UseDisposition> {
    tokio::time::sleep(std::time::Duration::from_millis(210)).await;
    let target = super::questpc7_hoist_story_fixtures::target(
        owner,
        Position { x, y, floor: -14 },
        appearance,
    )?;
    let n = a.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(owner, a, n, 2, target).await?;
    oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)
}

async fn guardian(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    x: i32,
    y: i32,
) -> TestResult<Option<crate::foundation::ExactActorRef>> {
    let r = owner.runtime.lock().await;
    let found: Vec<_> = r
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .filter(|(_, p, s)| {
            s.is_none()
                && p.position() == crate::foundation::MovementLocalPosition { x, y, floor: 14 }
        })
        .map(|(a, _, _)| a)
        .collect();
    assert!(found.len() <= 1);
    Ok(found.first().copied())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    shared: bool,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("QUESTPC7_HERO POSTGRES_STARTED version={version}");
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load().map_err(debug)?;
    assert!(
        callbacks
            .iter()
            .any(|c| c.key == "oteryn:quest-callback/questpc7-hero-entry"),
        "selected Hero native entry is absent"
    );
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let actor = a.runtime_actor.ok_or("actor")?;
    let f = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            a.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(f.character_id.as_bytes()).map_err(debug)?,
                f.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([3, 4, 6, 11, 15, 18, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    assert_eq!(value(owner, a, TRACK).await?, -1);
    assert_eq!(
        value(owner, a, "oteryn:quest-progress/hero_rathleton/access_door").await?,
        -1
    );
    walk(owner, a, 33564, 31951).await?;
    assert_eq!(
        value(owner, a, TRACK).await?,
        -1,
        "no investigation before Squire"
    );
    walk(owner, a, 33565, 31951).await?;
    // This isolated investigation starts on the workshop map. The separate
    // earned_votes_to_squire journey proves which promotion completes the quest.
    let election = oteryn_gameplay_world_change::owner::civic::rathleton().ok_or("election")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions(
        h,
        owner,
        a,
        &[(
            election.rank_track.clone(),
            i64::try_from(election.ranks.len())?,
        )],
        std::slice::from_ref(&election.quest),
        107,
    )
    .await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    walk(owner, a, 33564, 31951).await?;
    assert_eq!(value(owner, a, TRACK).await?, 1);
    walk(owner, a, 33565, 31951).await?;
    walk(owner, a, 33564, 31951).await?;
    assert_eq!(value(owner, a, TRACK).await?, 1);
    walk(owner, a, 33568, 31951).await?;
    assert_eq!(
        value(owner, a, TRACK).await?,
        1,
        "investigation evidence is required before dungeon access"
    );
    walk(owner, a, 33566, 31951).await?;
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    assert_eq!(
        use_at(owner, a, 33567, 31950, 20476).await?,
        UseDisposition::Rejected
    );
    owner.premium_coordinator = premium;
    assert_eq!(value(owner, a, TRACK).await?, 1);
    assert_eq!(
        use_at(owner, a, 33567, 31950, 20476).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, TRACK).await?, 2);
    walk(owner, a, 33568, 31951).await?;
    assert_eq!(
        value(owner, a, TRACK).await?,
        2,
        "Squire is required even with evidence"
    );

    // Marvin completes the civic quest on promotion to Squire.
    let civic = "oteryn:quest.authored.rathleton_quest";
    let hash = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(civic))
        .ok_or("civic quest")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_quest_states
         (character_id, quest_key, pinned_content_revision, definition_hash,
          started_character_revision, completed_character_revision, committed_character_revision)
         SELECT character_id, $2, 'content-1', $3, character_revision, character_revision, character_revision
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(super::fixture::id(41).as_slice())
    .bind(civic)
    .bind(hash.as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    walk(owner, a, 33566, 31951).await?;
    walk(owner, a, 33568, 31951).await?;
    assert_eq!(value(owner, a, TRACK).await?, 3);
    if shared {
        exercise_shared(owner, a, &callbacks, "hero-shared-deep-entry").await?;
        return chambers::exercise(owner, a, &callbacks).await;
    }
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert_eq!(
        guardian(owner, 33570, 31951).await?,
        None,
        "boss cannot start before the ten constructs"
    );
    walk(owner, a, 33570, 31952).await?;
    assert_eq!(
        use_at(owner, a, 33571, 31952, 1855).await?,
        UseDisposition::Rejected,
        "no premature loot"
    );
    for count in 1..=10 {
        let target = guardian(owner, 33566, 31950)
            .await?
            .ok_or("native construct")?;
        super::questpc7_native_deaths_fixtures::lethal_creature(
            owner,
            a,
            target,
            12000 + count,
            "oteryn:creature.glooth_golem",
        )
        .await?;
        assert_eq!(value(owner, a, KILLS).await?, i64::try_from(count)?);
        owner.refresh_quest_session(a.game_session_id, false).await;
        assert_eq!(guardian(owner, 33566, 31950).await?, None);
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(61))
            .ok_or("clock")?;
        owner.refresh_quest_session(a.game_session_id, false).await;
    }
    assert_eq!(
        guardian(owner, 33566, 31950).await?,
        None,
        "quota is bounded"
    );
    assert_eq!(
        use_at(owner, a, 33571, 31952, 1855).await?,
        UseDisposition::Rejected,
        "constructs alone are insufficient"
    );
    let boss = guardian(owner, 33570, 31951)
        .await?
        .ok_or("native Professor Maxxen")?;
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner,
        a,
        boss,
        13000,
        "oteryn:creature.professor_maxxen",
    )
    .await?;
    assert_eq!(value(owner, a, BOSS).await?, 1);
    let premium = owner.premium_coordinator;
    owner.premium_coordinator = None;
    // The quantity query includes platinum coins from the constructs' corpses.
    let before_reward = reward_quantities(h).await?;
    assert_eq!(
        use_at(owner, a, 33571, 31952, 1855).await?,
        UseDisposition::Rejected,
        "fresh Premium is required at reward delivery"
    );
    owner.premium_coordinator = premium;
    assert_eq!(
        reward_quantities(h).await?,
        before_reward,
        "refusal must not mint any reward"
    );
    assert_eq!(reward_sources(h).await?, 0);
    assert_eq!(professor_grants(h).await?, 0);
    assert_eq!(
        use_at(owner, a, 33571, 31952, 1855).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, TRACK).await?, 4);
    assert_eq!(
        value(owner, a, "oteryn:quest-progress/hero_rathleton/access_door").await?,
        1,
        "native dungeon-door access is earned with completion"
    );
    let [containers, blueprints, bags, coins, ingots, walnuts] = before_reward;
    let after_reward = [
        containers + 1,
        blueprints + 1,
        bags + 4,
        coins + 5,
        ingots,
        walnuts + 1,
    ];
    assert_eq!(reward_quantities(h).await?, after_reward);
    assert_eq!(
        professor_grants(h).await?,
        1,
        "Maxxen's chest grants the achievement"
    );
    let completed:bool=sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.hero_of_rathleton_quest'").bind(super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?;
    assert!(completed);
    assert_eq!(
        use_at(owner, a, 33571, 31952, 1855).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        reward_quantities(h).await?,
        after_reward,
        "repeat cannot duplicate rewards"
    );
    assert_eq!(reward_sources(h).await?, 1);
    assert_eq!(
        professor_grants(h).await?,
        1,
        "repeat keeps exactly one grant"
    );
    Ok(())
}

use oteryn_gameplay_quests::quest::world_callbacks::{Callback, SharedTrial};

pub(super) fn shared_world(
    callback: &Callback,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load().map_err(debug)?;
    let mut objects = Vec::new();
    let mut extra = Vec::new();
    for row in callbacks.iter().filter(|row| row.quest == callback.quest) {
        extra.extend(row.teleport);
        if let Some(at) = row.selector.position {
            if row.key != callback.key
                && let Some(item) = row.selector.appearance
            {
                objects.push((at, item));
            }
            extra.extend([at, Position { x: at.x - 1, ..at }]);
        }
        if let Some(SharedTrial::Entry { trial, .. }) = &row.effects.shared_trial {
            extra.extend([trial.arrival, trial.failure]);
            extra.extend(trial.waves.iter().flat_map(|wave| {
                wave.arrival
                    .into_iter()
                    .chain(wave.monsters.iter().map(|m| m.position))
            }));
        }
    }
    super::quest_world_callbacks_fixtures::world_cells(
        callback,
        start,
        callback.selector.appearance.ok_or("legacy entry")?,
        1,
        &objects,
        &[],
        None,
        &extra,
    )
}

async fn place(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    at: Position,
) -> TestResult<crate::foundation::MovementPositionSnapshot> {
    let map = owner.bundle_map().ok_or("shared trial map")?;
    let mut runtime = owner.runtime.lock().await;
    let actor = a.runtime_actor.ok_or("actor")?;
    let expected = runtime.read_actor_position(actor).map_err(debug)?;
    let closed = crate::map::floor::BundleDoors(&map.facts);
    let proof = crate::map::floor::prepare_quest_encounter_ejection(
        &runtime,
        &owner.movement_cells,
        actor,
        a.game_session_id,
        expected,
        crate::foundation::MovementLocalPosition {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        },
        &closed,
    )
    .map_err(debug)?;
    runtime.commit_source_step(proof).map_err(debug)
}

async fn enter_shared(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    at: Position,
) -> TestResult<crate::foundation::MovementPositionSnapshot> {
    let origin = place(owner, a, Position { x: at.x - 1, ..at }).await?;
    let entered = place(owner, a, at).await?;
    let permit = owner
        .spell_lane_permit()
        .await
        .map_err(|error| format!("movement lane: {error:?}"))?;
    Ok(owner
        .step_quest_callback(
            &permit,
            a.runtime_actor.ok_or("actor")?,
            a.game_session_id,
            origin,
            entered,
        )
        .await)
}

/// Waits out the 200 ms world-action clock, so a later USE is not answered Exhausted.
async fn wait_world_action(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    let actor = a.runtime_actor.ok_or("actor")?;
    loop {
        let delay = owner
            .states
            .world_gate
            .lock()
            .map_err(|_| "world gate")?
            .equip_delay(actor, 0, owner.clock_origin.elapsed());
        let Some(delay) = delay else {
            return Ok(());
        };
        tokio::time::sleep(delay).await;
    }
}

async fn exercise_shared(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    callbacks: &[Callback],
    key: &str,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_result};
    let entry = callbacks
        .iter()
        .find(|row| row.key.ends_with(key))
        .ok_or("Deep Terror entry")?;
    let Some(SharedTrial::Entry { group, trial }) = &entry.effects.shared_trial else {
        return Err("Deep Terror trial".into());
    };
    let at = entry.selector.position.ok_or("entry position")?;
    let denied = enter_shared(owner, a, at).await?.position();
    assert_ne!(
        (denied.x, denied.y),
        (i32::from(trial.arrival.x), i32::from(trial.arrival.y))
    );
    let machines: Vec<_> = callbacks.iter().filter(|row| matches!(
        &row.effects.shared_trial, Some(SharedTrial::Machine { group: source, .. }) if source == group
    )).collect();
    assert_eq!(machines.len(), usize::from(trial.quorum));
    for (index, machine) in machines.iter().enumerate() {
        let at = machine.selector.position.ok_or("machine position")?;
        place(owner, a, Position { x: at.x - 1, ..at }).await?;
        let appearance = machine.selector.appearance.ok_or("machine appearance")?;
        let target = super::questpc7_hoist_story_fixtures::target(owner, at, appearance)?;
        wait_world_action(owner, a).await?;
        let command = a.continuity.next_command_id;
        let reply =
            super::quest_world_callbacks_fixtures::wire(owner, a, command, 2, target.clone())
                .await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed
        );
        if index == 0 {
            wait_world_action(owner, a).await?;
            let command = a.continuity.next_command_id;
            let reply =
                super::quest_world_callbacks_fixtures::wire(owner, a, command, 2, target).await?;
            assert_eq!(
                decode_use_result(&reply).map_err(debug)?,
                UseDisposition::Occupied
            );
        }
    }
    let arrived = enter_shared(owner, a, at).await?.position();
    assert_eq!(
        (arrived.x, arrived.y, arrived.floor),
        (
            i32::from(trial.arrival.x),
            i32::from(trial.arrival.y),
            -i16::from(trial.arrival.floor)
        )
    );
    Ok(())
}
